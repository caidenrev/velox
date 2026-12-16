use std::path::PathBuf;

use dioxus::prelude::*;
use velox_engine::{
    analytics::format_bytes,
    config::ThemeMode,
    db_studio::{
        erd_edge_geometry, CreateColumnDraft, DatabaseEntry, ErdSchema, RawSqlOutcome, TablePage,
        TableSummary,
    },
    ipc::{IpcClient, IpcRequest, IpcResponse},
};

use crate::icons::{
    IconClose, IconDatabase, IconDownload, IconPlay, IconRefresh, IconSliders, IconTerminal,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DbWorkspaceTab {
    TableEditor,
    SqlEditor,
    ErdDiagram,
    Structure,
    CreateDatabase,
    CreateTable,
    ImportExport,
}

#[component]
pub fn DatabaseView(
    client: IpcClient,
    theme: ThemeMode,
    mariadb_running: bool,
    mariadb_port: u16,
    www_dir_display: String,
    on_start_mariadb: EventHandler<()>,
    on_open_mysql_cli: EventHandler<()>,
) -> Element {
    let mut active_tab = use_signal(|| DbWorkspaceTab::TableEditor);
    let mut databases = use_signal(Vec::<DatabaseEntry>::new);
    let mut selected_db = use_signal(|| None::<String>);
    let mut tables = use_signal(Vec::<TableSummary>::new);
    let mut selected_table = use_signal(|| None::<String>);
    let mut table_page = use_signal(|| None::<TablePage>);
    let mut page_num = use_signal(|| 0u32);
    let mut sort_col = use_signal(|| None::<(String, bool)>);

    // SQL Editor state
    let mut sql_text = use_signal(|| "SHOW TABLES;".to_string());
    let mut sql_outcome = use_signal(|| None::<RawSqlOutcome>);
    let mut is_running_sql = use_signal(|| false);

    // Auto-ERD state
    let mut erd_schema = use_signal(|| None::<ErdSchema>);
    let mut erd_zoom = use_signal(|| 100u32);

    // Workspace forms (full-page tabs instead of cramped popups)
    let mut new_db_name = use_signal(String::new);

    let mut new_table_name = use_signal(String::new);
    let mut new_table_cols = use_signal(|| {
        vec![
            CreateColumnDraft {
                name: "id".into(),
                data_type: "BIGINT UNSIGNED".into(),
                nullable: false,
                primary_key: true,
                auto_increment: true,
            },
            CreateColumnDraft {
                name: "nama".into(),
                data_type: "VARCHAR(120)".into(),
                nullable: false,
                primary_key: false,
                auto_increment: false,
            },
        ]
    });

    let mut insert_row_open = use_signal(|| false);
    let mut insert_values = use_signal(Vec::<(String, String)>::new);

    let mut edit_row_open = use_signal(|| false);
    let mut edit_row_pks = use_signal(Vec::<(String, String)>::new);
    let mut edit_row_values = use_signal(Vec::<(String, String)>::new);
    let mut confirm_delete_row = use_signal(|| None::<usize>);

    let mut is_transferring = use_signal(|| false);
    let mut import_path_input = use_signal(|| format!("{www_dir_display}\\backup.sql"));
    let mut export_path_input = use_signal(|| format!("{www_dir_display}\\export.sql"));

    let mut db_notice = use_signal(|| None::<String>);
    let mut is_loading = use_signal(|| false);
    let mut db_req_id = use_signal(|| 0u64);
    let mut tbl_req_id = use_signal(|| 0u64);
    let mut prev_mariadb_running = use_signal(|| false);

    // Auto-load when mounted and whenever MySQL transitions Stopped -> Running
    {
        let c = client.clone();
        use_effect(move || {
            let was_running = *prev_mariadb_running.peek();
            if mariadb_running && !was_running {
                prev_mariadb_running.set(true);
                let c = c.clone();
                let next_id = *db_req_id.peek() + 1;
                db_req_id.set(next_id);
                spawn(async move {
                    if let Ok(IpcResponse::Databases(dbs)) =
                        c.call(IpcRequest::DbListDatabases).await
                    {
                        if *db_req_id.peek() != next_id {
                            return;
                        }
                        let first_user = dbs.iter().find(|d| !d.is_system).map(|d| d.name.clone());
                        databases.set(dbs);
                        if let Some(db) = first_user {
                            selected_db.set(Some(db.clone()));
                            if let Ok(IpcResponse::Tables(tbls)) =
                                c.call(IpcRequest::DbListTables(db.clone())).await
                            {
                                if *db_req_id.peek() != next_id {
                                    return;
                                }
                                let first_tbl = tbls.first().map(|t| t.name.clone());
                                tables.set(tbls);
                                if let Some(t) = first_tbl {
                                    selected_table.set(Some(t.clone()));
                                    if let Ok(IpcResponse::TablePage(tp)) = c
                                        .call(IpcRequest::DbFetchTablePage {
                                            database: db.clone(),
                                            table: t,
                                            page: 0,
                                            page_size: 50,
                                            sort_col: None,
                                        })
                                        .await
                                    {
                                        if *db_req_id.peek() == next_id {
                                            table_page.set(Some(tp));
                                        }
                                    }
                                }
                            }
                            if let Ok(IpcResponse::ErdSchema(erd)) =
                                c.call(IpcRequest::DbGetErdSchema(db)).await
                            {
                                if *db_req_id.peek() == next_id {
                                    erd_schema.set(Some(erd));
                                }
                            }
                        }
                    }
                });
            } else if !mariadb_running && was_running {
                prev_mariadb_running.set(false);
            }
        });
    }

    let c_reload_dbs = client.clone();
    let reload_databases = move || {
        let c = c_reload_dbs.clone();
        is_loading.set(true);
        spawn(async move {
            match c.call(IpcRequest::DbListDatabases).await {
                Ok(IpcResponse::Databases(dbs)) => {
                    db_notice.set(None);
                    databases.set(dbs);
                }
                Ok(_) => {}
                Err(e) => db_notice.set(Some(e.to_string())),
            }
            is_loading.set(false);
        });
    };

    let c_select_db = client.clone();
    let select_database = move |db_name: String| {
        let req_id = *db_req_id.peek() + 1;
        db_req_id.set(req_id);
        selected_db.set(Some(db_name.clone()));
        selected_table.set(None);
        tables.set(Vec::new());
        table_page.set(None);
        erd_schema.set(None);
        confirm_delete_row.set(None);
        page_num.set(0);
        sort_col.set(None);
        let c = c_select_db.clone();
        spawn(async move {
            match c.call(IpcRequest::DbListTables(db_name.clone())).await {
                Ok(IpcResponse::Tables(tbls)) => {
                    if *db_req_id.peek() != req_id {
                        return;
                    }
                    let first_tbl = tbls.first().map(|t| t.name.clone());
                    tables.set(tbls);
                    if let Some(t) = first_tbl {
                        selected_table.set(Some(t.clone()));
                        if let Ok(IpcResponse::TablePage(tp)) = c
                            .call(IpcRequest::DbFetchTablePage {
                                database: db_name.clone(),
                                table: t,
                                page: 0,
                                page_size: 50,
                                sort_col: None,
                            })
                            .await
                        {
                            if *db_req_id.peek() == req_id {
                                table_page.set(Some(tp));
                            }
                        }
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    if *db_req_id.peek() == req_id {
                        db_notice.set(Some(e.to_string()));
                    }
                }
            }
            if let Ok(IpcResponse::ErdSchema(erd)) = c.call(IpcRequest::DbGetErdSchema(db_name)).await
            {
                if *db_req_id.peek() == req_id {
                    erd_schema.set(Some(erd));
                }
            }
        });
    };

    let c_fetch_tbl = client.clone();
    let load_table = move |db: String, tbl: String, p: u32, sort: Option<(String, bool)>| {
        let req_id = *tbl_req_id.peek() + 1;
        tbl_req_id.set(req_id);
        selected_table.set(Some(tbl.clone()));
        confirm_delete_row.set(None);
        page_num.set(p);
        sort_col.set(sort.clone());
        let c = c_fetch_tbl.clone();
        spawn(async move {
            match c
                .call(IpcRequest::DbFetchTablePage {
                    database: db,
                    table: tbl,
                    page: p,
                    page_size: 50,
                    sort_col: sort,
                })
                .await
            {
                Ok(IpcResponse::TablePage(tp)) => {
                    if *tbl_req_id.peek() == req_id {
                        table_page.set(Some(tp));
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    if *tbl_req_id.peek() == req_id {
                        db_notice.set(Some(e.to_string()));
                    }
                }
            }
        });
    };

    let c_run_sql = client.clone();
    let trigger_run_sql = move |_| {
        let q = sql_text.read().clone();
        if q.trim().is_empty() {
            return;
        }
        is_running_sql.set(true);
        let db = selected_db.read().clone();
        let c = c_run_sql.clone();
        spawn(async move {
            match c
                .call(IpcRequest::DbExecuteRawSql {
                    database: db.clone(),
                    sql: q,
                })
                .await
            {
                Ok(IpcResponse::SqlOutcome(out)) => {
                    db_notice.set(None);
                    sql_outcome.set(Some(out));
                    if let Ok(IpcResponse::Databases(dbs)) =
                        c.call(IpcRequest::DbListDatabases).await
                    {
                        databases.set(dbs);
                    }
                    // Refresh tables & ERD in case user ran CREATE/ALTER/DROP TABLE
                    if let Some(d) = db {
                        if let Ok(IpcResponse::Tables(tbls)) =
                            c.call(IpcRequest::DbListTables(d.clone())).await
                        {
                            tables.set(tbls);
                        }
                        if let Ok(IpcResponse::ErdSchema(erd)) =
                            c.call(IpcRequest::DbGetErdSchema(d)).await
                        {
                            erd_schema.set(Some(erd));
                        }
                    }
                }
                Ok(_) => {}
                Err(e) => db_notice.set(Some(e.to_string())),
            }
            is_running_sql.set(false);
        });
    };

    let c_refresh_erd = client.clone();
    let trigger_refresh_erd = move |_| {
        let Some(db) = selected_db.read().clone() else {
            return;
        };
        let c = c_refresh_erd.clone();
        spawn(async move {
            match c.call(IpcRequest::DbGetErdSchema(db)).await {
                Ok(IpcResponse::ErdSchema(erd)) => {
                    db_notice.set(None);
                    erd_schema.set(Some(erd));
                }
                Ok(_) => {}
                Err(e) => db_notice.set(Some(e.to_string())),
            }
        });
    };

    let c_export_erd = client.clone();
    let www_for_erd = www_dir_display.clone();
    let trigger_export_erd = move |_| {
        let Some(db) = selected_db.read().clone() else {
            return;
        };
        let safe_db: String = db
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let dest = PathBuf::from(format!("{www_for_erd}\\{safe_db}_erd.svg"));
        let c = c_export_erd.clone();
        spawn(async move {
            match c
                .call(IpcRequest::DbExportErdSvg {
                    database: db,
                    dest_path: dest,
                })
                .await
            {
                Ok(IpcResponse::ExportedPath(p)) => {
                    db_notice.set(Some(format!(
                        "ERD berhasil diekspor ke {} (siap dipakai untuk laporan/dokumentasi).",
                        p.display()
                    )));
                }
                Ok(_) => {}
                Err(e) => db_notice.set(Some(e.to_string())),
            }
        });
    };

    let c_create_db = client.clone();
    let c_create_tbl = client.clone();
    let c_insert_row = client.clone();
    let c_update_row = client.clone();
    let c_delete_row = client.clone();
    let c_import_sql = client.clone();
    let c_export_sql = client.clone();

    let sel_create_db = select_database.clone();
    let sel_create_tbl = select_database.clone();
    let sel_import_sql = select_database.clone();
    let load_after_edit = load_table.clone();

    let mut reload_dbs_btn = reload_databases.clone();

    rsx! {
        main { class: "velox-main velox-main-locked",
            div { class: "page-title-row",
                div {
                    h1 { class: "page-title", "Database Studio" }
                }
                div { class: "right-button-pair",
                    span { class: "port-chip tabular-nums", "127.0.0.1:{mariadb_port}" }
                    if !mariadb_running {
                        button {
                            r#type: "button",
                            class: "btn-primary-pill",
                            onclick: move |_| on_start_mariadb.call(()),
                            IconPlay { size: 12 }
                            span { "Start MySQL" }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill",
                        onclick: move |_| on_open_mysql_cli.call(()),
                        IconTerminal { size: 14 }
                        span { "MySQL CLI" }
                    }
                    button {
                        r#type: "button",
                        class: if *active_tab.read() == DbWorkspaceTab::ImportExport { "btn-primary-pill" } else { "btn-outline-pill" },
                        onclick: move |_| active_tab.set(DbWorkspaceTab::ImportExport),
                        IconDownload { size: 14 }
                        span { "Import / Export .sql" }
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary-pill",
                        onclick: move |_| active_tab.set(DbWorkspaceTab::CreateDatabase),
                        "+ New DB"
                    }
                }
            }

            if let Some(msg) = db_notice.read().clone() {
                div { class: "notice-banner",
                    span { "{msg}" }
                    button {
                        r#type: "button",
                        class: "btn-outline-pill btn-sm",
                        onclick: move |_| db_notice.set(None),
                        IconClose { size: 12 }
                    }
                }
            }

            section { class: "db-grid-12",
                // Left 3-col Sidebar: Databases & Tables
                aside { class: "bento-card db-sidebar-col",
                    div { class: "section-header-inline",
                        span { class: "font-semibold text-sm", "Databases" }
                        button {
                            r#type: "button",
                            class: "btn-outline-pill btn-sm",
                            disabled: *is_loading.read(),
                            onclick: move |_| reload_dbs_btn(),
                            IconRefresh { size: 12 }
                        }
                    }

                    div { class: "db-list",
                        if databases.read().is_empty() {
                            div { class: "muted-text text-xs", style: "padding: 6px 4px;",
                                if mariadb_running {
                                    "Klik Refresh untuk memuat daftar database."
                                } else {
                                    "Nyalakan MySQL dulu untuk melihat database."
                                }
                            }
                        } else {
                            for db in databases.read().iter().cloned() {
                                {
                                    let is_active = selected_db.read().as_deref() == Some(db.name.as_str());
                                    let db_name_click = db.name.clone();
                                    let mut sel_fn = select_database.clone();
                                    rsx! {
                                        button {
                                            key: "{db.name}",
                                            r#type: "button",
                                            class: if is_active { "db-list-btn db-list-btn-active" } else { "db-list-btn" },
                                            onclick: move |_| sel_fn(db_name_click.clone()),
                                            span { style: "display:inline-flex;align-items:center;gap:7px;overflow:hidden;text-overflow:ellipsis;",
                                                IconDatabase { size: 13 }
                                                span { "{db.name}" }
                                            }
                                            if db.is_system {
                                                span { class: "text-xs muted-text", "sys" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "section-header-inline mt-3",
                        span { class: "font-semibold text-sm", "Tables" }
                        if selected_db.read().is_some() {
                            button {
                                r#type: "button",
                                class: if *active_tab.read() == DbWorkspaceTab::CreateTable { "btn-primary-pill btn-sm" } else { "btn-outline-pill btn-sm" },
                                onclick: move |_| active_tab.set(DbWorkspaceTab::CreateTable),
                                "+ Table"
                            }
                        }
                    }

                    div { class: "db-list",
                        if tables.read().is_empty() {
                            div { class: "muted-text text-xs", style: "padding: 6px 4px;",
                                "Belum ada tabel di database ini."
                            }
                        } else {
                            for tbl in tables.read().iter().cloned() {
                                {
                                    let is_active = selected_table.read().as_deref() == Some(tbl.name.as_str());
                                    let t_click = tbl.name.clone();
                                    let db_cur = selected_db.read().clone().unwrap_or_default();
                                    let mut load_fn = load_table.clone();
                                    rsx! {
                                        button {
                                            key: "{tbl.name}",
                                            r#type: "button",
                                            class: if is_active { "db-list-btn db-list-btn-active" } else { "db-list-btn" },
                                            onclick: move |_| load_fn(db_cur.clone(), t_click.clone(), 0, None),
                                            span { style: "overflow:hidden;text-overflow:ellipsis;", "{tbl.name}" }
                                            span { class: "tabular-nums text-xs", style: "opacity:0.65;", "{tbl.estimated_rows}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Right 9-col Workspace: Table Editor | SQL Editor | Auto-ERD | Structure
                div { class: "db-main-col",
                    article { class: "bento-card db-workspace-card",
                        div { class: "section-header-inline",
                            div { class: "segmented-group",
                                button {
                                    r#type: "button",
                                    class: if *active_tab.read() == DbWorkspaceTab::TableEditor { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| active_tab.set(DbWorkspaceTab::TableEditor),
                                    "Table Editor"
                                }
                                button {
                                    r#type: "button",
                                    class: if *active_tab.read() == DbWorkspaceTab::SqlEditor { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| active_tab.set(DbWorkspaceTab::SqlEditor),
                                    "SQL Editor"
                                }
                                button {
                                    r#type: "button",
                                    class: if *active_tab.read() == DbWorkspaceTab::ErdDiagram { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| active_tab.set(DbWorkspaceTab::ErdDiagram),
                                    "ERD Diagram (Auto)"
                                }
                                button {
                                    r#type: "button",
                                    class: if *active_tab.read() == DbWorkspaceTab::Structure { "seg-btn seg-btn-active" } else { "seg-btn" },
                                    onclick: move |_| active_tab.set(DbWorkspaceTab::Structure),
                                    "Structure"
                                }
                            }

                            if let Some(ref db_name) = *selected_db.read() {
                                span { class: "port-chip",
                                    if let Some(ref tbl) = *selected_table.read() {
                                        "{db_name}.{tbl}"
                                    } else {
                                        "{db_name}"
                                    }
                                }
                            }
                        }

                        div { class: "db-workspace-scroll",
                            match *active_tab.read() {
                            DbWorkspaceTab::TableEditor => rsx! {
                                if let Some(tp) = table_page.read().clone() {
                                    div { class: "section-header-inline mt-4",
                                        div { class: "service-title-line",
                                            span { class: "text-xs muted-text tabular-nums",
                                                "Total {tp.total_rows} baris · Halaman {tp.page + 1}"
                                            }
                                            if tp.pk_columns.is_empty() {
                                                span { class: "badge-amber", "Read-only (tanpa Primary Key)" }
                                            }
                                        }
                                        div { class: "row-actions",
                                            button {
                                                r#type: "button",
                                                class: "btn-primary-pill btn-sm",
                                                onclick: move |_| {
                                                    let defaults: Vec<(String, String)> = tp
                                                        .columns
                                                        .iter()
                                                        .filter(|c| !c.extra.to_ascii_lowercase().contains("auto_increment"))
                                                        .map(|c| (c.name.clone(), String::new()))
                                                        .collect();
                                                    insert_values.set(defaults);
                                                    insert_row_open.set(true);
                                                },
                                                "+ Insert Row"
                                            }
                                            if tp.page > 0 {
                                                {
                                                    let db = tp.database.clone();
                                                    let tb = tp.table.clone();
                                                    let prev_p = tp.page - 1;
                                                    let s = sort_col.read().clone();
                                                    let mut load_fn = load_table.clone();
                                                    rsx! {
                                                        button {
                                                            r#type: "button",
                                                            class: "btn-outline-pill btn-sm",
                                                            onclick: move |_| load_fn(db.clone(), tb.clone(), prev_p, s.clone()),
                                                            "Prev"
                                                        }
                                                    }
                                                }
                                            }
                                            if ((tp.page + 1) as u64) * (tp.page_size as u64) < tp.total_rows {
                                                {
                                                    let db = tp.database.clone();
                                                    let tb = tp.table.clone();
                                                    let next_p = tp.page + 1;
                                                    let s = sort_col.read().clone();
                                                    let mut load_fn = load_table.clone();
                                                    rsx! {
                                                        button {
                                                            r#type: "button",
                                                            class: "btn-outline-pill btn-sm",
                                                            onclick: move |_| load_fn(db.clone(), tb.clone(), next_p, s.clone()),
                                                            "Next"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    div { class: "table-wrap",
                                        table { class: "velox-table",
                                            thead {
                                                tr {
                                                    for col in tp.columns.iter() {
                                                        {
                                                            let db = tp.database.clone();
                                                            let tb = tp.table.clone();
                                                            let cname = col.name.clone();
                                                            let cur_sort = sort_col.read().clone();
                                                            let mut load_fn = load_table.clone();
                                                            rsx! {
                                                                th { key: "{col.name}",
                                                                    style: "cursor:pointer;",
                                                                    onclick: move |_| {
                                                                        let asc = match &cur_sort {
                                                                            Some((c, a)) if c == &cname => !*a,
                                                                            _ => true,
                                                                        };
                                                                        load_fn(db.clone(), tb.clone(), 0, Some((cname.clone(), asc)));
                                                                    },
                                                                    "{col.name}"
                                                                    if col.key_type.eq_ignore_ascii_case("PRI") {
                                                                        " (PK)"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    if !tp.pk_columns.is_empty() {
                                                        th { "Aksi" }
                                                    }
                                                }
                                            }
                                            tbody {
                                                if tp.rows.is_empty() {
                                                    tr {
                                                        td { colspan: "{tp.columns.len() + 1}", class: "muted-text text-xs",
                                                            "Tabel ini masih kosong. Klik + Insert Row untuk menambahkan data."
                                                        }
                                                    }
                                                } else {
                                                    for (r_idx, row) in tp.rows.iter().enumerate() {
                                                        tr { key: "r-{r_idx}",
                                                            for (c_idx, cell) in row.iter().enumerate() {
                                                                td { key: "c-{c_idx}",
                                                                    if let Some(val) = cell {
                                                                        "{val}"
                                                                    } else {
                                                                        span { class: "db-cell-null", "NULL" }
                                                                    }
                                                                }
                                                            }
                                                            if !tp.pk_columns.is_empty() {
                                                                {
                                                                    let mut pk_pairs = Vec::new();
                                                                    for pk_col in &tp.pk_columns {
                                                                        if let Some(pos) = tp.columns.iter().position(|c| &c.name == pk_col) {
                                                                            if let Some(Some(v)) = row.get(pos) {
                                                                                pk_pairs.push((pk_col.clone(), v.clone()));
                                                                            }
                                                                        }
                                                                    }
                                                                    let pk_complete = pk_pairs.len() == tp.pk_columns.len();
                                                                    let row_vals: Vec<(String, String)> = tp
                                                                        .columns
                                                                        .iter()
                                                                        .enumerate()
                                                                        .map(|(idx, col)| {
                                                                            let val = row
                                                                                .get(idx)
                                                                                .and_then(|c| c.clone())
                                                                                .unwrap_or_default();
                                                                            (col.name.clone(), val)
                                                                        })
                                                                        .collect();
                                                                    let db_del = tp.database.clone();
                                                                    let tbl_del = tp.table.clone();
                                                                    let next_page = if tp.rows.len() <= 1 && tp.page > 0 {
                                                                        tp.page - 1
                                                                    } else {
                                                                        tp.page
                                                                    };
                                                                    let s_cur = sort_col.read().clone();
                                                                    let c_del = c_delete_row.clone();
                                                                    let load_fn = load_table.clone();
                                                                    let is_armed = *confirm_delete_row.read() == Some(r_idx);
                                                                    let pk_for_edit = pk_pairs.clone();
                                                                    rsx! {
                                                                        td {
                                                                            div { class: "row-actions",
                                                                                button {
                                                                                    r#type: "button",
                                                                                    class: "btn-outline-pill btn-sm",
                                                                                    disabled: !pk_complete,
                                                                                    onclick: move |_| {
                                                                                        edit_row_pks.set(pk_for_edit.clone());
                                                                                        edit_row_values.set(row_vals.clone());
                                                                                        edit_row_open.set(true);
                                                                                    },
                                                                                    "Edit"
                                                                                }
                                                                                if is_armed {
                                                                                    button {
                                                                                        r#type: "button",
                                                                                        class: "btn-danger-pill btn-sm",
                                                                                        disabled: !pk_complete,
                                                                                        onclick: move |_| {
                                                                                            let c = c_del.clone();
                                                                                            let d = db_del.clone();
                                                                                            let t = tbl_del.clone();
                                                                                            let pks = pk_pairs.clone();
                                                                                            let s = s_cur.clone();
                                                                                            let mut load_fn = load_fn.clone();
                                                                                            confirm_delete_row.set(None);
                                                                                            spawn(async move {
                                                                                                match c
                                                                                                    .call(IpcRequest::DbDeleteRow {
                                                                                                        database: d.clone(),
                                                                                                        table: t.clone(),
                                                                                                        pk_matches: pks,
                                                                                                    })
                                                                                                    .await
                                                                                                {
                                                                                                    Ok(_) => load_fn(d, t, next_page, s),
                                                                                                    Err(e) => db_notice.set(Some(e.to_string())),
                                                                                                }
                                                                                            });
                                                                                        },
                                                                                        "Yakin?"
                                                                                    }
                                                                                } else {
                                                                                    button {
                                                                                        r#type: "button",
                                                                                        class: "btn-outline-pill btn-sm",
                                                                                        disabled: !pk_complete,
                                                                                        onclick: move |_| confirm_delete_row.set(Some(r_idx)),
                                                                                        "Hapus"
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
                                } else {
                                    div { class: "muted-text text-sm mt-4",
                                        "Pilih database & tabel di sidebar kiri untuk melihat dan mengelola isi data, atau klik + New DB untuk membuat database baru."
                                    }
                                }
                            },

                            DbWorkspaceTab::SqlEditor => rsx! {
                                div { class: "mt-4",
                                    div { class: "snippet-strip",
                                        button {
                                            r#type: "button",
                                            class: "btn-outline-pill btn-sm",
                                            onclick: move |_| sql_text.set("SHOW TABLES;".into()),
                                            "SHOW TABLES"
                                        }
                                        button {
                                            r#type: "button",
                                            class: "btn-outline-pill btn-sm",
                                            onclick: move |_| {
                                                let t = selected_table.read().clone().unwrap_or_else(|| "users".into());
                                                sql_text.set(format!("SELECT * FROM `{t}` LIMIT 50;"));
                                            },
                                            "SELECT * LIMIT 50"
                                        }
                                        button {
                                            r#type: "button",
                                            class: "btn-outline-pill btn-sm",
                                            onclick: move |_| sql_text.set("CREATE TABLE `contoh` (\n  `id` INT AUTO_INCREMENT PRIMARY KEY,\n  `nama` VARCHAR(120) NOT NULL,\n  `created_at` TIMESTAMP DEFAULT CURRENT_TIMESTAMP\n);".into()),
                                            "CREATE TABLE Template"
                                        }
                                    }

                                    textarea {
                                        class: "velox-textarea mt-3",
                                        value: "{sql_text}",
                                        placeholder: "SELECT * FROM mahasiswa LIMIT 50;",
                                        oninput: move |e| sql_text.set(e.value()),
                                    }

                                    div { class: "row-actions mt-3",
                                        button {
                                            r#type: "button",
                                            class: "btn-primary-pill",
                                            disabled: *is_running_sql.read(),
                                            onclick: trigger_run_sql,
                                            IconPlay { size: 12 }
                                            if *is_running_sql.read() {
                                                span { "Menjalankan..." }
                                            } else {
                                                span { "Run SQL" }
                                            }
                                        }
                                    }

                                    if let Some(ref out) = *sql_outcome.read() {
                                        div { class: "mt-4",
                                            div { class: "service-title-line",
                                                span { class: "badge-green tabular-nums", "{out.message}" }
                                                if out.truncated {
                                                    span { class: "badge-amber", "Maks 500 baris" }
                                                }
                                            }
                                            if !out.columns.is_empty() {
                                                div { class: "table-wrap",
                                                    table { class: "velox-table",
                                                        thead {
                                                            tr {
                                                                for col in out.columns.iter() {
                                                                    th { "{col}" }
                                                                }
                                                            }
                                                        }
                                                        tbody {
                                                            for (r_i, row) in out.rows.iter().enumerate() {
                                                                tr { key: "sr-{r_i}",
                                                                    for (c_i, cell) in row.iter().enumerate() {
                                                                        td { key: "sc-{c_i}",
                                                                            if let Some(v) = cell {
                                                                                "{v}"
                                                                            } else {
                                                                                span { class: "db-cell-null", "NULL" }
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
                            },

                            DbWorkspaceTab::ErdDiagram => rsx! {
                                div { class: "mt-4",
                                    div { class: "section-header-inline",
                                        div { class: "service-title-line",
                                            span { class: "font-semibold text-sm", "Auto-Generated Entity-Relationship Diagram (ERD)" }
                                            if let Some(ref schema) = *erd_schema.read() {
                                                span { class: "port-chip tabular-nums",
                                                    "{schema.tables.len()} tabel · {schema.relations.len()} relasi FK"
                                                }
                                            }
                                        }
                                        div { class: "row-actions",
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: move |_| {
                                                    let cur = *erd_zoom.read();
                                                    erd_zoom.set(cur.saturating_sub(15).max(55));
                                                },
                                                "-"
                                            }
                                            span { class: "port-chip tabular-nums", "{erd_zoom}%" }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: move |_| {
                                                    let cur = *erd_zoom.read();
                                                    erd_zoom.set((cur + 15).min(150));
                                                },
                                                "+"
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: trigger_refresh_erd,
                                                IconRefresh { size: 12 }
                                                span { "Refresh" }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-primary-pill btn-sm",
                                                onclick: trigger_export_erd,
                                                IconDownload { size: 12 }
                                                span { "Export SVG" }
                                            }
                                        }
                                    }

                                    if let Some(ref schema) = *erd_schema.read() {
                                        if schema.tables.is_empty() {
                                            div { class: "muted-text text-sm mt-4",
                                                "Database ini belum memiliki tabel untuk digambar menjadi ERD."
                                            }
                                        } else {
                                            {
                                                let scale = (*erd_zoom.read() as f32) / 100.0;
                                                let scaled_w = schema.canvas_width * scale;
                                                let scaled_h = schema.canvas_height * scale;
                                                rsx! {
                                                    div { class: "erd-canvas-wrap",
                                                        div {
                                                            class: "erd-svg-box",
                                                            svg {
                                                                width: "{scaled_w}",
                                                                height: "{scaled_h}",
                                                                view_box: "0 0 {schema.canvas_width} {schema.canvas_height}",
                                                                // FK Bezier relationship curves
                                                                for (r_idx, rel) in schema.relations.iter().enumerate() {
                                                                    if let (Some(from_node), Some(to_node)) = (
                                                                        schema.tables.iter().find(|t| t.name == rel.from_table),
                                                                        schema.tables.iter().find(|t| t.name == rel.to_table),
                                                                    ) {
                                                                        {
                                                                            let (x1, y1, c1, c2, x2, y2) = erd_edge_geometry(from_node, to_node, rel);
                                                                            rsx! {
                                                                                g { key: "rel-{r_idx}", class: "erd-edge-group",
                                                                                    path {
                                                                                        class: "erd-edge-path",
                                                                                        d: "M {x1} {y1} C {c1} {y1}, {c2} {y2}, {x2} {y2}",
                                                                                        fill: "none",
                                                                                        stroke: "#6B7077",
                                                                                        stroke_width: "1.75",
                                                                                    }
                                                                                    circle { class: "erd-dot", cx: "{x1}", cy: "{y1}", r: "3.5", fill: "#F59E0B" }
                                                                                    circle { class: "erd-dot", cx: "{x2}", cy: "{y2}", r: "3.5", fill: "#22C55E" }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }

                                                                // Table entity cards (theme-aware Light & Dark + staggered entrance)
                                                                for (t_idx, tbl) in schema.tables.iter().enumerate() {
                                                                    {
                                                                        let is_dark = theme == ThemeMode::Dark;
                                                                        let card_fill = if is_dark { "#1E2025" } else { "#FFFFFF" };
                                                                        let card_stroke = if is_dark { "rgba(255,255,255,0.14)" } else { "rgba(0,0,0,0.12)" };
                                                                        let type_fill = if is_dark { "#9CA3AF" } else { "#6B7280" };
                                                                        let delay_ms = (t_idx.min(10)) * 45;
                                                                        rsx! {
                                                                            g {
                                                                                key: "tbl-{tbl.name}",
                                                                                class: "erd-node-group",
                                                                                style: "animation-delay: {delay_ms}ms;",
                                                                                rect {
                                                                                    x: "{tbl.x}",
                                                                                    y: "{tbl.y}",
                                                                                    width: "{tbl.width}",
                                                                                    height: "{tbl.height}",
                                                                                    rx: "12",
                                                                                    fill: "{card_fill}",
                                                                                    stroke: "{card_stroke}",
                                                                                    stroke_width: "1",
                                                                                }
                                                                                rect {
                                                                                    x: "{tbl.x}",
                                                                                    y: "{tbl.y}",
                                                                                    width: "{tbl.width}",
                                                                                    height: "36",
                                                                                    rx: "12",
                                                                                    fill: "#141517",
                                                                                }
                                                                                text {
                                                                                    x: "{tbl.x + 12.0}",
                                                                                    y: "{tbl.y + 23.0}",
                                                                                    fill: "#FFFFFF",
                                                                                    font_size: "13",
                                                                                    font_weight: "600",
                                                                                    "{tbl.name}"
                                                                                }
                                                                                for (c_idx, col) in tbl.columns.iter().enumerate() {
                                                                                    {
                                                                                        let cy = tbl.y + 38.0 + (c_idx as f32) * 24.0 + 16.0;
                                                                                        let prefix = match (col.is_pk, col.is_fk) {
                                                                                            (true, true) => "PK/FK · ",
                                                                                            (true, false) => "PK · ",
                                                                                            (false, true) => "FK · ",
                                                                                            (false, false) => "",
                                                                                        };
                                                                                        let col_color = if col.is_pk {
                                                                                            if is_dark { "#4ADE80" } else { "#15803D" }
                                                                                        } else if col.is_fk {
                                                                                            if is_dark { "#FBBF24" } else { "#B45309" }
                                                                                        } else if is_dark {
                                                                                            "#E5E7EB"
                                                                                        } else {
                                                                                            "#141517"
                                                                                        };
                                                                                        rsx! {
                                                                                            g { key: "ec-{c_idx}",
                                                                                                text {
                                                                                                    x: "{tbl.x + 12.0}",
                                                                                                    y: "{cy}",
                                                                                                    fill: "{col_color}",
                                                                                                    font_size: "11.5",
                                                                                                    "{prefix}{col.name}"
                                                                                                }
                                                                                                text {
                                                                                                    x: "{tbl.x + tbl.width - 12.0}",
                                                                                                    y: "{cy}",
                                                                                                    text_anchor: "end",
                                                                                                    fill: "{type_fill}",
                                                                                                    font_size: "10.5",
                                                                                                    "{col.data_type}"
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
                                        }
                                    } else {
                                        div { class: "muted-text text-sm mt-4",
                                            "Pilih database di sebelah kiri lalu klik Refresh untuk meng-generate ERD otomatis dari relasi Foreign Key."
                                        }
                                    }
                                }
                            },

                            DbWorkspaceTab::Structure => rsx! {
                                if let Some(ref tp) = *table_page.read() {
                                    div { class: "table-wrap",
                                        table { class: "velox-table",
                                            thead {
                                                tr {
                                                    th { "Column" }
                                                    th { "Type" }
                                                    th { "Nullable" }
                                                    th { "Key" }
                                                    th { "Default" }
                                                    th { "Extra" }
                                                }
                                            }
                                            tbody {
                                                for col in tp.columns.iter() {
                                                    tr { key: "{col.name}",
                                                        td { class: "font-semibold", "{col.name}" }
                                                        td { class: "port-chip", "{col.data_type}" }
                                                        td { if col.nullable { "YES" } else { "NO" } }
                                                        td {
                                                            if col.key_type.eq_ignore_ascii_case("PRI") {
                                                                span { class: "badge-green", "PRIMARY" }
                                                            } else if !col.key_type.is_empty() {
                                                                span { class: "badge-amber", "{col.key_type}" }
                                                            } else {
                                                                "—"
                                                            }
                                                        }
                                                        td {
                                                            if let Some(ref d) = col.default_val {
                                                                "{d}"
                                                            } else {
                                                                span { class: "db-cell-null", "NULL" }
                                                            }
                                                        }
                                                        td { class: "muted-text text-xs", "{col.extra}" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                } else {
                                    div { class: "muted-text text-sm mt-4",
                                        "Pilih tabel di sidebar kiri untuk melihat struktur kolom & index."
                                    }
                                }
                            },

                            DbWorkspaceTab::CreateDatabase => {
                                let preview_name = {
                                    let trimmed = new_db_name.read().trim().to_string();
                                    if trimmed.is_empty() {
                                        "db_proyek_baru".to_string()
                                    } else {
                                        trimmed.replace('`', "``")
                                    }
                                };
                                let preview_sql = format!(
                                    "CREATE DATABASE `{preview_name}`\n  CHARACTER SET utf8mb4\n  COLLATE utf8mb4_unicode_ci;"
                                );
                                rsx! {
                                    div { class: "mt-3",
                                        div { class: "card-head",
                                            h2 { class: "card-title", "Buat Database Baru" }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: move |_| active_tab.set(DbWorkspaceTab::TableEditor),
                                                "Kembali ke Table Editor"
                                            }
                                        }

                                        div { class: "two-col-grid mt-4",
                                            div { class: "form-field",
                                                label { class: "form-label", "Nama Database (huruf, angka, underscore)" }
                                                input {
                                                    class: "velox-input",
                                                    value: "{new_db_name}",
                                                    placeholder: "db_pengajuan_paspor",
                                                    oninput: move |e| new_db_name.set(e.value()),
                                                }
                                            }
                                            div { class: "form-field",
                                                label { class: "form-label", "Charset & Collation Default" }
                                                input {
                                                    class: "velox-input",
                                                    value: "utf8mb4 / utf8mb4_unicode_ci",
                                                    disabled: true,
                                                }
                                            }
                                        }

                                        div { class: "sql-preview-box", "{preview_sql}" }

                                        div { class: "row-actions mt-4",
                                            button {
                                                r#type: "button",
                                                class: "btn-primary-pill",
                                                onclick: move |_| {
                                                    let name = new_db_name.read().trim().to_string();
                                                    let c = c_create_db.clone();
                                                    let mut sel_fn = sel_create_db.clone();
                                                    spawn(async move {
                                                        match c.call(IpcRequest::DbCreateDatabase(name.clone())).await {
                                                            Ok(_) => {
                                                                new_db_name.set(String::new());
                                                                db_notice.set(Some(format!("Database `{name}` berhasil dibuat.")));
                                                                if let Ok(IpcResponse::Databases(dbs)) = c.call(IpcRequest::DbListDatabases).await {
                                                                    databases.set(dbs);
                                                                }
                                                                sel_fn(name);
                                                                active_tab.set(DbWorkspaceTab::CreateTable);
                                                            }
                                                            Err(e) => db_notice.set(Some(e.to_string())),
                                                        }
                                                    });
                                                },
                                                "Buat Database & Lanjut Bikin Tabel"
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill",
                                                onclick: move |_| active_tab.set(DbWorkspaceTab::TableEditor),
                                                "Batal"
                                            }
                                        }
                                    }
                                }
                            },

                            DbWorkspaceTab::CreateTable => {
                                let target_db = selected_db
                                    .read()
                                    .clone()
                                    .unwrap_or_else(|| "(pilih database di sidebar kiri)".into());
                                let preview_tbl = {
                                    let t = new_table_name.read().trim().to_string();
                                    if t.is_empty() { "mahasiswa".to_string() } else { t }
                                };
                                let preview_cols: Vec<String> = new_table_cols
                                    .read()
                                    .iter()
                                    .map(|c| {
                                        let cname = if c.name.trim().is_empty() { "kolom" } else { c.name.trim() };
                                        let dtype = if c.data_type.trim().is_empty() { "VARCHAR(120)" } else { c.data_type.trim() };
                                        let mut line = format!("  `{cname}` {dtype}");
                                        if !c.nullable {
                                            line.push_str(" NOT NULL");
                                        }
                                        if c.auto_increment {
                                            line.push_str(" AUTO_INCREMENT");
                                        }
                                        line
                                    })
                                    .collect();
                                let pks: Vec<String> = new_table_cols
                                    .read()
                                    .iter()
                                    .filter(|c| c.primary_key && !c.name.trim().is_empty())
                                    .map(|c| format!("`{}`", c.name.trim()))
                                    .collect();
                                let mut ddl_lines = preview_cols;
                                if !pks.is_empty() {
                                    ddl_lines.push(format!("  PRIMARY KEY ({})", pks.join(", ")));
                                }
                                let ddl_preview = format!(
                                    "CREATE TABLE `{preview_tbl}` (\n{}\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;",
                                    ddl_lines.join(",\n")
                                );

                                rsx! {
                                    div { class: "mt-3",
                                        div { class: "card-head",
                                            div {
                                                h2 { class: "card-title", "Buat Tabel Baru" }
                                                p { class: "muted-text text-xs", "Database: {target_db}" }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: move |_| active_tab.set(DbWorkspaceTab::TableEditor),
                                                "Kembali ke Table Editor"
                                            }
                                        }

                                        div { class: "two-col-grid mt-4",
                                            div { class: "form-field",
                                                label { class: "form-label", "Nama Tabel" }
                                                input {
                                                    class: "velox-input",
                                                    value: "{new_table_name}",
                                                    placeholder: "mahasiswa",
                                                    oninput: move |e| new_table_name.set(e.value()),
                                                }
                                            }
                                            div { class: "form-field",
                                                label { class: "form-label", "Database Tujuan" }
                                                input {
                                                    class: "velox-input",
                                                    value: "{target_db}",
                                                    disabled: true,
                                                }
                                            }
                                        }

                                        div { class: "mt-4",
                                            div { class: "db-designer-head",
                                                span { "Nama Kolom" }
                                                span { "Tipe Data (INT, VARCHAR(120), TEXT, DATE)" }
                                                span { "PK" }
                                                span { "AI" }
                                                span { "NULL" }
                                                span { "" }
                                            }
                                            for (idx, col) in new_table_cols.read().iter().cloned().enumerate() {
                                                div { key: "nc-{idx}", class: "db-designer-row",
                                                    input {
                                                        class: "velox-input",
                                                        placeholder: "nama_kolom",
                                                        value: "{col.name}",
                                                        oninput: move |e| {
                                                            if let Some(c) = new_table_cols.write().get_mut(idx) {
                                                                c.name = e.value();
                                                            }
                                                        },
                                                    }
                                                    input {
                                                        class: "velox-input",
                                                        placeholder: "VARCHAR(120)",
                                                        value: "{col.data_type}",
                                                        oninput: move |e| {
                                                            if let Some(c) = new_table_cols.write().get_mut(idx) {
                                                                c.data_type = e.value();
                                                            }
                                                        },
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: if col.primary_key { "btn-primary-pill btn-sm" } else { "btn-outline-pill btn-sm" },
                                                        onclick: move |_| {
                                                            if let Some(c) = new_table_cols.write().get_mut(idx) {
                                                                c.primary_key = !c.primary_key;
                                                                if c.primary_key {
                                                                    c.nullable = false;
                                                                }
                                                            }
                                                        },
                                                        "PK"
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: if col.auto_increment { "btn-primary-pill btn-sm" } else { "btn-outline-pill btn-sm" },
                                                        onclick: move |_| {
                                                            if let Some(c) = new_table_cols.write().get_mut(idx) {
                                                                c.auto_increment = !c.auto_increment;
                                                                if c.auto_increment {
                                                                    c.primary_key = true;
                                                                    c.nullable = false;
                                                                }
                                                            }
                                                        },
                                                        "AI"
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: if col.nullable { "btn-primary-pill btn-sm" } else { "btn-outline-pill btn-sm" },
                                                        onclick: move |_| {
                                                            if let Some(c) = new_table_cols.write().get_mut(idx) {
                                                                c.nullable = !c.nullable;
                                                            }
                                                        },
                                                        "NULL"
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: "btn-outline-pill btn-sm",
                                                        onclick: move |_| {
                                                            let mut list = new_table_cols.write();
                                                            if idx < list.len() {
                                                                list.remove(idx);
                                                            }
                                                        },
                                                        IconClose { size: 11 }
                                                    }
                                                }
                                            }
                                            div { class: "snippet-strip mt-3",
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| new_table_cols.write().push(CreateColumnDraft {
                                                        name: String::new(),
                                                        data_type: "VARCHAR(120)".into(),
                                                        nullable: true,
                                                        primary_key: false,
                                                        auto_increment: false,
                                                    }),
                                                    "+ Tambah Kolom"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "btn-outline-pill btn-sm",
                                                    onclick: move |_| new_table_cols.write().push(CreateColumnDraft {
                                                        name: "created_at".into(),
                                                        data_type: "TIMESTAMP".into(),
                                                        nullable: true,
                                                        primary_key: false,
                                                        auto_increment: false,
                                                    }),
                                                    "+ created_at"
                                                }
                                            }
                                        }

                                        div { class: "sql-preview-box", "{ddl_preview}" }

                                        div { class: "row-actions mt-4",
                                            button {
                                                r#type: "button",
                                                class: "btn-primary-pill",
                                                onclick: move |_| {
                                                    let Some(db) = selected_db.read().clone() else {
                                                        db_notice.set(Some("Pilih database tujuan dulu di sidebar kiri.".into()));
                                                        return;
                                                    };
                                                    let tbl = new_table_name.read().trim().to_string();
                                                    let cols = new_table_cols.read().clone();
                                                    let c = c_create_tbl.clone();
                                                    let mut sel_fn = sel_create_tbl.clone();
                                                    spawn(async move {
                                                        match c
                                                            .call(IpcRequest::DbCreateTable {
                                                                database: db.clone(),
                                                                table: tbl.clone(),
                                                                columns: cols,
                                                            })
                                                            .await
                                                        {
                                                            Ok(_) => {
                                                                new_table_name.set(String::new());
                                                                new_table_cols.set(vec![
                                                                    CreateColumnDraft {
                                                                        name: "id".into(),
                                                                        data_type: "BIGINT UNSIGNED".into(),
                                                                        nullable: false,
                                                                        primary_key: true,
                                                                        auto_increment: true,
                                                                    },
                                                                    CreateColumnDraft {
                                                                        name: "nama".into(),
                                                                        data_type: "VARCHAR(120)".into(),
                                                                        nullable: false,
                                                                        primary_key: false,
                                                                        auto_increment: false,
                                                                    },
                                                                ]);
                                                                db_notice.set(Some(format!("Tabel `{tbl}` berhasil dibuat.")));
                                                                sel_fn(db);
                                                                active_tab.set(DbWorkspaceTab::TableEditor);
                                                            }
                                                            Err(e) => db_notice.set(Some(e.to_string())),
                                                        }
                                                    });
                                                },
                                                "Simpan Tabel"
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill",
                                                onclick: move |_| active_tab.set(DbWorkspaceTab::TableEditor),
                                                "Batal"
                                            }
                                        }
                                    }
                                }
                            },

                            DbWorkspaceTab::ImportExport => {
                                let target_db = selected_db
                                    .read()
                                    .clone()
                                    .unwrap_or_else(|| "(belum ada database dipilih)".into());
                                rsx! {
                                    div { class: "mt-3",
                                        div { class: "card-head",
                                            div {
                                                h2 { class: "card-title", "Import & Export File .sql" }
                                                p { class: "muted-text text-xs", "Database: {target_db}" }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn-outline-pill btn-sm",
                                                onclick: move |_| active_tab.set(DbWorkspaceTab::TableEditor),
                                                "Kembali ke Table Editor"
                                            }
                                        }

                                        div { class: "two-col-grid mt-4",
                                            div { class: "service-row-card",
                                                div { class: "form-field", style: "width: 100%;",
                                                    label { class: "form-label", "Import .sql ke database `{target_db}`" }
                                                    input {
                                                        class: "velox-input",
                                                        value: "{import_path_input}",
                                                        oninput: move |e| import_path_input.set(e.value()),
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: "btn-primary-pill btn-sm mt-3",
                                                        style: "align-self: flex-start;",
                                                        disabled: *is_transferring.read(),
                                                        onclick: move |_| {
                                                            let Some(db) = selected_db.read().clone() else {
                                                                db_notice.set(Some("Pilih database tujuan dulu di sidebar kiri.".into()));
                                                                return;
                                                            };
                                                            let sql_path = PathBuf::from(import_path_input.read().trim());
                                                            let c = c_import_sql.clone();
                                                            let mut sel_fn = sel_import_sql.clone();
                                                            is_transferring.set(true);
                                                            spawn(async move {
                                                                match c.call(IpcRequest::DbImportSqlDump { database: db.clone(), sql_path }).await {
                                                                    Ok(_) => {
                                                                        db_notice.set(Some(format!("Import .sql ke `{db}` berhasil!")));
                                                                        sel_fn(db);
                                                                        active_tab.set(DbWorkspaceTab::TableEditor);
                                                                    }
                                                                    Err(e) => db_notice.set(Some(e.to_string())),
                                                                }
                                                                is_transferring.set(false);
                                                            });
                                                        },
                                                        IconSliders { size: 12 }
                                                        span { if *is_transferring.read() { "Mengimpor..." } else { "Jalankan Import .sql" } }
                                                    }
                                                }
                                            }

                                            div { class: "service-row-card",
                                                div { class: "form-field", style: "width: 100%;",
                                                    label { class: "form-label", "Export database `{target_db}` ke file .sql" }
                                                    input {
                                                        class: "velox-input",
                                                        value: "{export_path_input}",
                                                        oninput: move |e| export_path_input.set(e.value()),
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: "btn-outline-pill btn-sm mt-3",
                                                        style: "align-self: flex-start;",
                                                        disabled: *is_transferring.read(),
                                                        onclick: move |_| {
                                                            let Some(db) = selected_db.read().clone() else {
                                                                db_notice.set(Some("Pilih database yang mau di-export dulu.".into()));
                                                                return;
                                                            };
                                                            let dest_path = PathBuf::from(export_path_input.read().trim());
                                                            let c = c_export_sql.clone();
                                                            is_transferring.set(true);
                                                            spawn(async move {
                                                                match c.call(IpcRequest::DbExportSqlDump { database: db, dest_path }).await {
                                                                    Ok(IpcResponse::ExportedPath(p)) => {
                                                                        db_notice.set(Some(format!("Export .sql berhasil disimpan ke {}", p.display())));
                                                                    }
                                                                    Ok(_) => {}
                                                                    Err(e) => db_notice.set(Some(e.to_string())),
                                                                }
                                                                is_transferring.set(false);
                                                            });
                                                        },
                                                        IconDownload { size: 12 }
                                                        span { if *is_transferring.read() { "Mengekspor..." } else { "Export .sql" } }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            },
                            }
                        }
                    }

                    // Table Size Summary Strip
                    if !tables.read().is_empty() {
                        div { class: "text-xs muted-text tabular-nums",
                            {
                                let total_bytes: u64 = tables.read().iter().map(|t| t.data_bytes).sum();
                                format!(
                                    "{} tabel di database aktif · estimasi ukuran data {}",
                                    tables.read().len(),
                                    format_bytes(total_bytes)
                                )
                            }
                        }
                    }
                }
            }

            // Modal: + Insert Row
            if *insert_row_open.read() {
                div { class: "drawer-backdrop",
                    div { class: "modal-card bento-card",
                        div { class: "modal-header-nowrap",
                            h2 { class: "card-title", "Tambah Baris Data" }
                            button {
                                r#type: "button",
                                class: "btn-outline-pill btn-sm",
                                onclick: move |_| insert_row_open.set(false),
                                "Tutup"
                            }
                        }
                        for (idx, (col_name, val)) in insert_values.read().iter().cloned().enumerate() {
                            div { key: "ins-{idx}", class: "form-field",
                                label { class: "form-label", "{col_name}" }
                                input {
                                    class: "velox-input",
                                    value: "{val}",
                                    placeholder: "Kosongkan untuk NULL",
                                    oninput: move |e| {
                                        if let Some(pair) = insert_values.write().get_mut(idx) {
                                            pair.1 = e.value();
                                        }
                                    },
                                }
                            }
                        }
                        div { class: "row-actions mt-4",
                            button {
                                r#type: "button",
                                class: "btn-primary-pill",
                                onclick: move |_| {
                                    let Some(db) = selected_db.read().clone() else { return; };
                                    let Some(tbl) = selected_table.read().clone() else { return; };
                                    let vals: Vec<(String, Option<String>)> = insert_values
                                        .read()
                                        .iter()
                                        .map(|(k, v)| {
                                            (
                                                k.clone(),
                                                if v.is_empty() { None } else { Some(v.clone()) },
                                            )
                                        })
                                        .collect();
                                    let c = c_insert_row.clone();
                                    let mut load_fn = load_table.clone();
                                    let p = *page_num.read();
                                    let s = sort_col.read().clone();
                                    spawn(async move {
                                        match c
                                            .call(IpcRequest::DbInsertRow {
                                                database: db.clone(),
                                                table: tbl.clone(),
                                                values: vals,
                                            })
                                            .await
                                        {
                                            Ok(_) => {
                                                insert_row_open.set(false);
                                                load_fn(db, tbl, p, s);
                                            }
                                            Err(e) => db_notice.set(Some(e.to_string())),
                                        }
                                    });
                                },
                                "Simpan Baris"
                            }
                        }
                    }
                }
            }

            // Modal: Edit Row (Update by Primary Key)
            if *edit_row_open.read() {
                div { class: "drawer-backdrop",
                    div { class: "modal-card bento-card",
                        div { class: "card-head",
                            h2 { class: "card-title", "Edit Baris Data" }
                            button {
                                r#type: "button",
                                class: "btn-outline-pill btn-sm",
                                onclick: move |_| edit_row_open.set(false),
                                "Tutup"
                            }
                        }
                        div { class: "mt-3",
                            for (idx, (col_name, val)) in edit_row_values.read().iter().cloned().enumerate() {
                                div { key: "ed-{idx}", class: "form-field mt-2",
                                    label { class: "form-label", "{col_name}" }
                                    input {
                                        class: "velox-input",
                                        value: "{val}",
                                        oninput: move |e| {
                                            if let Some(pair) = edit_row_values.write().get_mut(idx) {
                                                pair.1 = e.value();
                                            }
                                        },
                                    }
                                }
                            }
                        }
                        div { class: "row-actions mt-4",
                            button {
                                r#type: "button",
                                class: "btn-primary-pill",
                                onclick: move |_| {
                                    let (Some(db), Some(tbl)) = (
                                        selected_db.read().clone(),
                                        selected_table.read().clone(),
                                    ) else {
                                        return;
                                    };
                                    let pks = edit_row_pks.read().clone();
                                    let edits: Vec<(String, Option<String>)> = edit_row_values
                                        .read()
                                        .iter()
                                        .map(|(k, v)| (k.clone(), Some(v.clone())))
                                        .collect();
                                    let p_cur = *page_num.read();
                                    let s_cur = sort_col.read().clone();
                                    let c = c_update_row.clone();
                                    let mut load_fn = load_after_edit.clone();
                                    spawn(async move {
                                        match c
                                            .call(IpcRequest::DbUpdateRow {
                                                database: db.clone(),
                                                table: tbl.clone(),
                                                edits,
                                                pk_matches: pks,
                                            })
                                            .await
                                        {
                                            Ok(_) => {
                                                edit_row_open.set(false);
                                                db_notice.set(Some("Baris berhasil diperbarui.".into()));
                                                load_fn(db, tbl, p_cur, s_cur);
                                            }
                                            Err(e) => db_notice.set(Some(e.to_string())),
                                        }
                                    });
                                },
                                "Simpan Perubahan"
                            }
                        }
                    }
                }
            }
        }
    }
}
