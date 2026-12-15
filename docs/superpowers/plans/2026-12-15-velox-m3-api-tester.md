# Velox Milestone 3 (Smart Mini-Postman / Built-in API Tester) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build Velox's built-in CORS-free API Tester ("Smart Mini-Postman") featuring automatic endpoint discovery for Laravel (`artisan route:list`), Next.js (`app/api` & `pages/api`), and Plain PHP projects, native `reqwest` execution trusting Velox's local `.test` Root CA, JSON formatting/highlighting, and offline JSON collections & history.

**Architecture:** Adds two modules to `velox-engine` (`route_scanner` for framework-aware endpoint discovery with mtime caching, and `api_tester` for `reqwest` request execution with Root CA trust, 2 MB response body preview safety cap, and local JSON collection/history persistence under `velox-data/collections/`). `velox-ui` replaces the `API Tester` placeholder tab with a 12-column Monochrome Bento workspace (`col-span-4` route & collection sidebar + `col-span-8` request composer & syntax-highlighted response card) and links the `[API]` shortcut button on `ProjectsView` cards directly into it.

**Tech Stack:** Rust (`reqwest` with `rustls-tls`, `serde_json`, `regex`, `walkdir`, `tokio`, `dioxus` 0.6).

**Spec:** `docs/superpowers/specs/2026-12-15-rust-local-dev-server-design.md` (Milestone 3 of 4; builds on Milestones 1 & 2).

## Global Constraints

- Zero cloud accounts, telemetry, or external Electron dependencies: all collections and recent history (50 entries max) persist locally in `velox-data/collections/*.json`.
- HTTP execution runs inside `velox-engine` via Rust `reqwest` pre-configured with `velox-root-ca.pem` so local `https://*.test` endpoints work out-of-the-box without TLS errors or browser CORS blocks.
- UI follows Monochrome Bento tokens (`#F3F4F2` / `#111214`, `rounded-[22px]` cards, `tabular-nums` on status codes, latency ms, and byte sizes) and lightweight pure-Rust JSON syntax highlighting (no heavy JS Monaco/CodeMirror bundle).

## Review Focus

1. **Laravel `php artisan route:list --json` emitting PHP deprecation warnings or banner text before the JSON array** — `RouteScanner::parse_laravel_artisan_json` must locate the outermost JSON array (`[`..`]`) or return a clean diagnostic error if `artisan` fails (e.g., syntax error in `routes/api.php`) instead of crashing JSON deserialization (pinned in Task 1).
2. **Next.js App Router dynamic & catch-all folders (`app/api/users/[id]/route.ts`, `[...slug]`, `(group)`)** — `RouteScanner::scan_nextjs_routes` must strip route groups `(group)`, map `[id]` → `:id` and `[...slug]` → `:slug*`, and extract only actually exported HTTP verb handlers (`export async function GET`, `export const POST`, etc.) while skipping `node_modules` / `.next` (pinned in Task 1).
3. **Multi-megabyte or binary API responses (e.g., PDF download or 50 MB dump endpoint)** — `ApiRunner::execute` must cap streamed body bytes at `2 * 1024 * 1024` (2 MB), detect non-UTF8 binary payloads cleanly (`"[Binary payload: N bytes]"`), and mark `truncated: true` so the Dioxus WebView never freezes (pinned in Task 2).
4. **Malformed URL or missing scheme typed by user** (e.g., `kampus.test/api/login` without `https://`) — `ApiRunner::normalize_url` must prepend `https://` for `.test` hosts (or `http://` for `localhost`/`127.0.0.1`) rather than failing with a bare relative-URL parse error (pinned in Task 2).
5. **Invalid JSON body when user clicks `Format JSON` or `Send` with `Content-Type: application/json`** — `JsonFormatter::format_or_locate_error` must return exact line and column numbers from `serde_json::Error` so the UI highlights the syntax mistake cleanly (pinned in Task 3).

---

## File Structure

