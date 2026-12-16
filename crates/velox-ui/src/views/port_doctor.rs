use dioxus::prelude::*;
use velox_engine::port_doctor::PortStatus;

#[component]
pub fn PortDoctorView(
    ports: Vec<PortStatus>,
    http_port: u16,
    mariadb_port: u16,
    on_refresh: EventHandler<()>,
    on_kill_pid: EventHandler<u32>,
    on_shift_http: EventHandler<()>,
    on_shift_mariadb: EventHandler<()>,
    on_set_http_port: EventHandler<u16>,
    on_set_mariadb_port: EventHandler<u16>,
    on_reset_ports: EventHandler<()>,
) -> Element {
    let conflicts = ports.iter().filter(|p| p.conflict).count();
    let mut http_input = use_signal(|| http_port.to_string());
    let mut db_input = use_signal(|| mariadb_port.to_string());
    let mut prev_http = use_signal(|| http_port);
    let mut prev_db = use_signal(|| mariadb_port);
    let mut port_err = use_signal(|| None::<String>);

    if *prev_http.peek() != http_port {
        prev_http.set(http_port);
        http_input.set(http_port.to_string());
    }
    if *prev_db.peek() != mariadb_port {
        prev_db.set(mariadb_port);
        db_input.set(mariadb_port.to_string());
    }

    rsx! {
        main { class: "velox-main",
            div { class: "page-title-row",
                div {
                    h1 { class: "page-title", "Netstat & Port Doctor" }
                    p { class: "muted-text text-sm",
                        "Deteksi konflik port, pindah port manual (Switch Port), atau reset balik ke default 80 & 3306."
                    }
                }
                div { class: "right-button-pair",
                    button {
                        r#type: "button",
                        class: "btn-outline-pill",
                        onclick: move |_| on_shift_http.call(()),
                        "Auto-Shift Web (:{http_port})"
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill",
                        onclick: move |_| on_shift_mariadb.call(()),
                        "Auto-Shift MySQL (:{mariadb_port})"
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
                div { class: "card-head",
                    div {
                        h2 { class: "card-title", "Switch & Reset Port" }
                        p { class: "muted-text text-xs",
                            "Ubah port Web Server atau MySQL ke angka yang diinginkan (php.ini otomatis ikut sinkron)."
                        }
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| {
                            port_err.set(None);
                            on_reset_ports.call(());
                        },
                        "Reset ke Default (80 & 3306)"
                    }
                }

                if let Some(ref err) = *port_err.read() {
                    div { class: "notice-banner mt-3", "{err}" }
                }

                div { class: "two-col-grid mt-3",
                    div { class: "service-row-card",
                        div { class: "form-field", style: "width: 100%;",
                            label { class: "form-label", "Web Server (HTTP) — aktif :{http_port}" }
                            div { class: "row-actions",
                                input {
                                    class: "velox-input tabular-nums",
                                    style: "max-width: 110px;",
                                    value: "{http_input}",
                                    oninput: move |e| http_input.set(e.value()),
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-primary-pill btn-sm",
                                    onclick: move |_| {
                                        match http_input.read().trim().parse::<u16>() {
                                            Ok(p) if p > 0 => {
                                                port_err.set(None);
                                                on_set_http_port.call(p);
                                            }
                                            _ => port_err.set(Some("Port HTTP harus angka 1–65535.".into())),
                                        }
                                    },
                                    "Terapkan"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| {
                                        port_err.set(None);
                                        on_set_http_port.call(80);
                                    },
                                    ":80"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| {
                                        port_err.set(None);
                                        on_set_http_port.call(8080);
                                    },
                                    ":8080"
                                }
                            }
                        }
                    }

                    div { class: "service-row-card",
                        div { class: "form-field", style: "width: 100%;",
                            label { class: "form-label", "MySQL / MariaDB — aktif :{mariadb_port}" }
                            div { class: "row-actions",
                                input {
                                    class: "velox-input tabular-nums",
                                    style: "max-width: 110px;",
                                    value: "{db_input}",
                                    oninput: move |e| db_input.set(e.value()),
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-primary-pill btn-sm",
                                    onclick: move |_| {
                                        match db_input.read().trim().parse::<u16>() {
                                            Ok(p) if p > 0 => {
                                                port_err.set(None);
                                                on_set_mariadb_port.call(p);
                                            }
                                            _ => port_err.set(Some("Port MySQL harus angka 1–65535.".into())),
                                        }
                                    },
                                    "Terapkan"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| {
                                        port_err.set(None);
                                        on_set_mariadb_port.call(3306);
                                    },
                                    ":3306"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| {
                                        port_err.set(None);
                                        on_set_mariadb_port.call(3307);
                                    },
                                    ":3307"
                                }
                            }
                        }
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
                                            if owner.pid > 0 {
                                                "{owner.pid}"
                                            } else {
                                                "—"
                                            }
                                        } else {
                                            "—"
                                        }
                                    }
                                    td {
                                        div { class: "row-actions",
                                            if let Some(ref owner) = item.owner {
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
                                            }
                                            if item.conflict && item.port == http_port {
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| on_shift_http.call(()),
                                                    "Shift Port"
                                                }
                                            }
                                            if item.conflict && item.port == mariadb_port {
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
