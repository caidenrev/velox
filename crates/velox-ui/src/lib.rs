pub mod components;
pub mod views;

use dioxus::prelude::*;
use velox_engine::{
    config::ThemeMode,
    ipc::{EngineSnapshot, IpcClient, IpcRequest, IpcResponse},
    log_hub::LogEntry,
    runtimes::RuntimeKind,
    supervisor::ServiceState,
};

use components::{FloatingRail, TopHeader};
use views::{
    dashboard::DashboardView,
    drawers::{LiveLogsDrawer, RuntimeSetupModal},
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
    let mut logs_open = use_signal(|| false);
    let mut runtimes_open = use_signal(|| false);
    let mut logs_buf = use_signal(Vec::<LogEntry>::new);
    let mut status_banner = use_signal(|| None::<String>);
    let mut is_busy = use_signal(|| false);

    // Background polling ticker refreshing snapshot (and live logs while drawer is open).
    {
        let poll_client = client.clone();
        use_future(move || {
            let poll_client = poll_client.clone();
            async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    if let Ok(fresh) = poll_client.get_snapshot().await {
                        snapshot.set(fresh);
                    }
                    if *logs_open.read() {
                        if let Ok(IpcResponse::Logs(entries)) =
                            poll_client.call(IpcRequest::RecentLogs(None)).await
                        {
                            logs_buf.set(entries);
                        }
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

    let running_services = [
        &snap.php_state,
        &snap.mariadb_state,
        &snap.proxy_state,
    ]
    .into_iter()
    .filter(|s| matches!(s, ServiceState::Running { .. }))
    .count();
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

    let client_toggle_all = client.clone();
    let on_toggle_all_services = move |_| {
        if *is_busy.read() {
            return;
        }
        is_busy.set(true);
        let c = client_toggle_all.clone();
        let req = if any_running {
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

    let client_logs = client.clone();
    let fetch_logs = move || {
        let c = client_logs.clone();
        spawn(async move {
            if let Ok(IpcResponse::Logs(entries)) = c.call(IpcRequest::RecentLogs(None)).await {
                logs_buf.set(entries);
            }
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

    let client_shift = client.clone();
    let trigger_shift = move |_| {
        let c = client_shift.clone();
        spawn(async move {
            match c.call(IpcRequest::ShiftMariaDbPort).await {
                Ok(IpcResponse::PortShifted(new_port)) => {
                    status_banner.set(Some(format!(
                        "MariaDB shifted cleanly to free port :{new_port}"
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
                    status_banner.set(Some(format!("Terminated conflicting PID {pid}")));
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

    rsx! {
        div {
            id: "app",
            "data-theme": "{theme_str}",
            class: "velox-shell group/app bg-[#F3F4F2] data-[theme=dark]:bg-[#111214]",
            style { "{OFFLINE_STYLESHEET}" }

            FloatingRail {
                active_tab: *active_tab.read(),
                logs_open: *logs_open.read(),
                runtimes_open: *runtimes_open.read(),
                theme: snap.settings.theme,
                on_select_tab: move |t| active_tab.set(t),
                on_toggle_logs: {
                    let fetch_logs = fetch_logs.clone();
                    move |_| {
                        let next = !*logs_open.read();
                        logs_open.set(next);
                        if next {
                            fetch_logs();
                        }
                    }
                },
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
                    on_toggle_all_services,
                }

                if let Some(msg) = status_banner.read().clone() {
                    div { class: "notice-banner", "{msg}" }
                }

                match *active_tab.read() {
                    ActiveTab::Dashboard => rsx! {
                        DashboardView {
                            snapshot: snap.clone(),
                            on_open_runtimes: move |_| runtimes_open.set(true),
                            on_open_logs: {
                                let fetch_logs = fetch_logs.clone();
                                move |_| {
                                    logs_open.set(true);
                                    fetch_logs();
                                }
                            },
                            on_navigate: move |t| active_tab.set(t),
                            on_install_runtime: trigger_install.clone(),
                            on_shift_mariadb_port: trigger_shift.clone(),
                        }
                    },
                    ActiveTab::PortDoctor => rsx! {
                        PortDoctorView {
                            ports: snap.ports.clone(),
                            mariadb_port: snap.settings.mariadb_port,
                            on_refresh: trigger_rescan,
                            on_kill_pid: trigger_kill,
                            on_shift_mariadb: trigger_shift.clone(),
                        }
                    },
                    ActiveTab::Projects => rsx! {
                        MilestonePreviewCard {
                            title: "Projects (.test Auto-Router & On-Demand Sleep/Wake)",
                            subtitle: "Sprint 2 connects pure-Rust *.test HTTPS reverse proxy, PHP/Laravel FastCGI, Next.js sleep/wake, and .env Sync into this Kanban board.",
                        }
                    },
                    ActiveTab::ApiTester => rsx! {
                        MilestonePreviewCard {
                            title: "Smart Mini-Postman (CORS-Free API Tester)",
                            subtitle: "Sprint 3 wires Laravel artisan route:list & Next.js app/api auto-discovery with native Rust reqwest collections.",
                        }
                    },
                    ActiveTab::Database => rsx! {
                        MilestonePreviewCard {
                            title: "Quick Database Viewer (Native MariaDB Studio)",
                            subtitle: "Sprint 4 unlocks native sqlx paginated row CRUD, SQL query runner, and streaming .sql import/export.",
                        }
                    },
                }
            }

            if *logs_open.read() {
                LiveLogsDrawer {
                    logs: logs_buf.read().clone(),
                    on_refresh: {
                        let fetch_logs = fetch_logs.clone();
                        move |_| fetch_logs()
                    },
                    on_close: move |_| logs_open.set(false),
                }
            }

            if *runtimes_open.read() {
                RuntimeSetupModal {
                    php_installed: snap.php_installed,
                    mariadb_installed: snap.mariadb_installed,
                    progress: snap.download_progress.clone(),
                    on_install: trigger_install,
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
    use components::score_to_arc_endpoint;
    use velox_engine::{config::AppSettings, supervisor::ServiceState};

    fn sample_snapshot() -> EngineSnapshot {
        EngineSnapshot {
            settings: AppSettings::default(),
            php_installed: false,
            mariadb_installed: false,
            php_state: ServiceState::Stopped,
            mariadb_state: ServiceState::Stopped,
            proxy_state: ServiceState::Stopped,
            daemon_memory_bytes: 14 * 1024 * 1024,
            ports: Vec::new(),
            download_progress: None,
        }
    }

    #[test]
    fn computes_240_degree_gauge_arc_endpoints_accurately() {
        let (x0, y0, large0) = score_to_arc_endpoint(0);
        assert!((x0 - 55.52).abs() < 0.1);
        assert!((y0 - 171.0).abs() < 0.1);
        assert_eq!(large0, 0);

        let (x100, y100, large100) = score_to_arc_endpoint(100);
        assert!((x100 - 204.48).abs() < 0.1);
        assert!((y100 - 171.0).abs() < 0.1);
        assert_eq!(large100, 1);
    }

    #[test]
    fn renders_studio_shell_with_monochrome_bento_tokens_and_nav_tabs() {
        let props = StudioAppProps {
            client: IpcClient::new(54321, "test-token".into()),
            initial_snapshot: sample_snapshot(),
        };

        let mut vdom = VirtualDom::new_with_props(StudioAppHost, props);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);

        assert!(html.contains("data-theme=\"light\""));
        assert!(html.contains("bg-[#F3F4F2]"));
        assert!(html.contains("Dashboard"));
        assert!(html.contains("Projects"));
        assert!(html.contains("API Tester"));
        assert!(html.contains("Database"));
        assert!(html.contains("Port Doctor"));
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
                    mariadb_port: 3306,
                    on_refresh: move |_| {},
                    on_kill_pid: move |_| {},
                    on_shift_mariadb: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(PortDoctorHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(html.contains("Kill PID 4567"));
        assert!(
            html.contains(">Shift Port<"),
            "MariaDB conflict row with PID > 4 must still render inline Shift Port action, got: {html}"
        );
    }

    #[test]
    fn disables_install_buttons_while_bootstrap_in_progress() {
        use velox_engine::runtimes::{BootstrapPhase, DownloadProgress};

        #[component]
        fn ModalHarness() -> Element {
            rsx! {
                RuntimeSetupModal {
                    php_installed: false,
                    mariadb_installed: false,
                    progress: Some(DownloadProgress {
                        kind: RuntimeKind::Php,
                        downloaded_bytes: 1024,
                        total_bytes: Some(4096),
                        phase: BootstrapPhase::Downloading,
                    }),
                    on_install: move |_| {},
                    on_close: move |_| {},
                }
            }
        }

        let mut vdom = VirtualDom::new(ModalHarness);
        vdom.rebuild_in_place();
        let html = dioxus_ssr::render(&vdom);
        assert!(
            html.contains("disabled"),
            "RuntimeSetupModal must disable install buttons while download/extract is active, got: {html}"
        );
    }
}
