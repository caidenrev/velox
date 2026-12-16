use dioxus::prelude::*;
use velox_engine::{
    analytics::format_bytes,
    desktop_actions::{format_project_url, ConfigTarget, DirectoryTarget},
    ipc::EngineSnapshot,
};

use crate::icons::{
    IconDatabase, IconExternalLink, IconFileText, IconFolder, IconGlobe, IconHardDrive,
    IconPackage, IconRefresh, IconSliders,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StorageFilter {
    All,
    NodeModules,
    Vendor,
}

#[component]
pub fn StorageView(
    snapshot: EngineSnapshot,
    on_refresh_analytics: EventHandler<()>,
    on_open_local_url: EventHandler<String>,
    on_open_dir: EventHandler<DirectoryTarget>,
    on_open_config: EventHandler<ConfigTarget>,
    on_set_www_dir: EventHandler<String>,
) -> Element {
    let mut filter = use_signal(|| StorageFilter::All);
    let mut www_input = use_signal(|| snapshot.www_dir.display().to_string());

    let web_port = snapshot
        .web_bound_port
        .unwrap_or(snapshot.settings.http_port);
    let www_display = snapshot.www_dir.display().to_string();
    let data_root_display = snapshot.data_root.display().to_string();

    let total_files: u64 = snapshot
        .analytics
        .projects
        .iter()
        .map(|p| p.file_count)
        .sum();
    let node_modules_count = snapshot
        .analytics
        .projects
        .iter()
        .filter(|p| p.has_node_modules)
        .count();
    let vendor_count = snapshot
        .analytics
        .projects
        .iter()
        .filter(|p| p.has_vendor)
        .count();
    let max_proj_bytes = snapshot
        .analytics
        .projects
        .first()
        .map(|p| p.size_bytes.max(1))
        .unwrap_or(1);

    let visible_projects: Vec<_> = snapshot
        .analytics
        .projects
        .iter()
        .filter(|p| match *filter.read() {
            StorageFilter::All => true,
            StorageFilter::NodeModules => p.has_node_modules,
            StorageFilter::Vendor => p.has_vendor,
        })
        .cloned()
        .collect();

    rsx! {
        main { class: "velox-main",
            div { class: "page-title-row",
                div {
                    h1 { class: "page-title", "Storage & Folders" }
                    p { class: "muted-text text-sm",
                        "Detail penyimpanan seluruh projek di folder www, ukuran database MySQL, serta akses cepat folder & konfigurasi."
                    }
                }
                div { class: "right-button-pair",
                    button {
                        r#type: "button",
                        class: "btn-outline-pill",
                        onclick: move |_| on_open_dir.call(DirectoryTarget::Www),
                        IconFolder { size: 14 }
                        span { "Buka Folder www" }
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary-pill",
                        onclick: move |_| on_refresh_analytics.call(()),
                        IconRefresh { size: 14 }
                        span { "Scan Ulang" }
                    }
                }
            }

            // 3 Summary KPI Cards
            section { class: "analytics-grid-3 mt-5",
                article { class: "kpi-card kpi-card-featured",
                    div { class: "kpi-head",
                        span { class: "kpi-label",
                            IconHardDrive { size: 15 }
                            span { "Total Workspace (www)" }
                        }
                        span { class: "badge-neutral tabular-nums", style: "background:rgba(255,255,255,0.12);color:#FFFFFF;",
                            "{snapshot.analytics.www_project_count} projek"
                        }
                    }
                    div { class: "kpi-body",
                        div {
                            p { class: "kpi-value tabular-nums", "{format_bytes(snapshot.analytics.www_total_bytes)}" }
                            div { class: "kpi-sub tabular-nums",
                                span { "{total_files} file terdeteksi" }
                            }
                        }
                    }
                }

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
                                span { "Folder data/mariadb" }
                            }
                        }
                    }
                }

                article { class: "kpi-card",
                    div { class: "kpi-head",
                        span { class: "kpi-label",
                            IconPackage { size: 15 }
                            span { "Dependencies Terdeteksi" }
                        }
                    }
                    div { class: "kpi-body",
                        div {
                            p { class: "kpi-value tabular-nums", "{node_modules_count + vendor_count}" }
                            div { class: "kpi-sub tabular-nums",
                                span { class: "badge-amber", "{node_modules_count} node_modules" }
                                span { class: "badge-neutral", "{vendor_count} vendor" }
                            }
                        }
                    }
                }
            }

            // Full-width Project Storage Breakdown
            section { class: "bento-card",
                div { class: "section-header-inline",
                    div { class: "service-title-line",
                        h2 { class: "card-title", "Breakdown Ukuran Projek di www" }
                        div { class: "segmented-group",
                            button {
                                r#type: "button",
                                class: if *filter.read() == StorageFilter::All { "seg-btn seg-btn-active" } else { "seg-btn" },
                                onclick: move |_| filter.set(StorageFilter::All),
                                "Semua ({snapshot.analytics.projects.len()})"
                            }
                            button {
                                r#type: "button",
                                class: if *filter.read() == StorageFilter::NodeModules { "seg-btn seg-btn-active" } else { "seg-btn" },
                                onclick: move |_| filter.set(StorageFilter::NodeModules),
                                "node_modules ({node_modules_count})"
                            }
                            button {
                                r#type: "button",
                                class: if *filter.read() == StorageFilter::Vendor { "seg-btn seg-btn-active" } else { "seg-btn" },
                                onclick: move |_| filter.set(StorageFilter::Vendor),
                                "vendor ({vendor_count})"
                            }
                        }
                    }
                    span { class: "port-chip", "{www_display}" }
                }

                div { class: "storage-list",
                    if visible_projects.is_empty() {
                        div { class: "storage-row",
                            span { class: "font-medium text-sm", "Tidak ada folder projek pada filter ini." }
                            span { class: "muted-text text-xs",
                                "Taruh folder projek PHP, Laravel, atau Next.js ke {www_display} lalu klik Scan Ulang."
                            }
                        }
                    } else {
                        for proj in visible_projects {
                            {
                                let pct = ((proj.size_bytes as f64 / max_proj_bytes as f64) * 100.0)
                                    .clamp(3.0, 100.0) as u32;
                                let share_pct = if snapshot.analytics.www_total_bytes > 0 {
                                    ((proj.size_bytes as f64 / snapshot.analytics.www_total_bytes as f64) * 100.0)
                                        .round() as u32
                                } else {
                                    0
                                };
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
                                                    "{format_bytes(proj.size_bytes)} ({share_pct}%) · {proj.file_count} file"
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
            }

            // Folders & Configs Explorer Card
            section { class: "bento-card mt-5",
                h2 { class: "card-title", "Lokasi Folder & File Konfigurasi" }
                p { class: "muted-text text-xs",
                    "Ubah root folder www atau buka langsung folder sistem Velox & file konfigurasi."
                }

                div { class: "www-path-form",
                    span { class: "text-xs font-semibold", "Root folder www:" }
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

                div { class: "row-actions mt-4",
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
        }
    }
}
