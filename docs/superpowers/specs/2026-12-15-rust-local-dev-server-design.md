# Velox — Pure-Rust All-in-One Local Web Server & Dev Studio (Design Spec)

> **Note on Naming:** `Velox` is a working codename (*builder's call*) and can be renamed by the author at any point without affecting the architecture.

## 1. Intent and Why

Developers working across **JavaScript (Next.js, React)** and **PHP / Laravel** (for university coursework and backend APIs) on Windows face three daily frustrations with existing tools:

1. **XAMPP is fragile and PHP-centric:** Frequent `MySQL shutdown unexpectedly` errors, corrupted InnoDB tables after unclean laptop shutdowns, opaque port `80`/`3306` clashes, sluggish phpMyAdmin, and zero support for Node.js/Next.js dev servers.
2. **Laragon is now gated by commercial licensing:** Newer versions restrict free usage with license walls, and its architecture still relies on bundling external Apache/Nginx web servers rather than treating modern JS + PHP stacks equally.
3. **Tool fragmentation & RAM bloat:** Testing APIs between Next.js and Laravel typically requires opening Postman (an Electron app consuming 400–800 MB RAM and forcing cloud login) alongside separate terminal windows, browser tabs for phpMyAdmin, and Notepad for `.env` / `hosts` edits.

**Velox** solves this as a **100% Pure-Rust Desktop GUI + System Tray Local Dev Studio** on Windows. It replaces Apache/Nginx, XAMPP/Laragon, phpMyAdmin, and Postman for local development in one lightweight binary with a crisp Monochrome Bento interface modeled directly on `ui-sample.html` and `ui-sample.mp4`.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals (v1)
1. **100% Pure-Rust Stack (Engine to UI):** Built end-to-end in Rust using **Dioxus Desktop (`0.6+`) + Tailwind CSS v4 + `rust-ui`-style owned RSX components**, matching the Monochrome Bento visual design system (`ui-sample.html`).
2. **Near-Zero Idle UI Overhead via System Tray Lifecycle:** Closing the desktop window (`X`) **destroys the WebView2 UI window** completely while the Rust server engine keeps running in the background (~10–15 MB RAM for the core daemon). Clicking the System Tray icon recreates the UI window on demand in under a second.
3. **Portable PHP & MariaDB (`bin/`) with 1-Click First-Run Setup:** Stores portable Windows builds of PHP (`php-cgi.exe`, `php.exe`) and MariaDB (`mysqld.exe`, `mysqladmin.exe`) inside an isolated `bin/` directory, with a 1-click onboarding downloader/extractor so users can uninstall XAMPP immediately without manual binary setup. Node.js/Next.js/React projects use the system's existing `node` / `npm` / `pnpm` / `yarn` / `bun` on `PATH`.
4. **Pure-Rust `.test` HTTP/HTTPS Reverse Proxy & FastCGI Engine (No Apache/Nginx):**
   - Serves local `https://<project>.test` and `http://<project>.test` domains directly from Rust (`tokio` + `hyper` + `rustls`), backed by an auto-generated local Root CA (`rcgen`) and managed Windows `hosts` entries.
   - Serves static assets and executes PHP/Laravel scripts directly via a Rust-managed `php-cgi.exe` FastCGI process pool (`127.0.0.1:9000`), including standard front-controller routing (`index.php` fallback for Laravel/CodeIgniter) and plain `.php` script resolution for college assignments.
   - Proxies HTTP and **WebSocket** traffic (required for Next.js / Vite HMR) to JS dev servers, featuring **On-Demand Sleep/Wake**: sleeping JS projects consume 0 MB RAM until `<project>.test` is visited in a browser, at which point Rust spawns the dev server, displays an auto-refreshing *"Waking up `<project>.test`…"* page until the port is ready, and puts the process tree back to sleep after 15 minutes (configurable) of inactivity.
5. **Port Doctor & Safe MariaDB Crash Guard:**
   - Detects port conflicts (`80`, `443`, `3306`, `9000`, `3000`, `5173`, etc.) with owning PID, process name, and executable path, offering **1-Click Kill Process** or **1-Click Remap Port + `.env` Sync**.
   - Guarantees graceful MariaDB shutdown (`mysqladmin shutdown` / clean termination before app exit or Windows logoff) and pre-flight data directory health/backup snapshots to eliminate XAMPP-style database corruption.
6. **Automatic `.env` Sync:** Non-destructively updates `APP_URL`, `DB_HOST`, `DB_PORT`, `DB_DATABASE`, `DB_USERNAME`, and `DB_PASSWORD` in project `.env` files (preserving comments and unrelated keys, or bootstrapping `.env` from `.env.example` if absent).
7. **Smart Mini-Postman (Built-in API Tester):**
   - Executes HTTP requests natively via Rust `reqwest` (immune to browser CORS restrictions, reporting exact status, duration in ms, payload size, and headers).
   - **Auto-Detects Project Routes:** Automatically populates a clickable endpoint list by reading `php artisan route:list --json` for Laravel projects, scanning `app/api/**/route.{ts,js}` and `pages/api/**/*.{ts,js}` for Next.js projects, and scanning `.php` files for plain PHP projects.
   - Persists request history and saved collections locally as JSON files (zero cloud account required).
8. **Quick Database Viewer:**
   - Connects natively to MariaDB/MySQL via Rust `sqlx` (no PHP or phpMyAdmin required).
   - Supports 1-click database creation, schema/table browser, paginated row viewing (100 rows/page), row insert/edit/delete, ad-hoc SQL query execution, and `.sql` file import/export.

### Non-Goals (Deferred to v2)
- **Local SMTP Mail Catcher** (dummy inbox for OTP / password-reset emails).
- **1-Click Public Tunnel** (`cloudflared` integration for sharing localhost externally).
- **Multi-PHP Per-Project Version Switcher UI** (v1 runs one active portable PHP 8.3+ runtime under `bin/php/current/`, though directory layout anticipates multiple version folders in v2).
- **Bundling PostgreSQL, Redis, or MongoDB** (v1 ships MariaDB; internal service traits remain extensible).
- **Apache `.htaccess` parsing** (v1 implements static file serving + `.php` FastCGI + `index.php` front-controller fallback, which covers plain PHP coursework and modern PHP frameworks).

### Anti-Goals (Failure Conditions Even If Technically Functional)
- Keeping WebView2 alive in RAM when closed to the System Tray, or idling at Electron-scale memory (300+ MB).
- Forcing users to manually edit config files (`php.ini`, `my.ini`, `hosts`) or run the entire app permanently as Administrator.
- Requiring any user registration, cloud sync, telemetry wall, or license activation.
- Corrupting MariaDB tables when stopping services or closing the app.
- Drifting away from the user's Monochrome Bento visual reference (`ui-sample.html`) into generic dashboard templates.

---

## 3. Constraints

- **Platform:** Windows 10 / Windows 11 (`x86_64`).
- **Process Isolation:** All spawned child processes (`php-cgi.exe`, `mysqld.exe`, `node.exe` / `cmd.exe` dev scripts) **must** be attached to Windows Job Objects configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` (plus explicit graceful shutdown hooks) so crashed or restarted sessions never leave orphan processes hogging ports `3306`, `9000`, or `3000`.
- **Privilege Model:** The main Velox app runs under standard user privileges so file permissions on user projects and Node/Composer caches work normally. Administrator privileges (UAC prompt) are requested **only** via a minimal elevated subcommand (`velox.exe --elevated-net-setup ...`) when:
  1. Installing the local Velox Root CA into the Windows Trusted Root Certification Authorities store (once on initial setup).
  2. Updating Velox's fenced `# BEGIN VELOX` / `# END VELOX` block in `C:\Windows\System32\drivers\etc\hosts` when a `.test` project domain is added, renamed, or removed.
- **Language & Styling:** 100% Rust codebase; Dioxus Desktop (`wry`/WebView2) with Tailwind CSS v4 compiled offline into bundled CSS assets (no CDN dependency at runtime so local dev works completely offline).

---

## 4. Approaches Considered

### Approach A (Selected): Dioxus Desktop + `rust-ui` Pattern (Tailwind v4) + Pure-Rust Proxy & FastCGI Engine
- **Description:** Single Rust binary/workspace. The background server engine (`tokio` + `hyper` + `rustls` + FastCGI client + `reqwest` + `sqlx`) runs in a persistent Rust `tokio` runtime. The UI is built in Dioxus RSX using owned Tailwind v4 components modeled on `rust-ui` and `ui-sample.html`, reading engine state directly in-process via shared `Arc` state and broadcast channels. Closing the window drops the Dioxus WebView window while the tray loop and Tokio engine stay alive.
- **Trade-offs:**
  - *Pros:* 100% Pure Rust from server socket to UI button; zero JS-to-Rust IPC serialization boilerplate; complete control over `.test` routing and Next.js On-Demand Sleep/Wake; translates `ui-sample.html` Tailwind v4 classes nearly 1:1 into `rsx!`; ~10–15 MB daemon RAM when minimized to tray.
  - *Cons:* Cannot drop in React npm libraries like Monaco or TanStack Table—JSON/SQL editors and paginated DB grids must be built cleanly in RSX (with lightweight syntax highlighting), and UI logic edits compile via `cargo`.

### Approach B: Tauri v2 (Rust Core + React/TypeScript UI) + Pure-Rust Proxy & FastCGI Engine
- **Description:** Same Rust backend engine, paired with a separate Vite + React + TypeScript frontend communicating over Tauri `invoke` commands and events.
- **Trade-offs:**
  - *Pros:* Instant frontend HMR and access to prebuilt React code-editor/data-grid packages.
  - *Cons:* Splits the project across two languages/toolchains (Rust + Node/TS) and requires maintaining IPC command/DTO layers for every feature. Rejected because the author explicitly chose a 100% Pure-Rust architecture with Dioxus + `rust-ui`.

### Approach C: Desktop GUI Orchestrator + Bundled Caddy / Nginx Binary
- **Description:** Rust GUI generates `Caddyfile`/`nginx.conf` files on disk and delegates HTTP, TLS, and FastCGI handling to an external Caddy or Nginx binary.
- **Trade-offs:**
  - *Pros:* Less custom HTTP/FastCGI proxy code to write initially.
  - *Cons:* No longer a true Rust web server; adds extra external binaries and config file synchronization bugs; makes intercepting sleeping Next.js requests (holding/serving a wake screen until Node binds its port) awkward. Rejected.

### Approach D: Native GPU Rust GUI (`iced` / `egui`) + Pure-Rust Engine
- **Description:** Immediate/retained native GPU rendering without WebView2 or HTML/CSS.
- **Trade-offs:**
  - *Pros:* Lowest RAM usage even while the window is open (~25–35 MB).
  - *Cons:* Cannot reuse the Tailwind v4 markup and visual polish of `ui-sample.html`, and building rich text inputs, tables, and layouts takes drastically more effort. Rejected.

---

## 5. System Architecture & Core Decisions

### 5.1 Process & Window Lifecycle (Decoupled Daemon + On-Demand Dioxus Window)
To ensure closing the GUI frees WebView2 RAM without interrupting local `.test` sites or MariaDB:
- **Primary Event Loop (`tao` / `tray-icon` + background `tokio` runtime):**
  - On app launch, Velox initializes `Arc<VeloxEngine>` on a dedicated multi-threaded `tokio::runtime::Runtime` and registers the Windows System Tray icon & context menu (`Open Studio`, `Start All`, `Stop All`, `Projects ▸`, `Quit Velox`).
  - Opening the Studio spawns the Dioxus Desktop WebView2 window bound to `Arc<VeloxEngine>`.
  - Clicking the window's Close (`X`) button intercepts `CloseRequested`, **destroys the WebView2 window** (releasing all browser/DOM memory), and leaves `VeloxEngine` + System Tray running.
  - Selecting `Quit Velox` from the tray triggers graceful shutdown of all active dev servers, `php-cgi` workers, and `mysqld.exe` before exiting.
  - Single-instance lock (named Windows Mutex / local IPC pipe): launching `velox.exe` a second time focuses or re-opens the Studio window of the existing instance.

### 5.2 Directory & Data Layout
All runtime binaries and state live in a portable-friendly app root (`%LOCALAPPDATA%\Velox\` by default, or beside `velox.exe` if a `portable.flag` file exists—*builder's call*):
```text
velox-data/
├── bin/
│   ├── php/current/          # Portable Windows PHP (php-cgi.exe, php.exe, php.ini)
│   └── mariadb/current/      # Portable MariaDB (mysqld.exe, mysqladmin.exe, mysql.exe)
├── data/
│   └── mariadb/              # MariaDB datadir + auto-generated my.ini + pre-start backups
├── certs/
│   ├── velox-root-ca.pem     # Local Root CA (trusted once in Windows Cert Store)
│   ├── velox-root-ca-key.pem
│   └── sites/                # Cached leaf TLS certs for *.test domains
├── config/
│   ├── settings.json         # Ports (80, 443, 3306, 9000), sleep timeout, theme ("light"|"dark")
│   └── projects.json         # Registered projects, domains, stack type, custom start commands
├── collections/              # Mini-Postman saved API collections & recent history (*.json)
└── logs/                     # Rotating logs for proxy, php-cgi, mariadb, and per-project stdout
```

### 5.3 Pure-Rust `.test` Reverse Proxy, FastCGI, and Sleep/Wake Engine
1. **Listeners:**
   - HTTP listener on `127.0.0.1:80` (optional redirect to HTTPS per project, or direct HTTP serving; handles WebSocket `Upgrade` headers).
   - HTTPS listener on `127.0.0.1:443` using `tokio-rustls` with dynamic `ResolvesServerCert` (generates & caches a leaf certificate signed by `velox-root-ca` on first request for any registered `<slug>.test` host).
2. **Host Routing (`Host` header / TLS SNI):**
   - Unknown `*.test` host → clean Velox diagnostic page (*"Domain `foo.test` isn't linked to a project yet — click to register in Velox"*).
   - **PHP / Laravel Project:**
     - Document root auto-detected: `<project_path>/public` if `public/index.php` exists (Laravel/Symfony), otherwise `<project_path>`.
     - Request path resolution order:
       1. If path maps to an existing non-PHP static file → stream directly from Rust with MIME type & `Cache-Control: no-cache` for instant dev reloads.
       2. If path maps to an existing `*.php` file (or directory containing `index.php`) → forward via FastCGI to the managed `php-cgi.exe` pool (`127.0.0.1:9000`, default 4 worker processes auto-restarted if `PHP_FCGI_MAX_REQUESTS` exits).
       3. Otherwise, if `<docroot>/index.php` exists → rewrite internally to `/index.php` with `SCRIPT_FILENAME`, `REQUEST_URI`, and `QUERY_STRING` (standard Laravel front-controller routing).
       4. Otherwise → 404 diagnostic page.
   - **Next.js / React / Node Project (with On-Demand Sleep/Wake):**
     - Each JS project is assigned a deterministic free internal port (e.g., `4100..4999`) injected via `PORT=<port>` (and `--port <port>` for Vite scripts when detected) so multiple Next.js/React projects never collide on `:3000`.
     - **State = `Awake`:** Proxy HTTP requests and bidirectional WebSocket streams (`/_next/webpack-hmr`, Vite HMR) directly to `127.0.0.1:<assigned_port>`, updating `last_active_at`.
     - **State = `Sleeping`:** On incoming browser `GET`, transition to `Waking`, spawn the project's dev command (`npm run dev` / `pnpm dev` / custom command) inside a Windows Job Object, and immediately respond `200 OK` (or `503` for non-HTML `fetch` API calls with `Retry-After: 2`) with a lightweight Monochrome-Bento HTML splash screen that polls `/__velox_wake_status` every 400 ms and reloads the page automatically the instant `127.0.0.1:<assigned_port>` accepts TCP connections.
     - **Idle Reaper Task:** Background Tokio ticker checks every 30 seconds; if an `Awake` JS project has `now - last_active_at > idle_timeout` (default 15 mins) and 0 active WebSocket/HTTP streams, Wait—**important nuance**: Next.js/Vite open a persistent HMR WebSocket whenever a browser tab is left open! Therefore:
       - Activity tracking counts incoming HTTP requests; if the user selects **"Sleep when idle (even if tab open)"** (default: 15 min without HTTP navigation/API requests, or 5 min after last HMR WS closes—*configurable in settings*), Velox cleanly terminates the Node job object and transitions to `Sleeping`.

### 5.4 Project Registration & `.env` Sync
When the user clicks `+ Add Project` and picks a folder (or drags a folder in):
1. **Stack Auto-Detection:**
   - `artisan` + `composer.json` → **Laravel** (docroot `public/`, route scanner: `artisan`).
   - `index.php` or `*.php` without `package.json` dev server → **Plain PHP** (docroot `.`, route scanner: filesystem `.php`).
   - `next.config.{js,mjs,ts}` → **Next.js** (dev command from `package.json` `scripts.dev`, route scanner: Next App/Pages API router).
   - `package.json` with `vite` / `react-scripts` / `dev` → **React / Node** (dev command `scripts.dev`).
2. **Domain & Optional Database Setup:**
   - Default domain `<folder-slug>.test` (editable). Triggers elevated `hosts` sync if not yet present.
   - Checkbox (enabled by default for Laravel/PHP): *"Create MariaDB database `<folder_slug_snake>` & sync `.env`"*.
3. **Non-Destructive `.env` Sync:**
   - Reads `.env` line-by-line (copying `.env.example` → `.env` first if `.env` is missing; for Laravel, also offers 1-click `php artisan key:generate` if `APP_KEY` is blank).
   - Updates only targeted keys (`APP_URL=https://<domain>`, `DB_CONNECTION=mysql` if Laravel, `DB_HOST=127.0.0.1`, `DB_PORT=<mariadb_port>`, `DB_DATABASE=<db_name>`, `DB_USERNAME=root`, `DB_PASSWORD=`) while keeping all comments, blank lines, and user keys untouched.

### 5.5 Port Doctor & Safe MariaDB Lifecycle
- **Port Doctor:** Queries Windows TCP listener tables (`GetExtendedTcpTable` via crate/API) + process metadata (`sysinfo`) every 2 seconds while viewing the tab (and before starting any service).
  - Monitored ports: Proxy (`80`, `443`), MariaDB (`3306`), PHP FastCGI (`9000`), common dev ports (`3000`, `5173`, `8000`), and all assigned project ports.
  - Actions on conflict:
    1. **Kill Process:** Terminates external PID (prompts UAC only if owned by a system service like Windows `MySQL80` or `W3SVC`, with a clear warning).
    2. **Auto-Shift Port:** Moves Velox's service (e.g., MariaDB `3306` → `3307`) in `settings.json`, regenerates `my.ini`, restarts MariaDB, and runs `.env` Sync across registered projects in one click.
- **Safe MariaDB Guard:**
  - Generates a clean, isolated `my.ini` pointing strictly to `velox-data/data/mariadb/` (preventing cross-contamination with any stray `C:\xampp\mysql` configs!).
  - On first bootstrap, initializes data directory via `mysql_install_db.exe` / `mysqld --initialize-insecure`.
  - Before starting `mysqld.exe`, checks for unclean PID lockfiles and rotates a lightweight metadata/dump backup hook; on shutdown, runs `mysqladmin -u root --port=<port> shutdown` with a 10-second graceful wait before closing the Job Object.

### 5.6 Smart Mini-Postman (API Tester)
- **Route Auto-Discovery Engine:**
  - **Laravel:** Spawns `bin/php/current/php.exe artisan route:list --json` inside the project directory (cached, with 1-click `↻ Refresh Routes` button + auto-refresh when `routes/*.php` mtime changes). Filters/groups `api/*` and `web` routes with HTTP method badges (`GET`, `POST`, `PUT`, `DELETE`).
  - **Next.js:** Walks `app/api/**/route.{ts,js}` (parsing exported `GET`, `POST`, `PUT`, `PATCH`, `DELETE` function names via fast regex/line scan, converting `[id]` → `:id`) and `pages/api/**/*.{ts,js}`.
  - **Plain PHP:** Scans `*.php` relative paths under docroot.
- **Request Execution & Storage:**
  - Clicking any discovered route pre-fills Method + `https://<project>.test/<path>`.
  - Request editor supports Query Params key-value table, Headers table, Auth (`None`, `Bearer Token`, `Basic`), and JSON/Form body editor with 1-click *"Format JSON"* (`serde_json` pretty-print + validation error indicator).
  - Executed via `reqwest::Client` (configured to trust `velox-root-ca.pem` so local `https://*.test` works seamlessly!).
  - Response viewer displays HTTP status badge, elapsed ms, byte size, formatted JSON tree/code block, and response headers.
  - Saved collections and last 50 history items stored in `velox-data/collections/<project_or_collection>.json`.

### 5.7 Quick Database Viewer
- **Connection:** Uses `sqlx::mysql::MySqlPool` connected to Velox's local MariaDB (`127.0.0.1:<mariadb_port>`, `root`)—with an option to connect to an external local MySQL port if needed.
- **Capabilities (scoped for 90% daily dev speed):**
  - Left sidebar: `+ Create Database` quick input, database selector, table list with approximate row counts.
  - Main workspace tabs:
    1. **Rows:** Clean paginated table (`LIMIT 100 OFFSET N`), column sort click, quick `WHERE` filter bar, `+ Insert Row` drawer, inline/drawer row edit (keyed by primary key; read-only warning if table has no PK), and row delete confirmation.
    2. **Structure:** Column names, types, nullability, keys, defaults (`SHOW FULL COLUMNS`).
    3. **SQL Query:** Multi-line SQL input + `Run Query (Ctrl+Enter)` rendering result sets or affected-row counts.
  - **Import / Export `.sql`:** Streams `.sql` dumps cleanly by piping to/from `bin/mariadb/current/mysql.exe` and `mysqldump.exe` (`mariadb-dump.exe`) asynchronously so large coursework `.sql` dumps import fast and reliably without Rust SQL parser edge cases.

---

## 6. UI & Visual Design System (From `ui-sample.html` & `ui-sample.mp4`)

Velox adopts the exact **Monochrome Bento** aesthetic and interaction model defined in `ui-sample.html`:

### 6.1 Design Tokens & Dual Theme (`data-theme="light" | "dark"`)
- **Typography:** `Inter` (`400`, `500`, `600`, `700`), tight display tracking (`-0.03em`) on page titles and KPI numbers, `tabular-nums` mandatory on all ports, latencies, row counts, and memory gauges.
- **Light Mode (Default):**
  - App Canvas: `#F3F4F2` | Primary Ink: `#141517` | Muted Ink: `#6B7077`
  - Standard Card: `#FFFFFF`, `rounded-[22px]`, `border-black/[0.04]`, `shadow-[0_2px_10px_rgba(0,0,0,0.025)]`
  - Featured Hero Dark Card: `#16171A` with crisp white metrics & `#4ADE80` on `#1A3828` positive status pills
  - Secondary Tinted Card (4th KPI slot / Kanban column well): `#E3E5E1` / `#E9EBEA`
- **Dark Mode (Toggled from Left Floating Rail):**
  - App Canvas: `#111214` | Primary Ink: `#F4F5F6`
  - Standard Card: `#18191C`, `border-white/[0.06]` | Featured Card: `#1B1D21`
  - Active Pill Inversion: `#FFFFFF` pill background with `#111214` text.
- **Semantic Status Dots:** `#22C55E` (Running / Healthy), `#F59E0B` (Sleeping / Port Warning), `#EF4444` (Error / Port Clash), `#9CA3AF` (Stopped).

### 6.2 Shell & Views
- **Top Header Bar:**
  - Left: Brand mark (`34x34px` rounded-`[10px]` obsidian square + app name).
  - Center Capsule Nav (`rounded-full bg-white p-1`):
    1. `Dashboard`
    2. `Projects` (with count badge, e.g. `4`)
    3. `API Tester`
    4. `Database`
    5. `Port Doctor` (shows red/amber badge count when conflicts > 0)
  - Right Status & Action: Live status pill (`● 3 services live`) + Primary action pill (`Start All` / `Stop All` or contextual `+ Add Project`).
- **Left Floating Vertical Capsule Rail (`w-[52px] rounded-full bg-[#161719]`):**
  - Quick icons with hover tooltips: `Overview`, `Projects Board`, `Live Logs Drawer` (slide-over real-time stdout/stderr viewer for Proxy/PHP/MariaDB/Node), `Runtimes & Settings` (1-click PHP/MariaDB downloader, Root CA trust button, idle timeout), divider, and `Theme Toggle` (Moon/Sun).
- **View Layouts:**
  1. **Control Panel (Revised from Dashboard after Sprint 1 User Testing):** Replaces abstract KPI/RAM telemetry cards and the 80/100 score gauge with an immediately familiar **XAMPP + Laragon Control Panel** styled in Monochrome Bento tokens:
     - **Top Header:** `Control Panel` · `Projects` · `API Tester` · `Database` · `Netstat` pills, live running count, and **`▶ Start All` / `■ Stop All`** primary button (no native Win32 `Window Edit Help` menu bar).
     - **Services Table (`col-span-8`):** Two primary rows matching daily dev muscle memory — **`Web Server`** (built-in Rust HTTP server serving `velox-data/www` on `http://localhost:<http_port>` + PHP FastCGI execution) and **`MySQL`** (MariaDB 11.4) — displaying `Status`, `PID`, `Port`, and per-row **`Start/Stop`**, **`Web` / `Database`**, **`Config`** (`php.ini` / `my.ini`), and **`Logs`** buttons.
     - **Quick Actions Sidebar (`col-span-4`):** Laragon/XAMPP 1-click buttons for **`▶ Start All`**, **`🗄️ Database`**, **`🌐 Open Web`**, **`📁 Explorer (www)`**, **`💻 Terminal`** (shell preloaded with portable PHP & MariaDB `PATH`), **`🩺 Netstat`**, and **`📦 Runtimes`**.
     - **Permanent Bottom Live Console Log:** Always-visible scrollable log console (`[Velox]`, `[Web]`, `[MySQL]`) with filter pills and plain human-readable messages (zero raw `IPC error:` prefixes), plus a visual progress bar (`%` width bar) in the Runtime Installer modal.
  2. **Projects (Kanban/Status Board style from View 3 of `ui-sample.html`):** Summary banner + stack filter chips + 3 clean columns: `Running / Awake`, `Sleeping (On-Demand)`, and `Stopped`. Each card displays stack pill (`Laravel`, `Next.js`, `PHP`, `React`), clickable `https://<name>.test` link, internal port, and quick buttons (`Open`, `.env Sync`, `API`, `Sleep/Stop`).
  3. **API Tester:** 12-column Bento split (`col-span-4` card: Project dropdown + Auto-Detected Routes / Saved Collections / History list; `col-span-8` stacked cards: Request composer bar & tabs on top, Response status/latency/JSON viewer below).
  4. **Database:** 12-column Bento split (`col-span-3` card: DB selector, `+ New DB`, table list; `col-span-9` card: `Rows` / `Structure` / `SQL` segmented pills, `.sql` Import/Export buttons, paginated table grid).
  5. **Port Doctor:** Summary health banner + clean Bento table of watched & active ports with process owner details and 1-click `Kill` or `Auto-Shift & Sync .env` pills.

---

## 7. Phased Implementation Slices (Within v1)

Because this is a full multi-subsystem desktop application, implementation planning should sequence work into four vertical, testable milestones rather than building everything at once:
1. **Milestone 1 — Shell, Runtime Bootstrapper & Service Supervisor:** Decoupled Tokio engine + System Tray lifecycle (WebView destroy/recreate), Monochrome Bento UI shell (`ui-sample.html` translated to Dioxus + Tailwind v4 with Light/Dark toggle), 1-click portable PHP & MariaDB downloader (`bin/`), safe MariaDB startup/shutdown, and Port Doctor.
2. **Milestone 2 — Pure-Rust `.test` Proxy, FastCGI, Sleep/Wake & Projects Board:** HTTP/HTTPS proxy (`:80`/`:443`), elevated `hosts` & Root CA helper, PHP/Laravel FastCGI serving, Next.js/React WebSocket proxy + On-Demand Sleep/Wake splash screen, Project registration, and `.env` Sync.
3. **Milestone 3 — Smart Mini-Postman (API Tester):** `reqwest` runner trusting local CA, Laravel/Next.js/PHP route auto-detection, JSON request/response UI, and local collection/history JSON persistence.
4. **Milestone 4 — Quick Database Viewer:** `sqlx` MariaDB pool, 1-click DB creation wired into project setup, paginated table browser & row CRUD, SQL query tab, and `.sql` import/export via `mysql.exe` / `mariadb-dump.exe`.

---

## 8. Left to the Builder's Discretion

The following implementation details do not alter user-facing behavior and are intentionally left to the builder during planning/coding:
- Exact crate selection for FastCGI wire framing (existing crate vs ~250-line minimal FastCGI record encoder/decoder over `tokio::net::TcpStream`), Windows TCP table inspection, and tray/window management with Dioxus `0.6+`.
- Exact official download mirror URLs and pinned minor versions for portable Windows PHP 8.3+ (x64 Non-Thread-Safe zip for FastCGI) and MariaDB 11.x (x64 zip), including checksum verification and progress bar UX.
- Lightweight JSON/SQL syntax highlighting technique inside Dioxus RSX (e.g., pure-Rust tokenizer rendering styled `<span>` elements overlaid or paired with monospace editor input, avoiding heavy JS editors).
- Bundled offline `Inter` font files (`woff2`) and Tailwind v4 CLI build integration inside `build.rs` / Dioxus asset pipeline.
