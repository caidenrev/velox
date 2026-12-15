use dioxus::prelude::*;
use velox_engine::config::ThemeMode;

use crate::ActiveTab;

/// Computes the `(x, y)` SVG endpoint and `large_arc_flag` (`0` or `1`) for the
/// 240-degree radial gauge from `ui-sample.html` (center `(130, 128)`, radius `86`,
/// sweeping clockwise from `150°` at score `0` to `390°` (`30°`) at score `100`).
pub fn score_to_arc_endpoint(score_0_to_100: u8) -> (f32, f32, u8) {
    let clamped = score_0_to_100.min(100) as f32;
    let sweep_deg = (clamped / 100.0) * 240.0;
    let angle_rad = (150.0 + sweep_deg).to_radians();
    let cx = 130.0_f32;
    let cy = 128.0_f32;
    let r = 86.0_f32;
    let x = cx + r * angle_rad.cos();
    let y = cy + r * angle_rad.sin();
    let large_arc = if sweep_deg > 180.0 { 1 } else { 0 };
    (x, y, large_arc)
}

#[component]
pub fn FloatingRail(
    active_tab: ActiveTab,
    logs_open: bool,
    runtimes_open: bool,
    theme: ThemeMode,
    on_select_tab: EventHandler<ActiveTab>,
    on_toggle_logs: EventHandler<()>,
    on_toggle_runtimes: EventHandler<()>,
    on_toggle_theme: EventHandler<()>,
) -> Element {
    let overview_cls = if active_tab == ActiveTab::Dashboard && !logs_open && !runtimes_open {
        "rail-btn rail-btn-active"
    } else {
        "rail-btn"
    };
    let projects_cls = if active_tab == ActiveTab::Projects {
        "rail-btn rail-btn-active"
    } else {
        "rail-btn"
    };
    let logs_cls = if logs_open {
        "rail-btn rail-btn-active"
    } else {
        "rail-btn"
    };
    let runtimes_cls = if runtimes_open {
        "rail-btn rail-btn-active"
    } else {
        "rail-btn"
    };

    rsx! {
        aside {
            aria_label: "Workspace navigation",
            class: "velox-rail",

            button {
                r#type: "button",
                title: "Overview",
                aria_label: "Dashboard overview",
                class: "{overview_cls}",
                onclick: move |_| on_select_tab.call(ActiveTab::Dashboard),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    rect { x: "3", y: "3", width: "7", height: "7", rx: "1.5" }
                    rect { x: "14", y: "3", width: "7", height: "7", rx: "1.5" }
                    rect { x: "3", y: "14", width: "7", height: "7", rx: "1.5" }
                    rect { x: "14", y: "14", width: "7", height: "7", rx: "1.5" }
                }
            }

            button {
                r#type: "button",
                title: "Projects Board",
                aria_label: "Projects Board",
                class: "{projects_cls}",
                onclick: move |_| on_select_tab.call(ActiveTab::Projects),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    rect { x: "3", y: "4", width: "18", height: "16", rx: "2.5" }
                    path { d: "M9 4v16" }
                    path { d: "M15 4v10" }
                }
            }

            button {
                r#type: "button",
                title: "Live Logs",
                aria_label: "Live Logs",
                class: "{logs_cls}",
                onclick: move |_| on_toggle_logs.call(()),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    polyline { points: "4 17 10 11 4 5" }
                    line { x1: "12", y1: "19", x2: "20", y2: "19" }
                }
            }

            button {
                r#type: "button",
                title: "Runtimes & 1-Click Setup",
                aria_label: "Runtimes and Settings",
                class: "{runtimes_cls}",
                onclick: move |_| on_toggle_runtimes.call(()),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    line { x1: "4", x2: "20", y1: "9", y2: "9" }
                    line { x1: "4", x2: "20", y1: "15", y2: "15" }
                    circle { cx: "9", cy: "9", r: "2", fill: "currentColor" }
                    circle { cx: "15", cy: "15", r: "2", fill: "currentColor" }
                }
            }

            div { class: "rail-divider" }

            button {
                r#type: "button",
                title: "Toggle Light / Dark Theme",
                aria_label: "Toggle theme",
                class: "rail-btn",
                onclick: move |_| on_toggle_theme.call(()),
                if theme == ThemeMode::Light {
                    svg {
                        class: "icon-17",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.9",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" }
                    }
                } else {
                    svg {
                        class: "icon-17",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.9",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        circle { cx: "12", cy: "12", r: "4" }
                        path { d: "M12 2v2" }
                        path { d: "M12 20v2" }
                        path { d: "m4.93 4.93 1.41 1.41" }
                        path { d: "m17.66 17.66 1.41 1.41" }
                        path { d: "M2 12h2" }
                        path { d: "M20 12h2" }
                        path { d: "m6.34 17.66-1.41 1.41" }
                        path { d: "m19.07 4.93-1.41 1.41" }
                    }
                }
            }
        }
    }
}

#[component]
pub fn TopHeader(
    active_tab: ActiveTab,
    running_services: usize,
    conflict_count: usize,
    any_running: bool,
    on_select_tab: EventHandler<ActiveTab>,
    on_toggle_all_services: EventHandler<()>,
) -> Element {
    let tab_cls = |tab: ActiveTab| {
        if active_tab == tab {
            "nav-pill nav-pill-active"
        } else {
            "nav-pill"
        }
    };

    rsx! {
        header { class: "velox-header",
            div {
                class: "brand-mark-wrap",
                onclick: move |_| on_select_tab.call(ActiveTab::Dashboard),
                span { class: "brand-box",
                    svg {
                        class: "icon-19",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2.4",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "M13 2L4 14h7l-1 8 9-12h-7l1-8z" }
                    }
                }
                span { class: "brand-name", "Velox Studio" }
            }

            nav {
                aria_label: "Primary navigation",
                class: "top-pill-nav",
                button {
                    r#type: "button",
                    class: "{tab_cls(ActiveTab::Dashboard)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::Dashboard),
                    "Dashboard"
                }
                button {
                    r#type: "button",
                    class: "{tab_cls(ActiveTab::Projects)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::Projects),
                    span { "Projects" }
                    span { class: "pill-count tabular-nums", "0" }
                }
                button {
                    r#type: "button",
                    class: "{tab_cls(ActiveTab::ApiTester)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::ApiTester),
                    "API Tester"
                }
                button {
                    r#type: "button",
                    class: "{tab_cls(ActiveTab::Database)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::Database),
                    "Database"
                }
                button {
                    r#type: "button",
                    class: "{tab_cls(ActiveTab::PortDoctor)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::PortDoctor),
                    span { "Port Doctor" }
                    if conflict_count > 0 {
                        span { class: "pill-count pill-count-alert tabular-nums", "{conflict_count}" }
                    }
                }
            }

            div { class: "header-actions",
                div { class: "live-status-pill",
                    span {
                        class: if running_services > 0 { "status-dot status-dot-green" } else { "status-dot status-dot-muted" }
                    }
                    span { class: "font-semibold tabular-nums", "{running_services}" }
                    span { class: "muted-text", "services live" }
                }

                button {
                    r#type: "button",
                    class: "btn-primary-pill",
                    onclick: move |_| on_toggle_all_services.call(()),
                    if any_running {
                        "Stop All"
                    } else {
                        "Start Core"
                    }
                }
            }
        }
    }
}
