pub mod components;
pub mod views;

use dioxus::prelude::*;
use velox_engine::{
    config::ThemeMode,
    desktop_actions::ConfigTarget,
    ipc::{EngineSnapshot, IpcClient, IpcRequest, IpcResponse},
    runtimes::RuntimeKind,
    supervisor::ServiceState,
};

use components::{FloatingRail, TopHeader};
use views::{
    dashboard::DashboardView,
    drawers::RuntimeSetupModal,
    port_doctor::PortDoctorView,
};

const OFFLINE_STYLESHEET: &str = include_str!("../assets/tailwind.css");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Dashboard,
    Projects,
    ApiTester,
    Database,
    PortDoctor,
}

#[derive(Props, Clone, PartialEq)]
pub struct StudioAppProps {
    pub client: IpcClient,
    pub initial_snapshot: EngineSnapshot,
}

#[allow(non_snake_case)]
pub fn StudioAppHost(props: StudioAppProps) -> Element {
    let client = props.client.clone();
    let mut snapshot = use_signal(|| props.initial_snapshot.clone());
    let mut active_tab = use_signal(|| ActiveTab::Dashboard);
    let mut runtimes_open = use_signal(|| false);
    let mut status_banner = use_signal(|| None::<String>);
    let mut is_busy = use_signal(|| false);
    let mut web_busy = use_signal(|| false);
    let mut maria_busy = use_signal(|| false);

    // Poll snapshot every 1.2s so download progress bars & Live Console Logs feel smooth and real-time.
    {
        let poll_client = client.clone();
        use_future(move || {
            let poll_client = poll_client.clone();
            async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                    if let Ok(fresh) = poll_client.get_snapshot().await {
                        snapshot.set(fresh);
                    }
                }
            }
        });
    }

    let snap = snapshot.read().clone();
    let theme_str = match snap.settings.theme {
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    };

    let maria_running = matches!(snap.mariadb_state, ServiceState::Running { .. });
    let running_services = usize::from(snap.web_running) + usize::from(maria_running);
    let any_running = running_services > 0;
    let conflict_count = snap.ports.iter().filter(|p| p.conflict).count();

    let client_theme = client.clone();
    let on_toggle_theme = move |_| {
        let next = match snapshot.read().settings.theme {
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Light,
        };
        let c = client_theme.clone();
        spawn(async move {
            if let Ok(IpcResponse::Snapshot(s)) = c.call(IpcRequest::SetTheme(next)).await {
                snapshot.set(s);
            }
        });
    };

    // Start All / Stop All: if neither PHP nor MySQL is installed, open setup modal gracefully instead of throwing raw error!
    let client_toggle_all = client.clone();
    let on_toggle_all_services = move || {
        if *is_busy.read() || *web_busy.read() || *maria_busy.read() {
            return;
        }
        let cur = snapshot.read().clone();
        let cur_running =
            cur.web_running || matches!(cur.mariadb_state, ServiceState::Running { .. });
        if !cur_running && !cur.php_installed && !cur.mariadb_installed {
            runtimes_open.set(true);
            status_banner.set(Some(
                "Pasang PHP & MySQL portable terlebih dahulu (1 klik), lalu klik Start All."
                    .into(),
            ));
            return;
        }

        is_busy.set(true);
        let c = client_toggle_all.clone();
        let req = if cur_running {
            IpcRequest::StopAllServices
        } else {
            IpcRequest::StartCoreServices
        };
        spawn(async move {
            match c.call(req).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(None);
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
            is_busy.set(false);
        });
    };

    let client_web = client.clone();
    let on_toggle_web = move |_| {
        if *web_busy.read() || *is_busy.read() {
            return;
        }
        web_busy.set(true);
        let c = client_web.clone();
        let is_on = snapshot.read().web_running;
        let req = if is_on {
            IpcRequest::StopWebServer
        } else {
            IpcRequest::StartWebServer
        };
        spawn(async move {
            match c.call(req).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(None);
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
            web_busy.set(false);
        });
    };

    let client_maria = client.clone();
    let on_toggle_mariadb = move |_| {
        if *maria_busy.read() || *is_busy.read() {
            return;
        }
        let cur = snapshot.read().clone();
        if !cur.mariadb_installed {
            runtimes_open.set(true);
            return;
        }
        if matches!(
            cur.mariadb_state,
            ServiceState::Starting | ServiceState::Stopping
        ) {
            return;
        }
        maria_busy.set(true);
        let is_on = matches!(cur.mariadb_state, ServiceState::Running { .. });
        let req = if is_on {
            IpcRequest::StopMariaDb
        } else {
            IpcRequest::StartMariaDb
        };
        let c = client_maria.clone();
        spawn(async move {
            match c.call(req).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(None);
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
            maria_busy.set(false);
        });
    };

    let client_install = client.clone();
    let trigger_install = move |kind: RuntimeKind| {
        let c = client_install.clone();
        runtimes_open.set(true);
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::InstallRuntime(kind)).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_install_all = client.clone();
    let trigger_install_all = move |_| {
        let c = client_install_all.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::InstallAllRuntimes).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_web = client.clone();
    let trigger_open_web = move |_| {
        let c = client_open_web.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenWebBrowser).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_www = client.clone();
    let trigger_open_www = move || {
        let c = client_open_www.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenWwwFolder).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_term = client.clone();
    let trigger_open_term = move |_| {
        let c = client_open_term.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenTerminal).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_cfg = client.clone();
    let trigger_open_cfg = move |target: ConfigTarget| {
        let c = client_open_cfg.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenConfigFile(target)).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_shift_http = client.clone();
    let trigger_shift_http = move |_| {
        let c = client_shift_http.clone();
        spawn(async move {
            match c.call(IpcRequest::ShiftHttpPort).await {
                Ok(IpcResponse::PortShifted(new_port)) => {
                    status_banner.set(Some(format!(
                        "Port Web Server berhasil dipindah ke :{new_port}"
                    )));
                    if let Ok(s) = c.get_snapshot().await {
                        snapshot.set(s);
                    }
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_shift = client.clone();
    let trigger_shift_maria = move |_| {
        let c = client_shift.clone();
        spawn(async move {
            match c.call(IpcRequest::ShiftMariaDbPort).await {
                Ok(IpcResponse::PortShifted(new_port)) => {
                    status_banner.set(Some(format!(
                        "Port MySQL berhasil dipindah ke :{new_port}"
                    )));
                    if let Ok(s) = c.get_snapshot().await {
                        snapshot.set(s);
                    }
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_kill = client.clone();
    let trigger_kill = move |pid: u32| {
        let c = client_kill.clone();
        spawn(async move {
            match c.call(IpcRequest::KillPortPid(pid)).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(format!(
                        "Proses bentrok (PID {pid}) berhasil dihentikan."
                    )));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_rescan = client.clone();
    let trigger_rescan = move |_| {
        let c = client_rescan.clone();
        spawn(async move {
            if let Ok(s) = c.get_snapshot().await {
                snapshot.set(s);
            }
        });
    };

    let mut toggle_all_header = on_toggle_all_services.clone();
    let mut toggle_all_panel = on_toggle_all_services.clone();
    let open_www_rail = trigger_open_www.clone();
    let open_www_panel = trigger_open_www.clone();

    rsx! {
        div {
            id: "app",
            "data-theme": "{theme_str}",
            class: "velox-shell group/app bg-[#F3F4F2] data-[theme=dark]:bg-[#111214]",
            style { "{OFFLINE_STYLESHEET}" }

            FloatingRail {
                active_tab: *active_tab.read(),
                runtimes_open: *runtimes_open.read(),
                theme: snap.settings.theme,
                on_select_tab: move |t| active_tab.set(t),
                on_open_www: move |_| open_www_rail(),
                on_toggle_runtimes: move |_| {
                    let next = !*runtimes_open.read();
                    runtimes_open.set(next);
                },
                on_toggle_theme,
            }

            div { class: "velox-container",
                TopHeader {
                    active_tab: *active_tab.read(),
                    running_services,
                    conflict_count,
                    any_running,
                    on_select_tab: move |t| active_tab.set(t),
                    on_toggle_all_services: move |_| toggle_all_header(),
                }

                if let Some(msg) = status_banner.read().clone() {
                    div { class: "notice-banner",
                        span { "{msg}" }
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| status_banner.set(None),
                            "✕"
                        }
                    }
                }

                match *active_tab.read() {
                    ActiveTab::Dashboard => rsx! {
                        DashboardView {
                            snapshot: snap.clone(),
                            any_running,
                            web_busy: *web_busy.read(),
                            maria_busy: *maria_busy.read(),
                            on_toggle_all: move |_| toggle_all_panel(),
                            on_toggle_web,
                            on_toggle_mariadb,
                            on_open_web: trigger_open_web,
                            on_open_www: move |_| open_www_panel(),
                            on_open_terminal: trigger_open_term,
                            on_open_config: trigger_open_cfg,
                            on_open_runtimes: move |_| runtimes_open.set(true),
                            on_install_all: trigger_install_all.clone(),
                            on_navigate: move |t| active_tab.set(t),
                        }
                    },
                    ActiveTab::PortDoctor => rsx! {
                        PortDoctorView {
                            ports: snap.ports.clone(),
                            http_port: snap.settings.http_port,
                            mariadb_port: snap.settings.mariadb_port,
                            on_refresh: trigger_rescan,
                            on_kill_pid: trigger_kill,
                            on_shift_http: trigger_shift_http,
                            on_shift_mariadb: trigger_shift_maria,
                        }
                    },
                    ActiveTab::Projects => rsx! {
                        MilestonePreviewCard {
                            title: "Projects (Auto-Domain .test & Sleep Mode Next.js)",
                            subtitle: "Untuk sekarang kamu sudah bisa langsung menaruh folder project PHP/HTML di Explorer (www) dan membukanya lewat http://localhost. Di Sprint 2, tab ini otomatis memberi domain cantik (*.test + HTTPS) dan Sleep Mode hemat RAM untuk project Next.js/React & Laravel.",
                        }
                    },
                    ActiveTab::ApiTester => rsx! {
                        MilestonePreviewCard {
                            title: "API Tester (Smart Mini-Postman Bawaan)",
                            subtitle: "Hadir di Sprint 3 — otomatis membaca daftar endpoint API dari project Laravel & Next.js kamu untuk langsung ditest tanpa buka Postman.",
                        }
                    },
                    ActiveTab::Database => rsx! {
                        MilestonePreviewCard {
                            title: "Database Manager (Pengganti phpMyAdmin)",
                            subtitle: "Hadir di Sprint 4 — buat database 1 klik, lihat & edit isi tabel MySQL, jalankan SQL query, dan import/export file .sql langsung di dalam aplikasi.",
                        }
                    },
                }
            }

            if *runtimes_open.read() {
                RuntimeSetupModal {
                    php_installed: snap.php_installed,
                    mariadb_installed: snap.mariadb_installed,
                    progress: snap.download_progress.clone(),
                    on_install: trigger_install,
                    on_install_all: Some(EventHandler::new(trigger_install_all)),
                    on_close: move |_| runtimes_open.set(false),
                }
            }
        }
    }
}

#[component]
fn MilestonePreviewCard(title: &'static str, subtitle: &'static str) -> Element {
    rsx! {
        main { class: "velox-main",
            section { class: "bento-card",
                h1 { class: "card-title", "{title}" }
                p { class: "muted-text text-sm mt-3", "{subtitle}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velox_engine::{config::AppSettings, supervisor::ServiceState};

    fn sample_snapshot() -> EngineSnapshot {
        EngineSnapshot {
            settings: AppSettings::default(),
            www_dir: std::path::PathBuf::from("D:\\velox-data\\www"),
            web_running: false,
            web_bound_port: None,
            daemon_pid: 4242,
            php_installed: false,
            mariadb_installed: false,
            php_state: ServiceState::Stopped,
            mariadb_state: ServiceState::Stopped,
            proxy_state: ServiceState::Stopped,
            daemon_memory_bytes: 14 * 1024 * 1024,
            ports: Vec::new(),
            download_progress: None,
            recent_logs: Vec::new(),
        }
    }

    #[test]
    fn renders_control_panel_with_xampp_services_laragon_actions_and_live_console() {
        let props = StudioAppProps {
            client: IpcClient::new(54321, "test-token".into()),
            initial_snapshot: sample_snapshot(),
        };

        let mut vdom = VirtualDom::new_with_props(StudioAppHost, props);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);

        assert!(html.contains("data-theme=\"light\""));
        assert!(html.contains("bg-[#F3F4F2]"));
        assert!(html.contains("Control Panel"));
        assert!(html.contains("Projects"));
        assert!(html.contains("API Tester"));
        assert!(html.contains("Database"));
        assert!(html.contains("Netstat"));
        assert!(html.contains("Start All"));
        assert!(html.contains("Web Server"));
        assert!(html.contains("MySQL"));
        assert!(html.contains("Explorer (www)"));
        assert!(html.contains("Terminal"));
        assert!(html.contains("Live Console Log"));
        assert!(!html.contains("Rust Daemon RAM"));
        assert!(!html.contains("Environment Readiness"));
        assert!(!html.contains("Start Core"));
    }

    #[test]
    fn renders_visual_progress_bar_percentage_in_runtime_modal() {
        use velox_engine::runtimes::{BootstrapPhase, DownloadProgress};

        #[component]
        fn ProgressHarness() -> Element {
            rsx! {
                RuntimeSetupModal {
                    php_installed: false,
                    mariadb_installed: false,
                    progress: Some(DownloadProgress {
                        kind: RuntimeKind::MariaDb,
                        downloaded_bytes: 1024,
                        total_bytes: Some(4096),
                        phase: BootstrapPhase::Downloading,
                    }),
                    on_install: move |_| {},
                    on_install_all: None,
                    on_close: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(ProgressHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("progress-bar-fill"));
        assert!(html.contains("width: 25%"));
        assert!(html.contains("disabled"));
    }

    #[test]
    fn renders_both_kill_and_shift_buttons_on_mariadb_conflict() {
        use velox_engine::port_doctor::{PortOwner, PortStatus};

        #[component]
        fn PortDoctorHarness() -> Element {
            let ports = vec![PortStatus {
                port: 3306,
                label: "MariaDB Server".into(),
                owner: Some(PortOwner {
                    port: 3306,
                    pid: 4567,
                    process_name: "mysqld.exe".into(),
                    exe_path: None,
                    is_velox_managed: false,
                }),
                conflict: true,
            }];
            rsx! {
                PortDoctorView {
                    ports,
                    http_port: 80,
                    mariadb_port: 3306,
                    on_refresh: move |_| {},
                    on_kill_pid: move |_| {},
                    on_shift_http: move |_| {},
                    on_shift_mariadb: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(PortDoctorHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("Kill PID 4567"));
        assert!(html.contains(">Shift Port<"));
    }

    #[test]
    fn renders_http_shift_port_button_on_protected_pid4_port_80_conflict() {
        use velox_engine::port_doctor::{PortOwner, PortStatus};

        #[component]
        fn Port80ConflictHarness() -> Element {
            let ports = vec![PortStatus {
                port: 80,
                label: "Web Server (HTTP)".into(),
                owner: Some(PortOwner {
                    port: 80,
                    pid: 4,
                    process_name: "System".into(),
                    exe_path: None,
                    is_velox_managed: false,
                }),
                conflict: true,
            }];
            rsx! {
                PortDoctorView {
                    ports,
                    http_port: 80,
                    mariadb_port: 3306,
                    on_refresh: move |_| {},
                    on_kill_pid: move |_| {},
                    on_shift_http: move |_| {},
                    on_shift_mariadb: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(Port80ConflictHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(!html.contains("Kill PID 4"));
        assert!(html.contains(">Shift Port<"));
        assert!(html.contains("Auto-Shift Web (:80)"));
    }
}
