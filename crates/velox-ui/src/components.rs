use dioxus::prelude::*;
use velox_engine::config::ThemeMode;

use crate::ActiveTab;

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
    runtimes_open: bool,
    theme: ThemeMode,
    on_select_tab: EventHandler<ActiveTab>,
    on_open_www: EventHandler<()>,
    on_toggle_runtimes: EventHandler<()>,
    on_toggle_theme: EventHandler<()>,
) -> Element {
    let cp_cls = if active_tab == ActiveTab::Dashboard && !runtimes_open {
        "rail-btn rail-btn-active"
    } else {
        "rail-btn"
    };
    let db_cls = if active_tab == ActiveTab::Database {
        "rail-btn rail-btn-active"
    } else {
        "rail-btn"
    };
    let api_cls = if active_tab == ActiveTab::ApiTester {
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
            aria_label: "Quick rail",
            class: "velox-rail",

            button {
                r#type: "button",
                title: "Control Panel",
                aria_label: "Control Panel",
                class: "{cp_cls}",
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
                title: "Buka Folder www (Explorer)",
                aria_label: "Open www folder",
                class: "rail-btn",
                onclick: move |_| on_open_www.call(()),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    path { d: "M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" }
                }
            }

            button {
                r#type: "button",
                title: "Database",
                aria_label: "Database",
                class: "{db_cls}",
                onclick: move |_| on_select_tab.call(ActiveTab::Database),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    ellipse { cx: "12", cy: "5", rx: "9", ry: "3" }
                    path { d: "M3 5V19A9 3 0 0 0 21 19V5" }
                    path { d: "M3 12A9 3 0 0 0 21 12" }
                }
            }

            button {
                r#type: "button",
                title: "API Tester (Mini-Postman)",
                aria_label: "API Tester",
                class: "{api_cls}",
                onclick: move |_| on_select_tab.call(ActiveTab::ApiTester),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    path { d: "M13 2L3 14h9l-1 8 10-12h-9l1-8z" }
                }
            }

            button {
                r#type: "button",
                title: "Install / Pengaturan PHP & MySQL",
                aria_label: "Runtimes Setup",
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
                title: "Ganti Tema Light / Dark",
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
                span { class: "brand-name", "Velox" }
            }

            nav {
                aria_label: "Primary navigation",
                class: "top-pill-nav",
                button {
                    r#type: "button",
                    class: "{tab_cls(ActiveTab::Dashboard)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::Dashboard),
                    "Control Panel"
                }
                button {
                    r#type: "button",
                    class: "{tab_cls(ActiveTab::Projects)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::Projects),
                    "Projects"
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
                    span { "Netstat" }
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
                    if running_services > 0 {
                        span { class: "font-semibold tabular-nums", "{running_services} Running" }
                    } else {
                        span { class: "muted-text", "Stopped" }
                    }
                }

                button {
                    r#type: "button",
                    class: if any_running { "btn-stop-pill" } else { "btn-primary-pill" },
                    onclick: move |_| on_toggle_all_services.call(()),
                    if any_running {
                        "■ Stop All"
                    } else {
                        "▶ Start All"
                    }
                }
            }
        }
    }
}
