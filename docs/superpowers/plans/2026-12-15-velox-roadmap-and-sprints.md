# Velox — Master Project Playbook, Architecture & Sprints Roadmap

This document is the master index tying together the product design, visual prototype, crate architecture, tech stack, and step-by-step sprint plans for **Velox** (working codename).

---

## 1. Reference Documents

| Artifact | Path | Purpose |
| :--- | :--- | :--- |
| **UI Interactive Prototype** | `ui-sample.html` & `ui-sample.mp4` | Monochrome Bento design system (Tailwind CSS v4, Light/Dark `data-theme`, radial gauges, Kanban board). |
| **Master Design & Architecture Spec** | `docs/superpowers/specs/2026-12-15-rust-local-dev-server-design.md` | Full product specification, security/privilege model, trade-offs, and module boundaries. |
| **Sprint 1 Plan (Foundation & Shell)** | `docs/superpowers/plans/2026-12-15-velox-m1-core-shell.md` | 6 TDD tasks: Workspace, Job Objects, Port Doctor, 1-Click Portable PHP/MariaDB, Bento UI Shell, Tray Daemon. |
| **Sprint 2 Plan (Proxy & Projects)** | `docs/superpowers/plans/2026-12-15-velox-m2-proxy-projects.md` | 5 TDD tasks: Stack Detector, `.env` Sync, Local SSL CA & `hosts`, Pure-Rust FastCGI, `.test` Proxy + Next.js Sleep/Wake, Projects Kanban UI. |
| **Sprint 3 Plan (Smart Mini-Postman)** | `docs/superpowers/plans/2026-12-15-velox-m3-api-tester.md` | 3 TDD tasks: Auto-Route Scanner (Laravel/Next.js/PHP), Native `reqwest` Runner + Collections, API Tester UI. |
| **Sprint 4 Plan (Quick DB Viewer)** | `docs/superpowers/plans/2026-12-15-velox-m4-db-viewer.md` | 3 TDD tasks: `IdentifierGuard` & Schema Inspector, PK-Safe Row CRUD + Streaming `.sql` Dump Transfer, Database Studio UI. |

---

## 2. Architecture & Crate Map

```text
d:\web-server-rust\
├── Cargo.toml                  # Rust Workspace (Edition 2021, x86_64-pc-windows-msvc)
├── crates/
│   ├── velox-engine/           # Headless Pure-Rust Server & Studio Engine (0 UI dependencies)
│   │   ├── config.rs           # VeloxPaths (portable/AppData) & atomic ConfigStore
│   │   ├── log_hub.rs          # Bounded ring-buffer + broadcast real-time logs
│   │   ├── supervisor.rs       # Windows Job Objects (anti-zombie child processes)
│   │   ├── port_doctor.rs      # Native Win32 TCP table scanner, kill guard & auto-shift
│   │   ├── runtimes.rs         # 1-click portable PHP/MariaDB zip installer & safe MariaDB shutdown
│   │   ├── ipc.rs              # Authenticated loopback RPC between Tray daemon & Studio UI
│   │   ├── projects.rs         # Stack detector (Laravel, PHP, Next.js, React/Vite) & port allocator
│   │   ├── env_sync.rs         # Comment/format-preserving .env synchronizer
│   │   ├── net_trust.rs        # rcgen Local Root CA + dynamic *.test SNI TLS + fenced hosts block
│   │   ├── fastcgi.rs          # Traversal-safe docroot router & pure-Rust FastCGI v1 client
│   │   ├── proxy.rs            # hyper HTTP/HTTPS + WebSocket proxy + Next.js On-Demand Sleep/Wake
│   │   ├── route_scanner.rs    # Auto-detect endpoints (artisan route:list, app/api, *.php)
│   │   ├── api_tester.rs       # Native CORS-free reqwest client & offline JSON collections
│   │   └── db_studio.rs        # Native sqlx MariaDB browser, PK-safe CRUD & .sql stream pipe
│   │
│   ├── velox-ui/               # 100% Rust UI Components (Dioxus 0.6 + Offline Tailwind CSS v4)
│   │   ├── components.rs       # Owned rust-ui primitives (TopHeader, FloatingRail, Bento cards, Gauge)
│   │   ├── json_highlight.rs   # Pure-Rust JSON formatter, validator & syntax tokenizer
│   │   └── views/              # Dashboard, Projects Kanban, API Tester, Database, Port Doctor, Drawers
│   │
│   └── velox-app/              # Windows Desktop Binary (velox.exe)
│       ├── single_instance.rs  # Named Windows Mutex + wakeup Event
│       ├── elevated.rs         # Minimal UAC subcommand (--elevated-net-setup) for hosts & Root CA
│       └── main.rs             # Persistent ~10-15 MB Tray daemon + zero-RAM-on-close --studio process
```

