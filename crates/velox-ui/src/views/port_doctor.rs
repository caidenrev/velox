use dioxus::prelude::*;
use velox_engine::port_doctor::PortStatus;

#[component]
pub fn PortDoctorView(
    ports: Vec<PortStatus>,
    mariadb_port: u16,
    on_refresh: EventHandler<()>,
    on_kill_pid: EventHandler<u32>,
    on_shift_mariadb: EventHandler<()>,
) -> Element {
    let conflicts = ports.iter().filter(|p| p.conflict).count();

    rsx! {
        main { class: "velox-main",
            div { class: "page-title-row",
                div {
                    h1 { class: "page-title", "Netstat & Port Doctor" }
                    p { class: "muted-text text-sm",
                        "Deteksi siapa yang memakai port 80 / 3306 supaya tidak gagal start seperti di XAMPP—tinggal klik Kill atau Ganti Port."
                    }
                }
                div { class: "right-button-pair",
                    button {
                        r#type: "button",
                        class: "btn-outline-pill",
                        onclick: move |_| on_shift_mariadb.call(()),
                        "Auto-Shift MariaDB (:{mariadb_port})"
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary-pill",
                        onclick: move |_| on_refresh.call(()),
                        "Rescan Ports"
                    }
                }
            }

            section { class: "bento-card mt-5",
                div { class: "section-header-inline",
                    div { class: "service-title-line",
                        h2 { class: "card-title", "Watched Local Development Ports" }
                        if conflicts == 0 {
                            span { class: "badge-green", "0 Conflicts" }
                        } else {
                            span { class: "badge-red tabular-nums", "{conflicts} Conflicts" }
                        }
                    }
                }

                div { class: "table-wrap",
                    table { class: "velox-table",
                        thead {
                            tr {
                                th { "Port" }
                                th { "Role" }
                                th { "Status" }
                                th { "Owning Process" }
                                th { "PID" }
                                th { "Action" }
                            }
                        }
                        tbody {
                            for item in ports {
                                tr { key: "{item.port}",
                                    td { class: "font-semibold tabular-nums", ":{item.port}" }
                                    td { "{item.label}" }
                                    td {
                                        if item.conflict {
                                            span { class: "badge-red", "External Conflict" }
                                        } else if item.owner.is_some() {
                                            span { class: "badge-green", "Managed by Velox" }
                                        } else {
                                            span { class: "badge-neutral", "Free" }
                                        }
                                    }
                                    td {
                                        if let Some(ref owner) = item.owner {
                                            span { class: "font-medium", "{owner.process_name}" }
                                        } else {
                                            span { class: "muted-text", "—" }
                                        }
                                    }
                                    td { class: "tabular-nums",
                                        if let Some(ref owner) = item.owner {
                                            "{owner.pid}"
                                        } else {
                                            "—"
                                        }
                                    }
                                    td {
                                        if let Some(ref owner) = item.owner {
                                            div { class: "row-actions",
                                                if item.conflict && owner.pid > 4 {
                                                    {
                                                        let pid = owner.pid;
                                                        rsx! {
                                                            button {
                                                                r#type: "button",
                                                                class: "btn-danger-pill btn-sm",
                                                                onclick: move |_| on_kill_pid.call(pid),
                                                                "Kill PID {pid}"
                                                            }
                                                        }
                                                    }
                                                }
                                                if item.port == mariadb_port && item.conflict {
                                                    button {
                                                        r#type: "button",
                                                        class: "btn-outline-pill btn-sm",
                                                        onclick: move |_| on_shift_mariadb.call(()),
                                                        "Shift Port"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
