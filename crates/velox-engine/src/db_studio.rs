use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::config::VeloxPaths;
use crate::error::EngineError;
use crate::runtimes::MariaDbManager;

pub const MAX_RAW_SQL_ROWS: usize = 500;
const MAX_CELL_PREVIEW_BYTES: usize = 16 * 1024;
const SQL_CMD_TIMEOUT: Duration = Duration::from_secs(20);
const DUMP_CMD_TIMEOUT: Duration = Duration::from_secs(180);

const SYSTEM_DATABASES: &[&str] = &[
    "information_schema",
    "performance_schema",
    "mysql",
    "sys",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseEntry {
    pub name: String,
    pub is_system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSummary {
    pub name: String,
    pub engine: String,
    pub estimated_rows: u64,
    pub data_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnMeta {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub key_type: String,
    pub default_val: Option<String>,
    pub extra: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TablePage {
    pub database: String,
    pub table: String,
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<Vec<Option<String>>>,
    pub page: u32,
    pub page_size: u32,
    pub total_rows: u64,
    pub pk_columns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawSqlOutcome {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub elapsed_ms: u64,
    pub truncated: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateColumnDraft {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub primary_key: bool,
    pub auto_increment: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErdColumn {
    pub name: String,
    pub data_type: String,
    pub is_pk: bool,
    pub is_fk: bool,
    pub nullable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErdTableNode {
    pub name: String,
    pub columns: Vec<ErdColumn>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErdRelation {
    pub constraint_name: String,
    pub from_table: String,
    pub from_column: String,
    pub to_table: String,
    pub to_column: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErdSchema {
    pub database: String,
    pub tables: Vec<ErdTableNode>,
    pub relations: Vec<ErdRelation>,
    pub canvas_width: f32,
    pub canvas_height: f32,
}

pub struct IdentifierGuard;

impl IdentifierGuard {
    pub fn validate_new_db_name(name: &str) -> Result<(), EngineError> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.len() > 64 {
            return Err(EngineError::Runtime(
                "Nama database harus 1–64 karakter.".into(),
            ));
        }
        if !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(EngineError::Runtime(
                "Nama database hanya boleh berisi huruf, angka, dan underscore (_).".into(),
            ));
        }
        if SYSTEM_DATABASES
            .iter()
            .any(|s| s.eq_ignore_ascii_case(trimmed))
        {
            return Err(EngineError::Runtime(
                "Tidak boleh memakai nama database sistem.".into(),
            ));
        }
        Ok(())
    }

    pub fn validate_cli_db_name(name: &str) -> Result<(), EngineError> {
        if name.is_empty() || name.len() > 64 {
            return Err(EngineError::Runtime(
                "Nama database harus 1–64 karakter.".into(),
            ));
        }
        if name.starts_with('-') || name.chars().any(char::is_control) {
            return Err(EngineError::Runtime(
                "Nama database tidak boleh diawali '-' atau mengandung karakter kontrol.".into(),
            ));
        }
        Ok(())
    }

    pub fn quote_ident(ident: &str) -> Result<String, EngineError> {
        if ident.is_empty() || ident.len() > 128 {
            return Err(EngineError::Runtime(
                "Identifier SQL tidak boleh kosong atau lebih dari 128 karakter.".into(),
            ));
        }
        if ident.chars().any(char::is_control) {
            return Err(EngineError::Runtime(
                "Identifier SQL mengandung karakter kontrol tidak valid.".into(),
            ));
        }
        let escaped = ident.replace('`', "``");
        Ok(format!("`{escaped}`"))
    }

    pub fn sql_literal(val: Option<&str>) -> String {
        match val {
            None => "NULL".to_string(),
            Some(s) => {
                let mut out = String::with_capacity(s.len() + 4);
                out.push('\'');
                for ch in s.chars() {
                    match ch {
                        '\\' => out.push_str("\\\\"),
                        '\'' => out.push_str("\\'"),
                        '\0' => out.push_str("\\0"),
                        '\r' => out.push_str("\\r"),
                        '\n' => out.push_str("\\n"),
                        '\x1a' => out.push_str("\\Z"),
                        _ => out.push(ch),
                    }
                }
                out.push('\'');
                out
            }
        }
    }
}

pub struct DbStudio;

impl DbStudio {
    fn resolve_mysql_client(paths: &VeloxPaths) -> Result<PathBuf, EngineError> {
        MariaDbManager::resolve_binary(&paths.bin_mariadb, &["mariadb.exe", "mysql.exe"])
            .ok_or_else(|| {
                EngineError::Runtime(
                    "MySQL / MariaDB client belum terpasang. Install MySQL dulu di Control Panel."
                        .into(),
                )
            })
    }

    fn resolve_mysqldump(paths: &VeloxPaths) -> Result<PathBuf, EngineError> {
        MariaDbManager::resolve_binary(
            &paths.bin_mariadb,
            &["mariadb-dump.exe", "mysqldump.exe"],
        )
        .ok_or_else(|| {
            EngineError::Runtime("Binary mariadb-dump.exe / mysqldump.exe tidak ditemukan.".into())
        })
    }

    fn format_mysql_error(stderr: &str, port: u16, fallback: String) -> EngineError {
        let trimmed = stderr.trim();
        if trimmed.contains("Can't connect") || trimmed.contains("refused") {
            return EngineError::Runtime(format!(
                "Tidak bisa terhubung ke MySQL di port :{port} — nyalakan service MySQL dulu di Control Panel."
            ));
        }
        EngineError::Runtime(if trimmed.is_empty() {
            fallback
        } else {
            trimmed.to_string()
        })
    }

    async fn run_tsv_query(
        paths: &VeloxPaths,
        port: u16,
        database: Option<&str>,
        sql: &str,
    ) -> Result<(Vec<String>, Vec<Vec<Option<String>>>), EngineError> {
        if let Some(db) = database {
            IdentifierGuard::validate_cli_db_name(db)?;
        }
        let client = Self::resolve_mysql_client(paths)?;
        let mut cmd = Command::new(&client);
        cmd.kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .args([
                "-u",
                "root",
                "--protocol=tcp",
                "--host=127.0.0.1",
                &format!("--port={port}"),
                "--default-character-set=utf8mb4",
                "--batch",
            ]);
        if let Some(db) = database {
            cmd.arg(format!("--database={db}"));
        }

        let mut child = cmd.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(sql.as_bytes()).await?;
            stdin.write_all(b"\n").await?;
            stdin.shutdown().await?;
        }

        let output = tokio::time::timeout(SQL_CMD_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| {
                EngineError::Runtime("Query MySQL melebihi batas waktu (timeout 20 detik).".into())
            })??;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Self::format_mysql_error(
                &stderr,
                port,
                format!("Query MySQL gagal ({})", output.status),
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(parse_mysql_tsv(&stdout))
    }

    pub async fn list_databases(
        paths: &VeloxPaths,
        port: u16,
    ) -> Result<Vec<DatabaseEntry>, EngineError> {
        let (_, rows) = Self::run_tsv_query(paths, port, None, "SHOW DATABASES;").await?;
        let mut user_dbs = Vec::new();
        let mut sys_dbs = Vec::new();
        for row in rows {
            if let Some(Some(name)) = row.first() {
                let is_system = SYSTEM_DATABASES
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(name));
                let entry = DatabaseEntry {
                    name: name.clone(),
                    is_system,
                };
                if is_system {
                    sys_dbs.push(entry);
                } else {
                    user_dbs.push(entry);
                }
            }
        }
        user_dbs.sort_by(|a, b| a.name.cmp(&b.name));
        sys_dbs.sort_by(|a, b| a.name.cmp(&b.name));
        user_dbs.extend(sys_dbs);
        Ok(user_dbs)
    }

    pub async fn create_database(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
    ) -> Result<(), EngineError> {
        IdentifierGuard::validate_new_db_name(db_name)?;
        let q = IdentifierGuard::quote_ident(db_name.trim())?;
        let sql = format!(
            "CREATE DATABASE IF NOT EXISTS {q} CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;"
        );
        let _ = Self::run_tsv_query(paths, port, None, &sql).await?;
        Ok(())
    }

    pub async fn drop_database(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
    ) -> Result<(), EngineError> {
        if SYSTEM_DATABASES
            .iter()
            .any(|s| s.eq_ignore_ascii_case(db_name.trim()))
        {
            return Err(EngineError::Runtime(
                "Database sistem tidak boleh dihapus.".into(),
            ));
        }
        let q = IdentifierGuard::quote_ident(db_name.trim())?;
        let sql = format!("DROP DATABASE {q};");
        let _ = Self::run_tsv_query(paths, port, None, &sql).await?;
        Ok(())
    }

    pub async fn list_tables(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
    ) -> Result<Vec<TableSummary>, EngineError> {
        let q_db = IdentifierGuard::quote_ident(db_name)?;
        let sql = format!("SHOW TABLE STATUS FROM {q_db};");
        let (cols, rows) = Self::run_tsv_query(paths, port, Some(db_name), &sql).await?;

        let idx_name = cols.iter().position(|c| c.eq_ignore_ascii_case("Name")).unwrap_or(0);
        let idx_engine = cols.iter().position(|c| c.eq_ignore_ascii_case("Engine")).unwrap_or(1);
        let idx_rows = cols.iter().position(|c| c.eq_ignore_ascii_case("Rows")).unwrap_or(4);
        let idx_data = cols.iter().position(|c| c.eq_ignore_ascii_case("Data_length")).unwrap_or(6);

        let mut out = Vec::new();
        for row in rows {
            let name = row
                .get(idx_name)
                .and_then(|v| v.clone())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let engine = row
                .get(idx_engine)
                .and_then(|v| v.clone())
                .unwrap_or_else(|| "InnoDB".into());
            let estimated_rows = row
                .get(idx_rows)
                .and_then(|v| v.as_deref())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let data_bytes = row
                .get(idx_data)
                .and_then(|v| v.as_deref())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            out.push(TableSummary {
                name,
                engine,
                estimated_rows,
                data_bytes,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub async fn describe_table(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        table: &str,
    ) -> Result<Vec<ColumnMeta>, EngineError> {
        let q_tbl = IdentifierGuard::quote_ident(table)?;
        let sql = format!("SHOW FULL COLUMNS FROM {q_tbl};");
        let (_, rows) = Self::run_tsv_query(paths, port, Some(db_name), &sql).await?;

        let mut cols = Vec::new();
        for row in rows {
            let name = row.first().and_then(|v| v.clone()).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let data_type = row.get(1).and_then(|v| v.clone()).unwrap_or_default();
            let nullable = row
                .get(3)
                .and_then(|v| v.as_deref())
                .is_some_and(|s| s.eq_ignore_ascii_case("YES"));
            let key_type = row.get(4).and_then(|v| v.clone()).unwrap_or_default();
            let default_val = row.get(5).cloned().flatten();
            let extra = row.get(6).and_then(|v| v.clone()).unwrap_or_default();
            cols.push(ColumnMeta {
                name,
                data_type,
                nullable,
                key_type,
                default_val,
                extra,
            });
        }
        Ok(cols)
    }

    pub fn build_create_table_sql(
        table: &str,
        columns: &[CreateColumnDraft],
    ) -> Result<String, EngineError> {
        if columns.is_empty() {
            return Err(EngineError::Runtime(
                "Minimal harus ada 1 kolom untuk membuat tabel.".into(),
            ));
        }
        let q_tbl = IdentifierGuard::quote_ident(table.trim())?;
        let mut col_defs = Vec::new();
        let mut pks = Vec::new();

        for c in columns {
            let q_col = IdentifierGuard::quote_ident(c.name.trim())?;
            let safe_type = sanitize_sql_type(&c.data_type)?;
            let null_clause = if c.nullable && !c.primary_key {
                "NULL"
            } else {
                "NOT NULL"
            };
            let ai_clause = if c.auto_increment {
                " AUTO_INCREMENT"
            } else {
                ""
            };
            col_defs.push(format!("{q_col} {safe_type} {null_clause}{ai_clause}"));
            if c.primary_key {
                pks.push(q_col);
            }
        }
        if !pks.is_empty() {
            col_defs.push(format!("PRIMARY KEY ({})", pks.join(", ")));
        }

        Ok(format!(
            "CREATE TABLE {q_tbl} ({}) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;",
            col_defs.join(", ")
        ))
    }

    pub async fn create_table(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        table: &str,
        columns: &[CreateColumnDraft],
    ) -> Result<(), EngineError> {
        let sql = Self::build_create_table_sql(table, columns)?;
        let _ = Self::run_tsv_query(paths, port, Some(db_name), &sql).await?;
        Ok(())
    }

    pub async fn drop_table(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        table: &str,
    ) -> Result<(), EngineError> {
        let q_tbl = IdentifierGuard::quote_ident(table)?;
        let sql = format!("DROP TABLE {q_tbl};");
        let _ = Self::run_tsv_query(paths, port, Some(db_name), &sql).await?;
        Ok(())
    }

    pub async fn fetch_rows_paginated(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        table: &str,
        page: u32,
        page_size: u32,
        sort_col: Option<(&str, bool)>,
    ) -> Result<TablePage, EngineError> {
        let clamped_size = page_size.clamp(1, 250);
        let offset = (page as u64) * (clamped_size as u64);
        let columns = Self::describe_table(paths, port, db_name, table).await?;
        let pk_columns: Vec<String> = columns
            .iter()
            .filter(|c| c.key_type.eq_ignore_ascii_case("PRI"))
            .map(|c| c.name.clone())
            .collect();

        let q_tbl = IdentifierGuard::quote_ident(table)?;
        let (_, count_rows) = Self::run_tsv_query(
            paths,
            port,
            Some(db_name),
            &format!("SELECT COUNT(*) FROM {q_tbl};"),
        )
        .await?;
        let total_rows = count_rows
            .first()
            .and_then(|r| r.first())
            .and_then(|v| v.as_deref())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);

        let order_clause = if let Some((col, asc)) = sort_col {
            let q_col = IdentifierGuard::quote_ident(col)?;
            let dir = if asc { "ASC" } else { "DESC" };
            format!(" ORDER BY {q_col} {dir}")
        } else {
            String::new()
        };

        let select_sql =
            format!("SELECT * FROM {q_tbl}{order_clause} LIMIT {clamped_size} OFFSET {offset};");
        let (_, rows) = Self::run_tsv_query(paths, port, Some(db_name), &select_sql).await?;

        Ok(TablePage {
            database: db_name.to_string(),
            table: table.to_string(),
            columns,
            rows: cap_rows_cell_sizes(rows),
            page,
            page_size: clamped_size,
            total_rows,
            pk_columns,
        })
    }

    pub async fn insert_row(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        table: &str,
        values: &[(String, Option<String>)],
    ) -> Result<(), EngineError> {
        if values.is_empty() {
            return Err(EngineError::Runtime(
                "Tidak ada kolom yang diisi untuk Insert Row.".into(),
            ));
        }
        let q_tbl = IdentifierGuard::quote_ident(table)?;
        let mut col_names = Vec::new();
        let mut val_exprs = Vec::new();
        for (col, val) in values {
            col_names.push(IdentifierGuard::quote_ident(col)?);
            val_exprs.push(IdentifierGuard::sql_literal(val.as_deref()));
        }
        let sql = format!(
            "INSERT INTO {q_tbl} ({}) VALUES ({});",
            col_names.join(", "),
            val_exprs.join(", ")
        );
        let _ = Self::run_tsv_query(paths, port, Some(db_name), &sql).await?;
        Ok(())
    }

    pub fn build_pk_where_clause(pk_matches: &[(String, String)]) -> Result<String, EngineError> {
        if pk_matches.is_empty() {
            return Err(EngineError::Runtime(
                "Tabel ini tidak memiliki Primary Key — edit/hapus baris harus dilakukan lewat tab SQL Editor demi keamanan.".into(),
            ));
        }
        let mut parts = Vec::with_capacity(pk_matches.len());
        for (col, val) in pk_matches {
            let q_col = IdentifierGuard::quote_ident(col)?;
            let lit = IdentifierGuard::sql_literal(Some(val));
            parts.push(format!("{q_col} = {lit}"));
        }
        Ok(parts.join(" AND "))
    }

    pub async fn update_row(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        table: &str,
        edits: &[(String, Option<String>)],
        pk_matches: &[(String, String)],
    ) -> Result<(), EngineError> {
        if edits.is_empty() {
            return Ok(());
        }
        let q_tbl = IdentifierGuard::quote_ident(table)?;
        let where_clause = Self::build_pk_where_clause(pk_matches)?;
        let mut set_parts = Vec::with_capacity(edits.len());
        for (col, val) in edits {
            let q_col = IdentifierGuard::quote_ident(col)?;
            let lit = IdentifierGuard::sql_literal(val.as_deref());
            set_parts.push(format!("{q_col} = {lit}"));
        }
        let sql = format!(
            "UPDATE {q_tbl} SET {} WHERE {where_clause} LIMIT 1;",
            set_parts.join(", ")
        );
        let _ = Self::run_tsv_query(paths, port, Some(db_name), &sql).await?;
        Ok(())
    }

    pub async fn delete_row(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        table: &str,
        pk_matches: &[(String, String)],
    ) -> Result<(), EngineError> {
        let q_tbl = IdentifierGuard::quote_ident(table)?;
        let where_clause = Self::build_pk_where_clause(pk_matches)?;
        let sql = format!("DELETE FROM {q_tbl} WHERE {where_clause} LIMIT 1;");
        let _ = Self::run_tsv_query(paths, port, Some(db_name), &sql).await?;
        Ok(())
    }

    pub async fn execute_raw_sql(
        paths: &VeloxPaths,
        port: u16,
        database: Option<&str>,
        sql: &str,
    ) -> Result<RawSqlOutcome, EngineError> {
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            return Err(EngineError::Runtime("Query SQL tidak boleh kosong.".into()));
        }
        let started = Instant::now();
        let (columns, mut rows) = Self::run_tsv_query(paths, port, database, trimmed).await?;
        let elapsed_ms = started.elapsed().as_millis() as u64;

        let truncated = rows.len() > MAX_RAW_SQL_ROWS;
        if truncated {
            rows.truncate(MAX_RAW_SQL_ROWS);
        }
        let message = if columns.is_empty() {
            format!("Query berhasil dijalankan dalam {elapsed_ms} ms.")
        } else if truncated {
            format!(
                "Menampilkan {} baris pertama (dibatasi agar UI tetap ringan) · {elapsed_ms} ms.",
                rows.len()
            )
        } else {
            format!("{} baris dikembalikan · {elapsed_ms} ms.", rows.len())
        };

        Ok(RawSqlOutcome {
            columns,
            rows: cap_rows_cell_sizes(rows),
            elapsed_ms,
            truncated,
            message,
        })
    }

    /// Reads `INFORMATION_SCHEMA.COLUMNS` and `INFORMATION_SCHEMA.KEY_COLUMN_USAGE`
    /// to auto-generate a full Entity-Relationship Diagram (ERD) with layout coordinates!
    pub async fn build_erd_schema(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
    ) -> Result<ErdSchema, EngineError> {
        let db_lit = IdentifierGuard::sql_literal(Some(db_name));

        let cols_sql = format!(
            "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY \
             FROM INFORMATION_SCHEMA.COLUMNS \
             WHERE TABLE_SCHEMA = {db_lit} \
             ORDER BY TABLE_NAME, ORDINAL_POSITION;"
        );
        let (_, col_rows) = Self::run_tsv_query(paths, port, None, &cols_sql).await?;

        let fk_sql = format!(
            "SELECT CONSTRAINT_NAME, TABLE_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
             FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE \
             WHERE TABLE_SCHEMA = {db_lit} AND REFERENCED_TABLE_SCHEMA = {db_lit} AND REFERENCED_TABLE_NAME IS NOT NULL \
             ORDER BY TABLE_NAME, COLUMN_NAME;"
        );
        let (_, fk_rows) = Self::run_tsv_query(paths, port, None, &fk_sql).await?;

        let mut relations = Vec::new();
        let mut fk_set: HashSet<(String, String)> = HashSet::new();
        for row in fk_rows {
            let constraint_name = row.first().and_then(|v| v.clone()).unwrap_or_default();
            let from_table = row.get(1).and_then(|v| v.clone()).unwrap_or_default();
            let from_column = row.get(2).and_then(|v| v.clone()).unwrap_or_default();
            let to_table = row.get(3).and_then(|v| v.clone()).unwrap_or_default();
            let to_column = row.get(4).and_then(|v| v.clone()).unwrap_or_default();
            if !from_table.is_empty() && !to_table.is_empty() {
                fk_set.insert((from_table.clone(), from_column.clone()));
                relations.push(ErdRelation {
                    constraint_name,
                    from_table,
                    from_column,
                    to_table,
                    to_column,
                });
            }
        }

        let mut table_order: Vec<String> = Vec::new();
        let mut table_cols: HashMap<String, Vec<ErdColumn>> = HashMap::new();
        for row in col_rows {
            let tbl = row.first().and_then(|v| v.clone()).unwrap_or_default();
            let col = row.get(1).and_then(|v| v.clone()).unwrap_or_default();
            let dtype = row.get(2).and_then(|v| v.clone()).unwrap_or_default();
            let nullable = row
                .get(3)
                .and_then(|v| v.as_deref())
                .is_some_and(|s| s.eq_ignore_ascii_case("YES"));
            let key = row.get(4).and_then(|v| v.clone()).unwrap_or_default();
            if tbl.is_empty() || col.is_empty() {
                continue;
            }
            if !table_cols.contains_key(&tbl) {
                table_order.push(tbl.clone());
            }
            let is_pk = key.eq_ignore_ascii_case("PRI");
            let is_fk = fk_set.contains(&(tbl.clone(), col.clone()));
            table_cols.entry(tbl).or_default().push(ErdColumn {
                name: col,
                data_type: dtype,
                is_pk,
                is_fk,
                nullable,
            });
        }

        let raw_tables: Vec<(String, Vec<ErdColumn>)> = table_order
            .into_iter()
            .map(|name| {
                let cols = table_cols.remove(&name).unwrap_or_default();
                (name, cols)
            })
            .collect();

        Ok(layout_erd_schema(db_name, raw_tables, relations))
    }

    /// Streams a `.sql` dump file directly into `mariadb.exe` stdin (handles 200MB+ dumps and `DELIMITER $$`).
    pub async fn import_sql_file(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        sql_file: &Path,
    ) -> Result<(), EngineError> {
        IdentifierGuard::validate_cli_db_name(db_name)?;
        if !sql_file.is_file() {
            return Err(EngineError::Runtime(format!(
                "File SQL tidak ditemukan: {}",
                sql_file.display()
            )));
        }
        let client = Self::resolve_mysql_client(paths)?;
        let file = File::open(sql_file)?;

        let mut cmd = Command::new(&client);
        cmd.kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::from(file))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .args([
                "-u",
                "root",
                "--protocol=tcp",
                "--host=127.0.0.1",
                &format!("--port={port}"),
                "--default-character-set=utf8mb4",
                &format!("--database={db_name}"),
            ]);

        let output = tokio::time::timeout(DUMP_CMD_TIMEOUT, cmd.output())
            .await
            .map_err(|_| EngineError::Runtime("Import .sql timeout (>180 detik).".into()))??;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Self::format_mysql_error(
                &stderr,
                port,
                format!("Import .sql gagal ({})", output.status),
            ));
        }
        Ok(())
    }

    /// Streams `mariadb-dump.exe` output atomically via a temp file to `dest_file` on disk.
    pub async fn export_sql_file(
        paths: &VeloxPaths,
        port: u16,
        db_name: &str,
        dest_file: &Path,
    ) -> Result<PathBuf, EngineError> {
        IdentifierGuard::validate_cli_db_name(db_name)?;
        if let Some(parent) = dest_file.parent() {
            fs::create_dir_all(parent)?;
        }
        let dump_exe = Self::resolve_mysqldump(paths)?;
        let tmp_file = dest_file.with_extension("sql.tmp");
        let out_file = File::create(&tmp_file)?;

        let mut cmd = Command::new(&dump_exe);
        cmd.kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::piped())
            .args([
                "-u",
                "root",
                "--protocol=tcp",
                "--host=127.0.0.1",
                &format!("--port={port}"),
                "--default-character-set=utf8mb4",
                "--single-transaction",
                "--routines",
                "--triggers",
                "--",
                db_name,
            ]);

        let output = match tokio::time::timeout(DUMP_CMD_TIMEOUT, cmd.output()).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => {
                let _ = fs::remove_file(&tmp_file);
                return Err(e.into());
            }
            Err(_) => {
                let _ = fs::remove_file(&tmp_file);
                return Err(EngineError::Runtime(
                    "Export .sql timeout (>180 detik).".into(),
                ));
            }
        };

        if !output.status.success() {
            let _ = fs::remove_file(&tmp_file);
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Self::format_mysql_error(
                &stderr,
                port,
                format!("Export .sql gagal ({})", output.status),
            ));
        }
        fs::rename(&tmp_file, dest_file)?;
        Ok(dest_file.to_path_buf())
    }
}

/// Infers implicit foreign-key relationships from common naming conventions
/// (`<table_name>_id`, `id_<table_name>`, or shared non-generic PK names)
/// when explicit `FOREIGN KEY` constraints are absent (e.g., MyISAM or PHP/college schemas).
pub fn infer_implicit_erd_relations(
    raw_tables: &mut [(String, Vec<ErdColumn>)],
    relations: &mut Vec<ErdRelation>,
) {
    // Index candidate target tables by lowercase name -> (actual_name, primary_key_col)
    let mut table_pks: Vec<(String, String, String)> = Vec::new();
    for (tname, cols) in raw_tables.iter() {
        if let Some(pk) = cols
            .iter()
            .find(|c| c.is_pk)
            .or_else(|| cols.iter().find(|c| c.name.eq_ignore_ascii_case("id")))
        {
            table_pks.push((tname.to_ascii_lowercase(), tname.clone(), pk.name.clone()));
        }
    }

    let mut existing: HashSet<(String, String)> = relations
        .iter()
        .map(|r| (r.from_table.clone(), r.from_column.clone()))
        .collect();

    let match_target = |stem: &str, from_lower: &str| -> Option<(String, String)> {
        if stem.is_empty() {
            return None;
        }
        let stem_l = stem.to_ascii_lowercase();
        for (tl, actual_name, pk_col) in &table_pks {
            if tl == from_lower {
                continue;
            }
            if tl == &stem_l
                || tl == &format!("{stem_l}s")
                || tl == &format!("{stem_l}es")
                || tl == &format!("tbl_{stem_l}")
                || tl == &format!("tb_{stem_l}")
                || tl.strip_prefix("tbl_").is_some_and(|s| s == stem_l)
                || tl.strip_prefix("tb_").is_some_and(|s| s == stem_l)
            {
                return Some((actual_name.clone(), pk_col.clone()));
            }
        }
        None
    };

    for (from_table, cols) in raw_tables.iter_mut() {
        let from_lower = from_table.to_ascii_lowercase();
        for col in cols.iter_mut() {
            if col.is_pk || existing.contains(&(from_table.clone(), col.name.clone())) {
                continue;
            }
            let col_lower = col.name.to_ascii_lowercase();

            // 1. `<target>_id` (e.g., `daftar_ulang_id` -> `daftar_ulang.id`, `user_id` -> `users.id`)
            let inferred = if let Some(stem) = col_lower.strip_suffix("_id") {
                match_target(stem, &from_lower)
            // 2. `id_<target>` (e.g., `id_mahasiswa` -> `mahasiswa.id`)
            } else if let Some(stem) = col_lower.strip_prefix("id_") {
                match_target(stem, &from_lower)
            // 3. Exact match to another table's non-generic PK (e.g., `nim`, `kode_barang`)
            } else if col_lower != "id" {
                table_pks
                    .iter()
                    .find(|(tl, _, pk_col)| {
                        tl != &from_lower && pk_col.eq_ignore_ascii_case(&col.name)
                    })
                    .map(|(_, actual, pk_col)| (actual.clone(), pk_col.clone()))
            } else {
                None
            };

            if let Some((to_table, to_column)) = inferred {
                col.is_fk = true;
                existing.insert((from_table.clone(), col.name.clone()));
                relations.push(ErdRelation {
                    constraint_name: format!("auto_{}_{}", from_table, col.name),
                    from_table: from_table.clone(),
                    from_column: col.name.clone(),
                    to_table,
                    to_column,
                });
            }
        }
    }
}

/// Computes a clean, non-overlapping grid layout for an auto-generated ERD canvas.
pub fn layout_erd_schema(
    database: &str,
    mut raw_tables: Vec<(String, Vec<ErdColumn>)>,
    mut relations: Vec<ErdRelation>,
) -> ErdSchema {
    infer_implicit_erd_relations(&mut raw_tables, &mut relations);

    const CARD_W: f32 = 248.0;
    const HEADER_H: f32 = 38.0;
    const ROW_H: f32 = 24.0;
    const PAD_BOTTOM: f32 = 12.0;
    const GAP_X: f32 = 76.0;
    const GAP_Y: f32 = 44.0;
    const MARGIN: f32 = 32.0;
    const COLS_PER_ROW: usize = 3;

    let mut nodes: Vec<ErdTableNode> = Vec::with_capacity(raw_tables.len());
    let mut col_y = [MARGIN; COLS_PER_ROW];

    for (idx, (name, columns)) in raw_tables.into_iter().enumerate() {
        let col_idx = idx % COLS_PER_ROW;
        let height = HEADER_H + (columns.len().max(1) as f32) * ROW_H + PAD_BOTTOM;
        let x = MARGIN + (col_idx as f32) * (CARD_W + GAP_X);
        let y = col_y[col_idx];
        col_y[col_idx] += height + GAP_Y;

        nodes.push(ErdTableNode {
            name,
            columns,
            x,
            y,
            width: CARD_W,
            height,
        });
    }

    let used_cols = nodes.len().min(COLS_PER_ROW).max(1) as f32;
    let canvas_width =
        (MARGIN * 2.0 + used_cols * CARD_W + (used_cols - 1.0) * GAP_X + 56.0).max(760.0);
    let max_y = col_y.iter().copied().fold(360.0_f32, f32::max);
    let canvas_height = (max_y + MARGIN).max(420.0);

    ErdSchema {
        database: database.to_string(),
        tables: nodes,
        relations,
        canvas_width,
        canvas_height,
    }
}

/// Computes `(x1, y1, c1, c2, x2, y2)` Bezier coordinates for an ERD FK connector,
/// routing self-referencing and same-column edges cleanly around the right side of cards.
pub fn erd_edge_geometry(
    from_node: &ErdTableNode,
    to_node: &ErdTableNode,
    rel: &ErdRelation,
) -> (f32, f32, f32, f32, f32, f32) {
    let from_idx = from_node
        .columns
        .iter()
        .position(|c| c.name == rel.from_column)
        .unwrap_or(0);
    let to_idx = to_node
        .columns
        .iter()
        .position(|c| c.name == rel.to_column)
        .unwrap_or(0);

    let y1 = from_node.y + 38.0 + (from_idx as f32) * 24.0 + 12.0;
    let y2 = to_node.y + 38.0 + (to_idx as f32) * 24.0 + 12.0;

    let (x1, x2, c1, c2) = if from_node.name == to_node.name || (from_node.x - to_node.x).abs() < 1.0
    {
        let sx = from_node.x + from_node.width;
        let tx = to_node.x + to_node.width;
        (sx, tx, sx + 48.0, tx + 48.0)
    } else if from_node.x < to_node.x {
        let sx = from_node.x + from_node.width;
        let tx = to_node.x;
        let mid = (sx + tx) * 0.5;
        (sx, tx, mid, mid)
    } else {
        let sx = from_node.x;
        let tx = to_node.x + to_node.width;
        let mid = (sx + tx) * 0.5;
        (sx, tx, mid, mid)
    };
    (x1, y1, c1, c2, x2, y2)
}

/// Renders a standalone Monochrome Bento `.svg` ERD file suitable for coursework reports & docs.
pub fn render_erd_to_standalone_svg(schema: &ErdSchema) -> String {
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n\
         <rect width=\"100%\" height=\"100%\" fill=\"#F3F4F2\"/>\n\
         <style>text{{font-family:Inter,Segoe UI,sans-serif;}}</style>\n",
        w = schema.canvas_width,
        h = schema.canvas_height
    );

    // Draw Bezier relation curves first (behind table cards)
    for rel in &schema.relations {
        if let (Some(from_node), Some(to_node)) = (
            schema.tables.iter().find(|t| t.name == rel.from_table),
            schema.tables.iter().find(|t| t.name == rel.to_table),
        ) {
            let (x1, y1, c1, c2, x2, y2) = erd_edge_geometry(from_node, to_node, rel);
            svg.push_str(&format!(
                "<path d=\"M {x1} {y1} C {c1} {y1}, {c2} {y2}, {x2} {y2}\" fill=\"none\" stroke=\"#5C6068\" stroke-width=\"1.75\"/>\n\
                 <circle cx=\"{x1}\" cy=\"{y1}\" r=\"3.5\" fill=\"#141517\"/>\n\
                 <circle cx=\"{x2}\" cy=\"{y2}\" r=\"3.5\" fill=\"#22C55E\"/>\n"
            ));
        }
    }

    // Draw table cards
    for tbl in &schema.tables {
        svg.push_str(&format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"12\" fill=\"#FFFFFF\" stroke=\"#D4D7D3\" stroke-width=\"1\"/>\n\
             <rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"36\" rx=\"12\" fill=\"#16171A\"/>\n\
             <text x=\"{tx}\" y=\"{ty}\" fill=\"#FFFFFF\" font-size=\"13\" font-weight=\"600\">{name}</text>\n",
            x = tbl.x,
            y = tbl.y,
            w = tbl.width,
            h = tbl.height,
            tx = tbl.x + 12.0,
            ty = tbl.y + 23.0,
            name = escape_xml(&tbl.name),
        ));

        for (i, col) in tbl.columns.iter().enumerate() {
            let cy = tbl.y + 38.0 + (i as f32) * 24.0 + 16.0;
            let badge = match (col.is_pk, col.is_fk) {
                (true, true) => "PK/FK ",
                (true, false) => "PK ",
                (false, true) => "FK ",
                (false, false) => "",
            };
            svg.push_str(&format!(
                "<text x=\"{lx}\" y=\"{cy}\" fill=\"#141517\" font-size=\"11.5\">{badge}{cname}</text>\n\
                 <text x=\"{rx}\" y=\"{cy}\" text-anchor=\"end\" fill=\"#7B8088\" font-size=\"10.5\">{dtype}</text>\n",
                lx = tbl.x + 12.0,
                rx = tbl.x + tbl.width - 12.0,
                cname = escape_xml(&col.name),
                dtype = escape_xml(&col.data_type),
            ));
        }
    }

    svg.push_str("</svg>\n");
    svg
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

const ALLOWED_SQL_BASE_TYPES: &[&str] = &[
    "TINYINT",
    "SMALLINT",
    "MEDIUMINT",
    "INT",
    "INTEGER",
    "BIGINT",
    "DECIMAL",
    "NUMERIC",
    "FLOAT",
    "DOUBLE",
    "BIT",
    "BOOLEAN",
    "BOOL",
    "CHAR",
    "VARCHAR",
    "BINARY",
    "VARBINARY",
    "TINYBLOB",
    "BLOB",
    "MEDIUMBLOB",
    "LONGBLOB",
    "TINYTEXT",
    "TEXT",
    "MEDIUMTEXT",
    "LONGTEXT",
    "DATE",
    "DATETIME",
    "TIMESTAMP",
    "TIME",
    "YEAR",
    "JSON",
    "UUID",
];

fn sanitize_sql_type(raw: &str) -> Result<String, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(EngineError::Runtime("Tipe data kolom tidak valid.".into()));
    }

    // Parse: BASE_TYPE [ ( digits [, digits] ) ] [ UNSIGNED | ZEROFILL ]*
    let (base_and_args, rest_after_args) = if let Some(open_idx) = trimmed.find('(') {
        let close_idx = trimmed.find(')').ok_or_else(|| {
            EngineError::Runtime(format!("Tipe data kolom tidak valid: {trimmed}"))
        })?;
        if close_idx < open_idx {
            return Err(EngineError::Runtime(format!(
                "Tipe data kolom tidak valid: {trimmed}"
            )));
        }
        let base = trimmed[..open_idx].trim();
        let inner = trimmed[open_idx + 1..close_idx].trim();
        let after = trimmed[close_idx + 1..].trim();

        let dims: Vec<&str> = inner.split(',').map(str::trim).collect();
        if dims.is_empty()
            || dims.len() > 2
            || !dims
                .iter()
                .all(|d| !d.is_empty() && d.len() <= 5 && d.chars().all(|c| c.is_ascii_digit()))
        {
            return Err(EngineError::Runtime(format!(
                "Parameter ukuran tipe data tidak valid: {trimmed}"
            )));
        }
        ((base, Some(dims.join(","))), after)
    } else {
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let base = parts.next().unwrap_or("").trim();
        let after = parts.next().unwrap_or("").trim();
        ((base, None), after)
    };

    let base_upper = base_and_args.0.to_ascii_uppercase();
    if !ALLOWED_SQL_BASE_TYPES.contains(&base_upper.as_str()) {
        return Err(EngineError::Runtime(format!(
            "Tipe data SQL tidak didukung: {}",
            base_and_args.0
        )));
    }

    let mut modifiers = Vec::new();
    for tok in rest_after_args.split_whitespace() {
        let up = tok.to_ascii_uppercase();
        if matches!(up.as_str(), "UNSIGNED" | "ZEROFILL") {
            modifiers.push(up);
        } else {
            return Err(EngineError::Runtime(format!(
                "Modifier tipe data tidak diizinkan: {tok}"
            )));
        }
    }

    let mut normalized = match base_and_args.1 {
        Some(args) => format!("{base_upper}({args})"),
        None => base_upper,
    };
    if !modifiers.is_empty() {
        normalized.push(' ');
        normalized.push_str(&modifiers.join(" "));
    }
    Ok(normalized)
}