- `crates/velox-engine/src/route_scanner.rs` — `HttpMethod`, `DiscoveredRoute`, Laravel `artisan route:list --json` parser/invoker, Next.js `app/api` & `pages/api` filesystem walker, and Plain PHP `.php` endpoint scanner.
- `crates/velox-engine/src/api_tester.rs` — `ApiAuth`, `KeyValueRow`, `ApiRequestSpec`, `ApiResponseSnapshot`, `ApiRunner` (`reqwest::Client` trusting `velox-root-ca.pem` + 2 MB cap + URL normalizer), and `CollectionStore` (saved collections + 50-item ring history).
- `crates/velox-engine/src/ipc.rs` — Extended IPC commands (`ScanProjectRoutes`, `ExecuteApiRequest`, `ListApiCollections`, `SaveApiCollectionItem`, `DeleteApiCollectionItem`, `ListApiHistory`).
- `crates/velox-ui/src/json_highlight.rs` — Lightweight pure-Rust JSON formatter, line/col validator, and token span classifier (keys, strings, numbers, booleans, null) for Monochrome Bento code rendering.
- `crates/velox-ui/src/views/api_tester.rs` — 12-column Bento API Tester view (Project route browser, Collections/History switcher, Method/URL bar, Params/Headers/Auth/Body tabs, Response telemetry & highlighted JSON viewer).

---

### Task 1: Multi-Stack API Route Auto-Discovery (`route_scanner`)

**Files:**
- Create: `crates/velox-engine/src/route_scanner.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/Cargo.toml`

**Interfaces:**
- Consumes: `ProjectRecord`, `ProjectStack` (M2 Task 1), `VeloxPaths`, `EngineError` (M1 Task 1).
- Produces:
  - `velox_engine::route_scanner::{HttpMethod, DiscoveredRoute, RouteScanner}`:
    - `HttpMethod { Get, Post, Put, Patch, Delete, Head, Options }`
    - `DiscoveredRoute { method: HttpMethod, path: String, group: String }`
    - `RouteScanner::parse_laravel_artisan_json(raw_stdout: &str) -> Result<Vec<DiscoveredRoute>, EngineError>`
    - `RouteScanner::scan_nextjs_routes(project_root: &Path) -> Result<Vec<DiscoveredRoute>, EngineError>`
    - `RouteScanner::scan_plain_php_routes(docroot: &Path) -> Result<Vec<DiscoveredRoute>, EngineError>`
    - `RouteScanner::discover_for_project(project: &ProjectRecord, paths: &VeloxPaths) -> Result<Vec<DiscoveredRoute>, EngineError>`

- [ ] **Step 1: Write failing tests for noisy Laravel JSON output, Next.js App/Pages Router patterns, and Plain PHP files**

Add unit tests in `crates/velox-engine/src/route_scanner.rs`:

```rust
#[test]
fn parses_laravel_routes_even_with_leading_php_warning_noise() {
    let noisy = "PHP Deprecated: something in vendor.php on line 4\n[{\"method\":\"GET|HEAD\",\"uri\":\"api/mahasiswa\"},{\"method\":\"POST\",\"uri\":\"api/login\"}]";
    let routes = RouteScanner::parse_laravel_artisan_json(noisy).unwrap();
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].method, HttpMethod::Get);
    assert_eq!(routes[0].path, "/api/mahasiswa");
    assert_eq!(routes[1].method, HttpMethod::Post);
}

#[test]
fn scans_nextjs_app_router_groups_dynamic_params_and_exported_verbs() {
    let dir = tempfile::tempdir().unwrap();
    let route_dir = dir.path().join("src/app/(v1)/api/users/[id]");
    std::fs::create_dir_all(&route_dir).unwrap();
    std::fs::write(
        route_dir.join("route.ts"),
        "export async function GET() {}\nexport const DELETE = async () => {};\n",
    ).unwrap();

    let routes = RouteScanner::scan_nextjs_routes(dir.path()).unwrap();
    assert!(routes.iter().any(|r| r.method == HttpMethod::Get && r.path == "/api/users/:id"));
    assert!(routes.iter().any(|r| r.method == HttpMethod::Delete && r.path == "/api/users/:id"));
    assert_eq!(routes.len(), 2);
}
```

