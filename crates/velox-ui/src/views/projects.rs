use std::collections::HashMap;

use dioxus::prelude::*;
use velox_engine::{
    log_hub::{format_local_hms, LogEntry, ServiceId},
    project_creator::{CreateProjectRequest, ProjectTemplate},
    projects::{ProjectRecord, ProjectRunState, ProjectStack},
    tunnel::TunnelInfo,
};

use crate::icons::{
    IconExternalLink, IconFolder, IconGlobe, IconPlay, IconRefresh, IconSliders, IconStop,
    IconTerminal,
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
    active_tunnels: HashMap<String, TunnelInfo>,
    recent_logs: Vec<LogEntry>,
    terminal_running: bool,
    www_dir_display: String,
    hosts_synced: bool,
    on_add_project: EventHandler<AddProjectPayload>,
    on_create_project: EventHandler<CreateProjectRequest>,
    on_run_command: EventHandler<(String, String)>,
    on_stop_command: EventHandler<()>,
    on_set_dev_command: EventHandler<(String, String)>,
    on_start_tunnel: EventHandler<String>,
    on_stop_tunnel: EventHandler<String>,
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
    let mut create_open = use_signal(|| false);
    let mut new_proj_name = use_signal(String::new);
    let mut new_proj_tpl = use_signal(|| ProjectTemplate::PlainPhp);
    let mut new_proj_create_db = use_signal(|| true);
    let mut path_input = use_signal(|| www_dir_display.clone());
    let mut domain_input = use_signal(String::new);
    let mut db_input = use_signal(String::new);
    let mut sync_env_checked = use_signal(|| true);
    let mut term_cwd = use_signal(|| www_dir_display.clone());
    let mut term_cmd = use_signal(String::new);

    let all_projects_for_cwd: Vec<(String, String)> = projects
        .iter()
        .map(|(p, _)| (p.name.clone(), p.root_path.display().to_string()))
        .collect();
    let term_logs: Vec<LogEntry> = recent_logs
        .into_iter()
        .filter(|l| matches!(l.source, ServiceId::Project(_) | ServiceId::Velox))
        .collect();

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
                        class: "btn-outline-pill",
                        onclick: move |_| add_open.set(true),
                        span { "Daftar Folder" }
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary-pill",
                        onclick: move |_| {
                            let next = !*create_open.read();
                            create_open.set(next);
                        },
                        span { "+ Create New Project" }
                    }
                }
            }

            // 1-Click Project Generator Card (Inline Full-Width — Laravel / Next.js / React Vite / PHP)
            if *create_open.read() {
                section { class: "bento-card mt-4",
                    div { class: "card-head",
                        h2 { class: "card-title", "Create New Project (1-Click Generator)" }
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| create_open.set(false),
                            "Tutup"
                        }
                    }

                    div { class: "snippet-strip mt-3",
                        for tpl in [
                            ProjectTemplate::PlainPhp,
                            ProjectTemplate::Laravel,
                            ProjectTemplate::NextJs,
                            ProjectTemplate::ReactVite,
                        ] {
                            button {
                                key: "{tpl.label()}",
                                r#type: "button",
                                class: if *new_proj_tpl.read() == tpl { "btn-primary-pill btn-sm" } else { "btn-outline-pill btn-sm" },
                                onclick: move |_| new_proj_tpl.set(tpl),
                                "{tpl.label()}"
                            }
                        }
                    }

                    div { class: "two-col-grid mt-3",
                        div { class: "form-field",
                            label { class: "form-label", "Nama Project (otomatis jadi folder & domain .test)" }
                            input {
                                class: "velox-input",
                                placeholder: "sistem-kampus",
                                value: "{new_proj_name}",
                                oninput: move |e| new_proj_name.set(e.value()),
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "Lokasi Folder" }
                            input {
                                class: "velox-input",
                                value: "{www_dir_display}",
                                disabled: true,
                            }
                        }
                    }

                    label { class: "checkbox-row",
                        input {
                            r#type: "checkbox",
                            checked: *new_proj_create_db.read(),
                            onchange: move |e| new_proj_create_db.set(e.checked()),
                        }
                        span { "Otomatis buat database MySQL & sinkronkan .env / koneksi.php" }
                    }

                    div { class: "row-actions mt-4",
                        button {
                            r#type: "button",
                            class: "btn-primary-pill",
                            disabled: new_proj_name.read().trim().is_empty(),
                            onclick: move |_| {
                                let name = new_proj_name.read().trim().to_string();
                                let template = *new_proj_tpl.read();
                                let create_database = *new_proj_create_db.read();
                                on_create_project.call(CreateProjectRequest {
                                    name,
                                    template,
                                    create_database,
                                    db_name: None,
                                });
                                new_proj_name.set(String::new());
                                create_open.set(false);
                            },
                            "Generate Project"
                        }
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
                            {
                                let proj_key = proj.id.clone();
                                let tunnel = active_tunnels.get(&proj.id).cloned();
                                rsx! {
                                    ProjectCard {
                                        key: "{proj_key}",
                                        project: proj,
                                        state,
                                        tunnel,
                                        on_open_url,
                                        on_open_api,
                                        on_run_command,
                                        on_set_dev_command,
                                        on_start_tunnel,
                                        on_stop_tunnel,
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
                            {
                                let proj_key = proj.id.clone();
                                let tunnel = active_tunnels.get(&proj.id).cloned();
                                rsx! {
                                    ProjectCard {
                                        key: "{proj_key}",
                                        project: proj,
                                        state,
                                        tunnel,
                                        on_open_url,
                                        on_open_api,
                                        on_run_command,
                                        on_set_dev_command,
                                        on_start_tunnel,
                                        on_stop_tunnel,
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
                            {
                                let proj_key = proj.id.clone();
                                let tunnel = active_tunnels.get(&proj.id).cloned();
                                rsx! {
                                    ProjectCard {
                                        key: "{proj_key}",
                                        project: proj,
                                        state,
                                        tunnel,
                                        on_open_url,
                                        on_open_api,
                                        on_run_command,
                                        on_set_dev_command,
                                        on_start_tunnel,
                                        on_stop_tunnel,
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
                }
            }

            // Live Project Terminal (tanpa bungkus bento-card, langsung rapi di bawah Kanban)
            section { class: "project-term-section mt-5",
                div { class: "section-header-inline",
                    div { class: "service-title-line",
                        IconTerminal { size: 15 }
                        span { class: "font-semibold text-sm", "Project Live Terminal" }
                        if terminal_running {
                            span { class: "badge-green",
                                span { class: "status-dot status-dot-green", style: "margin-right:6px;" }
                                "Running"
                            }
                        } else {
                            span { class: "port-chip", "Ready" }
                        }
                    }

                    div { class: "row-actions",
                        select {
                            class: "velox-select erd-fk-select",
                            aria_label: "Folder kerja terminal",
                            value: "{term_cwd}",
                            onchange: move |e| term_cwd.set(e.value()),
                            option { value: "{www_dir_display}", "www ({www_dir_display})" }
                            for (pname, ppath) in all_projects_for_cwd.iter() {
                                option { key: "cwd-{pname}", value: "{ppath}", "{pname}" }
                            }
                        }
                        if terminal_running {
                            button {
                                r#type: "button",
                                class: "btn-danger-pill btn-sm",
                                onclick: move |_| on_stop_command.call(()),
                                IconStop { size: 11 }
                                span { "Stop" }
                            }
                        }
                    }
                }

                div { class: "snippet-strip mt-3",
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| term_cmd.set("composer create-project laravel/laravel my-laravel --no-interaction".into()),
                        "Laravel"
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| term_cmd.set("npx --yes create-next-app@latest my-next --ts --tailwind --app --use-npm --yes".into()),
                        "Next.js"
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| term_cmd.set("npx --yes create-vite@latest my-react --template react".into()),
                        "React + Vite"
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| term_cmd.set("php artisan serve --host=127.0.0.1 --port=8000".into()),
                        "php artisan serve"
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| term_cmd.set("npm run dev".into()),
                        "npm run dev"
                    }
                }

                div { class: "console-stream project-term-stream mt-3",
                    if term_logs.is_empty() {
                        div { class: "muted-text text-xs",
                            "Output instalasi Laravel / Next.js / React, php artisan serve, npm run dev, atau perintah manual akan tampil live di sini."
                        }
                    } else {
                        for (idx, line) in term_logs.iter().enumerate() {
                            {
                                let ts = format_local_hms(line.timestamp_ms);
                                let tag = match &line.source {
                                    ServiceId::Project(name) => name.as_str(),
                                    ServiceId::Velox => "Velox",
                                    ServiceId::Proxy => "Web",
                                    ServiceId::MariaDb => "MySQL",
                                    ServiceId::PhpFastCgi => "PHP",
                                };
                                rsx! {
                                    div { key: "ptlog-{idx}", class: "console-line",
                                        span { class: "console-ts", "{ts}" }
                                        span { class: if line.is_stderr { "console-tag-err" } else { "console-tag" },
                                            "[{tag}]"
                                        }
                                        span { class: if line.is_stderr { "console-msg-err" } else { "console-msg" },
                                            "{line.line}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "project-term-input-row mt-3",
                    span { class: "project-term-prompt", "$" }
                    input {
                        class: "velox-input",
                        r#type: "text",
                        value: "{term_cmd}",
                        placeholder: "Ketik perintah manual (misal: composer install, npm install, php artisan serve, npm run dev)...",
                        oninput: move |e| term_cmd.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter {
                                let cmd = term_cmd.read().trim().to_string();
                                if !cmd.is_empty() {
                                    let cwd = term_cwd.read().clone();
                                    on_run_command.call((cwd, cmd));
                                    term_cmd.set(String::new());
                                }
                            }
                        },
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary-pill btn-sm",
                        onclick: move |_| {
                            let cmd = term_cmd.read().trim().to_string();
                            if !cmd.is_empty() {
                                let cwd = term_cwd.read().clone();
                                on_run_command.call((cwd, cmd));
                                term_cmd.set(String::new());
                            }
                        },
                        IconPlay { size: 11 }
                        span { "Run" }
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
    tunnel: Option<TunnelInfo>,
    on_open_url: EventHandler<String>,
    on_open_api: EventHandler<String>,
    on_run_command: EventHandler<(String, String)>,
    on_set_dev_command: EventHandler<(String, String)>,
    on_start_tunnel: EventHandler<String>,
    on_stop_tunnel: EventHandler<String>,
    on_sync_env: EventHandler<String>,
    on_wake_project: EventHandler<String>,
    on_sleep_project: EventHandler<String>,
    on_stop_project: EventHandler<String>,
    on_remove_project: EventHandler<String>,
) -> Element {
    let default_cmd = match project.stack {
        ProjectStack::Laravel => project
            .dev_command
            .clone()
            .unwrap_or_else(|| "php artisan serve --host=127.0.0.1 --port=8000".into()),
        ProjectStack::NextJs | ProjectStack::ReactVite | ProjectStack::NodeCustom => project
            .dev_command
            .clone()
            .unwrap_or_else(|| "npm run dev".into()),
        ProjectStack::PlainPhp => project
            .dev_command
            .clone()
            .unwrap_or_else(|| "php -S 127.0.0.1:8000".into()),
    };
    let mut cmd_edit_open = use_signal(|| false);
    let mut cmd_draft = use_signal(|| default_cmd.clone());

    let url = match project.stack {
        ProjectStack::Laravel => "http://127.0.0.1:8000".to_string(),
        ProjectStack::NextJs => "http://localhost:3000".to_string(),
        ProjectStack::ReactVite => "http://localhost:5173".to_string(),
        ProjectStack::NodeCustom => {
            let p = project.internal_port.unwrap_or(3000);
            format!("http://localhost:{p}")
        }
        ProjectStack::PlainPhp => format!("https://{}", project.domain),
    };
    let url_display = url.clone();
    let url_open = url.clone();
    let root_for_play = project.root_path.display().to_string();
    let root_for_custom = project.root_path.display().to_string();
    let play_cmd_run = default_cmd.clone();
    let id_for_cmd = project.id.clone();
    let id_api = project.id.clone();
    let id_tunnel_start = project.id.clone();
    let id_tunnel_stop = project.id.clone();
    let id_env = project.id.clone();
    let id_wake = project.id.clone();
    let id_sleep = project.id.clone();
    let id_stop = project.id.clone();
    let id_rm = project.id.clone();

    let is_running = matches!(state, ProjectRunState::Running { .. });
    let is_waking = matches!(state, ProjectRunState::Waking);

    let port_label = match project.stack {
        ProjectStack::Laravel => ":8000".to_string(),
        ProjectStack::NextJs => ":3000".to_string(),
        ProjectStack::ReactVite => ":5173".to_string(),
        ProjectStack::NodeCustom => match project.internal_port {
            Some(p) => format!(":{p}"),
            None => ":3000".to_string(),
        },
        ProjectStack::PlainPhp => "FastCGI".to_string(),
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
                    span { "{url_display}" }
                    IconExternalLink { size: 12 }
                }
                div { class: "muted-text text-xs", style: "display:flex;align-items:center;gap:5px;margin-top:4px;",
                    IconFolder { size: 12 }
                    span { "{project.root_path.display()}" }
                }
                if let Some(ref tun) = tunnel {
                    {
                        let pub_url = tun.public_url.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                class: "badge-green mt-3",
                                style: "border:none;cursor:pointer;max-width:100%;overflow:hidden;text-overflow:ellipsis;",
                                onclick: move |_| on_open_url.call(pub_url.clone()),
                                "Share Live: {tun.public_url}"
                            }
                        }
                    }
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
                if tunnel.is_some() {
                    button {
                        r#type: "button",
                        class: "btn-danger-pill btn-sm",
                        onclick: move |_| on_stop_tunnel.call(id_tunnel_stop.clone()),
                        "Stop Share"
                    }
                } else {
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| on_start_tunnel.call(id_tunnel_start.clone()),
                        IconGlobe { size: 12 }
                        span { "Share URL" }
                    }
                }
                button {
                    r#type: "button",
                    class: "btn-outline-pill btn-sm",
                    onclick: move |_| on_sync_env.call(id_env.clone()),
                    IconSliders { size: 12 }
                    span { ".env Sync" }
                }
                if project.stack == ProjectStack::Laravel {
                    button {
                        r#type: "button",
                        class: "btn-primary-pill btn-sm",
                        title: "{play_cmd_run}",
                        onclick: move |_| on_run_command.call((root_for_play.clone(), play_cmd_run.clone())),
                        IconPlay { size: 11 }
                        span { "artisan serve" }
                    }
                } else if project.stack.is_js_runtime() {
                    button {
                        r#type: "button",
                        class: "btn-primary-pill btn-sm",
                        title: "{play_cmd_run}",
                        onclick: move |_| on_run_command.call((root_for_play.clone(), play_cmd_run.clone())),
                        IconPlay { size: 11 }
                        span { "npm run dev" }
                    }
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
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| on_wake_project.call(id_wake.clone()),
                            "Wake Proxy"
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
                    title: "Atur perintah Play custom",
                    onclick: move |_| {
                        let cur = *cmd_edit_open.read();
                        cmd_edit_open.set(!cur);
                    },
                    IconTerminal { size: 11 }
                    span { "Cmd" }
                }
                button {
                    r#type: "button",
                    class: "btn-outline-pill btn-sm",
                    onclick: move |_| on_remove_project.call(id_rm.clone()),
                    "Hapus"
                }
            }

            if *cmd_edit_open.read() {
                div { class: "project-custom-cmd-box mt-3",
                    input {
                        class: "velox-input",
                        r#type: "text",
                        value: "{cmd_draft}",
                        placeholder: "php artisan serve / npm run dev / yarn dev",
                        oninput: move |e| cmd_draft.set(e.value()),
                    }
                    div { class: "row-actions mt-2",
                        button {
                            r#type: "button",
                            class: "btn-primary-pill btn-sm",
                            onclick: move |_| {
                                let c = cmd_draft.read().trim().to_string();
                                if !c.is_empty() {
                                    on_set_dev_command.call((id_for_cmd.clone(), c.clone()));
                                    on_run_command.call((root_for_custom.clone(), c));
                                    cmd_edit_open.set(false);
                                }
                            },
                            IconPlay { size: 11 }
                            span { "Simpan & Jalankan" }
                        }
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            onclick: move |_| cmd_edit_open.set(false),
                            "Tutup"
                        }
                    }
                }
            }
        }
    }
}
