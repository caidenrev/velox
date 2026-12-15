use dioxus::prelude::*;
use velox_engine::{
    log_hub::{LogEntry, ServiceId},
    runtimes::{BootstrapPhase, DownloadProgress, RuntimeKind},
};

fn format_service_tag(id: &ServiceId) -> String {
    match id {
        ServiceId::Proxy => "PROXY".into(),
        ServiceId::MariaDb => "MARIADB".into(),
        ServiceId::PhpFastCgi => "PHP-CGI".into(),
        ServiceId::Project(name) => format!("APP:{name}"),
    }
}

#[component]
pub fn LiveLogsDrawer(
    logs: Vec<LogEntry>,
    on_refresh: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "drawer-backdrop",
            aside { class: "drawer-panel",
                div { class: "section-header-inline",
                    div {
                        h2 { class: "card-title", "Live Process Logs" }
                        p { class: "muted-text text-xs", "Ring-buffered stdout & stderr from supervised services" }
                    }
                    div { class: "row-actions",
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| on_refresh.call(()),
                            "Refresh"
                        }
                        button {
                            r#type: "button",
                            class: "btn-primary-pill btn-sm",
                            onclick: move |_| on_close.call(()),
                            "Close"
                        }
                    }
                }

                div { class: "log-console",
                    if logs.is_empty() {
                        p { class: "muted-text text-xs", "No process output recorded yet." }
                    } else {
                        for (idx, entry) in logs.iter().enumerate() {
                            div {
                                key: "{idx}-{entry.timestamp_ms}",
                                class: if entry.is_stderr { "log-line log-line-err" } else { "log-line" },
                                span { class: "log-tag", "[{format_service_tag(&entry.source)}]" }
                                span { "{entry.line}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn RuntimeSetupModal(
    php_installed: bool,
    mariadb_installed: bool,
    progress: Option<DownloadProgress>,
    on_install: EventHandler<RuntimeKind>,
    on_close: EventHandler<()>,
) -> Element {
    let install_busy = matches!(
        progress.as_ref().map(|p| &p.phase),
        Some(BootstrapPhase::Downloading | BootstrapPhase::Extracting)
    );
    let progress_text = progress.as_ref().map(|p| {
        let mb = p.downloaded_bytes as f64 / (1024.0 * 1024.0);
        let pct = p
            .total_bytes
            .filter(|&t| t > 0)
            .map(|t| format!(" ({:.0}%)", (p.downloaded_bytes as f64 / t as f64) * 100.0))
            .unwrap_or_default();
        let target_name = match p.kind {
            RuntimeKind::Php => "PHP 8.3",
            RuntimeKind::MariaDb => "MariaDB 11.4",
        };
        match &p.phase {
            BootstrapPhase::Downloading => format!("Downloading {target_name}: {mb:.1} MB{pct}"),
            BootstrapPhase::Extracting => format!("Extracting {target_name} into isolated bin/…"),
            BootstrapPhase::Complete => format!("{target_name} installed cleanly!"),
            BootstrapPhase::Failed(err) => format!("{target_name} setup failed: {err}"),
        }
    });

    rsx! {
        div { class: "drawer-backdrop",
            div { class: "modal-card bento-card",
                div { class: "section-header-inline",
                    div {
                        h2 { class: "card-title", "1-Click Portable Runtimes" }
                        p { class: "muted-text text-xs",
                            "Downloads official portable Windows x64 archives into velox-data/bin/ so you can uninstall XAMPP safely."
                        }
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| on_close.call(()),
                        "Done"
                    }
                }

                if let Some(text) = progress_text {
                    div { class: "notice-banner mt-3 tabular-nums", "{text}" }
                }

                div { class: "service-list mt-4",
                    div { class: "service-row",
                        div {
                            div { class: "service-title-line",
                                span { class: "service-name", "PHP 8.3 NTS (x64 FastCGI)" }
                                if php_installed {
                                    span { class: "badge-green", "Installed" }
                                } else {
                                    span { class: "badge-amber", "Missing" }
                                }
                            }
                            p { class: "muted-text text-xs", "Includes php.exe, php-cgi.exe, pdo_mysql, openssl, mbstring, curl" }
                        }
                        button {
                            r#type: "button",
                            class: "btn-primary-pill btn-sm",
                            disabled: install_busy,
                            onclick: move |_| on_install.call(RuntimeKind::Php),
                            if php_installed { "Reinstall PHP" } else { "Download & Install" }
                        }
                    }

                    div { class: "service-row",
                        div {
                            div { class: "service-title-line",
                                span { class: "service-name", "MariaDB 11.4 Server (x64)" }
                                if mariadb_installed {
                                    span { class: "badge-green", "Installed" }
                                } else {
                                    span { class: "badge-amber", "Missing" }
                                }
                            }
                            p { class: "muted-text text-xs", "Includes mysqld.exe, mariadb-admin.exe, mysql.exe & mariadb-dump.exe" }
                        }
                        button {
                            r#type: "button",
                            class: "btn-primary-pill btn-sm",
                            disabled: install_busy,
                            onclick: move |_| on_install.call(RuntimeKind::MariaDb),
                            if mariadb_installed { "Reinstall MariaDB" } else { "Download & Install" }
                        }
                    }
                }
            }
        }
    }
}
