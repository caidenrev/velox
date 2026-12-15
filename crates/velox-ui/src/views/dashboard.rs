use dioxus::prelude::*;
use velox_engine::{
    desktop_actions::ConfigTarget,
    ipc::EngineSnapshot,
    log_hub::{format_local_hms, LogEntry, ServiceId},
    runtimes::{BootstrapPhase, DownloadProgress, RuntimeKind},
    supervisor::ServiceState,
};

use crate::ActiveTab;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFilter {
    All,
    Web,
    Mysql,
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
                Some((35, format!("Mengunduh {target}: {dl_mb:.1} MB…")))
            }
        }
        BootstrapPhase::Extracting => {
            Some((96, format!("Mengekstrak {target} ke folder portable…")))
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
    on_open_www: EventHandler<()>,
    on_open_terminal: EventHandler<()>,
    on_open_config: EventHandler<ConfigTarget>,
    on_open_runtimes: EventHandler<()>,
    on_install_all: EventHandler<()>,
    on_navigate: EventHandler<ActiveTab>,
) -> Element {
    let mut log_filter = use_signal(|| LogFilter::All);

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

    let maria_transitioning =
        maria_busy || matches!(snapshot.mariadb_state, ServiceState::Starting | ServiceState::Stopping);
    let (maria_running, maria_pid_str, maria_badge_text, maria_badge_cls) =
        if !snapshot.mariadb_installed {
            (false, "—".to_string(), "Belum Terpasang", "badge-amber")
        } else {
            match &snapshot.mariadb_state {
                ServiceState::Running { pid } => (true, format!("{pid}"), "● Running", "badge-green"),
                ServiceState::Starting => (false, "…".to_string(), "Starting…", "badge-amber"),
                ServiceState::Stopping => (false, "…".to_string(), "Stopping…", "badge-amber"),
                ServiceState::Stopped => (false, "—".to_string(), "Stopped", "badge-neutral"),
                ServiceState::Failed(_) => (false, "—".to_string(), "Error (Cek Log)", "badge-red"),
            }
        };

    let conflict_count = snapshot.ports.iter().filter(|p| p.conflict).count();
    let www_display = snapshot.www_dir.display().to_string();

    let filtered_logs: Vec<LogEntry> = snapshot
        .recent_logs
        .iter()
        .filter(|e| matches_log_filter(e, *log_filter.read()))
        .cloned()
        .collect();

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
                                "Klik 1 tombol di kanan untuk mengunduh PHP 8.3 & MySQL (MariaDB) otomatis—tanpa setting manual."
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
                            if install_busy {
                                "Sedang Mengunduh…"
                            } else {
                                "⬇ Install PHP & MySQL (1-Klik)"
                            }
                        }
                    }
                }
            }

            // Main Control Panel Grid: Left 8-col Services Table (XAMPP) + Right 4-col Quick Actions (Laragon)
            section { class: "control-grid-12",

                // Left: Modules / Services Table
                article { class: "bento-card panel-col-8",
                    div {
                        div { class: "section-header-inline",
                            div {
                                h1 { class: "card-title", "Services (Modules)" }
                                p { class: "muted-text text-xs", "Nyalakan Web Server & MySQL seperti Apache/MySQL di XAMPP atau Start All di Laragon." }
                            }
                            button {
                                r#type: "button",
                                class: "btn-outline-pill btn-sm",
                                onclick: move |_| on_open_www.call(()),
                                "📁 Folder www"
                            }
                        }

                        div { class: "table-wrap",
                            table { class: "velox-table",
                                thead {
                                    tr {
                                        th { "Module" }
                                        th { "Status" }
                                        th { "PID(s)" }
                                        th { "Port(s)" }
                                        th { "Actions" }
                                    }
                                }
                                tbody {
                                    // Row 1: Web Server (Apache/Nginx equivalent)
                                    tr {
                                        td {
                                            span { class: "module-name", "Web Server" }
                                            span { class: "module-sub",
                                                if snapshot.php_installed {
                                                    "HTTP + PHP 8.3 · localhost"
                                                } else {
                                                    "HTTP Static · (Install PHP untuk .php)"
                                                }
                                            }
                                        }
                                        td {
                                            if snapshot.web_running && php_crashed {
                                                span { class: "badge-amber", "● Running (PHP Error)" }
                                            } else if snapshot.web_running {
                                                span { class: "badge-green", "● Running" }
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
                                                        "…"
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
                                                    "Web"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| on_open_config.call(ConfigTarget::PhpIni),
                                                    "Config"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| log_filter.set(LogFilter::Web),
                                                    "Logs"
                                                }
                                            }
                                        }
                                    }

                                    // Row 2: MySQL (MariaDB)
                                    tr {
                                        td {
                                            span { class: "module-name", "MySQL" }
                                            span { class: "module-sub", "MariaDB 11.4 Database" }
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
                                                        "…"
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
                                                    "Database"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| on_open_config.call(ConfigTarget::MyIni),
                                                    "Config"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| log_filter.set(LogFilter::Mysql),
                                                    "Logs"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "text-xs muted-text mt-3",
                        "Root folder project: "
                        span { class: "port-chip", "{www_display}" }
                    }
                }

                // Right: Laragon + XAMPP Quick Actions Card
                aside { class: "bento-card panel-col-4",
                    h2 { class: "card-title", "Quick Actions" }

                    button {
                        r#type: "button",
                        class: if any_running { "btn-stop-pill hero-start-btn" } else { "btn-primary-pill hero-start-btn" },
                        onclick: move |_| on_toggle_all.call(()),
                        if any_running {
                            "■ Stop All Services"
                        } else {
                            "▶ Start All"
                        }
                    }

                    div { class: "quick-actions-grid",
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_navigate.call(ActiveTab::Database),
                            span { "🗄️" }
                            span { "Database" }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_web.call(()),
                            span { "🌐" }
                            span { "Open Web" }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_www.call(()),
                            span { "📁" }
                            span { "Explorer (www)" }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_terminal.call(()),
                            span { "💻" }
                            span { "Terminal" }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_navigate.call(ActiveTab::PortDoctor),
                            span { "🩺" }
                            span {
                                if conflict_count > 0 {
                                    "Netstat ({conflict_count})"
                                } else {
                                    "Netstat"
                                }
                            }
                        }
                        button {
                            r#type: "button",
                            class: "quick-tile",
                            onclick: move |_| on_open_runtimes.call(()),
                            span { "📦" }
                            span { "PHP / MySQL" }
                        }
                    }
                }
            }

            // Bottom Permanent Live Console Log (XAMPP Style — pure CSS column-reverse pins newest entries in view)
            section { class: "bento-card console-card",
                div { class: "section-header-inline",
                    div { class: "service-title-line",
                        h2 { class: "card-title", "Live Console Log" }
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
                                "Web Server"
                            }
                            button {
                                r#type: "button",
                                class: if *log_filter.read() == LogFilter::Mysql { "seg-btn seg-btn-active" } else { "seg-btn" },
                                onclick: move |_| log_filter.set(LogFilter::Mysql),
                                "MySQL"
                            }
                        }
                    }
                    span { class: "muted-text text-xs",
                        "Tutup jendela (X) untuk jalan hemat di System Tray"
                    }
                }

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
            }
        }
    }
}
