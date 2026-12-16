use dioxus::prelude::*;
use velox_engine::config::ThemeMode;

use crate::icons::{IconPlay, IconStop};
use crate::ActiveTab;

#[component]
pub fn FloatingRail(
    active_tab: ActiveTab,
    runtimes_open: bool,
    theme: ThemeMode,
    on_select_tab: EventHandler<ActiveTab>,
    on_open_www: EventHandler<()>,
    on_toggle_runtimes: EventHandler<()>,
    on_open_guide: EventHandler<()>,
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

    let rail_slot: Option<usize> = if runtimes_open {
        Some(4)
    } else {
        match active_tab {
            ActiveTab::Dashboard => Some(0),
            ActiveTab::Database => Some(2),
            ActiveTab::ApiTester => Some(3),
            _ => None,
        }
    };
    let capsule_y = rail_slot.unwrap_or(0) * 44;
    let capsule_op = if rail_slot.is_some() { "1" } else { "0" };

    rsx! {
        aside {
            aria_label: "Quick rail",
            class: "velox-rail",

            div {
                class: "rail-active-capsule",
                style: "transform: translateY({capsule_y}px); opacity: {capsule_op};",
            }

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
                title: "API Tester",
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
                title: "Panduan Penggunaan Velox",
                aria_label: "Panduan Penggunaan",
                class: "rail-btn",
                onclick: move |_| on_open_guide.call(()),
                svg {
                    class: "icon-17",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    circle { cx: "12", cy: "12", r: "10" }
                    path { d: "M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3" }
                    line { x1: "12", x2: "12.01", y1: "17", y2: "17" }
                }
            }

            button {
                id: "velox-theme-toggle",
                r#type: "button",
                title: "Ganti Tema Light / Dark",
                aria_label: "Toggle theme",
                class: "rail-btn rail-theme-btn",
                onclick: move |_| on_toggle_theme.call(()),
                span {
                    key: "{theme:?}",
                    class: "theme-icon-morph",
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
}

#[component]
pub fn TopHeader(
    active_tab: ActiveTab,
    theme: ThemeMode,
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

    // Bind MutationObserver + ResizeObserver + font-load sync so the sliding capsule ALWAYS glides
    // smoothly whenever Dioxus updates .nav-pill-active, badges, font metrics, or window size.
    use_effect(move || {
        let _ = document::eval(
            r#"
            (function() {
                var nav = document.getElementById('velox-top-nav');
                var cap = document.getElementById('velox-nav-capsule');
                if (!nav || !cap) return;

                function syncCapsule(instant) {
                    var n = document.getElementById('velox-top-nav');
                    var c = document.getElementById('velox-nav-capsule');
                    if (!n || !c) return;
                    var active = n.querySelector('.nav-pill-active');
                    if (!active) {
                        c.style.opacity = '0';
                        return;
                    }
                    if (instant) {
                        var prevTrans = c.style.transition;
                        c.style.transition = 'none';
                        n.classList.add('nav-capsule-ready');
                        c.style.width = active.offsetWidth + 'px';
                        c.style.transform = 'translateX(' + active.offsetLeft + 'px)';
                        c.style.opacity = '1';
                        void c.offsetWidth;
                        c.style.transition = prevTrans || '';
                    } else {
                        n.classList.add('nav-capsule-ready');
                        c.style.width = active.offsetWidth + 'px';
                        c.style.transform = 'translateX(' + active.offsetLeft + 'px)';
                        c.style.opacity = '1';
                    }
                }

                window.__veloxSyncNavCapsule = syncCapsule;
                requestAnimationFrame(function() { syncCapsule(true); });

                if (nav.dataset.veloxCapsuleObserved !== '1') {
                    nav.dataset.veloxCapsuleObserved = '1';

                    var mo = new MutationObserver(function() {
                        requestAnimationFrame(function() { syncCapsule(false); });
                    });
                    mo.observe(nav, {
                        subtree: true,
                        attributes: true,
                        attributeFilter: ['class'],
                        childList: true,
                    });

                    if (window.ResizeObserver) {
                        var ro = new ResizeObserver(function() {
                            requestAnimationFrame(function() { syncCapsule(false); });
                        });
                        ro.observe(nav);
                    }

                    if (document.fonts && document.fonts.ready) {
                        document.fonts.ready.then(function() {
                            requestAnimationFrame(function() { syncCapsule(true); });
                        });
                    }
                }

                if (!window.__veloxNavResizeBound) {
                    window.__veloxNavResizeBound = true;
                    window.addEventListener('resize', function() {
                        if (window.__veloxSyncNavCapsule) window.__veloxSyncNavCapsule(false);
                    });
                }
            })();
            "#,
        );
    });

    rsx! {
        header { class: "velox-header",
            div {
                class: "brand-mark-wrap",
                onclick: move |_| on_select_tab.call(ActiveTab::Dashboard),
                span { class: "brand-box",
                    if theme == ThemeMode::Dark {
                        svg {
                            width: "32",
                            height: "32",
                            view_box: "0 0 256 256",
                            path { fill: "#9CA3AF", d: "M84.0 166.0 L128.0 154.0 L172.0 166.0 L128.0 178.0 Z" }
                            path { fill: "#D4D7DD", d: "M84.0 166.0 L128.0 178.0 L128.0 220.0 L128.0 208.0 Z" }
                            path { fill: "#FFFFFF", d: "M128.0 178.0 L172.0 166.0 L128.0 208.0 L128.0 220.0 Z" }
                            path { fill: "#B8BEC9", d: "M56.0 114.0 L128.0 99.0 L200.0 114.0 L128.0 129.0 Z" }
                            path { fill: "#E5E7EB", d: "M56.0 114.0 L128.0 129.0 L128.0 167.0 L78.0 152.0 Z" }
                            path { fill: "#FFFFFF", d: "M128.0 129.0 L200.0 114.0 L178.0 152.0 L128.0 167.0 Z" }
                            path { fill: "#9CA3AF", d: "M30.0 58.0 L128.0 40.0 L226.0 58.0 L128.0 76.0 Z" }
                            path { fill: "#E5E7EB", d: "M30.0 58.0 L128.0 76.0 L128.0 116.0 L50.0 98.0 Z" }
                            path { fill: "#FFFFFF", d: "M128.0 76.0 L226.0 58.0 L206.0 98.0 L128.0 116.0 Z" }
                            path { fill: "#9CA3AF", d: "M145.0 84.2 L102.6 147.8 L132.3 147.8 L119.6 198.6 L166.2 132.9 L136.5 132.9 Z" }
                            path { fill: "#111214", d: "M138.6 76.8 L96.2 140.4 L125.9 140.4 L113.2 191.2 L159.8 125.5 L130.1 125.5 Z" }
                            path { fill: "#2B2F38", d: "M138.6 76.8 L130.1 125.5 L159.8 125.5 L113.2 191.2 L125.9 140.4 Z" }
                            path { fill: "#090A0C", d: "M138.6 76.8 L96.2 140.4 L125.9 140.4 L130.1 125.5 Z" }
                        }
                    } else {
                        svg {
                            width: "32",
                            height: "32",
                            view_box: "0 0 256 256",
                            path { fill: "#4B515E", d: "M84.0 166.0 L128.0 154.0 L172.0 166.0 L128.0 178.0 Z" }
                            path { fill: "#141518", d: "M84.0 166.0 L128.0 178.0 L128.0 220.0 L128.0 208.0 Z" }
                            path { fill: "#2B2F38", d: "M128.0 178.0 L172.0 166.0 L128.0 208.0 L128.0 220.0 Z" }
                            path { fill: "#8B919E", d: "M56.0 114.0 L128.0 99.0 L200.0 114.0 L128.0 129.0 Z" }
                            path { fill: "#141518", d: "M56.0 114.0 L128.0 129.0 L128.0 167.0 L78.0 152.0 Z" }
                            path { fill: "#2B2F38", d: "M128.0 129.0 L200.0 114.0 L178.0 152.0 L128.0 167.0 Z" }
                            path { fill: "#E5E7EB", d: "M30.0 58.0 L128.0 40.0 L226.0 58.0 L128.0 76.0 Z" }
                            path { fill: "#181A1F", d: "M30.0 58.0 L128.0 76.0 L128.0 116.0 L50.0 98.0 Z" }
                            path { fill: "#343942", d: "M128.0 76.0 L226.0 58.0 L206.0 98.0 L128.0 116.0 Z" }
                            path { fill: "#090A0C", d: "M145.0 84.2 L102.6 147.8 L132.3 147.8 L119.6 198.6 L166.2 132.9 L136.5 132.9 Z" }
                            path { fill: "#FFFFFF", d: "M138.6 76.8 L96.2 140.4 L125.9 140.4 L113.2 191.2 L159.8 125.5 L130.1 125.5 Z" }
                            path { fill: "#D4D7DD", d: "M138.6 76.8 L130.1 125.5 L159.8 125.5 L113.2 191.2 L125.9 140.4 Z" }
                            path { fill: "#FFFFFF", d: "M138.6 76.8 L96.2 140.4 L125.9 140.4 L130.1 125.5 Z" }
                        }
                    }
                }
                span { class: "brand-name", "Velox" }
            }

            nav {
                id: "velox-top-nav",
                aria_label: "Primary navigation",
                class: "top-pill-nav",
                div { id: "velox-nav-capsule", class: "nav-active-capsule" }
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
                    class: "{tab_cls(ActiveTab::Storage)}",
                    onclick: move |_| on_select_tab.call(ActiveTab::Storage),
                    "Storage"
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
                        IconStop { size: 12 }
                        span { "Stop All" }
                    } else {
                        IconPlay { size: 12 }
                        span { "Start All" }
                    }
                }
            }
        }
    }
}

struct GuideStepInfo {
    badge: &'static str,
    title: &'static str,
    summary: &'static str,
    tips: &'static [&'static str],
    tab: ActiveTab,
}

