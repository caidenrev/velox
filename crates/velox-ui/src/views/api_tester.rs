use dioxus::prelude::*;
use velox_engine::{
    analytics::format_bytes,
    api_tester::{ApiAuth, ApiRequestSpec, ApiResponseSnapshot, HistoryEntry, KeyValueRow, SavedCollection},
    ipc::{IpcClient, IpcRequest, IpcResponse},
    projects::ProjectRecord,
    route_scanner::{DiscoveredRoute, HttpMethod},
};

use crate::icons::{IconClose, IconPlay, IconRefresh, IconSliders};
use crate::json_highlight::{
    format_json_with_line_error, tokenize_json_for_highlight, JsonTokenKind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarTab {
    Routes,
    Collections,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorTab {
    Params,
    Headers,
    Auth,
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResponseTab {
    Body,
    Headers,
}

fn method_badge_class(m: HttpMethod) -> &'static str {
    match m {
        HttpMethod::Get | HttpMethod::Head | HttpMethod::Options => "method-pill method-get",
        HttpMethod::Post => "method-pill method-post",
        HttpMethod::Put | HttpMethod::Patch => "method-pill method-put",
        HttpMethod::Delete => "method-pill method-delete",
    }
}

#[component]
pub fn ApiTesterView(
    client: IpcClient,
    projects: Vec<ProjectRecord>,
    initial_project_id: Option<String>,
) -> Element {
    let default_proj_id = initial_project_id
        .clone()
        .or_else(|| projects.first().map(|p| p.id.clone()))
        .unwrap_or_default();

    let mut selected_project_id = use_signal(move || default_proj_id);
    let mut sidebar_tab = use_signal(|| SidebarTab::Routes);
    let mut editor_tab = use_signal(|| EditorTab::Body);
    let mut response_tab = use_signal(|| ResponseTab::Body);

    let mut routes = use_signal(Vec::<DiscoveredRoute>::new);
    let mut collections = use_signal(Vec::<SavedCollection>::new);
    let mut history = use_signal(Vec::<HistoryEntry>::new);

    let mut method = use_signal(|| HttpMethod::Get);
    let mut url = use_signal(|| "http://localhost".to_string());
    let mut params = use_signal(|| vec![KeyValueRow {
        key: String::new(),
        value: String::new(),
        enabled: true,
    }]);
    let mut headers = use_signal(|| vec![KeyValueRow {
        key: "Accept".into(),
        value: "application/json".into(),
        enabled: true,
    }]);
    let mut auth_mode = use_signal(|| "none".to_string());
    let mut bearer_token = use_signal(String::new);
    let mut basic_user = use_signal(String::new);
    let mut basic_pass = use_signal(String::new);
    let mut body_json = use_signal(String::new);
    let mut json_error = use_signal(|| None::<String>);
    let mut api_notice = use_signal(|| None::<String>);
    let mut is_sending = use_signal(|| false);
    let mut is_scanning = use_signal(|| false);
    let mut last_response = use_signal(|| None::<ApiResponseSnapshot>);

    const MAX_HIGHLIGHT_BYTES: usize = 200 * 1024;
    let highlighted_spans = use_memo(move || {
        let guard = last_response.read();
        let Some(ref resp) = *guard else {
            return None;
        };
        if !resp.is_json || resp.body_pretty.len() > MAX_HIGHLIGHT_BYTES {
            return None;
        }
        Some(tokenize_json_for_highlight(&resp.body_pretty))
    });

    let load_request_into_editor = move |req: ApiRequestSpec| {
        method.set(req.method);
        url.set(req.url);
        params.set(if req.query_params.is_empty() {
            vec![KeyValueRow {
                key: String::new(),
                value: String::new(),
                enabled: true,
            }]
        } else {
            req.query_params
        });
        headers.set(if req.headers.is_empty() {
            vec![KeyValueRow {
                key: "Accept".into(),
                value: "application/json".into(),
                enabled: true,
            }]
        } else {
            req.headers
        });
        match req.auth {
            ApiAuth::None => auth_mode.set("none".into()),
            ApiAuth::Bearer { token } => {
                auth_mode.set("bearer".into());
                bearer_token.set(token);
            }
            ApiAuth::Basic { username, password } => {
                auth_mode.set("basic".into());
                basic_user.set(username);
                basic_pass.set(password);
            }
        }
        body_json.set(req.body_json);
        json_error.set(None);
    };

    // Load collections & history on first mount
    {
        let c = client.clone();
        use_future(move || {
            let c = c.clone();
            async move {
                if let Ok(IpcResponse::ApiCollections(cols)) =
                    c.call(IpcRequest::ListApiCollections).await
                {
                    collections.set(cols);
                }
                if let Ok(IpcResponse::ApiHistory(hist)) = c.call(IpcRequest::ListApiHistory).await
                {
                    history.set(hist);
                }
            }
        });
    }

    let build_current_spec = move || {
        let auth = match auth_mode.read().as_str() {
            "bearer" => ApiAuth::Bearer {
                token: bearer_token.read().clone(),
            },
            "basic" => ApiAuth::Basic {
                username: basic_user.read().clone(),
                password: basic_pass.read().clone(),
            },
            _ => ApiAuth::None,
        };
        ApiRequestSpec {
            id: String::new(),
            name: format!("{} {}", method.read().as_str(), url.read()),
            method: *method.read(),
            url: url.read().clone(),
            query_params: params.read().clone(),
            headers: headers.read().clone(),
            auth,
            body_json: body_json.read().clone(),
        }
    };

    let client_scan = client.clone();
    let trigger_scan_routes = move |_| {
        let pid = selected_project_id.read().clone();
        if pid.is_empty() {
            api_notice.set(Some("Pilih project dulu di dropdown untuk auto-scan route.".into()));
            return;
        }
        is_scanning.set(true);
        let c = client_scan.clone();
        spawn(async move {
            match c.call(IpcRequest::ScanProjectRoutes(pid)).await {
                Ok(IpcResponse::Routes(found)) => {
                    api_notice.set(Some(format!("{} route berhasil ditemukan.", found.len())));
                    routes.set(found);
                }
                Ok(_) => {}
                Err(e) => api_notice.set(Some(e.to_string())),
            }
            is_scanning.set(false);
        });
    };

    let client_send = client.clone();
    let trigger_send = move |_| {
        if *is_sending.read() {
            return;
        }
        let body_val = body_json.read().clone();
        let explicit_non_json_ct = headers.read().iter().any(|h| {
            h.enabled
                && h.key.trim().eq_ignore_ascii_case("content-type")
                && !h.value.to_ascii_lowercase().contains("json")
        });
        if !explicit_non_json_ct
            && !body_val.trim().is_empty()
            && !matches!(*method.read(), HttpMethod::Get | HttpMethod::Head)
        {
            if let Err((line, col, msg)) = format_json_with_line_error(&body_val) {
                json_error.set(Some(format!("JSON Error di baris {line}, kolom {col}: {msg}")));
                editor_tab.set(EditorTab::Body);
                return;
            }
        }
        json_error.set(None);
        is_sending.set(true);
        let spec = build_current_spec();
        let c = client_send.clone();
        spawn(async move {
            match c.call(IpcRequest::ExecuteApiRequest(spec)).await {
                Ok(IpcResponse::ApiResponse(resp)) => {
                    api_notice.set(None);
                    last_response.set(Some(resp));
                    if let Ok(IpcResponse::ApiHistory(hist)) =
                        c.call(IpcRequest::ListApiHistory).await
                    {
                        history.set(hist);
                    }
                }
                Ok(_) => {}
                Err(e) => api_notice.set(Some(e.to_string())),
            }
            is_sending.set(false);
        });
    };

    let client_save = client.clone();
    let projects_for_save = projects.clone();
    let trigger_save = move |_| {
        let col_name = projects_for_save
            .iter()
            .find(|p| p.id == *selected_project_id.read())
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Default".to_string());
        let spec = build_current_spec();
        let c = client_save.clone();
        spawn(async move {
            match c
                .call(IpcRequest::SaveApiCollectionItem {
                    collection: col_name.clone(),
                    request: spec,
                })
                .await
            {
                Ok(IpcResponse::ApiCollections(cols)) => {
                    collections.set(cols);
                    api_notice.set(Some(format!("Request disimpan ke koleksi \"{col_name}\".")));
                }
                Ok(_) => {}
                Err(e) => api_notice.set(Some(e.to_string())),
            }
        });
    };

    let active_domain = projects
        .iter()
        .find(|p| p.id == *selected_project_id.read())
        .map(|p| p.domain.clone())
        .unwrap_or_else(|| "localhost".to_string());

    let client_del = client.clone();

    rsx! {
        main { class: "velox-main",
            div { class: "page-title-row",
                div {
                    h1 { class: "page-title", "API Tester" }
                    p { class: "muted-text text-sm",
                        "Smart Mini-Postman bawaan (bebas CORS, otomatis percaya HTTPS *.test lokal & auto-scan route Laravel/Next.js)."
                    }
                }
            }

            if let Some(msg) = api_notice.read().clone() {
                div { class: "notice-banner",
                    span { "{msg}" }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| api_notice.set(None),
                        IconClose { size: 12 }
                    }
                }
            }

            section { class: "api-grid-12",
                // Left 4-col: Project Auto-Route Scanner, Collections & History
                aside { class: "bento-card api-sidebar-col",
                    div { class: "api-url-bar",
                        select {
                            class: "velox-select",
                            style: "width: 100%; flex: 1 1 160px;",
                            value: "{selected_project_id}",
                            onchange: move |e| {
                                selected_project_id.set(e.value());
                                routes.set(Vec::new());
                            },
                            if projects.is_empty() {
                                option { value: "", "Belum ada project terdaftar" }
                            } else {
                                for p in projects.iter() {
                                    option { key: "{p.id}", value: "{p.id}", "{p.name} ({p.domain})" }
                                }
                            }
                        }
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            disabled: *is_scanning.read(),
                            onclick: trigger_scan_routes,
                            IconRefresh { size: 13 }
                            span { "Scan Routes" }
                        }
                    }

                    div { class: "segmented-group",
                        button {
                            r#type: "button",
                            class: if *sidebar_tab.read() == SidebarTab::Routes { "seg-btn seg-btn-active" } else { "seg-btn" },
                            onclick: move |_| sidebar_tab.set(SidebarTab::Routes),
                            "Routes ({routes.read().len()})"
                        }
                        button {
                            r#type: "button",
                            class: if *sidebar_tab.read() == SidebarTab::Collections { "seg-btn seg-btn-active" } else { "seg-btn" },
                            onclick: move |_| sidebar_tab.set(SidebarTab::Collections),
                            "Collections"
                        }
                        button {
                            r#type: "button",
                            class: if *sidebar_tab.read() == SidebarTab::History { "seg-btn seg-btn-active" } else { "seg-btn" },
                            onclick: move |_| sidebar_tab.set(SidebarTab::History),
                            "History"
                        }
                    }

                    div { class: "api-route-list",
                        match *sidebar_tab.read() {
                            SidebarTab::Routes => rsx! {
                                if routes.read().is_empty() {
                                    div { class: "muted-text text-xs", style: "padding: 8px 4px;",
                                        "Klik Scan Routes untuk membaca otomatis endpoint Laravel (artisan route:list), Next.js (app/api), atau file PHP."
                                    }
                                } else {
                                    for r in routes.read().iter().cloned() {
                                        {
                                            let full_url = if active_domain == "localhost" {
                                                format!("http://localhost{}", r.path)
                                            } else {
                                                format!("https://{active_domain}{}", r.path)
                                            };
                                            let r_method = r.method;
                                            let badge_cls = method_badge_class(r_method);
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    class: "api-route-item",
                                                    onclick: move |_| {
                                                        method.set(r_method);
                                                        url.set(full_url.clone());
                                                    },
                                                    span { class: "{badge_cls}", "{r_method.as_str()}" }
                                                    span { style: "flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;", "{r.path}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            },
                            SidebarTab::Collections => rsx! {
                                if collections.read().is_empty() {
                                    div { class: "muted-text text-xs", style: "padding: 8px 4px;",
                                        "Belum ada request tersimpan. Klik tombol Save di kanan untuk menyimpan ke koleksi lokal."
                                    }
                                } else {
                                    for col in collections.read().iter().cloned() {
                                        div { key: "{col.name}", style: "margin-bottom: 8px;",
                                            div { class: "text-xs font-semibold muted-text", style: "margin-bottom: 4px;", "{col.name}" }
                                            for req in col.requests {
                                                {
                                                    let req_load = req.clone();
                                                    let col_name = col.name.clone();
                                                    let req_id = req.id.clone();
                                                    let c_del = client_del.clone();
                                                    let badge_cls = method_badge_class(req.method);
                                                    rsx! {
                                                        div { key: "{req.id}", class: "api-route-item", style: "margin-bottom: 4px;",
                                                            button {
                                                                r#type: "button",
                                                                style: "flex:1;display:flex;align-items:center;gap:8px;border:none;background:transparent;color:inherit;cursor:pointer;text-align:left;min-width:0;",
                                                                onclick: move |_| {
                                                                    let mut loader = load_request_into_editor;
                                                                    loader(req_load.clone());
                                                                },
                                                                span { class: "{badge_cls}", "{req.method.as_str()}" }
                                                                span { style: "overflow:hidden;text-overflow:ellipsis;white-space:nowrap;", "{req.url}" }
                                                            }
                                                            button {
                                                                r#type: "button",
                                                                class: "btn-outline-pill btn-sm",
                                                                style: "padding: 2px 6px;",
                                                                onclick: move |_| {
                                                                    let c = c_del.clone();
                                                                    let cn = col_name.clone();
                                                                    let rid = req_id.clone();
                                                                    spawn(async move {
                                                                        if let Ok(IpcResponse::ApiCollections(cols)) = c
                                                                            .call(IpcRequest::DeleteApiCollectionItem {
                                                                                collection: cn,
                                                                                request_id: rid,
                                                                            })
                                                                            .await
                                                                        {
                                                                            collections.set(cols);
                                                                        }
                                                                    });
                                                                },
                                                                IconClose { size: 11 }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            },
                            SidebarTab::History => rsx! {
                                if history.read().is_empty() {
                                    div { class: "muted-text text-xs", style: "padding: 8px 4px;",
                                        "Belum ada riwayat request."
                                    }
                                } else {
                                    for item in history.read().iter().cloned() {
                                        {
                                            let req_load = item.request.clone();
                                            let badge_cls = method_badge_class(item.request.method);
                                            rsx! {
                                                button {
                                                    key: "{item.id}",
                                                    r#type: "button",
                                                    class: "api-route-item",
                                                    onclick: move |_| {
                                                        let mut loader = load_request_into_editor;
                                                        loader(req_load.clone());
                                                    },
                                                    span { class: "{badge_cls}", "{item.request.method.as_str()}" }
                                                    span { style: "flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;", "{item.request.url}" }
                                                    span { class: "port-chip tabular-nums", "{item.status_code}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            },
                        }
                    }
                }

                // Right 8-col: Request Composer & Syntax-Highlighted Response Card
                div { class: "api-main-col",
                    // Top Composer Card
                    article { class: "bento-card",
                        div { class: "api-url-bar",
                            select {
                                class: "velox-select",
                                value: "{method.read().as_str()}",
                                onchange: move |e| {
                                    if let Some(m) = HttpMethod::from_token(&e.value()) {
                                        method.set(m);
                                    }
                                },
                                option { value: "GET", "GET" }
                                option { value: "POST", "POST" }
                                option { value: "PUT", "PUT" }
                                option { value: "PATCH", "PATCH" }
                                option { value: "DELETE", "DELETE" }
                                option { value: "HEAD", "HEAD" }
                                option { value: "OPTIONS", "OPTIONS" }
                            }
                            input {
                                class: "velox-input",
                                r#type: "text",
                                value: "{url}",
                                placeholder: "https://kampus.test/api/users",
                                oninput: move |e| url.set(e.value()),
                            }
                            button {
                                r#type: "button",
                                class: "btn-primary-pill",
                                disabled: *is_sending.read(),
                                onclick: trigger_send,
                                IconPlay { size: 12 }
                                if *is_sending.read() {
                                    span { "Sending..." }
                                } else {
                                    span { "Send" }
                                }
                            }
                            button {
                                r#type: "button",
                                class: "btn-outline-pill",
                                onclick: trigger_save,
                                "Save"
                            }
                        }

                        div { class: "section-header-inline mt-4",
                            div { class: "segmented-group",
                                button {
                                    r#type: "button",
                                    class: if *editor_tab.read() == EditorTab::Params { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| editor_tab.set(EditorTab::Params),
                                    "Params"
                                }
                                button {
                                    r#type: "button",
                                    class: if *editor_tab.read() == EditorTab::Headers { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| editor_tab.set(EditorTab::Headers),
                                    "Headers"
                                }
                                button {
                                    r#type: "button",
                                    class: if *editor_tab.read() == EditorTab::Auth { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| editor_tab.set(EditorTab::Auth),
                                    "Auth"
                                }
                                button {
                                    r#type: "button",
                                    class: if *editor_tab.read() == EditorTab::Body { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| editor_tab.set(EditorTab::Body),
                                    "JSON Body"
                                }
                            }

                            if *editor_tab.read() == EditorTab::Body {
                                button {
                                    r#type: "button",
                                    class: "btn-outline-pill btn-sm",
                                    onclick: move |_| {
                                        let cur = body_json.read().clone();
                                        match format_json_with_line_error(&cur) {
                                            Ok(pretty) => {
                                                body_json.set(pretty);
                                                json_error.set(None);
                                            }
                                            Err((line, col, msg)) => {
                                                json_error.set(Some(format!(
                                                    "JSON tidak valid di baris {line}, kolom {col}: {msg}"
                                                )));
                                            }
                                        }
                                    },
                                    IconSliders { size: 12 }
                                    span { "Format JSON" }
                                }
                            }
                        }

                        match *editor_tab.read() {
                            EditorTab::Params => rsx! {
                                div { class: "mt-3",
                                    for (idx, row) in params.read().iter().cloned().enumerate() {
                                        div { key: "p-{idx}", class: "kv-row",
                                            input {
                                                class: "velox-input",
                                                style: "min-width: 120px;",
                                                placeholder: "Key",
                                                value: "{row.key}",
                                                oninput: move |e| {
                                                    if let Some(item) = params.write().get_mut(idx) {
                                                        item.key = e.value();
                                                    }
                                                },
                                            }
                                            input {
                                                class: "velox-input",
                                                style: "min-width: 140px;",
                                                placeholder: "Value",
                                                value: "{row.value}",
                                                oninput: move |e| {
                                                    if let Some(item) = params.write().get_mut(idx) {
                                                        item.value = e.value();
                                                    }
                                                },
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: move |_| {
                                                    let mut list = params.write();
                                                    if idx < list.len() {
                                                        list.remove(idx);
                                                    }
                                                },
                                                IconClose { size: 11 }
                                            }
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        class: "btn-outline-pill btn-sm mt-3",
                                        onclick: move |_| params.write().push(KeyValueRow {
                                            key: String::new(),
                                            value: String::new(),
                                            enabled: true,
                                        }),
                                        "+ Tambah Param"
                                    }
                                }
                            },
                            EditorTab::Headers => rsx! {
                                div { class: "mt-3",
                                    for (idx, row) in headers.read().iter().cloned().enumerate() {
                                        div { key: "h-{idx}", class: "kv-row",
                                            input {
                                                class: "velox-input",
                                                style: "min-width: 120px;",
                                                placeholder: "Header",
                                                value: "{row.key}",
                                                oninput: move |e| {
                                                    if let Some(item) = headers.write().get_mut(idx) {
                                                        item.key = e.value();
                                                    }
                                                },
                                            }
                                            input {
                                                class: "velox-input",
                                                style: "min-width: 140px;",
                                                placeholder: "Value",
                                                value: "{row.value}",
                                                oninput: move |e| {
                                                    if let Some(item) = headers.write().get_mut(idx) {
                                                        item.value = e.value();
                                                    }
                                                },
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: move |_| {
                                                    let mut list = headers.write();
                                                    if idx < list.len() {
                                                        list.remove(idx);
                                                    }
                                                },
                                                IconClose { size: 11 }
                                            }
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        class: "btn-outline-pill btn-sm mt-3",
                                        onclick: move |_| headers.write().push(KeyValueRow {
                                            key: String::new(),
                                            value: String::new(),
                                            enabled: true,
                                        }),
                                        "+ Tambah Header"
                                    }
                                }
                            },
                            EditorTab::Auth => rsx! {
                                div { class: "mt-3",
                                    select {
                                        class: "velox-select",
                                        value: "{auth_mode}",
                                        onchange: move |e| auth_mode.set(e.value()),
                                        option { value: "none", "No Auth" }
                                        option { value: "bearer", "Bearer Token" }
                                        option { value: "basic", "Basic Auth" }
                                    }
                                    if *auth_mode.read() == "bearer" {
                                        div { class: "form-field",
                                            label { class: "form-label", "Bearer Token" }
                                            input {
                                                class: "velox-input",
                                                r#type: "password",
                                                value: "{bearer_token}",
                                                placeholder: "eyJhbGciOi...",
                                                oninput: move |e| bearer_token.set(e.value()),
                                            }
                                        }
                                    } else if *auth_mode.read() == "basic" {
                                        div { class: "kv-row mt-3",
                                            input {
                                                class: "velox-input",
                                                placeholder: "Username",
                                                value: "{basic_user}",
                                                oninput: move |e| basic_user.set(e.value()),
                                            }
                                            input {
                                                class: "velox-input",
                                                r#type: "password",
                                                placeholder: "Password",
                                                value: "{basic_pass}",
                                                oninput: move |e| basic_pass.set(e.value()),
                                            }
                                        }
                                    }
                                }
                            },
                            EditorTab::Body => rsx! {
                                div { class: "mt-3",
                                    if let Some(err) = json_error.read().clone() {
                                        div { class: "badge-red", style: "margin-bottom: 8px; display: block;", "{err}" }
                                    }
                                    textarea {
                                        class: "velox-textarea",
                                        value: "{body_json}",
                                        placeholder: "{{\n  \"email\": \"mahasiswa@kampus.ac.id\",\n  \"password\": \"secret\"\n}}",
                                        oninput: move |e| body_json.set(e.value()),
                                    }
                                }
                            },
                        }
                    }

                    // Bottom Response Card
                    article { class: "bento-card",
                        div { class: "section-header-inline",
                            div { class: "service-title-line",
                                h2 { class: "card-title", "Response" }
                                if let Some(ref resp) = *last_response.read() {
                                    {
                                        let status_cls = if resp.status_code < 300 {
                                            "badge-green tabular-nums"
                                        } else if resp.status_code < 500 {
                                            "badge-amber tabular-nums"
                                        } else {
                                            "badge-red tabular-nums"
                                        };
                                        rsx! {
                                            span { class: "{status_cls}", "{resp.status_code} {resp.status_text}" }
                                            span { class: "port-chip tabular-nums", "{resp.elapsed_ms} ms" }
                                            span { class: "port-chip tabular-nums", "{format_bytes(resp.size_bytes as u64)}" }
                                            if resp.truncated {
                                                span { class: "badge-amber", "Truncated 2 MB" }
                                            }
                                        }
                                    }
                                }
                            }
                            div { class: "segmented-group",
                                button {
                                    r#type: "button",
                                    class: if *response_tab.read() == ResponseTab::Body { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| response_tab.set(ResponseTab::Body),
                                    "Body"
                                }
                                button {
                                    r#type: "button",
                                    class: if *response_tab.read() == ResponseTab::Headers { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| response_tab.set(ResponseTab::Headers),
                                    "Headers"
                                }
                            }
                        }

                        if let Some(ref resp) = *last_response.read() {
                            match *response_tab.read() {
                                ResponseTab::Body => rsx! {
                                    div { class: "json-viewer",
                                        if let Some(ref spans) = *highlighted_spans.read() {
                                            for (idx, span) in spans.iter().enumerate() {
                                                {
                                                    let cls = match span.kind {
                                                        JsonTokenKind::Key => "jt-key",
                                                        JsonTokenKind::String => "jt-str",
                                                        JsonTokenKind::Number => "jt-num",
                                                        JsonTokenKind::Bool => "jt-bool",
                                                        JsonTokenKind::Null => "jt-null",
                                                        JsonTokenKind::Punctuation => "jt-punct",
                                                        JsonTokenKind::Whitespace => "",
                                                    };
                                                    rsx! {
                                                        span { key: "tok-{idx}", class: "{cls}", "{span.text}" }
                                                    }
                                                }
                                            }
                                        } else {
                                            "{resp.body_pretty}"
                                        }
                                    }
                                },
                                ResponseTab::Headers => rsx! {
                                    div { class: "table-wrap",
                                        table { class: "velox-table",
                                            thead {
                                                tr {
                                                    th { "Header" }
                                                    th { "Value" }
                                                }
                                            }
                                            tbody {
                                                for (idx, (k, v)) in resp.headers.iter().enumerate() {
                                                    tr { key: "{k}-{idx}",
                                                        td { class: "font-semibold", "{k}" }
                                                        td { "{v}" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                },
                            }
                        } else {
                            div { class: "json-viewer muted-text",
                                "Klik Send atau pilih route di sidebar kiri untuk mulai menguji endpoint API lokal."
                            }
                        }
                    }
                }
            }
        }
    }
}