---

## 3. Tech Stack Summary

- **Language & Toolchain:** 100% Rust (`stable-x86_64-pc-windows-msvc`), Visual Studio C++ Build Tools, Windows 10/11 SDK.
- **Desktop UI & Styling:** `dioxus` (`0.6`, desktop feature via `wry`/WebView2), `dioxus-ssr` (unit-test rendering), owned `rust-ui`-pattern RSX components, **Tailwind CSS v4** compiled offline (`assets/tailwind.css`), `tray-icon`.
- **Async & Web Server Core:** `tokio` (multi-threaded runtime), `hyper` `1.x` + `hyper-util` + `http-body-util`, `tokio-rustls` + `rustls`, `rcgen` (local Root CA & dynamic `.test` leaf certs), custom FastCGI v1 wire client.
- **Flagship Dev Tools:** `reqwest` (`rustls-tls`, streaming, custom Root CA) for Smart Mini-Postman; `sqlx` (`mysql`, `runtime-tokio-rustls`) for Quick Database Viewer.
- **Windows Systems & Utilities:** `windows-sys` (Job Objects, Named Mutex/Events, `GetExtendedTcpTable`, `ShellExecuteExW`), `sysinfo`, `zip`, `serde` + `serde_json`, `regex`, `walkdir`, `thiserror`.

---

## 4. End-to-End Sprints Breakdown (17 Tasks Total for v1)

### Sprint 1 — Core Daemon, Portable Runtimes, Port Doctor & Bento UI Shell (`6 Tasks`)
* **Plan:** `docs/superpowers/plans/2026-12-15-velox-m1-core-shell.md`
* **Deliverables:**
  1. Workspace & crash-safe `settings.json` + portable `velox-data/` directory layout.
  2. Windows Job Object supervisor (`CREATE_NO_WINDOW`, zero zombie processes) & live log ring buffer.
  3. **Port Doctor** native TCP scanner, system-PID kill guard, and free-port shifter.
  4. **1-Click Setup** downloader/extractor for portable PHP 8.3+ & MariaDB + **Safe MariaDB Shutdown Guard**.
  5. **Monochrome Bento UI Shell** (`ui-sample.html` Light/Dark mode, Dashboard radial gauge, Port Doctor tab, Live Logs & Runtime drawers) + authenticated loopback IPC.
  6. **System Tray Daemon** (`velox.exe`) + child window mode (`velox.exe --studio`) dropping UI memory to **0 MB** when closed to tray.
* **Definition of Done:** `velox.exe` launches into the Monochrome Bento dashboard, toggles Light/Dark theme, downloads & boots portable PHP + MariaDB cleanly, detects/resolves port conflicts, and shrinks to ~10–15 MB RAM when closed to the Windows System Tray.

