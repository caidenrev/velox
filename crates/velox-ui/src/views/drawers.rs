use dioxus::prelude::*;
use velox_engine::runtimes::{BootstrapPhase, DownloadProgress, RuntimeKind};

use crate::icons::IconDownload;
use crate::views::dashboard::compute_progress_percent;

#[component]
pub fn RuntimeSetupModal(
    php_installed: bool,
    mariadb_installed: bool,
    progress: Option<DownloadProgress>,
    on_install: EventHandler<RuntimeKind>,
    on_install_all: Option<EventHandler<()>>,
    on_close: EventHandler<()>,
) -> Element {
    let install_busy = matches!(
        progress.as_ref().map(|p| &p.phase),
        Some(BootstrapPhase::Downloading | BootstrapPhase::Extracting)
    );
    let active_kind = progress.as_ref().map(|p| p.kind);
    let bar_info = progress.as_ref().and_then(compute_progress_percent);

    let status_note = progress.as_ref().and_then(|p| match &p.phase {
        BootstrapPhase::Complete => {
            let name = match p.kind {
                RuntimeKind::Php => "PHP 8.3",
                RuntimeKind::MariaDb => "MySQL (MariaDB 11.4)",
            };
            Some((false, format!("✓ {name} selesai dipasang dan siap dinyalakan!")))
        }
        BootstrapPhase::Failed(err) => Some((true, format!("Gagal mengunduh: {err}"))),
        _ => None,
    });

    rsx! {
        div { class: "drawer-backdrop",
            div { class: "modal-card bento-card",
                div { class: "modal-header-nowrap",
                    div {
                        h2 { class: "card-title", "Manajemen PHP & MySQL Portable" }
                        p { class: "muted-text text-xs",
                            "Diunduh resmi & disimpan terpisah di dalam folder Velox (aman dari bentrok XAMPP)."
                        }
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| on_close.call(()),
                        "Tutup"
                    }
                }

                if let Some((pct, label)) = bar_info {
                    div { class: "progress-box tabular-nums",
                        div { class: "progress-label-row",
                            span { "{label}" }
                            span { "{pct}%" }
                        }
                        div { class: "progress-bar-track",
                            div { class: "progress-bar-fill", style: "width: {pct}%;" }
                        }
                    }
                }

                if let Some((is_err, msg)) = status_note {
                    div {
                        class: if is_err { "notice-banner badge-red mt-3" } else { "notice-banner mt-3" },
                        "{msg}"
                    }
                }

                if (!php_installed || !mariadb_installed) && on_install_all.is_some() {
                    if let Some(handler) = on_install_all {
                        div { class: "mt-4",
                            button {
                                r#type: "button",
                                class: "btn-primary-pill hero-start-btn",
                                disabled: install_busy,
                                onclick: move |_| handler.call(()),
                                if install_busy {
                                    span { "Sedang Memasang Runtime..." }
                                } else {
                                    IconDownload { size: 14 }
                                    span { "Install Semua (PHP 8.3 + MySQL) — 1 Klik" }
                                }
                            }
                        }
                    }
                }

                div { class: "service-list mt-4",
                    div { class: "service-row-nowrap",
                        div { style: "min-width: 0;",
                            div { class: "service-title-line",
                                span { class: "service-name", "PHP 8.3 (Windows x64)" }
                                if php_installed {
                                    span { class: "badge-green", "✓ Terpasang" }
                                } else {
                                    span { class: "badge-amber", "Belum Ada" }
                                }
                            }
                            p { class: "muted-text text-xs",
                                "Untuk menjalankan tugas PHP & Laravel (sudah aktif pdo_mysql, curl, mbstring, openssl)."
                            }
                        }
                        button {
                            r#type: "button",
                            class: if php_installed { "btn-outline-pill btn-sm" } else { "btn-primary-pill btn-sm" },
                            disabled: install_busy,
                            onclick: move |_| on_install.call(RuntimeKind::Php),
                            if install_busy && active_kind == Some(RuntimeKind::Php) {
                                "Memasang…"
                            } else if php_installed {
                                "Pasang Ulang"
                            } else {
                                "Download & Install"
                            }
                        }
                    }

                    div { class: "service-row-nowrap",
                        div { style: "min-width: 0;",
                            div { class: "service-title-line",
                                span { class: "service-name", "MySQL / MariaDB 11.4 (x64)" }
                                if mariadb_installed {
                                    span { class: "badge-green", "✓ Terpasang" }
                                } else {
                                    span { class: "badge-amber", "Belum Ada" }
                                }
                            }
                            p { class: "muted-text text-xs",
                                "Database server kompatibel penuh MySQL lengkap dengan proteksi anti-corrupt."
                            }
                        }
                        button {
                            r#type: "button",
                            class: if mariadb_installed { "btn-outline-pill btn-sm" } else { "btn-primary-pill btn-sm" },
                            disabled: install_busy,
                            onclick: move |_| on_install.call(RuntimeKind::MariaDb),
                            if install_busy && active_kind == Some(RuntimeKind::MariaDb) {
                                "Memasang…"
                            } else if mariadb_installed {
                                "Pasang Ulang"
                            } else {
                                "Download & Install"
                            }
                        }
                    }
                }
            }
        }
    }
}
