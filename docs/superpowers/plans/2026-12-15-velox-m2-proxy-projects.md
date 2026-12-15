# Velox Milestone 2 (Pure-Rust `.test` Proxy, FastCGI PHP, Next.js Sleep/Wake & Projects Board) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver Velox's core web server engine and Projects Kanban board: pure-Rust HTTP/HTTPS `*.test` reverse proxy with local Root CA & Windows `hosts` management, native FastCGI execution for PHP/Laravel, WebSocket-capable reverse proxy with On-Demand Sleep/Wake for Next.js/React, non-destructive `.env` Sync, and the 3-column Projects UI view.

**Architecture:** Extends `velox-engine` with five focused modules (`projects`, `env_sync`, `net_trust`, `fastcgi`, `proxy`) sitting on top of Milestone 1's `VeloxPaths`, `JobSupervisor`, and `LogHub`. `hyper` + `tokio-rustls` terminate HTTP/HTTPS on `:80`/`:443`, routing PHP/Laravel requests through static-file + FastCGI resolution (`127.0.0.1:9000`) and proxying JS projects (including HMR WebSockets) to deterministic internal ports (`4100..4999`) controlled by an idle-reaper Sleep/Wake state machine. `velox-ui` replaces the `Projects` placeholder tab with the Monochrome Bento 3-column board (`Awake`, `Sleeping`, `Stopped`) from View 3 of `ui-sample.html`.

**Tech Stack:** Rust (`tokio`, `hyper` 1.x, `hyper-util`, `http-body-util`, `tokio-rustls`, `rustls`, `rcgen`, `mime_guess`, `bytes`, `dioxus` 0.6).

**Spec:** `docs/superpowers/specs/2026-12-15-rust-local-dev-server-design.md` (Milestone 2 of 4; builds on `docs/superpowers/plans/2026-12-15-velox-m1-core-shell.md`).

## Global Constraints

- Platform: Windows 10 / Windows 11 (`x86_64`); main app runs non-elevated, invoking UAC (`--elevated-net-setup`) strictly when updating `# BEGIN VELOX` / `# END VELOX` in `C:\Windows\System32\drivers\etc\hosts` or trusting `velox-root-ca.pem`.
- Zero Apache or Nginx binaries: Rust directly serves static files, speaks FastCGI to `php-cgi.exe`, and proxies HTTP + WebSockets to Node/Next.js/Vite.
- Multiple Next.js/React projects must never collide on `:3000` — each receives a unique internal port (`4100..4999`) injected via `PORT` (and `--port` when Vite is detected).
- `.env` Sync must preserve comments, blank lines, quote style, and unrelated keys, creating `.env` from `.env.example` when `.env` does not exist.
- UI adheres strictly to Monochrome Bento tokens (`ui-sample.html` View 3 Kanban board: `#E9EBEA` light / `#18191C` dark column wells, `#FFFFFF` / `#202226` project cards, `rounded-[20px]` / `rounded-[16px]`, `tabular-nums`).

## Review Focus

1. **Path traversal (`GET /../../Windows/win.ini` or encoded `/%2e%2e/`) on PHP/static host routing** — docroot path resolver must canonicalize/clean segments and reject any path escaping `<project.docroot>` with `400`/`404` before touching disk or FastCGI (pinned in Task 3).
2. **Preserving user's existing custom entries and CRLF line endings in Windows `hosts` file** — `HostsFileEditor::apply_velox_block` must only replace lines inside `# BEGIN VELOX` .. `# END VELOX` and leave Docker/WSL/user hosts lines byte-for-byte intact (pinned in Task 2).
3. **`.env` values containing `=`, `#` inside quotes, or inline comments** (e.g., `APP_KEY=base64:abc=def=`, `APP_NAME="Toko #1"`) — `EnvSync` must update only targeted key prefixes without corrupting `base64:...=` values or stripping quoted `#` characters (pinned in Task 2).
4. **Concurrent browser tabs hitting a `Sleeping` Next.js domain simultaneously** — `SleepWakeController` must coalesce concurrent wake requests under an per-project async lock so `npm run dev` is spawned **once**, not 5 duplicate Node trees fighting for the same port (pinned in Task 4).
5. **Non-HTML `fetch` / XHR API request hitting a `Sleeping` JS backend** — requests without `Accept: text/html` must receive `503 Service Unavailable` with `Retry-After: 2` JSON error (while still triggering wake) instead of returning HTML splash markup that breaks `res.json()` (pinned in Task 4).

