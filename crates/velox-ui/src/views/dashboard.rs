use dioxus::prelude::*;
use velox_engine::{
    analytics::format_bytes,
    desktop_actions::{format_project_url, ConfigTarget, DirectoryTarget},
    ipc::EngineSnapshot,
    log_hub::{format_local_hms, LogEntry, ServiceId},
    runtimes::{BootstrapPhase, DownloadProgress, RuntimeKind},
    supervisor::ServiceState,
};

use crate::icons::{
    IconActivity, IconDatabase, IconDownload, IconExternalLink, IconFileText, IconFolder,
    IconGlobe, IconHardDrive, IconPackage, IconPlay, IconRefresh, IconServer, IconSliders,
    IconStop, IconTerminal,
};
use crate::ActiveTab;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFilter {
    All,
    Web,
    Mysql,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Console,
    Storage,
    Folders,
}

fn format_log_tag(id: &ServiceId) -> &'static str {
    match id {
        ServiceId::Velox => "Velox",
        ServiceId::Proxy => "Web",
        ServiceId::PhpFastCgi => "PHP",
        ServiceId::MariaDb => "MySQL",
        ServiceId::Project(_) => "App",
    }
}

fn matches_log_filter(entry: &LogEntry, filter: LogFilter) -> bool {
    match filter {
        LogFilter::All => true,
        LogFilter::Web => matches!(entry.source, ServiceId::Proxy | ServiceId::PhpFastCgi),
        LogFilter::Mysql => matches!(entry.source, ServiceId::MariaDb),
    }
}

pub fn compute_progress_percent(p: &DownloadProgress) -> Option<(u8, String)> {
    let target = match p.kind {
        RuntimeKind::Php => "PHP 8.3",
        RuntimeKind::MariaDb => "MySQL (MariaDB 11.4)",
    };
    let dl_mb = p.downloaded_bytes as f64 / (1024.0 * 1024.0);
    match &p.phase {
        BootstrapPhase::Downloading => {
            if let Some(total) = p.total_bytes.filter(|&t| t > 0) {
                let pct = ((p.downloaded_bytes as f64 / total as f64) * 100.0)
                    .clamp(1.0, 99.0) as u8;
                let tot_mb = total as f64 / (1024.0 * 1024.0);
                Some((
                    pct,
                    format!("Mengunduh {target}: {dl_mb:.1} / {tot_mb:.1} MB ({pct}%)"),
                ))
            } else {
                Some((35, format!("Mengunduh {target}: {dl_mb:.1} MB...")))
            }
        }
        BootstrapPhase::Extracting => {
            Some((96, format!("Mengekstrak {target} ke folder portable...")))
        }
        BootstrapPhase::Complete => None,
        BootstrapPhase::Failed(_) => None,
    }
}