const GUIDE_STEPS: &[GuideStepInfo] = &[
    GuideStepInfo {
        badge: "01 · MULAI CEPAT",
        title: "Nyalakan Web Server & MySQL dalam 1 Klik",
        summary: "Klik tombol Start All di pojok kanan atas untuk menyalakan Web Server (Rust + PHP) dan MySQL (MariaDB) secara bersamaan.",
        tips: &[
            "Pantau status service, penyimpanan www, dan Live Console Log langsung di Control Panel.",
            "Tutup jendela (X) kapan saja agar server tetap jalan hemat RAM di System Tray Windows.",
            "Klik ikon Bulan / Matahari di rail kiri untuk ganti tema Light & Dark Mode.",
        ],
        tab: ActiveTab::Dashboard,
    },
    GuideStepInfo {
        badge: "02 · MULTI-PHP SWITCHER",
        title: "Ganti Versi PHP (8.1 / 8.2 / 8.3 / 8.4)",
        summary: "Punya project kuliah lama dan project Laravel terbaru sekaligus? Switch versi PHP portable dalam 1 klik tanpa install ulang.",
        tips: &[
            "Klik ikon Runtimes (slider) di rail sebelah kiri untuk membuka Runtime Manager.",
            "Pilih versi PHP 8.1, 8.2, 8.3, atau 8.4 lalu klik Install dan Aktifkan.",
            "File php.ini dan port MySQL (mysqli.default_port) otomatis tersinkron.",
        ],
        tab: ActiveTab::Dashboard,
    },
    GuideStepInfo {
        badge: "03 · PROJECTS & SHARE URL",
        title: "Buat Project 1-Klik, Domain *.test & Share ke HP",
        summary: "Buat project PHP Polos, Laravel, Next.js, atau React + Vite lengkap dengan database otomatis dan domain lokal https://nama.test.",
        tips: &[
            "Klik + Create New Project di tab Projects untuk setup folder C:\\velox\\www + DB + .env.",
            "Klik Trust HTTPS & Sync hosts (1 kali saja) agar domain https://*.test langsung aktif.",
            "Klik Share URL di kartu project untuk dapat link publik https://xxx.trycloudflare.com gratis tanpa login.",
        ],
        tab: ActiveTab::Projects,
    },
    GuideStepInfo {
        badge: "04 · DATABASE STUDIO & ERD",
        title: "Pengganti phpMyAdmin dengan Auto-ERD Interaktif",
        summary: "Buat database, desain tabel, edit data, jalankan query SQL, Import/Export .sql, dan lihat diagram relasi ERD secara otomatis.",
        tips: &[
            "Klik + New DB untuk buat database, atau + Table untuk membuka Table Designer.",
            "Di tab ERD Diagram, relasi Foreign Key maupun kolom seperti daftar_ulang_id otomatis tersambung.",
            "Header kartu ERD bisa di-drag bebas dan hasilnya bisa disimpan lewat tombol Export SVG.",
        ],
        tab: ActiveTab::Database,
    },
    GuideStepInfo {
        badge: "05 · API TESTER",
        title: "Mini-Postman Bawaan + Auto-Scan Route",
        summary: "Uji endpoint API lokal bebas CORS dan otomatis percaya sertifikat SSL *.test tanpa perlu buka aplikasi tambahan.",
        tips: &[
            "Pilih project di sidebar kiri lalu klik Scan Routes untuk membaca endpoint Laravel, Next.js, atau PHP.",
            "Gunakan Format JSON untuk merapikan body request sekaligus mendeteksi baris error JSON.",
            "Simpan request penting ke Collections atau panggil ulang lewat tab History.",
        ],
        tab: ActiveTab::ApiTester,
    },
    GuideStepInfo {
        badge: "06 · PORT DOCTOR",
        title: "Atasi Port Bentrok & Reset Port Default",
        summary: "Jika port 80 (Web) atau 3306 (MySQL) dipakai aplikasi lain seperti XAMPP, perbaiki langsung di tab Netstat tanpa pusing.",
        tips: &[
            "Klik Kill PID untuk menghentikan proses lain yang memakai port tersebut.",
            "Klik Switch Port untuk memindahkan port Velox otomatis ke port kosong terdekat.",
            "Klik Reset Default (80 / 3306) kapan saja untuk kembali ke port standar.",
        ],
        tab: ActiveTab::PortDoctor,
    },
];