fn unescape_mysql_batch_cell(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    let mut chars = cell.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn cap_rows_cell_sizes(rows: Vec<Vec<Option<String>>>) -> Vec<Vec<Option<String>>> {
    rows.into_iter()
        .map(|row| {
            row.into_iter()
                .map(|cell| {
                    cell.map(|s| {
                        if s.len() <= MAX_CELL_PREVIEW_BYTES {
                            s
                        } else {
                            let mut end = MAX_CELL_PREVIEW_BYTES;
                            while end > 0 && !s.is_char_boundary(end) {
                                end -= 1;
                            }
                            format!("{}… [truncated]", &s[..end])
                        }
                    })
                })
                .collect()
        })
        .collect()
}

pub fn parse_mysql_tsv(raw: &str) -> (Vec<String>, Vec<Vec<Option<String>>>) {
    let mut lines = raw.lines();
    let Some(header_line) = lines.next() else {
        return (Vec::new(), Vec::new());
    };
    let columns: Vec<String> = header_line
        .split('\t')
        .map(unescape_mysql_batch_cell)
        .collect();
    let mut rows = Vec::new();
    for line in lines {
        if line.is_empty() && columns.len() > 1 {
            continue;
        }
        let cells: Vec<Option<String>> = line
            .split('\t')
            .map(|cell| {
                if cell == "\\N" || cell == "NULL" {
                    None
                } else {
                    Some(unescape_mysql_batch_cell(cell))
                }
            })
            .collect();
        rows.push(cells);
    }
    (columns, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_new_db_names_and_safely_quotes_reserved_or_backtick_identifiers() {
        assert!(IdentifierGuard::validate_new_db_name("kampus_db_2026").is_ok());
        assert!(IdentifierGuard::validate_new_db_name("bad; DROP DATABASE mysql").is_err());
        assert!(IdentifierGuard::validate_new_db_name("mysql").is_err());

        assert_eq!(IdentifierGuard::quote_ident("order").unwrap(), "`order`");
        assert_eq!(
            IdentifierGuard::quote_ident("weird`name").unwrap(),
            "`weird``name`"
        );
        assert!(IdentifierGuard::quote_ident("bad\0nul").is_err());
    }

    #[test]
    fn builds_safe_create_table_sql_and_requires_pk_for_row_mutations() {
        let sql = DbStudio::build_create_table_sql(
            "mahasiswa",
            &[
                CreateColumnDraft {
                    name: "id".into(),
                    data_type: "INT".into(),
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
            ],
        )
        .unwrap();
        assert!(sql.contains("CREATE TABLE `mahasiswa`"));
        assert!(sql.contains("PRIMARY KEY (`id`)"));

        assert!(DbStudio::build_pk_where_clause(&[]).is_err());
        let where_sql =
            DbStudio::build_pk_where_clause(&[("id".into(), "42".into())]).unwrap();
        assert_eq!(where_sql, "`id` = '42'");
    }

    #[test]
    fn parses_mysql_tsv_with_nulls_and_lays_out_erd_with_svg_export() {
        let tsv = "id\tnama\tcatatan\n1\tEka\t\\N\n2\tBudi\tAktif\n";
        let (cols, rows) = parse_mysql_tsv(tsv);
        assert_eq!(cols, vec!["id", "nama", "catatan"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][2], None);
        assert_eq!(rows[1][2].as_deref(), Some("Aktif"));

        let schema = layout_erd_schema(
            "kampus_db",
            vec![
                (
                    "users".into(),
                    vec![ErdColumn {
                        name: "id".into(),
                        data_type: "bigint".into(),
                        is_pk: true,
                        is_fk: false,
                        nullable: false,
                    }],
                ),
                (
                    "pengajuan".into(),
                    vec![
                        ErdColumn {
                            name: "id".into(),
                            data_type: "bigint".into(),
                            is_pk: true,
                            is_fk: false,
                            nullable: false,
                        },
                        ErdColumn {
                            name: "user_id".into(),
                            data_type: "bigint".into(),
                            is_pk: false,
                            is_fk: true,
                            nullable: false,
                        },
                    ],
                ),
            ],
            vec![ErdRelation {
                constraint_name: "fk_pengajuan_user".into(),
                from_table: "pengajuan".into(),
                from_column: "user_id".into(),
                to_table: "users".into(),
                to_column: "id".into(),
            }],
        );
        assert_eq!(schema.tables.len(), 2);
        assert_eq!(schema.relations.len(), 1);
        let svg = render_erd_to_standalone_svg(&schema);
        assert!(svg.contains("<svg"));
        assert!(svg.contains("pengajuan"));
        assert!(svg.contains("<path d=\"M "));
    }

    #[test]
    fn blocks_ddl_and_cli_flag_injection_and_unescapes_batch_tsv_safely() {
        // Strict SQL type allowlist blocks DDL injection
        assert_eq!(sanitize_sql_type("varchar(120)").unwrap(), "VARCHAR(120)");
        assert_eq!(
            sanitize_sql_type("decimal(10, 2) unsigned").unwrap(),
            "DECIMAL(10,2) UNSIGNED"
        );
        assert!(sanitize_sql_type("INT, injected INT").is_err());
        assert!(sanitize_sql_type("INT) ENGINE=InnoDB AS SELECT 1").is_err());
        assert!(sanitize_sql_type("EVILTYPE(5)").is_err());

        // CLI flag injection guard
        assert!(IdentifierGuard::validate_cli_db_name("--init-command=SELECT 1").is_err());
        assert!(IdentifierGuard::validate_cli_db_name("ok_db").is_ok());

        // Batch TSV unescaping preserves literal newlines, tabs, backslashes, and \\N
        let batch_tsv = "id\tnotes\n1\tline1\\nline2\\tcol\\N\n2\t\\\\N\n3\t\\N\n";
        let (cols, rows) = parse_mysql_tsv(batch_tsv);
        assert_eq!(cols, vec!["id", "notes"]);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0][1].as_deref(),
            Some("line1\nline2\tcol\\N")
        );
        assert_eq!(rows[1][1].as_deref(), Some("\\N"));
        assert_eq!(rows[2][1], None);

        // Single-column empty string row is preserved
        let single_col = "label\n\nhello\n";
        let (scols, srows) = parse_mysql_tsv(single_col);
        assert_eq!(scols, vec!["label"]);
        assert_eq!(srows.len(), 2);
        assert_eq!(srows[0][0].as_deref(), Some(""));
        assert_eq!(srows[1][0].as_deref(), Some("hello"));
    }

    #[test]
    fn erd_routes_self_referencing_fk_out_right_edge_and_renders_pk_fk_badge() {
        let schema = layout_erd_schema(
            "org_db",
            vec![(
                "employees".into(),
                vec![
                    ErdColumn {
                        name: "id".into(),
                        data_type: "bigint".into(),
                        is_pk: true,
                        is_fk: true,
                        nullable: false,
                    },
                    ErdColumn {
                        name: "manager_id".into(),
                        data_type: "bigint".into(),
                        is_pk: false,
                        is_fk: true,
                        nullable: true,
                    },
                ],
            )],
            vec![ErdRelation {
                constraint_name: "fk_mgr".into(),
                from_table: "employees".into(),
                from_column: "manager_id".into(),
                to_table: "employees".into(),
                to_column: "id".into(),
            }],
        );
        let node = &schema.tables[0];
        let (x1, _y1, c1, c2, x2, _y2) = erd_edge_geometry(node, node, &schema.relations[0]);
        assert!((x1 - (node.x + node.width)).abs() < 0.1);
        assert!((x2 - (node.x + node.width)).abs() < 0.1);
        assert!(c1 > x1 && c2 > x2);

        let svg = render_erd_to_standalone_svg(&schema);
        assert!(svg.contains("PK/FK id"));
        assert_eq!(escape_xml("a'b<\x07c"), "a&apos;b&lt;c");
    }

    #[test]
    fn erd_auto_infers_relations_from_table_id_and_id_table_conventions() {
        let schema = layout_erd_schema(
            "kampus_db",
            vec![
                (
                    "daftar_ulang".into(),
                    vec![ErdColumn {
                        name: "id".into(),
                        data_type: "int(11)".into(),
                        is_pk: true,
                        is_fk: false,
                        nullable: false,
                    }],
                ),
                (
                    "pengurusan".into(),
                    vec![
                        ErdColumn {
                            name: "id".into(),
                            data_type: "int(11)".into(),
                            is_pk: true,
                            is_fk: false,
                            nullable: false,
                        },
                        ErdColumn {
                            name: "daftar_ulang_id".into(),
                            data_type: "int(11)".into(),
                            is_pk: false,
                            is_fk: false,
                            nullable: false,
                        },
                    ],
                ),
            ],
            vec![],
        );

        assert_eq!(schema.relations.len(), 1);
        assert_eq!(schema.relations[0].from_table, "pengurusan");
        assert_eq!(schema.relations[0].from_column, "daftar_ulang_id");
        assert_eq!(schema.relations[0].to_table, "daftar_ulang");
        assert_eq!(schema.relations[0].to_column, "id");
        assert!(schema.tables[1].columns[1].is_fk);
    }
}