#[component]
pub fn DashboardView(
    snapshot: EngineSnapshot,
    any_running: bool,
    web_busy: bool,
    maria_busy: bool,
    on_toggle_all: EventHandler<()>,
    on_toggle_web: EventHandler<()>,
    on_toggle_mariadb: EventHandler<()>,
    on_open_web: EventHandler<()>,
    on_open_local_url: EventHandler<String>,
    on_open_www: EventHandler<()>,
    on_open_dir: EventHandler<DirectoryTarget>,
    on_open_terminal: EventHandler<()>,
    on_open_mysql_cli: EventHandler<()>,
    on_open_config: EventHandler<ConfigTarget>,
    on_set_www_dir: EventHandler<String>,
    on_refresh_analytics: EventHandler<()>,
    on_open_runtimes: EventHandler<()>,
    on_install_all: EventHandler<()>,
    on_navigate: EventHandler<ActiveTab>,
) -> Element {
    let mut log_filter = use_signal(|| LogFilter::All);
    let mut bottom_tab = use_signal(|| BottomTab::Console);
    let mut www_input = use_signal(|| snapshot.www_dir.display().to_string());

    let needs_setup = !snapshot.php_installed || !snapshot.mariadb_installed;
    let active_progress = snapshot
        .download_progress
        .as_ref()
        .and_then(compute_progress_percent);
    let install_busy = active_progress.is_some();

    let web_port = snapshot
        .web_bound_port
        .unwrap_or(snapshot.settings.http_port);
    let php_crashed = matches!(snapshot.php_state, ServiceState::Failed(_));
    let web_pid_str = if snapshot.web_running {
        match snapshot.php_state {
            ServiceState::Running { pid } => format!("{pid}"),
            _ => format!("{}", snapshot.daemon_pid),
        }
    } else {
        "—".to_string()
    };

    let maria_transitioning = maria_busy
        || matches!(
            snapshot.mariadb_state,
            ServiceState::Starting | ServiceState::Stopping
        );
    let (maria_running, maria_pid_str, maria_badge_text, maria_badge_cls) =
        if !snapshot.mariadb_installed {
            (false, "—".to_string(), "Belum Terpasang", "badge-amber")
        } else {
            match &snapshot.mariadb_state {
                ServiceState::Running { pid } => {
                    (true, format!("{pid}"), "Running", "badge-green")
                }
                ServiceState::Starting => (false, "...".to_string(), "Starting...", "badge-amber"),
                ServiceState::Stopping => (false, "...".to_string(), "Stopping...", "badge-amber"),
                ServiceState::Stopped => (false, "—".to_string(), "Stopped", "badge-neutral"),
                ServiceState::Failed(_) => {
                    (false, "—".to_string(), "Error (Cek Log)", "badge-red")
                }
            }
        };

    let conflict_count = snapshot.ports.iter().filter(|p| p.conflict).count();
    let www_display = snapshot.www_dir.display().to_string();
    let data_root_display = snapshot.data_root.display().to_string();

    let filtered_logs: Vec<LogEntry> = snapshot
        .recent_logs
        .iter()
        .filter(|e| matches_log_filter(e, *log_filter.read()))
        .cloned()
        .collect();

    // Compute proportional 5-bar SVG heights for Top 5 projects in www
    let max_proj_bytes = snapshot
        .analytics
        .projects
        .first()
        .map(|p| p.size_bytes.max(1))
        .unwrap_or(1);
    let storage_bars: [u32; 5] = {
        let mut arr = [6u32; 5];
        for (i, item) in snapshot.analytics.projects.iter().take(5).enumerate() {
            let scaled = ((item.size_bytes as f64 / max_proj_bytes as f64) * 38.0).round() as u32;
            arr[i] = scaled.clamp(6, 42);
        }
        arr
    };

    // Compute proportional 8-bar SVG heights for HTTP traffic buckets
    let max_bucket = snapshot
        .http_traffic
        .recent_buckets
        .iter()
        .copied()
        .max()
        .unwrap_or(1)
        .max(1);
    let traffic_bars: [u32; 8] = {
        let mut arr = [5u32; 8];
        for (i, &count) in snapshot.http_traffic.recent_buckets.iter().enumerate() {
            if count > 0 {
                let scaled = ((count as f64 / max_bucket as f64) * 36.0).round() as u32;
                arr[i] = scaled.clamp(8, 40);
            }
        }
        arr
    };

    let http_err_count = snapshot.http_traffic.status_4xx + snapshot.http_traffic.status_5xx;

    rsx! {
        main { class: "velox-main",

            // Top 1-Click Onboarding Strip (only visible until PHP & MySQL are both installed)
            if needs_setup || active_progress.is_some() {
                div { class: "setup-strip",
                    div { style: "flex: 1; min-width: 0;",
                        div { class: "service-title-line",
                            span { class: "font-semibold", "Langkah Awal: Pasang PHP & MySQL Portable" }
                            if !snapshot.php_installed {
                                span { class: "badge-amber", "PHP 8.3 Belum Ada" }
                            }
                            if !snapshot.mariadb_installed {
                                span { class: "badge-amber", "MySQL Belum Ada" }
                            }
                        }
                        if let Some((pct, label)) = &active_progress {
                            div { style: "margin-top: 10px;",
                                div { class: "progress-label-row tabular-nums",
                                    span { "{label}" }
                                    span { "{pct}%" }
                                }
                                div { class: "progress-bar-track",
                                    div { class: "progress-bar-fill", style: "width: {pct}%;" }
                                }
                            }
                        } else {
                            p { class: "text-xs", style: "color: rgba(255,255,255,0.68);",
                                "Klik 1 tombol di kanan untuk mengunduh PHP 8.3 & MySQL (MariaDB) otomatis tanpa setting manual."
                            }
                        }
                    }

                    div { class: "row-actions",
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| on_open_runtimes.call(()),
                            "Detail"
                        }
                        button {
                            r#type: "button",
                            class: "btn-primary-pill",
                            style: "background:#FFFFFF;color:#111214;",
                            disabled: install_busy,
                            onclick: move |_| on_install_all.call(()),
                            IconDownload { size: 14 }
                            if install_busy {
                                span { "Sedang Mengunduh..." }
                            } else {
                                span { "Install PHP & MySQL (1-Klik)" }
                            }
                        }
                    }
                }
            }

            // Top 3-Card Real Bento Analytics Strip (Monochrome Bento from ui-sample.html)
            section { class: "analytics-grid-3",
                // Card 1 (Featured Obsidian): Workspace Storage (www)
                article { class: "kpi-card kpi-card-featured",
                    div { class: "kpi-head",
                        span { class: "kpi-label",
                            IconHardDrive { size: 15 }
                            span { "Workspace Storage (www)" }
                        }
                        span { class: "badge-neutral tabular-nums", style: "background:rgba(255,255,255,0.12);color:#FFFFFF;",
                            "{snapshot.analytics.www_project_count} projek"
                        }
                    }

                    div { class: "kpi-body",
                        div {
                            p { class: "kpi-value tabular-nums", "{format_bytes(snapshot.analytics.www_total_bytes)}" }
                            div { class: "kpi-sub",
                                if let Some(top) = snapshot.analytics.projects.first() {
                                    span { "Terbesar: {top.name} ({format_bytes(top.size_bytes)})" }
                                } else {
                                    span { "Folder www siap untuk projek baru" }
                                }
                            }
                        }
                        svg {
                            width: "58",
                            height: "46",
                            view_box: "0 0 58 46",
                            "aria-hidden": "true",
                            for (i, h) in storage_bars.iter().enumerate() {
                                {
                                    let x = 2 + (i as u32) * 11;
                                    let y = 44 - *h;
                                    let opacity = match i {
                                        0 => "1",
                                        1 => "0.62",
                                        2 => "0.42",
                                        3 => "0.28",
                                        _ => "0.18",
                                    };
                                    rsx! {
                                        rect {
                                            x: "{x}",
                                            y: "{y}",
                                            width: "8",
                                            height: "{h}",
                                            rx: "3",
                                            fill: "#FFFFFF",
                                            fill_opacity: "{opacity}",
                                        }
                                    }
                                }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "kpi-link-btn",
                        onclick: move |_| bottom_tab.set(BottomTab::Storage),
                        span { "Lihat breakdown storage" }
                        IconExternalLink { size: 12 }
                    }
                }

                // Card 2: Database Storage (MySQL)
                article { class: "kpi-card",
                    div { class: "kpi-head",
                        span { class: "kpi-label",
                            IconDatabase { size: 15 }
                            span { "Database Storage (MySQL)" }
                        }
                        span { class: "port-chip tabular-nums", ":{snapshot.settings.mariadb_port}" }
                    }

                    div { class: "kpi-body",
                        div {
                            p { class: "kpi-value tabular-nums", "{format_bytes(snapshot.analytics.mariadb_data_bytes)}" }
                            div { class: "kpi-sub",
                                span { class: "{maria_badge_cls}", "{maria_badge_text}" }
                                span { "MariaDB 11.4" }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "kpi-link-btn",
                        onclick: move |_| on_open_mysql_cli.call(()),
                        IconTerminal { size: 13 }
                        span { "Buka MySQL CLI langsung" }
                    }
                }

                // Card 3: Local HTTP Activity
                article { class: "kpi-card",
                    div { class: "kpi-head",
                        span { class: "kpi-label",
                            IconActivity { size: 15 }
                            span { "Local HTTP Activity" }
                        }
                        span { class: "port-chip tabular-nums", ":{web_port}" }
                    }

                    div { class: "kpi-body",
                        div {
                            p { class: "kpi-value tabular-nums", "{snapshot.http_traffic.total_requests}" }
                            div { class: "kpi-sub tabular-nums",
                                span { class: "badge-green", "{snapshot.http_traffic.status_2xx} OK" }
                                if http_err_count > 0 {
                                    span { class: "badge-amber", "{http_err_count} Err" }
                                } else {
                                    span { "0 error" }
                                }
                            }
                        }
                        svg {
                            width: "76",
                            height: "44",
                            view_box: "0 0 76 44",
                            "aria-hidden": "true",
                            for (i, h) in traffic_bars.iter().enumerate() {
                                {
                                    let x = 2 + (i as u32) * 9;
                                    let y = 42 - *h;
                                    let fill_op = if i == 7 { "0.85" } else { "0.24" };
                                    rsx! {
                                        rect {
                                            x: "{x}",
                                            y: "{y}",
                                            width: "6",
                                            height: "{h}",
                                            rx: "2.5",
                                            fill: "currentColor",
                                            fill_opacity: "{fill_op}",
                                        }
                                    }
                                }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "kpi-link-btn",
                        onclick: move |_| {
                            log_filter.set(LogFilter::Web);
                            bottom_tab.set(BottomTab::Console);
                        },
                        span { "Filter log HTTP" }
                        IconExternalLink { size: 12 }
                    }
                }
            }

            // Middle Control Panel Grid: Left 8-col Services Table + Right 4-col Quick Actions
            section { class: "control-grid-12",

                // Left: Modules / Services Table
                article { class: "bento-card panel-col-8",
                    div {
                        div { class: "section-header-inline",
                            div {
                                h1 { class: "card-title", "Services" }
                                p { class: "muted-text text-xs", "Kontrol Web Server & MySQL per layanan atau nyalakan sekaligus lewat Start All." }
                            }
                            button {
                                r#type: "button",
                                class: "btn-outline-pill btn-sm",
                                onclick: move |_| on_open_www.call(()),
                                IconFolder { size: 14 }
                                span { "Folder www" }
                            }
                        }

                        div { class: "table-wrap",
                            table { class: "velox-table",
                                thead {
                                    tr {
                                        th { "Module" }
                                        th { "Status" }
                                        th { "PID" }
                                        th { "Port" }
                                        th { "Actions" }
                                    }
                                }
                                tbody {
                                    // Row 1: Web Server
                                    tr {
                                        td {
                                            div { class: "module-cell",
                                                span { class: "module-icon-box", IconServer { size: 16 } }
                                                div {
                                                    span { class: "module-name", "Web Server" }
                                                    span { class: "module-sub",
                                                        if snapshot.php_installed {
                                                            "HTTP + PHP 8.3 · localhost"
                                                        } else {
                                                            "HTTP Static · Install PHP untuk .php"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        td {
                                            if snapshot.web_running && php_crashed {
                                                span { class: "badge-amber", "PHP Error" }
                                            } else if snapshot.web_running {
                                                span { class: "badge-green", "Running" }
                                            } else {
                                                span { class: "badge-neutral", "Stopped" }
                                            }
                                        }
                                        td { class: "tabular-nums font-medium", "{web_pid_str}" }
                                        td { class: "tabular-nums",
                                            span { class: "port-chip", "{web_port}" }
                                        }
                                        td {
                                            div { class: "action-strip",
                                                button {
                                                    r#type: "button",
                                                    class: if snapshot.web_running { "btn-danger-pill btn-sm" } else { "btn-primary-pill btn-sm" },
                                                    disabled: web_busy,
                                                    onclick: move |_| on_toggle_web.call(()),
                                                    if web_busy {
                                                        "..."
                                                    } else if snapshot.web_running {
                                                        "Stop"
                                                    } else {
                                                        "Start"
                                                    }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    disabled: !snapshot.web_running,
                                                    onclick: move |_| on_open_web.call(()),
                                                    IconGlobe { size: 13 }
                                                    span { "Web" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| on_open_config.call(ConfigTarget::PhpIni),
                                                    IconSliders { size: 13 }
                                                    span { "php.ini" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| {
                                                        log_filter.set(LogFilter::Web);
                                                        bottom_tab.set(BottomTab::Console);
                                                    },
                                                    "Logs"
                                                }
                                            }
                                        }
                                    }

                                    // Row 2: MySQL (MariaDB)
                                    tr {
                                        td {
                                            div { class: "module-cell",
                                                span { class: "module-icon-box", IconDatabase { size: 16 } }
                                                div {
                                                    span { class: "module-name", "MySQL" }
                                                    span { class: "module-sub", "MariaDB 11.4 Database" }
                                                }
                                            }
                                        }
                                        td {
                                            span { class: "{maria_badge_cls}", "{maria_badge_text}" }
                                        }
                                        td { class: "tabular-nums font-medium", "{maria_pid_str}" }
                                        td { class: "tabular-nums",
                                            span { class: "port-chip", "{snapshot.settings.mariadb_port}" }
                                        }
                                        td {
                                            div { class: "action-strip",
                                                button {
                                                    r#type: "button",
                                                    class: if maria_running { "btn-danger-pill btn-sm" } else { "btn-primary-pill btn-sm" },
                                                    disabled: maria_transitioning,
                                                    onclick: move |_| on_toggle_mariadb.call(()),
                                                    if maria_transitioning {
                                                        "..."
                                                    } else if maria_running {
                                                        "Stop"
                                                    } else if !snapshot.mariadb_installed {
                                                        "Install"
                                                    } else {
                                                        "Start"
                                                    }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| on_navigate.call(ActiveTab::Database),
                                                    IconDatabase { size: 13 }
                                                    span { "Admin" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| on_open_mysql_cli.call(()),
                                                    IconTerminal { size: 13 }
                                                    span { "CLI" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| on_open_config.call(ConfigTarget::MyIni),
                                                    IconSliders { size: 13 }
                                                    span { "my.ini" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| {
                                                        log_filter.set(LogFilter::Mysql);
                                                        bottom_tab.set(BottomTab::Console);
                                                    },
                                                    "Logs"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "services-footer-bar",
                        div { class: "text-xs muted-text",
                            "Root folder www: "
                            span { class: "port-chip", "{www_display}" }
                        }
                        div { class: "row-actions",
                            button {
                                r#type: "button",
                                class: "btn-outline-pill btn-sm",
                                onclick: move |_| bottom_tab.set(BottomTab::Folders),
                                "Ubah Folder"
                            }
                            button {
                                r#type: "button",
                                class: if any_running { "btn-stop-pill hero-start-btn" } else { "btn-primary-pill hero-start-btn" },
                                onclick: move |_| on_toggle_all.call(()),
                                if any_running {
                                    IconStop { size: 13 }
                                    span { "Stop All Services" }
                                } else {
                                    IconPlay { size: 13 }
                                    span { "Start All" }
                                }
                            }
                        }
                    }
                }

                // Right: Single-Column Scrollable Quick Actions Card (100% SVG Icons)
                aside { class: "bento-card panel-col-4",
                    div { class: "section-header-inline",
                        h2 { class: "card-title", "Quick Actions" }
                        span { class: "muted-text text-xs", "Scroll" }
                    }

                    div { class: "quick-actions-scroll mt-3",
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_navigate.call(ActiveTab::Database),
                            span { class: "quick-tile-left",
                                IconDatabase { size: 15 }
                                span { "Database Manager" }
                            }
                            IconExternalLink { size: 12 }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_terminal.call(()),
                            span { class: "quick-tile-left",
                                IconTerminal { size: 15 }
                                span { "Terminal (www)" }
                            }
                            IconExternalLink { size: 12 }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_mysql_cli.call(()),
                            span { class: "quick-tile-left",
                                IconTerminal { size: 15 }
                                span { "MySQL CLI" }
                            }
                            IconExternalLink { size: 12 }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_web.call(()),
                            span { class: "quick-tile-left",
                                IconGlobe { size: 15 }
                                span { "Open Web (localhost)" }
                            }
                            IconExternalLink { size: 12 }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| bottom_tab.set(BottomTab::Folders),
                            span { class: "quick-tile-left",
                                IconFolder { size: 15 }
                                span { "Folders & Configs" }
                            }
                            IconExternalLink { size: 12 }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_navigate.call(ActiveTab::PortDoctor),
                            span { class: "quick-tile-left",
                                IconActivity { size: 15 }
                                span {
                                    if conflict_count > 0 {
                                        "Netstat ({conflict_count})"
                                    } else {
                                        "Netstat & Port Doctor"
                                    }
                                }
                            }
                            IconExternalLink { size: 12 }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_runtimes.call(()),
                            span { class: "quick-tile-left",
                                IconPackage { size: 15 }
                                span { "PHP & MySQL Runtimes" }
                            }
                            IconExternalLink { size: 12 }
                        }
                    }
                }
            }

            // Bottom Interactive 3-Tab Workbench: Console Log | Storage Analytics | Folders & Configs
            section { class: "bento-card console-card",
                div { class: "section-header-inline",
                    div { class: "service-title-line",
                        div { class: "segmented-group",
                            button {
                                r#type: "button",
                                class: if *bottom_tab.read() == BottomTab::Console { "seg-btn seg-btn-active" } else { "seg-btn" },
                                onclick: move |_| bottom_tab.set(BottomTab::Console),
                                "Live Console Log"
                            }
                            button {
                                r#type: "button",
                                class: if *bottom_tab.read() == BottomTab::Storage { "seg-btn seg-btn-active" } else { "seg-btn" },
                                onclick: move |_| bottom_tab.set(BottomTab::Storage),
                                "Storage Analytics"
                            }
                            button {
                                r#type: "button",
                                class: if *bottom_tab.read() == BottomTab::Folders { "seg-btn seg-btn-active" } else { "seg-btn" },
                                onclick: move |_| bottom_tab.set(BottomTab::Folders),
                                "Folders & Configs"
                            }
                        }

                        if *bottom_tab.read() == BottomTab::Console {
                            div { class: "segmented-group",
                                button {
                                    r#type: "button",
                                    class: if *log_filter.read() == LogFilter::All { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| log_filter.set(LogFilter::All),
                                    "Semua"
                                }
                                button {
                                    r#type: "button",
                                    class: if *log_filter.read() == LogFilter::Web { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| log_filter.set(LogFilter::Web),
                                    "Web"
                                }
                                button {
                                    r#type: "button",
                                    class: if *log_filter.read() == LogFilter::Mysql { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| log_filter.set(LogFilter::Mysql),
                                    "MySQL"
                                }
                            }
                        }
                    }

                    if *bottom_tab.read() == BottomTab::Storage {
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| on_refresh_analytics.call(()),
                            IconRefresh { size: 13 }
                            span { "Scan Ulang" }
                        }
                    } else {
                        span { class: "muted-text text-xs",
                            "Tutup jendela (X) untuk jalan hemat di System Tray"
                        }
                    }
                }

                match *bottom_tab.read() {
                    BottomTab::Console => rsx! {
                        div { class: "log-console-fixed",
                            div {
                                if filtered_logs.is_empty() {
                                    div { class: "log-line muted-text", "Belum ada aktivitas pada filter ini." }
                                } else {
                                    for (idx, entry) in filtered_logs.iter().enumerate() {
                                        div {
                                            key: "{idx}-{entry.timestamp_ms}",
                                            class: if entry.is_stderr { "log-line log-line-err" } else { "log-line" },
                                            span { class: "log-time tabular-nums", "{format_local_hms(entry.timestamp_ms)}" }
                                            span { class: "log-tag", "[{format_log_tag(&entry.source)}]" }
                                            span { "{entry.line}" }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    BottomTab::Storage => rsx! {
                        div { class: "storage-list",
                            if snapshot.analytics.projects.is_empty() {
                                div { class: "storage-row",
                                    span { class: "font-medium text-sm", "Belum ada folder projek di {www_display}" }
                                    span { class: "muted-text text-xs",
                                        "Buat atau salin folder projek PHP / Laravel / Next.js kamu ke {www_display} lalu klik Scan Ulang untuk melihat analisis penyimpanan."
                                    }
                                }
                            } else {
                                for proj in snapshot.analytics.projects.iter() {
                                    {
                                        let pct = ((proj.size_bytes as f64 / max_proj_bytes as f64) * 100.0)
                                            .clamp(3.0, 100.0) as u32;
                                        let proj_url = format_project_url(web_port, &proj.name);
                                        rsx! {
                                            div { key: "{proj.name}", class: "storage-row",
                                                div { class: "storage-row-top",
                                                    div { class: "service-title-line",
                                                        IconFolder { size: 15 }
                                                        span { class: "font-semibold", "{proj.name}" }
                                                        span { class: "badge-neutral", "{proj.stack_hint}" }
                                                        if proj.has_node_modules {
                                                            span { class: "badge-amber", "node_modules" }
                                                        }
                                                        if proj.has_vendor {
                                                            span { class: "badge-neutral", "vendor" }
                                                        }
                                                    }
                                                    div { class: "row-actions",
                                                        span { class: "font-semibold tabular-nums text-xs",
                                                            "{format_bytes(proj.size_bytes)} · {proj.file_count} file"
                                                        }
                                                        button {
                                                            r#type: "button",
                                                            class: "btn-outline-pill btn-sm",
                                                            onclick: move |_| on_open_local_url.call(proj_url.clone()),
                                                            IconGlobe { size: 13 }
                                                            span { "Buka Web" }
                                                        }
                                                    }
                                                }
                                                div { class: "storage-bar-track",
                                                    div { class: "storage-bar-fill", style: "width: {pct}%;" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    BottomTab::Folders => rsx! {
                        div {
                            div { class: "www-path-form",
                                span { class: "text-xs font-semibold", "Lokasi folder www:" }
                                input {
                                    class: "velox-input",
                                    r#type: "text",
                                    value: "{www_input}",
                                    placeholder: "C:\\velox\\www",
                                    oninput: move |evt| www_input.set(evt.value()),
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-primary-pill btn-sm",
                                    onclick: move |_| on_set_www_dir.call(www_input.read().clone()),
                                    "Simpan Path www"
                                }
                            }

                            div { class: "dir-grid",
                                button {
                                    r#type: "button",
                                    class: "dir-tile",
                                    onclick: move |_| on_open_dir.call(DirectoryTarget::Www),
                                    div { class: "dir-tile-meta",
                                        IconFolder { size: 16 }
                                        div {
                                            span { class: "dir-tile-title", "www (Projects)" }
                                            span { class: "dir-tile-sub", "{www_display}" }
                                        }
                                    }
                                    IconExternalLink { size: 13 }
                                }
                                button {
                                    r#type: "button",
                                    class: "dir-tile",
                                    onclick: move |_| on_open_dir.call(DirectoryTarget::Root),
                                    div { class: "dir-tile-meta",
                                        IconHardDrive { size: 16 }
                                        div {
                                            span { class: "dir-tile-title", "Velox System Root" }
                                            span { class: "dir-tile-sub", "{data_root_display}" }
                                        }
                                    }
                                    IconExternalLink { size: 13 }
                                }
                                button {
                                    r#type: "button",
                                    class: "dir-tile",
                                    onclick: move |_| on_open_dir.call(DirectoryTarget::BinPhp),
                                    div { class: "dir-tile-meta",
                                        IconPackage { size: 16 }
                                        div {
                                            span { class: "dir-tile-title", "bin/php" }
                                            span { class: "dir-tile-sub", "PHP 8.3 & ext/" }
                                        }
                                    }
                                    IconExternalLink { size: 13 }
                                }
                                button {
                                    r#type: "button",
                                    class: "dir-tile",
                                    onclick: move |_| on_open_dir.call(DirectoryTarget::BinMariaDb),
                                    div { class: "dir-tile-meta",
                                        IconDatabase { size: 16 }
                                        div {
                                            span { class: "dir-tile-title", "bin/mariadb" }
                                            span { class: "dir-tile-sub", "MySQL / MariaDB binaries" }
                                        }
                                    }
                                    IconExternalLink { size: 13 }
                                }
                                button {
                                    r#type: "button",
                                    class: "dir-tile",
                                    onclick: move |_| on_open_dir.call(DirectoryTarget::DataMariaDb),
                                    div { class: "dir-tile-meta",
                                        IconDatabase { size: 16 }
                                        div {
                                            span { class: "dir-tile-title", "data/mariadb" }
                                            span { class: "dir-tile-sub", "File database & InnoDB" }
                                        }
                                    }
                                    IconExternalLink { size: 13 }
                                }
                                button {
                                    r#type: "button",
                                    class: "dir-tile",
                                    onclick: move |_| on_open_dir.call(DirectoryTarget::Logs),
                                    div { class: "dir-tile-meta",
                                        IconFileText { size: 16 }
                                        div {
                                            span { class: "dir-tile-title", "logs" }
                                            span { class: "dir-tile-sub", "php-error.log & sistem" }
                                        }
                                    }
                                    IconExternalLink { size: 13 }
                                }
                            }

                            div { class: "row-actions mt-3",
                                span { class: "text-xs muted-text", "Edit cepat config:" }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| on_open_config.call(ConfigTarget::PhpIni),
                                    IconSliders { size: 13 }
                                    span { "php.ini" }
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| on_open_config.call(ConfigTarget::MyIni),
                                    IconSliders { size: 13 }
                                    span { "mariadb-my.ini" }
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| on_open_config.call(ConfigTarget::SettingsJson),
                                    IconFileText { size: 13 }
                                    span { "settings.json" }
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| on_open_config.call(ConfigTarget::PhpErrorLog),
                                    IconFileText { size: 13 }
                                    span { "php-error.log" }
                                }
                            }
                        }
                    },
                }
            }
        }
    }
}