### Sprint 2 — Pure-Rust `.test` Web Server, Next.js Sleep/Wake & Projects Board (`5 Tasks`)
* **Plan:** `docs/superpowers/plans/2026-12-15-velox-m2-proxy-projects.md`
* **Deliverables:**
  1. Stack auto-detector (`Laravel`, `Plain PHP`, `Next.js`, `React/Vite`, `Node`) & `4100..4999` port allocator.
  2. Comment-preserving **`.env` Sync**, dynamic `rcgen` `.test` HTTPS certificates, and fenced `# BEGIN VELOX` `hosts` updater via minimal UAC helper.
  3. Traversal-safe PHP/Laravel front-controller router & pure-Rust FastCGI client (`127.0.0.1:9000`).
  4. Pure-Rust HTTP/HTTPS + WebSocket reverse proxy (`:80`/`:443`) with **On-Demand Sleep/Wake** splash screen & idle reaper for Next.js/React.
  5. **Projects 3-Column Kanban Board** (`Running / Awake`, `Sleeping`, `Stopped`) matching View 3 of `ui-sample.html`.
* **Definition of Done:** Adding a Laravel folder and a Next.js folder immediately serves `https://kampus.test` (via Rust FastCGI) and `https://fe.test` (waking `npm run dev` on demand with working HMR WebSockets, then sleeping automatically when idle).

### Sprint 3 — Smart Mini-Postman / Built-in API Tester (`3 Tasks`)
* **Plan:** `docs/superpowers/plans/2026-12-15-velox-m3-api-tester.md`
* **Deliverables:**
  1. **Auto-Route Scanner** extracting endpoints automatically from Laravel (`artisan route:list --json`), Next.js (`app/api` & `pages/api`), and Plain PHP (`*.php`).
  2. Local-CA-trusted `reqwest` HTTP runner (CORS-free, 2 MB response preview cap, URL normalizer) + offline JSON collections & 50-item history ring.
  3. **API Tester Bento UI** with clickable discovered routes, Params/Headers/Auth/Body composer, pure-Rust JSON formatter & syntax highlighter, and 1-click `[API]` jump from Project cards.
* **Definition of Done:** Clicking `[API]` on a Laravel or Next.js project lists all its endpoints automatically and executes `GET`/`POST` JSON requests against `https://*.test` with latency/status telemetry and zero cloud login.

### Sprint 4 — Quick Database Viewer (`3 Tasks`)
* **Plan:** `docs/superpowers/plans/2026-12-15-velox-m4-db-viewer.md`
* **Deliverables:**
  1. `IdentifierGuard`, dynamic MySQL column decoder (`NULL`, `BLOB`, `DECIMAL`, `DATETIME`, `JSON`), 1-click UTF8MB4 database creation, and 100-row paginated table reader.
  2. Composite-PK-safe row Insert/Update/Delete, 500-row-bounded ad-hoc SQL runner, streaming `.sql` dump Import/Export via `mysql.exe` / `mariadb-dump.exe`, and auto-create-DB hook during `+ Add Project`.
  3. **Database Bento UI** (`Rows` | `Structure` | `SQL Query`, `.sql` Import/Export pills, row edit drawer) + 1-click `[DB]` jump from Project cards.
* **Definition of Done:** Users can create databases, inspect/edit coursework tables, run SQL queries, and import/export large `.sql` dumps inside Velox without opening phpMyAdmin or DBeaver.

---

## 5. Sprint 5 / v2 Post-Launch Backlog (Deferred Out of v1)

1. **Local SMTP Mail Catcher:** Lightweight Rust SMTP listener (`127.0.0.1:1025`) capturing outgoing registration/OTP/password-reset emails into an in-app HTML inbox tab + automatic `MAIL_HOST`/`MAIL_PORT` `.env` sync.
2. **1-Click Public Tunnel & Webhook Inspector:** Managed `cloudflared` quick-tunnel integration per `.test` project for instant mobile testing, college demos, and Midtrans/Stripe webhook debugging.
3. **Multi-PHP Per-Project Version Switcher:** Download multiple PHP versions (`bin/php/8.1`, `8.2`, `8.3`, `8.4`) and assign per-project FastCGI pools via dropdown.
