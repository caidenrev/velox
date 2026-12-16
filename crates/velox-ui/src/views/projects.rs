use dioxus::prelude::*;
use velox_engine::projects::{ProjectRecord, ProjectRunState};

use crate::icons::{
    IconExternalLink, IconFolder, IconGlobe, IconPlay, IconRefresh, IconSliders, IconStop,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackFilter {
    All,
    Js,
    Php,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddProjectPayload {
    pub path: String,
    pub domain: Option<String>,
    pub db_name: Option<String>,
    pub sync_env: bool,
}

#[component]
pub fn ProjectsView(
    projects: Vec<(ProjectRecord, ProjectRunState)>,
    www_dir_display: String,
    hosts_synced: bool,
    on_add_project: EventHandler<AddProjectPayload>,
    on_scan_www: EventHandler<()>,
    on_remove_project: EventHandler<String>,
    on_wake_project: EventHandler<String>,
    on_sleep_project: EventHandler<String>,
    on_stop_project: EventHandler<String>,
    on_sync_env: EventHandler<String>,
    on_open_url: EventHandler<String>,
    on_open_api: EventHandler<String>,
    on_run_net_setup: EventHandler<()>,
) -> Element {
    let mut filter = use_signal(|| StackFilter::All);
    let mut add_open = use_signal(|| false);
    let mut path_input = use_signal(|| www_dir_display.clone());
    let mut domain_input = use_signal(String::new);
    let mut db_input = use_signal(String::new);
    let mut sync_env_checked = use_signal(|| true);

    let all_count = projects.len();
    let filtered: Vec<(ProjectRecord, ProjectRunState)> = projects
        .into_iter()
        .filter(|(p, _)| match *filter.read() {
            StackFilter::All => true,
            StackFilter::Js => p.stack.is_js_runtime(),
            StackFilter::Php => p.stack.is_php_runtime(),
        })
        .collect();

    let mut awake_col = Vec::new();
    let mut sleeping_col = Vec::new();
    let mut stopped_col = Vec::new();

    for pair in filtered {
        match pair.1 {
            ProjectRunState::Running { .. } | ProjectRunState::Waking => awake_col.push(pair),
            ProjectRunState::Sleeping => sleeping_col.push(pair),
            ProjectRunState::Stopped | ProjectRunState::Failed(_) => stopped_col.push(pair),
        }
    }

    rsx! {
        main { class: "velox-main",
            div { class: "page-title-row",
                div {
                    h1 { class: "page-title", "Projects" }
                    p { class: "muted-text text-sm",
                        "Auto-domain *.test + HTTPS lokal untuk Next.js, React/Vite, Laravel, dan PHP dengan Sleep/Wake hemat RAM."
                    }
                }
                div { class: "right-button-pair",
                    if !hosts_synced {
                        button {
                            r#type: "button",
                            class: "btn-outline-pill",
                            onclick: move |_| on_run_net_setup.call(()),
                            IconGlobe { size: 14 }
                            span { "Trust HTTPS & Sync hosts" }
                        }
                    } else if all_count > 0 {
                        span { class: "badge-green", "hosts Synced" }
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill",
                        onclick: move |_| on_scan_www.call(()),
                        IconRefresh { size: 14 }
                        span { "Auto-Scan www" }
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary-pill",
                        onclick: move |_| add_open.set(true),
                        span { "+ Add Project" }
                    }
                }
            }

            div { class: "section-header-inline mt-4",
                div { class: "segmented-group",
                    button {
                        r#type: "button",
                        class: if *filter.read() == StackFilter::All { "seg-btn seg-btn-active" } else { "seg-btn" },
                        onclick: move |_| filter.set(StackFilter::All),
                        "All ({all_count})"
                    }
                    button {
                        r#type: "button",
                        class: if *filter.read() == StackFilter::Js { "seg-btn seg-btn-active" } else { "seg-btn" },
                        onclick: move |_| filter.set(StackFilter::Js),
                        "Next.js / React"
                    }
                    button {
                        r#type: "button",
                        class: if *filter.read() == StackFilter::Php { "seg-btn seg-btn-active" } else { "seg-btn" },
                        onclick: move |_| filter.set(StackFilter::Php),
                        "PHP / Laravel"
                    }
                }
                span { class: "muted-text text-xs tabular-nums",
                    "Port internal JS otomatis: 4100–4999"
                }
            }

            // 3-Column Monochrome Bento Kanban Board
            section { class: "kanban-grid-3",
                // Column 1: Running / Awake
                div { class: "kanban-column",
                    div { class: "kanban-col-head",
                        span { class: "kanban-col-title",
                            span { class: "status-dot status-dot-green" }
                            span { "Running / Awake" }
                        }
                        span { class: "port-chip tabular-nums", "{awake_col.len()}" }
                    }
                    if awake_col.is_empty() {
                        div { class: "muted-text text-xs", style: "padding: 8px 4px;",
                            "Belum ada project aktif."
                        }
                    } else {
                        for (proj, state) in awake_col {
                            ProjectCard {
                                key: "{proj.id}",
                                project: proj,
                                state,
                                on_open_url,
                                on_open_api,
                                on_sync_env,
                                on_wake_project,
                                on_sleep_project,
                                on_stop_project,
                                on_remove_project,
                            }
                        }
                    }
                }

                // Column 2: Sleeping (On-Demand)
                div { class: "kanban-column",
                    div { class: "kanban-col-head",
                        span { class: "kanban-col-title",
                            span { class: "status-dot status-dot-muted" }
                            span { "Sleeping (On-Demand)" }
                        }
                        span { class: "port-chip tabular-nums", "{sleeping_col.len()}" }
                    }
                    if sleeping_col.is_empty() {
                        div { class: "muted-text text-xs", style: "padding: 8px 4px;",
                            "Project Next.js / Vite yang tidur akan bangun otomatis saat domain dibuka di browser."
                        }
                    } else {
                        for (proj, state) in sleeping_col {
                            ProjectCard {
                                key: "{proj.id}",
                                project: proj,
                                state,
                                on_open_url,
                                on_open_api,
                                on_sync_env,
                                on_wake_project,
                                on_sleep_project,
                                on_stop_project,
                                on_remove_project,
                            }
                        }
                    }
                }

                // Column 3: Stopped
                div { class: "kanban-column",
                    div { class: "kanban-col-head",
                        span { class: "kanban-col-title",
                            span { class: "status-dot status-dot-muted" }
                            span { "Stopped" }
                        }
                        span { class: "port-chip tabular-nums", "{stopped_col.len()}" }
                    }
                    if stopped_col.is_empty() {
                        div { class: "muted-text text-xs", style: "padding: 8px 4px;",
                            "Klik Auto-Scan www atau + Add Project untuk mendaftarkan domain .test pertamamu."
                        }
                    } else {
                        for (proj, state) in stopped_col {
                            ProjectCard {
                                key: "{proj.id}",
                                project: proj,
                                state,
                                on_open_url,
                                on_open_api,
                                on_sync_env,
                                on_wake_project,
                                on_sleep_project,
                                on_stop_project,
                                on_remove_project,
                            }
                        }
                    }
                }
            }

            if *add_open.read() {
                div { class: "drawer-backdrop",
                    div { class: "modal-card bento-card",
                        div { class: "modal-header-nowrap",
                            div {
                                h2 { class: "card-title", "Tambah Project (.test)" }
                                p { class: "muted-text text-xs",
                                    "Deteksi otomatis Laravel, PHP, Next.js, atau Vite dan siapkan domain lokal HTTPS."
                                }
                            }
                            button {
                                r#type: "button",
                                class: "btn-outline-pill btn-sm",
                                onclick: move |_| add_open.set(false),
                                "Tutup"
                            }
                        }

                        div { class: "form-field",
                            label { class: "form-label", "Path Folder Project" }
                            input {
                                class: "velox-input",
                                r#type: "text",
                                value: "{path_input}",
                                placeholder: "C:\\velox\\www\\nama-project",
                                oninput: move |e| path_input.set(e.value()),
                            }
                        }

                        div { class: "form-field",
                            label { class: "form-label", "Domain Lokal (opsional, otomatis .test)" }
                            input {
                                class: "velox-input",
                                r#type: "text",
                                value: "{domain_input}",
                                placeholder: "kampus.test",
                                oninput: move |e| domain_input.set(e.value()),
                            }
                        }

                        div { class: "form-field",
                            label { class: "form-label", "Nama Database MySQL (opsional untuk .env Sync)" }
                            input {
                                class: "velox-input",
                                r#type: "text",
                                value: "{db_input}",
                                placeholder: "db_kampus",
                                oninput: move |e| db_input.set(e.value()),
                            }
                        }

                        label { class: "checkbox-row",
                            input {
                                r#type: "checkbox",
                                checked: *sync_env_checked.read(),
                                onchange: move |e| sync_env_checked.set(e.checked()),
                            }
                            span { "Otomatis sinkronkan file .env (APP_URL, DB_PORT, DB_DATABASE)" }
                        }

                        div { class: "row-actions mt-4",
                            button {
                                r#type: "button",
                                class: "btn-primary-pill",
                                onclick: move |_| {
                                    let p = path_input.read().trim().to_string();
                                    if !p.is_empty() {
                                        let dom = domain_input.read().trim().to_string();
                                        let db = db_input.read().trim().to_string();
                                        on_add_project.call(AddProjectPayload {
                                            path: p,
                                            domain: if dom.is_empty() { None } else { Some(dom) },
                                            db_name: if db.is_empty() { None } else { Some(db) },
                                            sync_env: *sync_env_checked.read(),
                                        });
                                        domain_input.set(String::new());
                                        db_input.set(String::new());
                                        add_open.set(false);
                                    }
                                },
                                "Simpan Project"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ProjectCard(
    project: ProjectRecord,
    state: ProjectRunState,
    on_open_url: EventHandler<String>,
    on_open_api: EventHandler<String>,
    on_sync_env: EventHandler<String>,
    on_wake_project: EventHandler<String>,
    on_sleep_project: EventHandler<String>,
    on_stop_project: EventHandler<String>,
    on_remove_project: EventHandler<String>,
) -> Element {
    let url = format!("https://{}", project.domain);
    let url_open = url.clone();
    let id_api = project.id.clone();
    let id_env = project.id.clone();
    let id_wake = project.id.clone();
    let id_sleep = project.id.clone();
    let id_stop = project.id.clone();
    let id_rm = project.id.clone();

    let is_running = matches!(state, ProjectRunState::Running { .. });
    let is_waking = matches!(state, ProjectRunState::Waking);

    let port_label = match project.internal_port {
        Some(p) => format!(":{p}"),
        None => "FastCGI".to_string(),
    };

    rsx! {
        article { class: "project-card",
            div { class: "project-card-top",
                span { class: "badge-neutral", "{project.stack.display_label()}" }
                span { class: "port-chip tabular-nums", "{port_label}" }
            }

            div {
                div { class: "font-semibold", "{project.name}" }
                button {
                    r#type: "button",
                    class: "project-domain-link mt-3",
                    style: "margin-top: 4px;",
                    onclick: move |_| on_open_url.call(url.clone()),
                    IconGlobe { size: 13 }
                    span { "https://{project.domain}" }
                    IconExternalLink { size: 12 }
                }
                div { class: "muted-text text-xs", style: "display:flex;align-items:center;gap:5px;margin-top:4px;",
                    IconFolder { size: 12 }
                    span { "{project.root_path.display()}" }
                }
                if let ProjectRunState::Failed(ref err) = state {
                    div { class: "badge-red mt-3", "{err}" }
                }
            }

            div { class: "project-card-actions",
                button {
                    r#type: "button",
                    class: "btn-outline-pill btn-sm",
                    onclick: move |_| on_open_url.call(url_open.clone()),
                    "Open"
                }
                button {
                    r#type: "button",
                    class: "btn-outline-pill btn-sm",
                    onclick: move |_| on_open_api.call(id_api.clone()),
                    "API"
                }
                button {
                    r#type: "button",
                    class: "btn-outline-pill btn-sm",
                    onclick: move |_| on_sync_env.call(id_env.clone()),
                    IconSliders { size: 12 }
                    span { ".env Sync" }
                }
                if project.stack.is_js_runtime() {
                    if is_running || is_waking {
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| on_sleep_project.call(id_sleep.clone()),
                            "Sleep"
                        }
                        button {
                            r#type: "button",
                            class: "btn-danger-pill btn-sm",
                            onclick: move |_| on_stop_project.call(id_stop.clone()),
                            IconStop { size: 11 }
                            span { "Stop" }
                        }
                    } else {
                        button {
                            r#type: "button",
                            class: "btn-primary-pill btn-sm",
                            onclick: move |_| on_wake_project.call(id_wake.clone()),
                            IconPlay { size: 11 }
                            span { "Wake" }
                        }
                    }
                } else if !is_running {
                    button {
                        r#type: "button",
                        class: "btn-primary-pill btn-sm",
                        onclick: move |_| on_wake_project.call(id_wake.clone()),
                        IconPlay { size: 11 }
                        span { "Start Web" }
                    }
                }
                button {
                    r#type: "button",
                    class: "btn-outline-pill btn-sm",
                    onclick: move |_| on_remove_project.call(id_rm.clone()),
                    "Hapus"
                }
            }
        }
    }
}
