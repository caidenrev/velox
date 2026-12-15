# Velox Milestone 4 (Quick Database Viewer & `.sql` Transfer) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver Velox's native Rust Quick Database Viewer ("phpMyAdmin replacement"): 1-click MariaDB database creation wired directly into project setup & `.env` Sync, schema/table explorer, 100-row paginated table browser with primary-key-safe row insert/edit/delete, ad-hoc SQL query runner, and streaming `.sql` dump import/export.

**Architecture:** Adds `db_studio` to `velox-engine` backed by `sqlx::mysql::MySqlPool` connecting directly to Velox's local MariaDB (`127.0.0.1:<mariadb_port>`). All dynamic identifiers (database, table, and column names) pass through `IdentifierGuard` backtick validation while row values use parameterized SQL bindings; large `.sql` dumps stream asynchronously through `mysql.exe` and `mariadb-dump.exe` (`mysqldump.exe`) child pipes so multi-hundred-megabyte coursework dumps never load into heap memory. `velox-ui` replaces the `Database` placeholder tab with a 12-column Monochrome Bento database studio.

**Tech Stack:** Rust (`sqlx` with `mysql` + `runtime-tokio-rustls`, `tokio`, `serde_json`, `dioxus` 0.6).

**Spec:** `docs/superpowers/specs/2026-12-15-rust-local-dev-server-design.md` (Milestone 4 of 4; completes Velox v1).

## Global Constraints

- Zero PHP or phpMyAdmin requirement: database browsing, row CRUD, and SQL queries run directly from Rust over `sqlx`.
- Paginated data grids default to `100` rows per page (`LIMIT 100 OFFSET N`) and ad-hoc `SELECT` results cap display at `500` rows with a truncation notice so WebView2 memory stays flat.
- Row `UPDATE` and `DELETE` in the UI grid are allowed **only** on tables with at least one Primary Key column (`has_primary_key == true`); keyless tables render in read-only grid mode with a clear notice directing edits to the SQL Query tab.
- `.sql` Import and Export stream directly via portable `bin/mariadb/current/bin/mysql.exe` and `mariadb-dump.exe` (`mysqldump.exe` fallback) with `CREATE_NO_WINDOW`.
- UI adheres to Monochrome Bento tokens (`ui-sample.html`: `#F3F4F2` / `#111214`, `rounded-[22px]` cards, `tabular-nums` on row counts, offsets, and query execution ms).

## Review Focus

