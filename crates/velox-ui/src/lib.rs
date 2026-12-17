pub mod components;
pub mod icons;
pub mod json_highlight;
pub mod views;

use dioxus::prelude::*;
use velox_engine::{
    config::ThemeMode,
    desktop_actions::{allow_foreground_handoff, ConfigTarget, DirectoryTarget},
    ipc::{EngineSnapshot, IpcClient, IpcRequest, IpcResponse},
    runtimes::RuntimeKind,
    supervisor::ServiceState,
};

use components::{FloatingRail, OnboardingTourModal, TopHeader};
use icons::IconClose;
use views::{
    api_tester::ApiTesterView,
    dashboard::DashboardView,
    database::DatabaseView,
    drawers::RuntimeSetupModal,
    port_doctor::PortDoctorView,
    projects::{AddProjectPayload, ProjectsView},
    storage::StorageView,
};

const OFFLINE_STYLESHEET: &str = include_str!("../assets/tailwind.css");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Dashboard,
    Projects,
    ApiTester,
    Database,
    Storage,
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
    let mut selected_api_project = use_signal(|| None::<String>);
    let mut runtimes_open = use_signal(|| false);
    let mut guide_open = use_signal(|| false);
    let mut guide_step = use_signal(|| 0usize);
    let mut status_banner = use_signal(|| None::<String>);
    let mut is_busy = use_signal(|| false);
    let mut web_busy = use_signal(|| false);
    let mut maria_busy = use_signal(|| false);

    // Poll snapshot every 1.2s so download progress bars, HTTP activity & Live Console Logs stay live.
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

    // Auto-open interactive onboarding tour on first launch (persisted in WebView2 localStorage).
    use_effect(move || {
        spawn(async move {
            let mut eval = document::eval(
                r#"
                var seen = '';
                try { seen = window.localStorage.getItem('velox_guide_v1_seen') || ''; } catch (e) {}
                dioxus.send(seen);
                "#,
            );
            if let Ok(seen) = eval.recv::<String>().await {
                if seen != "1" {
                    guide_step.set(0);
                    guide_open.set(true);
                }
            }
        });
    });

    // Initialize subtle Web Audio tactile click & theme-morph sounds once per WebView session.
    use_effect(move || {
        let _ = document::eval(
            r#"
            (function() {
                if (window.__veloxAudioInit) return;
                window.__veloxAudioInit = true;

                var audioCtx = null;
                function getCtx() {
                    if (!audioCtx) {
                        var AC = window.AudioContext || window.webkitAudioContext;
                        if (!AC) return null;
                        audioCtx = new AC();
                    }
                    if (audioCtx.state === 'suspended') {
                        audioCtx.resume().catch(function() {});
                    }
                    return audioCtx;
                }

                function playTone(fStart, fEnd, durSec, peakGain, type, filterHz) {
                    try {
                        var ctx = getCtx();
                        if (!ctx) return;
                        var now = ctx.currentTime;
                        var osc = ctx.createOscillator();
                        var gain = ctx.createGain();
                        var filter = ctx.createBiquadFilter();

                        osc.type = type || 'sine';
                        osc.frequency.setValueAtTime(fStart, now);
                        osc.frequency.exponentialRampToValueAtTime(Math.max(40, fEnd), now + durSec);

                        filter.type = 'lowpass';
                        filter.frequency.setValueAtTime(filterHz || 1900, now);

                        gain.gain.setValueAtTime(0.0001, now);
                        gain.gain.linearRampToValueAtTime(peakGain, now + 0.003);
                        gain.gain.exponentialRampToValueAtTime(0.0001, now + durSec);

                        osc.connect(filter);
                        filter.connect(gain);
                        gain.connect(ctx.destination);

                        osc.start(now);
                        osc.stop(now + durSec + 0.01);
                    } catch (e) {}
                }

                window.__veloxAudio = {
                    playClick: function() {
                        playTone(760, 260, 0.032, 0.42, 'triangle', 3200);
                    },
                    playNav: function() {
                        playTone(580, 300, 0.045, 0.48, 'sine', 2800);
                    },
                    playThemeMorph: function(toDark) {
                        if (toDark) {
                            playTone(540, 330, 0.16, 0.44, 'sine', 2400);
                            setTimeout(function() { playTone(330, 245, 0.14, 0.30, 'sine', 1800); }, 45);
                        } else {
                            playTone(380, 580, 0.15, 0.44, 'sine', 3000);
                            setTimeout(function() { playTone(580, 760, 0.14, 0.30, 'sine', 3200); }, 45);
                        }
                    }
                };

                document.addEventListener('pointerdown', function(ev) {
                    if (ev.button !== 0) return;
                    var el = ev.target && ev.target.closest
                        ? ev.target.closest('button, .nav-pill, .rail-btn, .seg-btn, .quick-tile, .db-list-btn, .api-route-item, .brand-mark-wrap, a')
                        : null;
                    if (!el || el.disabled || el.getAttribute('aria-disabled') === 'true') return;
                    if (el.id === 'velox-theme-toggle') return;
                    if (el.classList.contains('nav-pill') || el.classList.contains('rail-btn') || el.classList.contains('seg-btn')) {
                        window.__veloxAudio.playNav();
                    } else {
                        window.__veloxAudio.playClick();
                    }
                }, true);
            })();
            "#,
        );
    });

    let client_theme = client.clone();
    let on_toggle_theme = move |_| {
        let next = match snapshot.read().settings.theme {
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Light,
        };
        let to_dark = matches!(next, ThemeMode::Dark);
        let c = client_theme.clone();

        spawn(async move {
            let script = format!(
                r#"
                (function() {{
                    var toDark = {to_dark};
                    if (window.__veloxAudio) window.__veloxAudio.playThemeMorph(toDark);

                    var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
                    if (!document.startViewTransition || reduced) {{
                        dioxus.send("ready");
                        return;
                    }}

                    var btn = document.getElementById('velox-theme-toggle');
                    var rect = btn ? btn.getBoundingClientRect() : null;
                    var x = rect ? (rect.left + rect.width / 2) : 44;
                    var y = rect ? (rect.top + rect.height / 2) : (window.innerHeight / 2);
                    var endR = Math.hypot(
                        Math.max(x, window.innerWidth - x),
                        Math.max(y, window.innerHeight - y)
                    );

                    var transition = document.startViewTransition(function() {{
                        return new Promise(function(resolve) {{
                            window.__veloxResolveTheme = resolve;
                            dioxus.send("ready");
                            setTimeout(resolve, 260);
                        }});
                    }});

                    transition.ready.then(function() {{
                        document.documentElement.animate(
                            {{
                                clipPath: [
                                    'circle(0px at ' + x + 'px ' + y + 'px)',
                                    'circle(' + endR + 'px at ' + x + 'px ' + y + 'px)'
                                ]
                            }},
                            {{
                                duration: 520,
                                easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
                                pseudoElement: '::view-transition-new(root)'
                            }}
                        );
                    }}).catch(function() {{}});
                }})();
                "#
            );

            let mut eval = document::eval(&script);
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(220),
                eval.recv::<String>(),
            )
            .await;

            // Apply theme optimistically while Chromium holds the OLD snapshot for the morph
            snapshot.write().settings.theme = next;
            tokio::time::sleep(std::time::Duration::from_millis(24)).await;
            let _ = document::eval(
                "if (window.__veloxResolveTheme) { window.__veloxResolveTheme(); window.__veloxResolveTheme = null; }",
            );

            if let Ok(IpcResponse::Snapshot(s)) = c.call(IpcRequest::SetTheme(next)).await {
                snapshot.set(s);
            }
        });
    };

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
        allow_foreground_handoff();
        let c = client_open_web.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenWebBrowser).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_local_url = client.clone();
    let trigger_open_local_url = move |url: String| {
        allow_foreground_handoff();
        let c = client_open_local_url.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenLocalUrl(url)).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_www = client.clone();
    let trigger_open_www = move || {
        allow_foreground_handoff();
        let c = client_open_www.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenWwwFolder).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_dir = client.clone();
    let trigger_open_dir = move |target: DirectoryTarget| {
        allow_foreground_handoff();
        let c = client_open_dir.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenDirectory(target)).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_term = client.clone();
    let trigger_open_term = move |_| {
        allow_foreground_handoff();
        let c = client_open_term.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenTerminal).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_mysql_cli = client.clone();
    let trigger_open_mysql_cli = move |_| {
        let cur = snapshot.read().clone();
        if !cur.mariadb_installed {
            runtimes_open.set(true);
            status_banner.set(Some(
                "MySQL (MariaDB) belum terpasang. Install dulu sebelum membuka MySQL CLI.".into(),
            ));
            return;
        }
        allow_foreground_handoff();
        let c = client_open_mysql_cli.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenMySqlTerminal).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_open_cfg = client.clone();
    let trigger_open_cfg = move |target: ConfigTarget| {
        allow_foreground_handoff();
        let c = client_open_cfg.clone();
        spawn(async move {
            if let Err(e) = c.call(IpcRequest::OpenConfigFile(target)).await {
                status_banner.set(Some(e.to_string()));
            }
        });
    };

    let client_set_www = client.clone();
    let trigger_set_www = move |new_path: String| {
        let c = client_set_www.clone();
        spawn(async move {
            match c.call(IpcRequest::SetWwwDir(new_path)).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(format!(
                        "Lokasi folder www berhasil diubah ke {}",
                        s.www_dir.display()
                    )));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_refresh_analytics = client.clone();
    let trigger_refresh_analytics = move |_| {
        let c = client_refresh_analytics.clone();
        spawn(async move {
            if let Ok(IpcResponse::Snapshot(s)) = c.call(IpcRequest::RefreshAnalytics).await {
                snapshot.set(s);
            }
        });
    };

    let client_set_http = client.clone();
    let trigger_set_http_port = move |port: u16| {
        let c = client_set_http.clone();
        spawn(async move {
            match c.call(IpcRequest::SetHttpPort(port)).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(format!(
                        "Port Web Server berhasil diatur ke :{}",
                        s.settings.http_port
                    )));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_set_maria = client.clone();
    let trigger_set_maria_port = move |port: u16| {
        let c = client_set_maria.clone();
        spawn(async move {
            match c.call(IpcRequest::SetMariaDbPort(port)).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(format!(
                        "Port MySQL berhasil diatur ke :{} (php.ini ikut tersinkron).",
                        s.settings.mariadb_port
                    )));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_reset_ports = client.clone();
    let trigger_reset_ports = move |_| {
        let c = client_reset_ports.clone();
        spawn(async move {
            match c.call(IpcRequest::ResetDefaultPorts).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(format!(
                        "Port berhasil di-reset ke default (Web :{}, MySQL :{}).",
                        s.settings.http_port, s.settings.mariadb_port
                    )));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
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

    let client_add_proj = client.clone();
    let trigger_add_project = move |payload: AddProjectPayload| {
        let c = client_add_proj.clone();
        spawn(async move {
            match c
                .call(IpcRequest::AddProject {
                    path: std::path::PathBuf::from(payload.path),
                    domain: payload.domain,
                    db_name: payload.db_name,
                    sync_env: payload.sync_env,
                })
                .await
            {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(
                        "Project berhasil ditambahkan. Klik Trust HTTPS & Sync hosts jika domain .test belum aktif.".into(),
                    ));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_scan_www = client.clone();
    let trigger_scan_www = move |_| {
        let c = client_scan_www.clone();
        spawn(async move {
            match c.call(IpcRequest::ScanWwwProjects).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(format!(
                        "Scan www selesai ({} project terdaftar).",
                        s.projects.len()
                    )));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_rm_proj = client.clone();
    let trigger_remove_project = move |id: String| {
        let c = client_rm_proj.clone();
        spawn(async move {
            match c.call(IpcRequest::RemoveProject(id)).await {
                Ok(IpcResponse::Snapshot(s)) => snapshot.set(s),
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_wake = client.clone();
    let trigger_wake_project = move |id: String| {
        let c = client_wake.clone();
        spawn(async move {
            match c.call(IpcRequest::WakeProject(id)).await {
                Ok(IpcResponse::Snapshot(s)) => snapshot.set(s),
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_sleep = client.clone();
    let trigger_sleep_project = move |id: String| {
        let c = client_sleep.clone();
        spawn(async move {
            match c.call(IpcRequest::SleepProject(id)).await {
                Ok(IpcResponse::Snapshot(s)) => snapshot.set(s),
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_stop_proj = client.clone();
    let trigger_stop_project = move |id: String| {
        let c = client_stop_proj.clone();
        spawn(async move {
            match c.call(IpcRequest::StopProject(id)).await {
                Ok(IpcResponse::Snapshot(s)) => snapshot.set(s),
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_sync_env = client.clone();
    let trigger_sync_env = move |id: String| {
        let c = client_sync_env.clone();
        spawn(async move {
            match c.call(IpcRequest::SyncProjectEnv(id)).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(
                        "File .env project berhasil disinkronkan dengan domain & port MySQL Velox."
                            .into(),
                    ));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_create_proj = client.clone();
    let trigger_create_project = move |req: velox_engine::project_creator::CreateProjectRequest| {
        let c = client_create_proj.clone();
        let proj_name = req.name.clone();
        let tpl_label = req.template.label();
        status_banner.set(Some(format!(
            "Memulai instalasi project `{proj_name}` ({tpl_label}) — pantau progress live di Project Terminal di bawah."
        )));
        spawn(async move {
            match c.call(IpcRequest::CreateNewProject(req)).await {
                Ok(IpcResponse::Ack) => {}
                Ok(IpcResponse::Snapshot(s)) => snapshot.set(s),
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_run_cmd = client.clone();
    let trigger_run_project_cmd = move |(cwd, command): (String, String)| {
        let c = client_run_cmd.clone();
        spawn(async move {
            match c
                .call(IpcRequest::RunProjectCommand {
                    cwd: std::path::PathBuf::from(cwd),
                    command,
                })
                .await
            {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(None);
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_stop_cmd = client.clone();
    let trigger_stop_project_cmd = move |_| {
        let c = client_stop_cmd.clone();
        spawn(async move {
            if let Ok(IpcResponse::Snapshot(s)) = c.call(IpcRequest::StopProjectCommand).await {
                snapshot.set(s);
            }
        });
    };

    let client_set_dev_cmd = client.clone();
    let trigger_set_dev_cmd = move |(project_id, command): (String, String)| {
        let c = client_set_dev_cmd.clone();
        spawn(async move {
            match c
                .call(IpcRequest::SetProjectDevCommand {
                    project_id,
                    command,
                })
                .await
            {
                Ok(IpcResponse::Snapshot(s)) => snapshot.set(s),
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_start_tun = client.clone();
    let trigger_start_tunnel = move |id: String| {
        let c = client_start_tun.clone();
        status_banner.set(Some(
            "Membuka Cloudflare Quick Tunnel (mengunduh cloudflared otomatis bila belum ada)..."
                .into(),
        ));
        spawn(async move {
            match c.call(IpcRequest::StartProjectTunnel(id)).await {
                Ok(IpcResponse::TunnelStarted(info)) => {
                    status_banner.set(Some(format!(
                        "Share URL aktif: {} (siap dibuka di HP / dikirim ke dosen!)",
                        info.public_url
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

    let client_stop_tun = client.clone();
    let trigger_stop_tunnel = move |id: String| {
        let c = client_stop_tun.clone();
        spawn(async move {
            match c.call(IpcRequest::StopProjectTunnel(id)).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some("Share Tunnel berhasil dihentikan.".into()));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_inst_php_ver = client.clone();
    let trigger_install_php_ver = move |ver: String| {
        let c = client_inst_php_ver.clone();
        spawn(async move {
            match c.call(IpcRequest::InstallPhpVersion(ver.clone())).await {
                Ok(_) => status_banner.set(Some(format!("Mengunduh PHP {ver} portable..."))),
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_sw_php_ver = client.clone();
    let trigger_switch_php_ver = move |ver: String| {
        let c = client_sw_php_ver.clone();
        spawn(async move {
            match c.call(IpcRequest::SwitchPhpVersion(ver.clone())).await {
                Ok(IpcResponse::Snapshot(s)) => {
                    status_banner.set(Some(format!(
                        "Versi PHP aktif berhasil diganti ke PHP {ver}."
                    )));
                    snapshot.set(s);
                }
                Ok(_) => {}
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let client_net_setup = client.clone();
    let trigger_net_setup = move |_| {
        allow_foreground_handoff();
        let c = client_net_setup.clone();
        spawn(async move {
            match c.call(IpcRequest::RunElevatedNetSetup).await {
                Ok(_) => {
                    status_banner.set(Some(
                        "Konfirmasi UAC Windows untuk menyinkronkan file hosts & memasang sertifikat HTTPS lokal."
                            .into(),
                    ));
                }
                Err(e) => status_banner.set(Some(e.to_string())),
            }
        });
    };

    let toggle_maria_dash = on_toggle_mariadb.clone();
    let toggle_maria_db = on_toggle_mariadb.clone();
    let open_mysql_cli_dash = trigger_open_mysql_cli.clone();
    let open_mysql_cli_db = trigger_open_mysql_cli.clone();
    let open_url_dash = trigger_open_local_url.clone();
    let open_url_proj = trigger_open_local_url.clone();
    let open_url_storage = trigger_open_local_url.clone();
    let open_dir_dash = trigger_open_dir.clone();
    let open_dir_storage = trigger_open_dir.clone();
    let open_cfg_dash = trigger_open_cfg.clone();
    let open_cfg_storage = trigger_open_cfg.clone();
    let set_www_dash = trigger_set_www.clone();
    let set_www_storage = trigger_set_www.clone();
    let refresh_dash = trigger_refresh_analytics.clone();
    let refresh_storage = trigger_refresh_analytics.clone();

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
                on_open_guide: move |_| {
                    guide_step.set(0);
                    guide_open.set(true);
                },
                on_toggle_theme,
            }

            div { class: "velox-container",
                TopHeader {
                    active_tab: *active_tab.read(),
                    theme: snap.settings.theme,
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
                            aria_label: "Tutup pesan",
                            onclick: move |_| status_banner.set(None),
                            IconClose { size: 13 }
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
                            on_toggle_mariadb: toggle_maria_dash,
                            on_open_web: trigger_open_web,
                            on_open_local_url: open_url_dash,
                            on_open_www: move |_| open_www_panel(),
                            on_open_dir: open_dir_dash,
                            on_open_terminal: trigger_open_term,
                            on_open_mysql_cli: open_mysql_cli_dash,
                            on_open_config: open_cfg_dash,
                            on_set_www_dir: set_www_dash,
                            on_refresh_analytics: refresh_dash,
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
                            on_set_http_port: trigger_set_http_port,
                            on_set_mariadb_port: trigger_set_maria_port,
                            on_reset_ports: trigger_reset_ports,
                        }
                    },
                    ActiveTab::Projects => rsx! {
                        ProjectsView {
                            projects: snap.projects.clone(),
                            active_tunnels: snap.active_tunnels.clone(),
                            recent_logs: snap.recent_logs.clone(),
                            terminal_running: snap.terminal_running,
                            www_dir_display: snap.www_dir.display().to_string(),
                            hosts_synced: snap.hosts_synced,
                            on_add_project: trigger_add_project,
                            on_create_project: trigger_create_project,
                            on_run_command: trigger_run_project_cmd,
                            on_stop_command: trigger_stop_project_cmd,
                            on_set_dev_command: trigger_set_dev_cmd,
                            on_start_tunnel: trigger_start_tunnel,
                            on_stop_tunnel: trigger_stop_tunnel,
                            on_scan_www: trigger_scan_www,
                            on_remove_project: trigger_remove_project,
                            on_wake_project: trigger_wake_project,
                            on_sleep_project: trigger_sleep_project,
                            on_stop_project: trigger_stop_project,
                            on_sync_env: trigger_sync_env,
                            on_open_url: open_url_proj,
                            on_open_api: move |pid: String| {
                                selected_api_project.set(Some(pid));
                                active_tab.set(ActiveTab::ApiTester);
                            },
                            on_run_net_setup: trigger_net_setup,
                        }
                    },
                    ActiveTab::ApiTester => rsx! {
                        ApiTesterView {
                            client: client.clone(),
                            projects: snap.projects.iter().map(|(p, _)| p.clone()).collect(),
                            initial_project_id: selected_api_project.read().clone(),
                        }
                    },
                    ActiveTab::Database => rsx! {
                        DatabaseView {
                            client: client.clone(),
                            theme: snap.settings.theme,
                            mariadb_running: maria_running,
                            mariadb_port: snap.settings.mariadb_port,
                            www_dir_display: snap.www_dir.display().to_string(),
                            on_start_mariadb: toggle_maria_db,
                            on_open_mysql_cli: open_mysql_cli_db,
                        }
                    },
                    ActiveTab::Storage => rsx! {
                        StorageView {
                            snapshot: snap.clone(),
                            on_refresh_analytics: refresh_storage,
                            on_open_local_url: open_url_storage,
                            on_open_dir: open_dir_storage,
                            on_open_config: open_cfg_storage,
                            on_set_www_dir: set_www_storage,
                        }
                    },
                }
            }

            if *runtimes_open.read() {
                RuntimeSetupModal {
                    php_installed: snap.php_installed,
                    mariadb_installed: snap.mariadb_installed,
                    php_versions: snap.php_versions.clone(),
                    progress: snap.download_progress.clone(),
                    on_install: trigger_install,
                    on_install_php_version: trigger_install_php_ver,
                    on_switch_php_version: trigger_switch_php_ver,
                    on_install_all: Some(EventHandler::new(trigger_install_all)),
                    on_close: move |_| runtimes_open.set(false),
                }
            }

            if *guide_open.read() {
                OnboardingTourModal {
                    step: *guide_step.read(),
                    on_set_step: move |s| guide_step.set(s),
                    on_navigate: move |t| active_tab.set(t),
                    on_close: move |_| {
                        guide_open.set(false);
                        let _ = document::eval(
                            "try { window.localStorage.setItem('velox_guide_v1_seen', '1'); } catch (e) {}",
                        );
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velox_engine::{
        analytics::{HttpTrafficStats, ProjectStorageItem, WorkspaceAnalytics},
        config::AppSettings,
        supervisor::ServiceState,
    };

    fn sample_snapshot() -> EngineSnapshot {
        EngineSnapshot {
            settings: AppSettings::default(),
            data_root: std::path::PathBuf::from("C:\\Users\\Dev\\AppData\\Local\\Velox"),
            www_dir: std::path::PathBuf::from("C:\\velox\\www"),
            web_running: false,
            web_bound_port: None,
            daemon_pid: 4242,
            php_installed: true,
            mariadb_installed: true,
            php_state: ServiceState::Stopped,
            mariadb_state: ServiceState::Stopped,
            proxy_state: ServiceState::Stopped,
            daemon_memory_bytes: 14 * 1024 * 1024,
            ports: Vec::new(),
            download_progress: None,
            recent_logs: Vec::new(),
            analytics: WorkspaceAnalytics {
                www_total_bytes: 24 * 1024 * 1024,
                www_project_count: 1,
                mariadb_data_bytes: 12 * 1024 * 1024,
                projects: vec![ProjectStorageItem {
                    name: "belajar-laravel".into(),
                    path: std::path::PathBuf::from("C:\\velox\\www\\belajar-laravel"),
                    size_bytes: 24 * 1024 * 1024,
                    file_count: 320,
                    has_node_modules: false,
                    has_vendor: true,
                    stack_hint: "Laravel".into(),
                }],
                scanned_at_ms: 1000,
            },
            http_traffic: HttpTrafficStats {
                total_requests: 12,
                status_2xx: 11,
                status_4xx: 1,
                status_5xx: 0,
                recent_buckets: [0, 0, 1, 2, 0, 3, 2, 4],
            },
            projects: Vec::new(),
            hosts_synced: true,
            php_versions: Vec::new(),
            active_tunnels: std::collections::HashMap::new(),
            terminal_running: false,
        }
    }

    #[test]
    fn renders_control_panel_with_real_analytics_mysql_cli_and_zero_emojis() {
        let props = StudioAppProps {
            client: IpcClient::new(54321, "test-token".into()),
            initial_snapshot: sample_snapshot(),
        };

        let mut vdom = VirtualDom::new_with_props(StudioAppHost, props);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);

        assert!(html.contains("data-theme=\"light\""));
        assert!(html.contains("Workspace Storage (www)"));
        assert!(html.contains("24.0 MB"));
        assert!(html.contains("Database Storage (MySQL)"));
        assert!(html.contains("Local HTTP Activity"));
        assert!(html.contains("MySQL CLI"));
        assert!(html.contains("Storage Analytics"));
        assert!(html.contains("Folders &amp; Configs"));
        assert!(html.contains("Storage"));
        assert!(html.contains("C:\\velox\\www"));

        // Strictly zero emoji / slop glyphs in UI
        for forbidden in ["🗄", "🌐", "📁", "💻", "🩺", "📦", "⬇", "▶", "■"] {
            assert!(
                !html.contains(forbidden),
                "UI must use crisp SVG icons, not emoji/symbol `{forbidden}`"
            );
        }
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
                    php_versions: Vec::new(),
                    progress: Some(DownloadProgress {
                        kind: RuntimeKind::MariaDb,
                        downloaded_bytes: 1024,
                        total_bytes: Some(4096),
                        phase: BootstrapPhase::Downloading,
                    }),
                    on_install: move |_| {},
                    on_install_php_version: move |_| {},
                    on_switch_php_version: move |_| {},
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
                    on_set_http_port: move |_| {},
                    on_set_mariadb_port: move |_| {},
                    on_reset_ports: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(PortDoctorHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("Kill PID 4567"));
        assert!(html.contains(">Shift Port<"));
        assert!(html.contains("Reset ke Default (80 &amp; 3306)"));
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
                    on_set_http_port: move |_| {},
                    on_set_mariadb_port: move |_| {},
                    on_reset_ports: move |_| {},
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

    #[test]
    fn renders_three_column_projects_kanban_board_with_test_domains_and_zero_emojis() {
        use velox_engine::projects::{ProjectRecord, ProjectRunState, ProjectStack};

        #[component]
        fn ProjectsHarness() -> Element {
            let projects = vec![
                (
                    ProjectRecord {
                        id: "kampus".into(),
                        name: "kampus".into(),
                        domain: "kampus.test".into(),
                        root_path: std::path::PathBuf::from("C:\\velox\\www\\kampus"),
                        docroot: std::path::PathBuf::from("C:\\velox\\www\\kampus\\public"),
                        stack: ProjectStack::Laravel,
                        internal_port: None,
                        dev_command: None,
                        db_name: Some("kampus_db".into()),
                        auto_sleep: false,
                    },
                    ProjectRunState::Running {
                        pid: 1234,
                        internal_port: 80,
                    },
                ),
                (
                    ProjectRecord {
                        id: "portfolio".into(),
                        name: "portfolio".into(),
                        domain: "portfolio.test".into(),
                        root_path: std::path::PathBuf::from("C:\\velox\\www\\portfolio"),
                        docroot: std::path::PathBuf::from("C:\\velox\\www\\portfolio"),
                        stack: ProjectStack::NextJs,
                        internal_port: Some(4100),
                        dev_command: Some("npm run dev".into()),
                        db_name: None,
                        auto_sleep: true,
                    },
                    ProjectRunState::Sleeping,
                ),
            ];
            rsx! {
                ProjectsView {
                    projects,
                    active_tunnels: std::collections::HashMap::new(),
                    recent_logs: Vec::new(),
                    terminal_running: false,
                    www_dir_display: "C:\\velox\\www".to_string(),
                    hosts_synced: false,
                    on_add_project: move |_| {},
                    on_create_project: move |_| {},
                    on_run_command: move |_| {},
                    on_stop_command: move |_| {},
                    on_set_dev_command: move |_| {},
                    on_start_tunnel: move |_| {},
                    on_stop_tunnel: move |_| {},
                    on_scan_www: move |_| {},
                    on_remove_project: move |_| {},
                    on_wake_project: move |_| {},
                    on_sleep_project: move |_| {},
                    on_stop_project: move |_| {},
                    on_sync_env: move |_| {},
                    on_open_url: move |_| {},
                    on_open_api: move |_| {},
                    on_run_net_setup: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(ProjectsHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("Running / Awake"));
        assert!(html.contains("Sleeping (On-Demand)"));
        assert!(html.contains("Stopped"));
        assert!(html.contains("https://kampus.test"));
        assert!(html.contains("https://portfolio.test"));
        assert!(html.contains("Trust HTTPS &amp; Sync hosts"));
        assert!(html.contains(":4100"));
        assert!(html.contains("FastCGI"));
        assert!(html.contains("+ Create New Project"));
        assert!(html.contains("Share URL"));
        for forbidden in ["🗄", "🌐", "📁", "💻", "🩺", "📦", "⬇", "▶", "■"] {
            assert!(
                !html.contains(forbidden),
                "ProjectsView must not contain emoji/symbol `{forbidden}`"
            );
        }
    }

    #[test]
    fn renders_api_tester_workspace_with_route_scanner_and_zero_emojis() {
        #[component]
        fn ApiTesterHarness() -> Element {
            rsx! {
                ApiTesterView {
                    client: IpcClient::new(54321, "test-token".into()),
                    projects: Vec::new(),
                    initial_project_id: None,
                }
            }
        }

        let mut vdom = VirtualDom::new(ApiTesterHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("API Tester"));
        assert!(html.contains("Scan Routes"));
        assert!(html.contains("Collections"));
        assert!(html.contains("History"));
        assert!(html.contains("Send"));
        assert!(html.contains("Params"));
        assert!(html.contains("Headers"));
        assert!(html.contains("Auth"));
        assert!(html.contains("JSON Body"));
        assert!(html.contains("Format JSON"));
        for forbidden in ["🗄", "🌐", "📁", "💻", "🩺", "📦", "⬇", "▶", "■"] {
            assert!(
                !html.contains(forbidden),
                "ApiTesterView must not contain emoji/symbol `{forbidden}`"
            );
        }
    }

    #[test]
    fn renders_full_page_storage_view_with_breakdown_and_folders() {
        #[component]
        fn StorageHarness() -> Element {
            rsx! {
                StorageView {
                    snapshot: sample_snapshot(),
                    on_refresh_analytics: move |_| {},
                    on_open_local_url: move |_| {},
                    on_open_dir: move |_| {},
                    on_open_config: move |_| {},
                    on_set_www_dir: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(StorageHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("Storage &amp; Folders"));
        assert!(html.contains("Breakdown Ukuran Projek di www"));
        assert!(html.contains("belajar-laravel"));
        assert!(html.contains("24.0 MB"));
        assert!(html.contains("Lokasi Folder &amp; File Konfigurasi"));
        for forbidden in ["🗄", "🌐", "📁", "💻", "🩺", "📦", "⬇", "▶", "■"] {
            assert!(
                !html.contains(forbidden),
                "StorageView must not contain emoji/symbol `{forbidden}`"
            );
        }
    }

    #[test]
    fn renders_database_studio_with_erd_sql_editor_and_zero_emojis() {
        #[component]
        fn DatabaseHarness() -> Element {
            rsx! {
                DatabaseView {
                    client: IpcClient::new(54321, "test-token".into()),
                    theme: ThemeMode::Light,
                    mariadb_running: true,
                    mariadb_port: 3308,
                    www_dir_display: "C:\\velox\\www".to_string(),
                    on_start_mariadb: move |_| {},
                    on_open_mysql_cli: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(DatabaseHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("Database Studio"));
        assert!(html.contains("Table Editor"));
        assert!(html.contains("SQL Editor"));
        assert!(html.contains("ERD Diagram (Auto)"));
        assert!(html.contains("Structure"));
        assert!(html.contains("Import / Export .sql"));
        assert!(html.contains("+ New DB"));
        for forbidden in ["🗄", "🌐", "📁", "💻", "🩺", "📦", "⬇", "▶", "■"] {
            assert!(
                !html.contains(forbidden),
                "DatabaseView must not contain emoji/symbol `{forbidden}`"
            );
        }
    }
}