Also add a test for `scan_plain_php_routes` discovering `/proses_login.php` and `/api/nilai.php` while ignoring `vendor/` and hidden `.git/` directories.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine route_scanner`
Expected: FAIL.

- [ ] **Step 3: Implement `RouteScanner` for Laravel, Next.js (`app/` & `src/app/`, `pages/` & `src/pages/`), and Plain PHP**

For Laravel, split `GET|HEAD` into `HttpMethod::Get` (skipping redundant `HEAD` clutter and internal `_ignition` routes), and invoke `<bin_php>/php.exe artisan route:list --json` with `CREATE_NO_WINDOW` and a 10-second timeout in `discover_for_project`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine route_scanner`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-engine
git commit -m "feat(api-tester): add Laravel, Next.js, and PHP route auto-discovery engine"
```

---

### Task 2: Native `reqwest` Runner (Local CA Trust + 2 MB Safety Cap) & Local Collections Store

**Files:**
- Create: `crates/velox-engine/src/api_tester.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/Cargo.toml`

**Interfaces:**
- Consumes: `HttpMethod` (Task 1), `VeloxPaths`, `EngineError` (M1 Task 1).
- Produces:
  - `velox_engine::api_tester::{KeyValueRow, ApiAuth, ApiRequestSpec, ApiResponseSnapshot, SavedCollection, ApiRunner, CollectionStore}`:
    - `ApiRunner::new(root_ca_pem_path: Option<&Path>) -> Result<Self, EngineError>`
    - `ApiRunner::normalize_url(raw: &str) -> Result<reqwest::Url, EngineError>`
    - `ApiRunner::execute(&self, spec: &ApiRequestSpec) -> Result<ApiResponseSnapshot, EngineError>`
    - `CollectionStore::load_all(collections_dir: &Path) -> Result<Vec<SavedCollection>, EngineError>`
    - `CollectionStore::save_request(collections_dir: &Path, collection_name: &str, req: ApiRequestSpec) -> Result<(), EngineError>`
    - `CollectionStore::record_history(collections_dir: &Path, req: ApiRequestSpec, status: u16, elapsed_ms: u64) -> Result<(), EngineError>`

- [ ] **Step 1: Write failing tests for URL scheme normalization, 2 MB binary/oversized truncation, and 50-item history ring**

Add unit and local test-server tests in `crates/velox-engine/src/api_tester.rs`:

```rust
#[test]
fn normalizes_scheme_for_dot_test_and_localhost_urls() {
    assert_eq!(ApiRunner::normalize_url("kampus.test/api/users").unwrap().as_str(), "https://kampus.test/api/users");
    assert_eq!(ApiRunner::normalize_url("localhost:3000/api/ping").unwrap().as_str(), "http://localhost:3000/api/ping");
}

#[tokio::test]
async fn truncates_oversized_payloads_at_2mb_and_handles_binary_bytes() {
    let addr = spawn_3mb_test_http_server().await;
    let runner = ApiRunner::new(None).unwrap();
    let spec = ApiRequestSpec::simple_get(&format!("http://{addr}/huge"));

    let snap = runner.execute(&spec).await.unwrap();
    assert_eq!(snap.status_code, 200);
    assert!(snap.truncated);
    assert!(snap.body_pretty.len() <= 2 * 1024 * 1024 + 128);
}
```

Also add a test verifying `CollectionStore::record_history` caps stored entries at 50 newest-first items and persists atomically.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine api_tester`
Expected: FAIL.

- [ ] **Step 3: Implement `ApiRunner` and `CollectionStore`**