---

## File Structure

- `crates/velox-engine/src/projects.rs` — `ProjectStack`, `ProjectRunState`, `ProjectRecord`, `StackDetector` (Laravel, Plain PHP, Next.js, React/Vite, Node), deterministic port allocator (`4100..4999`), and `ProjectStore` atomic JSON persistence.
- `crates/velox-engine/src/env_sync.rs` — Line-preserving `.env` parser/updater and `.env.example` bootstrapper.
- `crates/velox-engine/src/net_trust.rs` — `CertManager` (`rcgen` local Root CA + dynamic `ResolvesServerCert` per `*.test` SNI with disk cache) and `HostsFileEditor` fenced-block updater.
- `crates/velox-engine/src/fastcgi.rs` — Safe docroot path/front-controller resolver (`index.php` fallback) and pure-Rust FastCGI client (`FCGI_BEGIN_REQUEST`, `FCGI_PARAMS`, `FCGI_STDIN`, `FCGI_STDOUT`, `FCGI_STDERR`).
- `crates/velox-engine/src/proxy.rs` — `SleepWakeController` (single-flight wake + idle reaper + Bento wake splash HTML) and `ReverseProxyServer` (`hyper` HTTP `:80` + `tokio-rustls` HTTPS `:443` + bidirectional WebSocket upgrade tunneling).
- `crates/velox-engine/src/ipc.rs` — Extended `IpcRequest` / `IpcResponse` / `EngineSnapshot` variants for project CRUD, wake/sleep/stop, `.env` sync, and SSL/hosts trust trigger.
- `crates/velox-app/src/elevated.rs` — CLI handler for `velox.exe --elevated-net-setup` + `ShellExecuteExW` (`"runas"`) launcher from non-admin daemon.
- `crates/velox-ui/src/views/projects.rs` — Monochrome Bento 3-column Projects Board (`Running / Awake`, `Sleeping (On-Demand)`, `Stopped`), stack filter pills, and `+ Add Project` modal.

---

### Task 1: Project Registry, Stack Auto-Detector & Deterministic Port Allocator

**Files:**
- Create: `crates/velox-engine/src/projects.rs`
- Modify: `crates/velox-engine/src/lib.rs`

**Interfaces:**
- Consumes: `EngineError`, `VeloxPaths` (M1 Task 1).
- Produces:
  - `velox_engine::projects::{ProjectStack, ProjectRunState, ProjectRecord, DetectedProject, StackDetector, ProjectStore}`:
    - `ProjectStack { Laravel, PlainPhp, NextJs, ReactVite, NodeCustom }`
    - `ProjectRunState { Stopped, Sleeping, Waking, Running { pid: u32, internal_port: u16 }, Failed(String) }`
    - `StackDetector::detect(project_dir: &Path) -> Result<DetectedProject, EngineError>`
    - `ProjectStore::allocate_internal_port(existing: &[ProjectRecord]) -> u16` (allocates lowest unused port in `4100..=4999`)
    - `ProjectStore::load_or_recover(config_dir: &Path) -> Result<Vec<ProjectRecord>, EngineError>`
    - `ProjectStore::save_atomic(config_dir: &Path, projects: &[ProjectRecord]) -> Result<(), EngineError>`

- [ ] **Step 1: Write failing tests for stack auto-detection (Laravel, Next.js, Vite, Plain PHP) and port allocation**

Add unit tests in `crates/velox-engine/src/projects.rs`:

