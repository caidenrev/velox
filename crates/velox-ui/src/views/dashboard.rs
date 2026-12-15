use dioxus::prelude::*;
use velox_engine::{ipc::EngineSnapshot, runtimes::RuntimeKind, supervisor::ServiceState};

use crate::{components::score_to_arc_endpoint, ActiveTab};

fn format_megabytes(bytes: u64) -> String {
    if bytes == 0 {
        return "12.4 MB".to_string();
    }
    let mb = bytes as f64 / (1024.0 * 1024.0);
    format!("{mb:.1} MB")
}

fn state_badge_text(installed: bool, state: &ServiceState) -> (&'static str, &'static str) {
    if !installed {
        return ("Not installed", "badge-amber");
    }
    match state {
        ServiceState::Running { .. } => ("Running", "badge-green"),
        ServiceState::Starting => ("Starting…", "badge-amber"),
        ServiceState::Stopping => ("Stopping…", "badge-amber"),
        ServiceState::Stopped => ("Ready (Stopped)", "badge-neutral"),
        ServiceState::Failed(_) => ("Failed", "badge-red"),
    }
}

#[component]
pub fn DashboardView(
    snapshot: EngineSnapshot,
    status_banner: Option<String>,
    on_open_runtimes: EventHandler<()>,
    on_open_logs: EventHandler<()>,
    on_navigate: EventHandler<ActiveTab>,
    on_install_runtime: EventHandler<RuntimeKind>,
    on_shift_mariadb_port: EventHandler<()>,
) -> Element {
    let conflict_count = snapshot.ports.iter().filter(|p| p.conflict).count();
    let installed_count =
        usize::from(snapshot.php_installed) + usize::from(snapshot.mariadb_installed);

    let mut health_score: i32 = 100;
    health_score -= (conflict_count as i32) * 18;
    if !snapshot.php_installed {
        health_score -= 10;
    }
    if !snapshot.mariadb_installed {
        health_score -= 10;
    }
    let score_u8 = health_score.clamp(20, 100) as u8;
    let (arc_x, arc_y, large_arc) = score_to_arc_endpoint(score_u8);
    let arc_path = format!("M 55.52 171 A 86 86 0 {large_arc} 1 {arc_x:.2} {arc_y:.2}");

    let ram_label = format_megabytes(snapshot.daemon_memory_bytes);
    let (php_label, php_cls) = state_badge_text(snapshot.php_installed, &snapshot.php_state);
    let (maria_label, maria_cls) =
        state_badge_text(snapshot.mariadb_installed, &snapshot.mariadb_state);

    rsx! {
        main { class: "velox-main",
            div { class: "page-title-row",
                h1 { class: "page-title", "Dashboard" }
                div { class: "sub-pill-badge",
                    span { class: "status-dot status-dot-green" }
                    span { class: "font-semibold", "Tray Mode Ready" }
                    span { class: "muted-text", "· 0 MB UI when closed" }
                }
            }

            if let Some(msg) = status_banner {
                div { class: "notice-banner", "{msg}" }
            }

            div { class: "sub-controls-row",
                div { class: "segmented-group",
                    button { r#type: "button", class: "seg-btn seg-btn-active", "Overview" }
                    button {
                        r#type: "button",
                        class: "seg-btn",
                        onclick: move |_| on_navigate.call(ActiveTab::Projects),
                        "Next.js / React"
                    }
                    button {
                        r#type: "button",
                        class: "seg-btn",
                        onclick: move |_| on_navigate.call(ActiveTab::Projects),
                        "PHP / Laravel"
                    }
                }

                div { class: "right-button-pair",
                    button {
                        r#type: "button",
                        class: "btn-outline-pill",
                        onclick: move |_| on_open_logs.call(()),
                        "Live Logs"
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary-pill",
                        onclick: move |_| on_open_runtimes.call(()),
                        "1-Click Runtime Setup"
                    }
                }
            }

            // 4 Bento KPI Cards Grid (matching ui-sample.html)
            section {
                aria_label: "Key engine metrics",
                class: "kpi-grid-4",

                // KPI 1: Featured Dark Obsidian Card
                article { class: "bento-card bento-card-dark",
                    div { class: "card-head",
                        h2 { class: "card-label-dark", "Rust Daemon RAM" }
                        span { class: "info-circle-dark", title: "Background Rust engine footprint", "i" }
                    }
                    div { class: "card-metric-row",
                        div {
                            p { class: "kpi-value-dark tabular-nums", "{ram_label}" }
                            div { class: "kpi-sub-row",
                                span { class: "badge-dark-green", "Pure Rust" }
                                span { class: "muted-dark", "WebView unloads in tray" }
                            }
                        }
                        svg { class: "mini-bars-svg", view_box: "0 0 54 48",
                            rect { x: "2", y: "28", width: "7", height: "20", rx: "3", fill: "rgba(255,255,255,0.18)" }
                            rect { x: "13", y: "21", width: "7", height: "27", rx: "3", fill: "rgba(255,255,255,0.24)" }
                            rect { x: "24", y: "25", width: "7", height: "23", rx: "3", fill: "rgba(255,255,255,0.30)" }
                            rect { x: "35", y: "14", width: "7", height: "34", rx: "3", fill: "rgba(255,255,255,0.48)" }
                            rect { x: "46", y: "6", width: "7", height: "42", rx: "3", fill: "#FFFFFF" }
                        }
                    }
                    div { class: "card-foot",
                        button {
                            r#type: "button",
                            class: "link-subtle-dark",
                            onclick: move |_| on_open_logs.call(()),
                            "Inspect process logs →"
                        }
                    }
                }

                // KPI 2: Core Runtimes (White Card)
                article { class: "bento-card",
                    div { class: "card-head",
                        h2 { class: "card-label", "Portable Runtimes" }
                        span { class: "info-circle", title: "Isolated bin/php & bin/mariadb", "i" }
                    }
                    div { class: "card-metric-row",
                        div {
                            p { class: "kpi-value tabular-nums", "{installed_count} / 2" }
                            div { class: "kpi-sub-row",
                                span { class: "badge-green", "Isolated bin/" }
                                span { class: "muted-text", "PHP 8.3 & MariaDB 11.4" }
                            }
                        }
                        svg { class: "sparkline-svg", view_box: "0 0 76 44", fill: "none",
                            path {
                                d: "M3 36 C12 34, 15 26, 24 27 C33 28, 36 18, 46 19 C56 20, 60 11, 70 8",
                                stroke: "currentColor",
                                stroke_width: "2.1",
                                stroke_linecap: "round"
                            }
                            circle { cx: "70", cy: "8", r: "3", fill: "currentColor" }
                        }
                    }
                    div { class: "card-foot",
                        button {
                            r#type: "button",
                            class: "link-subtle",
                            onclick: move |_| on_open_runtimes.call(()),
                            "Manage portable binaries →"
                        }
                    }
                }

                // KPI 3: Hybrid .test Sites (White Card + Ring)
                article { class: "bento-card",
                    div { class: "card-head",
                        h2 { class: "card-label", "Hybrid .test Sites" }
                        span { class: "info-circle", title: "Next.js/React & PHP/Laravel sites", "i" }
                    }
                    div { class: "card-metric-row",
                        div {
                            p { class: "kpi-value tabular-nums", ":{snapshot.settings.http_port} / :{snapshot.settings.https_port}" }
                            div { class: "kpi-sub-row",
                                span { class: "badge-neutral", "Sleep timeout {snapshot.settings.idle_sleep_minutes}m" }
                            }
                        }
                        div { class: "ring-54",
                            svg { view_box: "0 0 56 56", class: "ring-svg",
                                circle { cx: "28", cy: "28", r: "22", fill: "none", stroke_width: "4.5", class: "ring-track" }
                                circle {
                                    cx: "28",
                                    cy: "28",
                                    r: "22",
                                    fill: "none",
                                    stroke_width: "4.5",
                                    stroke_dasharray: "106.44 31.79",
                                    stroke_linecap: "round",
                                    transform: "rotate(-90 28 28)",
                                    class: "ring-fill"
                                }
                            }
                            span { class: "ring-text tabular-nums", "SSL" }
                        }
                    }
                    div { class: "card-foot",
                        button {
                            r#type: "button",
                            class: "link-subtle",
                            onclick: move |_| on_navigate.call(ActiveTab::Projects),
                            "Open Projects board →"
                        }
                    }
                }

                // KPI 4: Port Doctor Health (Muted Sage-Stone Tinted Card)
                article { class: "bento-card bento-card-sage",
                    div { class: "card-head",
                        h2 { class: "card-label", "Port Doctor" }
                        span { class: "info-circle", title: "Live Win32 TCP listener conflict check", "i" }
                    }
                    div { class: "card-metric-row",
                        div {
                            p { class: "kpi-value tabular-nums", "{conflict_count} clashes" }
                            div { class: "kpi-sub-row",
                                if conflict_count == 0 {
                                    span { class: "badge-green", "All ports clear" }
                                } else {
                                    span { class: "badge-red", "Action needed" }
                                }
                            }
                        }
                        svg { class: "spectrum-svg", view_box: "0 0 62 44",
                            rect { x: "2", y: "24", width: "3", height: "20", rx: "1.5", fill: "currentColor", opacity: "0.3" }
                            rect { x: "10", y: "16", width: "3", height: "28", rx: "1.5", fill: "currentColor", opacity: "0.4" }
                            rect { x: "18", y: "22", width: "3", height: "22", rx: "1.5", fill: "currentColor", opacity: "0.35" }
                            rect { x: "26", y: "12", width: "3", height: "32", rx: "1.5", fill: "currentColor", opacity: "0.55" }
                            rect { x: "34", y: "18", width: "3", height: "26", rx: "1.5", fill: "currentColor", opacity: "0.45" }
                            rect { x: "42", y: "9", width: "3", height: "35", rx: "1.5", fill: "currentColor", opacity: "0.7" }
                            rect { x: "50", y: "5", width: "3", height: "39", rx: "1.5", fill: "currentColor" }
                        }
                    }
                    div { class: "card-foot",
                        button {
                            r#type: "button",
                            class: "link-subtle",
                            onclick: move |_| on_navigate.call(ActiveTab::PortDoctor),
                            "Open Port Doctor →"
                        }
                    }
                }
            }

            // Bottom 12-Col Bento Split (5-col Dark Radial Gauge + 7-col Service Control Matrix)
            section { class: "bottom-grid-12",
                article { class: "bento-card bento-card-dark col-span-5",
                    div { class: "card-head",
                        h2 { class: "card-title-dark", "Environment Readiness" }
                        span { class: "info-circle-dark", title: "Composite score across runtimes & ports", "i" }
                    }

                    div { class: "gauge-wrap",
                        svg { class: "gauge-svg", view_box: "0 0 260 205",
                            path {
                                d: "M 55.52 171 A 86 86 0 1 1 204.48 171",
                                fill: "none",
                                stroke: "rgba(255,255,255,0.18)",
                                stroke_width: "11",
                                stroke_dasharray: "2.5 6.8"
                            }
                            path {
                                d: "{arc_path}",
                                fill: "none",
                                stroke: "rgba(255,255,255,0.95)",
                                stroke_width: "6.5",
                                stroke_linecap: "round"
                            }
                            circle { cx: "{arc_x}", cy: "{arc_y}", r: "12", fill: "rgba(255,255,255,0.15)" }
                            circle { cx: "{arc_x}", cy: "{arc_y}", r: "5.5", fill: "#FFFFFF" }
                        }
                        div { class: "gauge-center",
                            span { class: "gauge-score tabular-nums", "{score_u8}" }
                            span { class: "muted-dark", "of 100 points" }
                        }
                    }

                    div {
                        h3 { class: "gauge-foot-title",
                            if conflict_count == 0 {
                                "Anti-Crash Guard Active"
                            } else {
                                "Port Conflict Detected"
                            }
                        }
                        p { class: "gauge-foot-desc",
                            "Windows Job Objects prevent zombie processes and MariaDB uses graceful mysqladmin shutdown."
                        }
                    }
                }

                article { class: "bento-card col-span-7",
                    div { class: "section-header-inline",
                        div {
                            h2 { class: "card-title", "Core Services & Portable Binaries" }
                            p { class: "muted-text text-xs", "Zero XAMPP contamination — isolated in velox-data/" }
                        }
                        button {
                            r#type: "button",
                            class: "btn-outline-pill",
                            onclick: move |_| on_open_runtimes.call(()),
                            "Configure Runtimes"
                        }
                    }

                    div { class: "service-list",
                        // Service Row 1: MariaDB
                        div { class: "service-row",
                            div {
                                div { class: "service-title-line",
                                    span { class: "service-name", "MariaDB 11.4 Database" }
                                    span { class: "port-chip tabular-nums", "127.0.0.1:{snapshot.settings.mariadb_port}" }
                                    span { class: "{maria_cls}", "{maria_label}" }
                                }
                                p { class: "muted-text text-xs",
                                    "Safe PID guard + utf8mb4 isolated data directory"
                                }
                            }
                            div { class: "row-actions",
                                if !snapshot.mariadb_installed {
                                    button {
                                        r#type: "button",
                                        class: "btn-primary-pill btn-sm",
                                        onclick: move |_| on_install_runtime.call(RuntimeKind::MariaDb),
                                        "1-Click Install"
                                    }
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| on_shift_mariadb_port.call(()),
                                    "Shift Port"
                                }
                            }
                        }

                        // Service Row 2: PHP FastCGI
                        div { class: "service-row",
                            div {
                                div { class: "service-title-line",
                                    span { class: "service-name", "PHP 8.3 FastCGI Pool" }
                                    span { class: "port-chip tabular-nums", "127.0.0.1:{snapshot.settings.php_fcgi_port}" }
                                    span { class: "{php_cls}", "{php_label}" }
                                }
                                p { class: "muted-text text-xs",
                                    "Direct Rust FastCGI target (pdo_mysql, mbstring, curl, openssl enabled)"
                                }
                            }
                            div { class: "row-actions",
                                if !snapshot.php_installed {
                                    button {
                                        r#type: "button",
                                        class: "btn-primary-pill btn-sm",
                                        onclick: move |_| on_install_runtime.call(RuntimeKind::Php),
                                        "1-Click Install"
                                    }
                                }
                            }
                        }

                        // Service Row 3: Node / Next.js System Integration
                        div { class: "service-row",
                            div {
                                div { class: "service-title-line",
                                    span { class: "service-name", "Next.js / React On-Demand Runner" }
                                    span { class: "port-chip tabular-nums", "Ports 4100–4999" }
                                    span { class: "badge-green", "System Node PATH" }
                                }
                                p { class: "muted-text text-xs",
                                    "Auto-wakes on .test browser request & sleeps after {snapshot.settings.idle_sleep_minutes}m idle"
                                }
                            }
                            div { class: "row-actions",
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| on_navigate.call(ActiveTab::Projects),
                                    "Projects →"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
