#![cfg_attr(not(test), windows_subsystem = "windows")]

mod elevated;
mod single_instance;

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr;
use std::sync::OnceLock;
use std::time::Duration;

use dioxus::desktop::{Config as DesktopConfig, LogicalSize, WindowBuilder};
use dioxus::prelude::*;
use single_instance::{AcquireOutcome, SingleInstanceGuard};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use velox_engine::{
    config::VeloxPaths,
    error::EngineError,
    ipc::{IpcClient, IpcServer},
    VeloxEngine,
};
use velox_ui::{StudioAppHost, StudioAppProps};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
};

const DAEMON_MUTEX_NAME: &str = "Local\\VeloxStudioDaemonMutex";
const OPEN_WINDOW_EVENT_NAME: &str = "Local\\VeloxStudioOpenWindowEvent";

static STUDIO_BOOT_PROPS: OnceLock<StudioAppProps> = OnceLock::new();

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let is_studio_window = args.iter().any(|a| a == "--studio");
    let is_elevated_setup = args.iter().any(|a| a == "--elevated-net-setup");
    let start_minimized = args.iter().any(|a| a == "--minimized");

    let paths = match resolve_host_paths() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Velox path initialization failed: {e}");
            std::process::exit(1);
        }
    };

    if is_elevated_setup {
        let config_dir = arg_value(&args, "--config-dir")
            .map(PathBuf::from)
            .unwrap_or_else(|| paths.config_dir.clone());
        let certs_dir = arg_value(&args, "--certs-dir")
            .map(PathBuf::from)
            .unwrap_or_else(|| paths.certs_dir.clone());
        if let Err(e) = elevated::run_elevated_net_setup(&config_dir, &certs_dir) {
            eprintln!("Velox elevated net setup failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    if is_studio_window {
        if let Err(e) = run_studio_window_process(&paths) {
            eprintln!("Velox Studio window exited with error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if let Err(e) = run_tray_daemon(paths, start_minimized) {
        eprintln!("Velox daemon error: {e}");
        std::process::exit(1);
    }
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

fn resolve_host_paths() -> Result<VeloxPaths, EngineError> {
    let exe_path = std::env::current_exe()?;
    let exe_dir = exe_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| exe_dir.clone());
    let mut paths = VeloxPaths::resolve(&exe_dir, &local_app_data);

    // Prefer clean C:\velox\www (like C:\xampp\htdocs / C:\laragon\www) when not in portable mode.
    if !exe_dir.join("portable.flag").exists() {
        let preferred_www = PathBuf::from(r"C:\velox\www");
        if std::fs::create_dir_all(&preferred_www).is_ok() {
            paths.www_dir = preferred_www;
        }
    }
    Ok(paths)
}

fn run_studio_window_process(paths: &VeloxPaths) -> Result<(), EngineError> {
    let session_file = paths.config_dir.join("session.json");
    let client = IpcClient::from_session_file(&session_file)?;

    let boot_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let initial_snapshot = boot_rt.block_on(client.get_snapshot())?;
    drop(boot_rt);

    let _ = STUDIO_BOOT_PROPS.set(StudioAppProps {
        client,
        initial_snapshot,
    });

    let window = WindowBuilder::new()
        .with_title("Velox Control Panel")
        .with_inner_size(LogicalSize::new(1280.0, 820.0))
        .with_min_inner_size(LogicalSize::new(900.0, 620.0));

    let cfg = DesktopConfig::new()
        .with_window(window)
        .with_menu(None)
        .with_disable_context_menu(false);

    dioxus::LaunchBuilder::desktop()
        .with_cfg(cfg)
        .launch(studio_root_component);
    Ok(())
}

fn studio_root_component() -> Element {
    let props = STUDIO_BOOT_PROPS
        .get()
        .expect("STUDIO_BOOT_PROPS initialized before launch")
        .clone();
    rsx! {
        StudioAppHost {
            client: props.client,
            initial_snapshot: props.initial_snapshot,
        }
    }
}

fn run_tray_daemon(paths: VeloxPaths, start_minimized: bool) -> Result<(), EngineError> {
    let guard = match SingleInstanceGuard::try_acquire(DAEMON_MUTEX_NAME, OPEN_WINDOW_EVENT_NAME)? {
        AcquireOutcome::Primary(g) => g,
        AcquireOutcome::SecondaryNotified => return Ok(()),
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let engine = VeloxEngine::new(paths.clone())?;
    let session_file = paths.config_dir.join("session.json");
    let _ipc_server = rt.block_on(IpcServer::bind_loopback(engine.clone(), &session_file))?;

    let menu = Menu::new();
    let item_open = MenuItem::new("Open Velox Control Panel", true, None);
    let item_start = MenuItem::new("Start All Services", true, None);
    let item_stop = MenuItem::new("Stop All Services", true, None);
    let item_quit = MenuItem::new("Quit Velox", true, None);
    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();

    let _ = menu.append(&item_open);
    let _ = menu.append(&sep1);
    let _ = menu.append(&item_start);
    let _ = menu.append(&item_stop);
    let _ = menu.append(&sep2);
    let _ = menu.append(&item_quit);

    let icon = build_brand_tray_icon()?;
    let _tray = TrayIconBuilder::new()
        .with_tooltip("Velox — Pure-Rust Local Web Server & Dev Studio")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .build()
        .map_err(|e| EngineError::Runtime(format!("System Tray creation failed: {e}")))?;

    let mut studio_child: Option<Child> = None;
    if !start_minimized {
        ensure_studio_window_spawned(&mut studio_child);
    }

    let open_id = item_open.id().clone();
    let start_id = item_start.id().clone();
    let stop_id = item_stop.id().clone();
    let quit_id = item_quit.id().clone();

    loop {
        pump_win32_messages();

        if guard.poll_open_requested() {
            ensure_studio_window_spawned(&mut studio_child);
        }

        while let Ok(tray_ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = tray_ev
            {
                ensure_studio_window_spawned(&mut studio_child);
            }
        }

        let mut should_quit = false;
        while let Ok(menu_ev) = MenuEvent::receiver().try_recv() {
            if menu_ev.id == open_id {
                ensure_studio_window_spawned(&mut studio_child);
            } else if menu_ev.id == start_id {
                use velox_engine::{
                    log_hub::{LogEntry, ServiceId},
                    runtimes::RuntimeKind,
                };
                if !engine.is_runtime_installed(RuntimeKind::Php)
                    && !engine.is_runtime_installed(RuntimeKind::MariaDb)
                {
                    engine.log_hub.push(LogEntry::now(
                        ServiceId::Velox,
                        true,
                        "PHP & MySQL belum terpasang. Silakan klik Install PHP & MySQL (1-Klik) di Control Panel.".into(),
                    ));
                    ensure_studio_window_spawned(&mut studio_child);
                } else {
                    let eng = engine.clone();
                    rt.spawn(async move {
                        if let Err(e) = eng.start_core_services().await {
                            eng.log_hub.push(LogEntry::now(
                                ServiceId::Velox,
                                true,
                                format!("Start All gagal: {e}"),
                            ));
                        }
                    });
                }
            } else if menu_ev.id == stop_id {
                let eng = engine.clone();
                rt.spawn(async move {
                    let _ = eng.stop_all_services().await;
                });
            } else if menu_ev.id == quit_id {
                should_quit = true;
            }
        }

        if should_quit {
            if let Some(mut child) = studio_child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = rt.block_on(engine.stop_all_services());
            let _ = std::fs::remove_file(&session_file);
            break;
        }

        std::thread::sleep(Duration::from_millis(40));
    }

    Ok(())
}

fn ensure_studio_window_spawned(slot: &mut Option<Child>) {
    if let Some(child) = slot.as_mut() {
        match child.try_wait() {
            Ok(None) => return, // Studio window is already open
            _ => *slot = None,
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Ok(child) = Command::new(exe).arg("--studio").spawn() {
            *slot = Some(child);
        }
    }
}

fn pump_win32_messages() {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn build_brand_tray_icon() -> Result<Icon, EngineError> {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let in_box = (2..30).contains(&x) && (2..30).contains(&y);
            if !in_box {
                continue;
            }
            // Monochrome Bento obsidian square (#141517) with crisp white 'V' mark
            let dx_left = (x as i32) - (8 + ((y as i32 - 8) * 7) / 16);
            let dx_right = (x as i32) - (23 - ((y as i32 - 8) * 7) / 16);
            let is_v_stroke =
                (8..=24).contains(&y) && (dx_left.abs() <= 1 || dx_right.abs() <= 1);
            if is_v_stroke {
                rgba[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
            } else {
                rgba[idx..idx + 4].copy_from_slice(&[20, 21, 23, 255]);
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32)
        .map_err(|e| EngineError::Runtime(format!("invalid tray icon RGBA buffer: {e}")))
}