```rust
#[test]
fn detects_laravel_nextjs_vite_and_plain_php_layouts() {
    let laravel = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(laravel.path().join("public")).unwrap();
    std::fs::write(laravel.path().join("artisan"), "<?php").unwrap();
    std::fs::write(laravel.path().join("composer.json"), "{}").unwrap();
    std::fs::write(laravel.path().join("public/index.php"), "<?php").unwrap();
    let d1 = StackDetector::detect(laravel.path()).unwrap();
    assert_eq!(d1.stack, ProjectStack::Laravel);
    assert_eq!(d1.docroot, laravel.path().join("public"));

    let next = tempfile::tempdir().unwrap();
    std::fs::write(next.path().join("next.config.mjs"), "export default {}").unwrap();
    std::fs::write(next.path().join("package.json"), r#"{"scripts":{"dev":"next dev"}}"#).unwrap();
    let d2 = StackDetector::detect(next.path()).unwrap();
    assert_eq!(d2.stack, ProjectStack::NextJs);
    assert!(d2.needs_internal_port);
}

#[test]
fn allocates_unique_ports_from_4100_range() {
    let mut list = Vec::new();
    let p1 = ProjectStore::allocate_internal_port(&list);
    assert_eq!(p1, 4100);
    list.push(ProjectRecord::stub_with_port(4100));
    assert_eq!(ProjectStore::allocate_internal_port(&list), 4101);
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine projects`
Expected: FAIL.

- [ ] **Step 3: Implement `StackDetector` and `ProjectStore`**

Slugify folder names into lowercase `<slug>.test` domains (`[^a-z0-9-]` collapsed to `-`). Detect package manager lockfiles (`pnpm-lock.yaml` → `pnpm run dev`, `yarn.lock` → `yarn dev`, `bun.lockb` → `bun run dev`, default `npm run dev`). For `ReactVite`, append `-- --port {PORT} --host 127.0.0.1` so Vite honors the assigned internal port.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine projects`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine
git commit -m "feat(projects): add stack auto-detector, deterministic port allocator, and project store"
```

---

### Task 2: Non-Destructive `.env` Sync, Local Root CA (`rcgen`) & Fenced `hosts` Manager

**Files:**
- Create: `crates/velox-engine/src/env_sync.rs`
- Create: `crates/velox-engine/src/net_trust.rs`
- Create: `crates/velox-app/src/elevated.rs`
- Modify: `crates/velox-engine/Cargo.toml`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-app/src/main.rs`

**Interfaces:**
- Consumes: `ProjectRecord`, `ProjectStack` (Task 1), `VeloxPaths`, `EngineError` (M1 Task 1).
- Produces:
  - `velox_engine::env_sync::EnvSync::sync_project_env(project: &ProjectRecord, mariadb_port: u16) -> Result<PathBuf, EngineError>`
  - `velox_engine::net_trust::{CertManager, HostsFileEditor}`:
    - `CertManager::load_or_init(certs_dir: &Path) -> Result<Arc<Self>, EngineError>`
    - `CertManager::rustls_server_config(self: &Arc<Self>) -> Result<Arc<rustls::ServerConfig>, EngineError>`
    - `HostsFileEditor::apply_velox_block(existing_hosts: &str, domains: &[String]) -> String`

- [ ] **Step 1: Write failing tests for `.env` base64/comment preservation, `.test` dynamic SNI cert generation, and CRLF `hosts` fencing**

Add tests in `crates/velox-engine/src/env_sync.rs` and `crates/velox-engine/src/net_trust.rs`:

```rust
#[test]
fn preserves_comments_base64_equals_and_quoted_hashes_during_env_sync() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".env.example"),
        "# App Settings\r\nAPP_NAME=\"Kampus #1\"\r\nAPP_KEY=base64:abcd1234==\r\nAPP_URL=http://localhost\r\nDB_PORT=3306\r\nDB_DATABASE=laravel\r\n",
    ).unwrap();

    let proj = ProjectRecord::sample_laravel(dir.path(), "kampus.test", Some("kampus_db".into()));
    EnvSync::sync_project_env(&proj, 3307).unwrap();

    let out = std::fs::read_to_string(dir.path().join(".env")).unwrap();
    assert!(out.contains("# App Settings"));
    assert!(out.contains("APP_NAME=\"Kampus #1\""));
    assert!(out.contains("APP_KEY=base64:abcd1234=="));
    assert!(out.contains("APP_URL=https://kampus.test"));
    assert!(out.contains("DB_PORT=3307"));
    assert!(out.contains("DB_DATABASE=kampus_db"));
}