1. **SQL injection or broken queries via unusual database/table/column names** (e.g., `order-items`, reserved words like `order` / `group`, or malicious backtick injection ``users`; DROP TABLE--``) — `IdentifierGuard::quote_ident` must reject NUL/control characters and escape internal backticks as `` `` `` while wrapping identifiers in backticks, and `create_database` must restrict new DB names to `^[a-zA-Z0-9_]{1,64}$` (pinned in Task 1).
2. **Tables containing `NULL`, binary `BLOB`, `DATETIME`, or `DECIMAL` columns decoded dynamically via `sqlx::mysql::MySqlRow`** — `RowValueDecoder` must format arbitrary MySQL column types (`VARCHAR`, `INT`, `BIGINT`, `DECIMAL`, `DATETIME`, `JSON`, `BLOB` → `<BLOB N bytes>`, `NULL` → `None`) without panicking on `try_get::<String, _>` type mismatches (pinned in Task 1).
3. **Mutating a table that has no Primary Key (or composite Primary Key)** — `DbStudio::build_pk_where_clause` must support single and composite Primary Keys via parameterized `?` bindings and return `EngineError::MissingPrimaryKey` when `pk_columns.is_empty()` so an accidental `DELETE` never wipes duplicate rows (pinned in Task 2).
4. **Ad-hoc SQL runner executing `SELECT * FROM huge_log_table` returning 1,000,000 rows** — `DbStudio::execute_raw_sql` must stream rows via `sqlx::Executor::fetch` and stop after `500` rows (`truncated: true`) instead of calling `fetch_all` and exhausting RAM (pinned in Task 2).
5. **Importing a 200 MB `.sql` dump file containing `DELIMITER $$` triggers/views** — `SqlDumpTransfer::import_sql_file` must pipe the file handle directly into `mysql.exe --default-character-set=utf8mb4` stdin rather than splitting on `;` in Rust, and surface `stderr` lines cleanly if the `.sql` dump contains an error (pinned in Task 2).

---

## File Structure

- `crates/velox-engine/src/db_studio.rs` — `IdentifierGuard`, `DbConnectionConfig`, `ColumnMeta`, `TableSummary`, `TablePage`, `RawSqlOutcome`, `RowValueDecoder`, `DbStudio` (`sqlx::MySqlPool` schema & CRUD engine), and `SqlDumpTransfer` (streaming `mysql.exe` / `mariadb-dump.exe` pipes).
- `crates/velox-engine/src/ipc.rs` — Extended IPC commands (`ListDatabases`, `CreateDatabase`, `ListTables`, `FetchTablePage`, `InsertTableRow`, `UpdateTableRow`, `DeleteTableRow`, `ExecuteRawSql`, `ImportSqlDump`, `ExportSqlDump`) and updated `AddProject` option `create_database: bool`.
- `crates/velox-ui/src/views/database.rs` — 12-column Monochrome Bento Database Studio (`col-span-3` DB & Table sidebar + `+ New DB`; `col-span-9` `Rows` / `Structure` / `SQL Query` workspace, pagination bar, row insert/edit slide-over drawer, and `.sql` Import/Export controls).

---

### Task 1: `IdentifierGuard`, Dynamic MySQL Value Decoder & Paginated Schema/Table Inspector

**Files:**
- Create: `crates/velox-engine/src/db_studio.rs`
- Modify: `crates/velox-engine/src/error.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/Cargo.toml`

**Interfaces:**
- Consumes: `VeloxPaths`, `AppSettings`, `EngineError` (M1 Task 1).
- Produces:
  - `velox_engine::db_studio::{IdentifierGuard, DbConnectionConfig, TableSummary, ColumnMeta, TablePage, DbStudio}`:
    - `IdentifierGuard::validate_new_db_name(name: &str) -> Result<(), EngineError>`
    - `IdentifierGuard::quote_ident(ident: &str) -> Result<String, EngineError>`
    - `DbStudio::connect(cfg: &DbConnectionConfig, database: Option<&str>) -> Result<Self, EngineError>`
    - `DbStudio::list_databases(&self) -> Result<Vec<String>, EngineError>`
    - `DbStudio::create_database(&self, db_name: &str) -> Result<(), EngineError>`
    - `DbStudio::list_tables(&self, db_name: &str) -> Result<Vec<TableSummary>, EngineError>`
    - `DbStudio::describe_table(&self, db_name: &str, table: &str) -> Result<Vec<ColumnMeta>, EngineError>`
    - `DbStudio::fetch_rows_paginated(&self, db_name: &str, table: &str, page: u32, page_size: u32, sort_col: Option<(&str, bool)>) -> Result<TablePage, EngineError>`

- [ ] **Step 1: Write failing tests for identifier quoting/validation, pagination math, and dynamic column formatting**

Add unit tests in `crates/velox-engine/src/db_studio.rs`:

```rust
#[test]
fn validates_new_db_names_and_safely_quotes_reserved_or_backtick_identifiers() {
    assert!(IdentifierGuard::validate_new_db_name("kampus_db_2026").is_ok());
    assert!(IdentifierGuard::validate_new_db_name("bad; DROP DATABASE mysql").is_err());

    assert_eq!(IdentifierGuard::quote_ident("order").unwrap(), "`order`");
    assert_eq!(IdentifierGuard::quote_ident("weird`name").unwrap(), "`weird``name`");
    assert!(IdentifierGuard::quote_ident("bad\0nul").is_err());
}

#[test]
fn formats_null_utf8_and_binary_blob_cells_cleanly() {
    assert_eq!(RowValueDecoder::format_raw_bytes(None, "VARCHAR"), None);
    assert_eq!(RowValueDecoder::format_raw_bytes(Some(b"Rizky"), "VARCHAR"), Some("Rizky".into()));
    assert_eq!(
        RowValueDecoder::format_raw_bytes(Some(&[0xff, 0x00, 0xfe, 0x01]), "BLOB"),
        Some("<BLOB 4 bytes>".into())
    );
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine db_studio`
Expected: FAIL.

- [ ] **Step 3: Implement `IdentifierGuard`, `RowValueDecoder`, and `DbStudio` read/schema methods**

Create `CREATE DATABASE IF NOT EXISTS <quoted> CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci`. Filter system schemas (`information_schema`, `performance_schema`, `sys`) into a collapsible group or bottom of `list_databases`. Decode cells safely from `MySqlRow` raw value slices (`ValueRef::is_null()`, `type_info().name()`, UTF-8 string fallback vs `<BLOB N bytes>`) so numeric, date, JSON, and text columns never fail runtime type checks. Clamp `page_size` to `1..=250` (default `100`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine db_studio`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-engine
git commit -m "feat(db-studio): add safe SQL identifier guard, dynamic row decoder, and paginated table inspector"
```

---

### Task 2: Composite-PK Row CRUD, Bounded Ad-Hoc SQL Runner & Streaming `.sql` Import/Export

**Files:**
- Modify: `crates/velox-engine/src/db_studio.rs`
- Modify: `crates/velox-engine/src/lib.rs`

**Interfaces:**
- Consumes: `IdentifierGuard`, `DbConnectionConfig`, `ColumnMeta`, `DbStudio` (Task 1), `VeloxPaths` (M1 Task 1), `EnvSync` (M2 Task 2).
- Produces:
  - `velox_engine::db_studio::{PkMatch, RowMutation, RawSqlOutcome, SqlDumpTransfer}`:
    - `DbStudio::build_update_sql(table: &str, edits: &[(String, Option<String>)], pk: &[PkMatch]) -> Result<(String, Vec<Option<String>>), EngineError>`
    - `DbStudio::insert_row(&self, table: &str, values: &[(String, Option<String>)]) -> Result<u64, EngineError>`
    - `DbStudio::update_row_by_pk(&self, table: &str, edits: &[(String, Option<String>)], pk: &[PkMatch]) -> Result<u64, EngineError>`
    - `DbStudio::delete_row_by_pk(&self, table: &str, pk: &[PkMatch]) -> Result<u64, EngineError>`
    - `DbStudio::execute_raw_sql(&self, sql: &str, max_rows: usize) -> Result<RawSqlOutcome, EngineError>`
    - `SqlDumpTransfer::import_sql_file(mariadb_bin_dir: &Path, cfg: &DbConnectionConfig, db_name: &str, sql_file: &Path) -> Result<(), EngineError>`
    - `SqlDumpTransfer::export_sql_file(mariadb_bin_dir: &Path, cfg: &DbConnectionConfig, db_name: &str, dest_file: &Path) -> Result<(), EngineError>`

- [ ] **Step 1: Write failing tests for composite-PK parameterized query builder, missing-PK rejection, and `.sql` binary resolution**

Add unit tests in `crates/velox-engine/src/db_studio.rs`:

```rust
#[test]
fn rejects_row_mutation_without_primary_key_and_supports_composite_pk_bindings() {
    let err = DbStudio::build_update_sql("logs", &[("msg".into(), Some("hi".into()))], &[]);
    assert!(matches!(err, Err(EngineError::MissingPrimaryKey)));

    let (sql, binds) = DbStudio::build_update_sql(
        "krs_mahasiswa",
        &[("nilai".into(), Some("A".into()))],
        &[
            PkMatch { column: "nim".into(), value: "240101".into() },
            PkMatch { column: "kode_mk".into(), value: "IF102".into() },
        ],
    ).unwrap();

    assert_eq!(sql, "UPDATE `krs_mahasiswa` SET `nilai` = ? WHERE `nim` = ? AND `kode_mk` = ? LIMIT 1");
    assert_eq!(binds.len(), 3);
}
```

Also test `SqlDumpTransfer::resolve_dump_binaries` preferring `mariadb-dump.exe` and falling back to `mysqldump.exe` inside `bin/mariadb/current/bin/` or `bin/mariadb/current/`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine db_studio`
Expected: FAIL.

- [ ] **Step 3: Implement PK-safe row CRUD, streaming 500-row-capped `execute_raw_sql`, `.sql` transfer, and project-creation auto-DB hook**

- Use `futures_util::StreamExt` on `sqlx::raw_sql(sql).fetch(&self.pool)` in `execute_raw_sql`, stopping once `rows.len() == max_rows` (`500`) and setting `truncated = true`, while recording `elapsed_ms` and `rows_affected` for `INSERT`/`UPDATE`/`DELETE`/`ALTER` statements.
- In `SqlDumpTransfer`, pass `Stdio::from(std::fs::File::open(sql_file)?)` as `stdin` to `mysql.exe` (for import) and `Stdio::from(std::fs::File::create(dest_file)?)` as `stdout` to `mariadb-dump.exe` (for export) with `CREATE_NO_WINDOW`.
- Update `VeloxEngine::add_project` so when `create_database == true` and MariaDB is running, it calls `DbStudio::create_database(&slug_db)` before `EnvSync::sync_project_env`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine db_studio`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-engine
git commit -m "feat(db-studio): add PK-safe row CRUD, bounded SQL runner, and streaming .sql import/export"
```

---

### Task 3: Monochrome Bento Quick Database Viewer UI (`velox-ui`) & Full v1 Integration

**Files:**
- Modify: `crates/velox-engine/src/ipc.rs`
- Create: `crates/velox-ui/src/views/database.rs`
- Modify: `crates/velox-ui/src/views/projects.rs`
- Modify: `crates/velox-ui/src/views/mod.rs`
- Modify: `crates/velox-ui/src/lib.rs`

**Interfaces:**
- Consumes: `TableSummary`, `ColumnMeta`, `TablePage`, `PkMatch`, `RawSqlOutcome`, `DbStudio`, `SqlDumpTransfer` (Tasks 1–2), `IpcClient` (M1 Task 5).
- Produces:
  - Extended `IpcRequest` / `IpcResponse` variants for all DB Studio operations
  - `velox_ui::views::database::DatabaseView`

- [ ] **Step 1: Write failing tests for DB Studio IPC serialization and `DatabaseView` SSR render**

Add unit tests in `crates/velox-ui/src/views/database.rs` verifying `DatabaseView` renders the database sidebar (`+ New DB`), `Rows` / `Structure` / `SQL Query` segmented pills, `Import .sql` / `Export .sql` action pills, pagination controls (`100 / page`), and the read-only notice banner when `has_primary_key == false`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-ui`
Expected: FAIL.

- [ ] **Step 3: Wire DB Studio IPC commands and implement `DatabaseView`**

Build `DatabaseView` in `crates/velox-ui/src/views/database.rs` following `ui-sample.html` Monochrome Bento styling:
- `lg:col-span-3` card: Connection status pill (`MariaDB :3306 ●`), inline `+ Create Database` input, database dropdown, and searchable table list with `tabular-nums` row-count badges.
- `lg:col-span-9` card:
  - Header bar: Active table title, segmented pill switcher (`Rows` | `Structure` | `SQL Query`), and right action pills (`+ Insert Row`, `Import .sql`, `Export .sql`).
  - `Rows` mode: Crisp scrollable table (`100` rows/page, `Prev` / `Next` pills), `NULL` rendered as muted pill badge, click row to open Edit slide-over drawer (or Delete confirmation) when `has_primary_key` is true.
  - `Structure` mode: Column name, type, nullable, PK badge, default value table.
  - `SQL Query` mode: Monospace SQL editor + `Run Query` dark pill button + elapsed `ms` / rows result grid.
- Add a `[DB]` quick-jump button on PHP/Laravel project cards in `ProjectsView` that opens `ActiveTab::Database` pre-selected to `project.db_name`.

- [ ] **Step 4: Run full workspace test suite and release build check**

Run: `cargo test --workspace`
Expected: PASS (entire v1 test suite green across Milestones 1–4).

Run: `cargo build --workspace`
Expected: `Finished` cleanly.

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine crates/velox-ui
git commit -m "feat(ui): implement Monochrome Bento Quick Database Viewer and project DB quick-jump"
```