Load `velox-root-ca.pem` via `reqwest::Certificate::from_pem` + `ClientBuilder::add_root_certificate`, set `timeout(Duration::from_secs(30))`, apply enabled `query_params`, `headers`, and `ApiAuth` (`Bearer` / `Basic`), measure latency with `Instant::now()`, stream response chunks up to `2 * 1024 * 1024` bytes, pretty-print valid JSON via `serde_json`, and store collections/history atomically in `velox-data/collections/`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine api_tester`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-engine
git commit -m "feat(api-tester): add local-CA-aware reqwest runner and offline collection/history store"
```

---

### Task 3: Pure-Rust JSON Formatter/Highlighter & Monochrome Bento API Tester UI (`velox-ui`)

**Files:**
- Modify: `crates/velox-engine/src/ipc.rs`
- Create: `crates/velox-ui/src/json_highlight.rs`
- Create: `crates/velox-ui/src/views/api_tester.rs`
- Modify: `crates/velox-ui/src/views/projects.rs`
- Modify: `crates/velox-ui/src/views/mod.rs`
- Modify: `crates/velox-ui/src/lib.rs`

**Interfaces:**
- Consumes: `DiscoveredRoute`, `HttpMethod` (Task 1), `ApiRequestSpec`, `ApiResponseSnapshot`, `SavedCollection` (Task 2), `IpcClient` (M1 Task 5).
- Produces:
  - `velox_ui::json_highlight::{JsonTokenKind, JsonSpan, format_json_with_line_error, tokenize_json_for_highlight}`:
    - `format_json_with_line_error(raw: &str) -> Result<String, (usize, usize, String)>`
    - `tokenize_json_for_highlight(pretty: &str) -> Vec<JsonSpan>`
  - Extended `IpcRequest` / `IpcResponse` variants for route scanning, request execution, collections, and history
  - `velox_ui::views::api_tester::ApiTesterView`

- [ ] **Step 1: Write failing tests for JSON line/column error reporting, tokenizer spans, and `ApiTesterView` SSR render**

Add tests in `crates/velox-ui/src/json_highlight.rs` and `crates/velox-ui/src/views/api_tester.rs`:

```rust
#[test]
fn reports_exact_line_and_column_for_broken_json_body() {
    let broken = "{\n  \"nama\": \"Budi\",\n  \"umur\": \n}";
    let err = format_json_with_line_error(broken).unwrap_err();
    assert_eq!(err.0, 4); // line 4 unexpected '}'
}
```

And test `ApiTesterView` rendering the Project Route selector, Method pill selector, URL input, `Send` dark capsule button, and `Params` / `Headers` / `Auth` / `JSON Body` tabs.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-ui`
Expected: FAIL.

- [ ] **Step 3: Implement `json_highlight`, wire IPC endpoints, and build `ApiTesterView`**

- Build `ApiTesterView` as a 12-column Monochrome Bento layout:
  - `lg:col-span-4` card: Project dropdown + `↻ Scan Routes` button + segmented pill toggle (`Routes` | `Collections` | `History`). Clicking any route fills Method + `https://<domain><path>` immediately.
  - `lg:col-span-8` top card: Method badge dropdown (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`), URL input, `Send` dark button (`bg-[#141517]`), `Save` pill, and editor tabs (`Params`, `Headers`, `Auth`, `JSON Body` with `Format JSON` button & inline line/col error banner).
  - `lg:col-span-8` bottom card: Status pill (`200 OK` green / `4xx–5xx` amber-red), `tabular-nums` elapsed `ms` and `KB` badges, and syntax-highlighted JSON / Headers toggle.
- Connect the `[API]` button on project cards in `ProjectsView` so clicking it switches `ActiveTab` to `ApiTester` with that project pre-selected.

- [ ] **Step 4: Run full workspace tests to verify everything passes**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine crates/velox-ui
git commit -m "feat(ui): implement Smart Mini-Postman API Tester UI with auto-route sidebar and JSON highlighter"
```