#[test]
fn updates_only_fenced_velox_hosts_block_preserving_outside_entries() {
    let original = "127.0.0.1 localhost\r\n127.0.0.1 host.docker.internal\r\n# BEGIN VELOX\r\n127.0.0.1 old.test\r\n# END VELOX\r\n";
    let updated = HostsFileEditor::apply_velox_block(original, &["kampus.test".into(), "fe.test".into()]);
    assert!(updated.contains("127.0.0.1 host.docker.internal\r\n"));
    assert!(!updated.contains("old.test"));
    assert!(updated.contains("127.0.0.1 kampus.test\r\n127.0.0.1 fe.test\r\n"));
}
```

Also test `CertManager::load_or_init` generating `velox-root-ca.pem` and minting a valid SAN certificate for `kampus.test` on demand.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine env_sync` and `cargo test -p velox-engine net_trust`
Expected: FAIL.

- [ ] **Step 3: Implement `EnvSync`, `CertManager` (`ResolvesServerCert`), `HostsFileEditor`, and `--elevated-net-setup`**

Implement `rustls::server::ResolvesServerCert` on `CertManager` caching leaf `CertifiedKey` instances in a `DashMap` / `RwLock<HashMap<String, Arc<CertifiedKey>>>` and persisting `.pem` files under `certs/sites/`. In `velox-app/src/elevated.rs`, handle `--elevated-net-setup` to write `C:\Windows\System32\drivers\etc\hosts` atomically and run `certutil.exe -addstore Root <velox-root-ca.pem>` when requested via `ShellExecuteExW` (`runas`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-engine crates/velox-app
git commit -m "feat(net): add line-preserving .env sync, dynamic rcgen TLS CA, and fenced hosts updater"
```

---

### Task 3: Safe PHP Path/Front-Controller Resolver & Pure-Rust FastCGI Client

**Files:**
- Create: `crates/velox-engine/src/fastcgi.rs`
- Modify: `crates/velox-engine/src/lib.rs`

**Interfaces:**
- Consumes: `EngineError` (M1 Task 1).
- Produces:
  - `velox_engine::fastcgi::{PhpRouteTarget, resolve_docroot_target, FastCgiRequest, FastCgiResponse, FastCgiClient}`:
    - `PhpRouteTarget`: `StaticFile(PathBuf)` | `PhpScript { script_filename: PathBuf, script_name: String }` | `NotFound` | `Forbidden`
    - `resolve_docroot_target(docroot: &Path, request_uri_path: &str) -> PhpRouteTarget`
    - `FastCgiClient::execute(fcgi_addr: SocketAddr, req: FastCgiRequest) -> Result<FastCgiResponse, EngineError>`

- [ ] **Step 1: Write failing tests for path traversal rejection, Laravel `index.php` fallback, and FastCGI wire framing**

Add unit and loopback TCP mock FastCGI server tests in `crates/velox-engine/src/fastcgi.rs`:

```rust
#[test]
fn blocks_directory_traversal_and_falls_back_to_laravel_front_controller() {
    let docroot = tempfile::tempdir().unwrap();
    std::fs::write(docroot.path().join("index.php"), "<?php").unwrap();
    std::fs::write(docroot.path().join("app.css"), "body{}").unwrap();

    assert_eq!(resolve_docroot_target(docroot.path(), "/../../Windows/win.ini"), PhpRouteTarget::Forbidden);
    assert_eq!(resolve_docroot_target(docroot.path(), "/%2e%2e/secret.env"), PhpRouteTarget::Forbidden);
    assert!(matches!(resolve_docroot_target(docroot.path(), "/app.css"), PhpRouteTarget::StaticFile(_)));
    assert!(matches!(
        resolve_docroot_target(docroot.path(), "/api/mahasiswa/12"),
        PhpRouteTarget::PhpScript { script_name, .. } if script_name == "/index.php"
    ));
}

#[tokio::test]
async fn exchanges_fastcgi_records_and_parses_cgi_status_and_headers() {
    // Bind mock FastCGI TCP responder returning "Status: 201 Created\r\nContent-Type: application/json\r\n\r\n{\"ok\":true}"
    let addr = spawn_mock_fcgi_responder().await;
    let res = FastCgiClient::execute(addr, FastCgiRequest::sample_get("/index.php")).await.unwrap();
    assert_eq!(res.status, 201);
    assert_eq!(res.body.as_ref(), br#"{"ok":true}"#);
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine fastcgi`
Expected: FAIL.

- [ ] **Step 3: Implement `resolve_docroot_target` and FastCGI v1 wire protocol client**

Decode percent-encoding, reject NUL bytes and any `Component::ParentDir` escaping `docroot`, resolve exact static files -> exact `.php` / `<dir>/index.php` -> `<docroot>/index.php` fallback. Implement FastCGI v1 record framing (`version = 1`, 8-byte header, name-value pair encoding for `SCRIPT_FILENAME`, `QUERY_STRING`, `REQUEST_METHOD`, `CONTENT_TYPE`, `CONTENT_LENGTH`, `REQUEST_URI`, `DOCUMENT_ROOT`, `SERVER_PROTOCOL`, `HTTP_*` headers, chunked `FCGI_STDIN` <= 65535 bytes, and CGI header/body splitter on `FCGI_STDOUT`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine fastcgi`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine
git commit -m "feat(fastcgi): implement traversal-safe PHP/Laravel router and pure-Rust FastCGI client"
```

---

### Task 4: Pure-Rust `.test` HTTP/HTTPS Reverse Proxy, WebSocket Tunnel & Next.js Sleep/Wake

**Files:**
- Create: `crates/velox-engine/src/proxy.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/Cargo.toml`

**Interfaces:**
- Consumes: `ProjectRecord`, `ProjectStack`, `ProjectRunState` (Task 1), `CertManager` (Task 2), `resolve_docroot_target`, `FastCgiClient` (Task 3), `JobSupervisor`, `ServiceId` (M1 Task 2).
- Produces:
  - `velox_engine::proxy::{SleepWakeController, ReverseProxyServer, ProxyHandle}`:
    - `SleepWakeController::handle_js_request(&self, project: &ProjectRecord, req: Request<Incoming>) -> Result<Response<BoxBody<Bytes, Infallible>>, EngineError>`
    - `SleepWakeController::reap_idle_projects(&self, idle_timeout: Duration)`
    - `ReverseProxyServer::start(engine: Arc<VeloxEngine>) -> Result<ProxyHandle, EngineError>`

- [ ] **Step 1: Write failing tests for single-flight JS wake, HTML splash vs JSON 503, WebSocket tunneling, and idle reaping**

Add integration tests in `crates/velox-engine/src/proxy.rs`:

```rust
#[tokio::test]
async fn coalesces_concurrent_wake_calls_and_serves_splash_for_html_or_503_for_json() {
    let spawn_counter = Arc::new(AtomicUsize::new(0));
    let ctrl = SleepWakeController::with_test_spawner(spawn_counter.clone());
    let proj = ProjectRecord::sample_nextjs("fe.test", 4123);

    let (r_html, r_json) = tokio::join!(
        ctrl.classify_sleeping_response(&proj, Some("text/html,application/xhtml+xml")),
        ctrl.classify_sleeping_response(&proj, Some("application/json")),
    );

    assert_eq!(r_html.unwrap().status(), 200); // Monochrome Bento auto-reload wake splash
    assert_eq!(r_json.unwrap().status(), 503); // API caller receives Retry-After: 2 JSON
    assert_eq!(spawn_counter.load(Ordering::SeqCst), 1, "dev server must only spawn once");
}
```

Also add a loopback WebSocket upgrade echo test through `ReverseProxyServer` confirming bidirectional frames pass intact for Next.js/Vite HMR, plus an idle reaper test transitioning an inactive project back to `ProjectRunState::Sleeping`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine proxy`
Expected: FAIL.

- [ ] **Step 3: Implement `SleepWakeController` and `ReverseProxyServer` (`hyper` + `tokio-rustls`)**

- Bind HTTP (`127.0.0.1:<http_port>`) and HTTPS (`127.0.0.1:<https_port>`) with `CertManager::rustls_server_config()`.
- Extract hostname from `Host` header / `:authority`, look up matching `ProjectRecord` in `VeloxEngine`.
- Dispatch `Laravel` / `PlainPhp` via `resolve_docroot_target` + `FastCgiClient`.
- Dispatch `NextJs` / `ReactVite` / `NodeCustom` via `SleepWakeController`:
  - `Sleeping`: acquire per-project `tokio::sync::Mutex`, transition to `Waking`, spawn dev script with `PORT=<assigned_port>` via `JobSupervisor`, return Bento wake splash HTML (for `Accept: text/html`) or `503` JSON (otherwise). Expose `/__velox_wake_status` returning `{"ready": true|false}` probed via non-blocking TCP connect to `127.0.0.1:<assigned_port>`.
  - `Running`: forward HTTP requests (updating `last_http_activity`) and handle `Upgrade: websocket` using `hyper::upgrade::on` + `tokio::io::copy_bidirectional`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine proxy`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-engine
git commit -m "feat(proxy): implement pure-Rust .test HTTP/HTTPS reverse proxy, WebSocket tunnel, and JS sleep/wake"
```

---

### Task 5: Monochrome Bento Projects Kanban Board UI (`velox-ui`) & IPC Wiring

**Files:**
- Modify: `crates/velox-engine/src/ipc.rs`
- Create: `crates/velox-ui/src/views/projects.rs`
- Modify: `crates/velox-ui/src/views/mod.rs`
- Modify: `crates/velox-ui/src/lib.rs`

**Interfaces:**
- Consumes: `ProjectRecord`, `ProjectStack`, `ProjectRunState` (Task 1), `EnvSync` (Task 2), `SleepWakeController`, `ReverseProxyServer` (Task 4), `IpcServer` / `IpcClient` (M1 Task 5).
- Produces:
  - Extended `IpcRequest` variants: `AddProject { path: PathBuf, domain: Option<String>, sync_env: bool }`, `RemoveProject { id: String }`, `WakeProject { id: String }`, `SleepProject { id: String }`, `StopProject { id: String }`, `SyncProjectEnv { id: String }`, `RunElevatedNetSetup`
  - `velox_ui::views::projects::ProjectsView`

- [ ] **Step 1: Write failing tests for project IPC operations and SSR render of the 3-column Projects Kanban Board**

Add IPC round-trip test `adds_lists_and_removes_project_over_ipc` in `crates/velox-engine/src/ipc.rs` and SSR render test in `crates/velox-ui/src/views/projects.rs` asserting the 3 Kanban columns (`Running / Awake`, `Sleeping (On-Demand)`, `Stopped`), stack filter chips (`All`, `Next.js / React`, `PHP / Laravel`), and `.test` card badges render cleanly.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine ipc` and `cargo test -p velox-ui`
Expected: FAIL.

- [ ] **Step 3: Wire Project IPC handlers and build `ProjectsView` matching View 3 of `ui-sample.html`**

Replicate View 3 of `ui-sample.html` (`rounded-[20px] bg-[#E9EBEA] group-data-[theme=dark]/app:bg-[#18191C]` columns with `rounded-[16px] bg-white group-data-[theme=dark]/app:bg-[#202226]` project cards):
- Summary banner showing total `.test` sites, SSL Root CA trust status pill (`Trust HTTPS & Sync hosts` button if pending), and `+ Add Project` dark pill button.
- Stack filter pills (`All`, `Next.js / React`, `PHP / Laravel`).
- Each project card displays stack dot + badge, project name, clickable `https://<domain>` link, internal port (`:4100` or `FastCGI`), and quick actions (`Open`, `.env Sync`, `API`, `Sleep` / `Wake` / `Stop`).

- [ ] **Step 4: Run workspace tests to verify everything passes**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine crates/velox-ui crates/velox-app
git commit -m "feat(ui): implement Monochrome Bento Projects Kanban board and project lifecycle IPC"
```