#[component]
pub fn OnboardingTourModal(
    step: usize,
    on_set_step: EventHandler<usize>,
    on_navigate: EventHandler<ActiveTab>,
    on_close: EventHandler<()>,
) -> Element {
    let total = GUIDE_STEPS.len();
    let idx = step.min(total.saturating_sub(1));
    let info = &GUIDE_STEPS[idx];
    let is_first = idx == 0;
    let is_last = idx + 1 >= total;
    let pct = ((idx + 1) * 100) / total;

    rsx! {
        div { class: "drawer-backdrop",
            div { class: "modal-card bento-card guide-modal-card",
                div { class: "guide-top-row",
                    span { class: "port-chip tabular-nums", "{info.badge}" }
                    span { class: "muted-text text-xs tabular-nums", "Langkah {idx + 1} / {total}" }
                }

                div { class: "guide-progress-track mt-3",
                    div {
                        class: "guide-progress-fill",
                        style: "width: {pct}%;",
                    }
                }

                h2 { class: "guide-title mt-4", "{info.title}" }
                p { class: "guide-summary mt-2", "{info.summary}" }

                ul { class: "guide-tips-list mt-4",
                    for (t_idx, tip) in info.tips.iter().enumerate() {
                        li { key: "gt-{idx}-{t_idx}", class: "guide-tip-item",
                            span { class: "guide-tip-num tabular-nums", "0{t_idx + 1}" }
                            span { "{tip}" }
                        }
                    }
                }

                div { class: "guide-dots mt-5",
                    for d_idx in 0..total {
                        button {
                            key: "gd-{d_idx}",
                            r#type: "button",
                            aria_label: "Langkah {d_idx + 1}",
                            class: if d_idx == idx { "guide-dot guide-dot-active" } else { "guide-dot" },
                            onclick: move |_| {
                                on_set_step.call(d_idx);
                                on_navigate.call(GUIDE_STEPS[d_idx].tab);
                            },
                        }
                    }
                }

                div { class: "guide-footer mt-5",
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| on_close.call(()),
                        "Lewati"
                    }

                    div { class: "row-actions",
                        if !is_first {
                            button {
                                r#type: "button",
                                class: "btn-outline-pill btn-sm",
                                onclick: move |_| {
                                    let prev = idx.saturating_sub(1);
                                    on_set_step.call(prev);
                                    on_navigate.call(GUIDE_STEPS[prev].tab);
                                },
                                "Kembali"
                            }
                        }
                        if is_last {
                            button {
                                r#type: "button",
                                class: "btn-primary-pill btn-sm",
                                onclick: move |_| {
                                    on_navigate.call(ActiveTab::Dashboard);
                                    on_close.call(());
                                },
                                "Mulai Pakai Velox"
                            }
                        } else {
                            button {
                                r#type: "button",
                                class: "btn-primary-pill btn-sm",
                                onclick: move |_| {
                                    let next = (idx + 1).min(total - 1);
                                    on_set_step.call(next);
                                    on_navigate.call(GUIDE_STEPS[next].tab);
                                },
                                "Lanjut"
                            }
                        }
                    }
                }
            }
        }
    }
}
