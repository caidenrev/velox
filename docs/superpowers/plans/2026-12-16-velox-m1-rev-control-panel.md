# Velox Sprint 1 Revision (XAMPP/Laragon Control Panel UX & Built-in `localhost`/`www` Web Server) Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Transform Velox's first-run Dashboard from a technical telemetry screen into an intuitive XAMPP + Laragon Control Panel (kept in Monochrome Bento styling) complete with a working pure-Rust `http://localhost` + `www` PHP/static Web Server, per-service `Start`/`Stop`/`Admin`/`Config`/`Logs` controls, `Explorer (www)` & `Terminal` launchers, a permanent bottom Live Console Log, a visual download progress bar, and removal of the default Win32 window menu bar.

**Architecture:** Adds `www_dir` (`velox-data/www` with auto-generated `index.php` welcome dashboard), pure-Rust FastCGI v1 client (`fastcgi.rs`), traversal-safe `localhost` HTTP server (`web_server.rs` via `hyper` 1.x), and OS shell/explorer/editor launchers (`desktop_actions.rs`) into `velox-engine`. Replaces `DashboardView` in `velox-ui` with `ControlPanelView` (Services table + Quick Actions toolbar + permanent Live Console Log + visual runtime progress bar) and disables the native `wry` menu bar in `velox-app`.

**Tech Stack:** Rust (`tokio`, `hyper` 1.x, `hyper-util`, `http-body-util`, `bytes`, `dioxus` 0.6 desktop).

**Spec:** `docs/superpowers/specs/2026-12-15-rust-local-dev-server-design.md` (Section 6.2 Control Panel revision).

## Global Constraints

- Zero technical/internal jargon in user-facing UI: strip `IPC error:` / `Runtime bootstrap error:` prefixes; clicking `Start` when PHP or MariaDB is missing opens the Runtime Setup modal cleanly instead of showing a raw error banner.
- `Web Server` acts as one unified user-facing service (`http://localhost:<http_port>` serving `velox-data/www` static files + `.php` scripts via `php-cgi.exe` behind the scenes).
- Native desktop window must hide the default `Window / Edit / Help` menu bar (`DesktopConfig::new().with_menu(None)`).

---

### Task 1: `www` Root Bootstrap, Pure-Rust FastCGI Client & `localhost` HTTP Web Server

**Files:**
- Modify: `Cargo.toml`
- Modify: `crates/velox-engine/Cargo.toml`
- Modify: `crates/velox-engine/src/config.rs`
- Create: `crates/velox-engine/src/fastcgi.rs`
- Create: `crates/velox-engine/src/web_server.rs`

**Tests & Deliverables:**
- [ ] `VeloxPaths` resolves `www_dir` (`root.join("www")`) and seeds a default `index.php` welcome page when `www/` is empty.
- [ ] `fastcgi::resolve_www_target` blocks `/..` and `/%2e%2e/` traversal, resolves directory `index.php` / `index.html` or directory listing, and `FastCgiClient::execute` speaks FastCGI v1 over loopback TCP.
- [ ] `LocalWebServer::start` binds `127.0.0.1:<http_port>`, serves static files & directory listings from `www_dir`, forwards `.php` to `FastCgiClient`, and shuts down cleanly via oneshot/watch signal.

---

### Task 2: Per-Service Lifecycle (`Web Server` / `MySQL`), Sequential `Install All` & OS Quick Actions

**Files:**
- Create: `crates/velox-engine/src/desktop_actions.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/src/ipc.rs`

**Tests & Deliverables:**
- [ ] Independent `start_web_server` / `stop_web_server` and `start_mariadb` / `stop_mariadb` + `start_all_services` / `stop_all_services` + `install_all_missing_runtimes`.
- [ ] `desktop_actions` builders for `open_web_url`, `open_www_explorer`, `open_velox_terminal` (injecting `bin/php/current` & `bin/mariadb/current/bin` at front of `PATH` inside `www_dir`), and `open_config_in_editor` (`php.ini` / `mariadb-my.ini`).
- [ ] Extended `EngineSnapshot` (`web_state`, `www_dir`) and `IpcRequest` variants with clean human-readable error strings (`IpcClient` strips internal wrapper noise).

---

### Task 3: Monochrome Bento Control Panel UI, Visual Progress Bar & Clean Window Chrome

**Files:**
- Modify: `crates/velox-ui/assets/tailwind.css`
- Modify: `crates/velox-ui/src/components.rs`
- Modify: `crates/velox-ui/src/views/dashboard.rs`
- Modify: `crates/velox-ui/src/views/drawers.rs`
- Modify: `crates/velox-ui/src/lib.rs`
- Modify: `crates/velox-app/src/main.rs`

**Tests & Deliverables:**
- [ ] `TopHeader` uses `Control Panel` · `Projects` · `API Tester` · `Database` · `Netstat` and `▶ Start All` / `■ Stop All`.
- [ ] `DashboardView` renders XAMPP-style `Services` table (`Web Server` & `MySQL` rows with `Status`, `PID`, `Port`, `Start/Stop`, `Web`/`Database`, `Config`, `Logs`), Laragon-style `Quick Actions` card (`Start All`, `Database`, `Open Web`, `Explorer (www)`, `Terminal`, `Netstat`), and permanent bottom `Live Console Log`.
- [ ] `RuntimeSetupModal` renders visual percentage progress bar (`progress-bar-fill`), non-wrapping header/row buttons, and `Install All (PHP + MySQL)` 1-click button.
- [ ] `velox-app` hides native Win32 menu bar (`with_menu(None)`).
