# Velox Milestone 1 (Core Engine, Portable Runtimes, Port Doctor & Bento Shell) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the runnable pure-Rust Windows desktop foundation of Velox: a decoupled background Tokio engine with Windows Job Object process supervision, a System Tray host that destroys the WebView2 UI window when closed (~10–15 MB background RAM), a 1-click portable PHP & MariaDB bootstrapper with safe MariaDB shutdown, Port Doctor conflict resolution, and the Monochrome Bento Dioxus + Tailwind v4 UI shell.

**Architecture:** A 3-crate Cargo workspace separates headless server logic from UI rendering and desktop window lifecycle: `velox-engine` owns config persistence, Windows Job Objects, ring-buffer logging, native TCP port inspection, and portable PHP/MariaDB lifecycle without any WebView dependencies; `velox-ui` provides owned `rust-ui`-style Dioxus `0.6` RSX components implementing the exact Monochrome Bento design system from `ui-sample.html`; `velox-app` owns the single-instance lock, persistent Tokio runtime, Windows System Tray menu, and on-demand creation/destruction of the Dioxus WebView2 window.

**Tech Stack:** Rust (2021 edition, `x86_64-pc-windows-msvc`), `tokio`, `serde` / `serde_json`, `thiserror`, `windows-sys` (`Win32_System_JobObjects`, `Win32_System_Threading`, `Win32_NetworkManagement_IpHelper`, `Win32_Networking_WinSock`), `sysinfo`, `reqwest` (rustls-tls, stream), `zip`, `dioxus` (`0.6`, `desktop`), `tray-icon`, Tailwind CSS v4 CLI.

**Spec:** `docs/superpowers/specs/2026-12-15-rust-local-dev-server-design.md` (Milestone 1 of 4; Milestones 2–4 will each have their own focused plan once Milestone 1 compiles and passes verification).

## Global Constraints

- Platform: Windows 10 / Windows 11 (`x86_64`), running under standard non-Administrator privileges during normal operation.
- 100% Rust codebase; Dioxus Desktop (`0.6+`) with offline-bundled CSS compiled from Tailwind CSS v4 (zero runtime CDN dependencies).
- Closing the Studio window (`X`) MUST destroy/unload the WebView2 window rather than hiding it, keeping `VeloxEngine` + System Tray alive; only `Quit Velox` from the tray terminates services and exits.
- Every spawned child process (`mysqld.exe`, `php-cgi.exe`, etc.) MUST be assigned to a Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
- Monochrome Bento design tokens from `ui-sample.html`: Light canvas `#F3F4F2`, card `#FFFFFF`, hero dark card `#16171A`, muted sage card `#E3E5E1`, ink `#141517`; Dark canvas `#111214`, card `#18191C`, hero `#1B1D21`, active pill `#FFFFFF` with `#111214` text; `rounded-[22px]` cards and `tabular-nums` on all metrics/ports.

## Review Focus

1. **Corrupted `settings.json` after an unexpected laptop power cut** — `ConfigStore::load_or_recover` must rename unreadable/malformed JSON to `settings.json.corrupt.bak` and return default `AppSettings` rather than crashing on startup (pinned in Task 1).
2. **Windows user paths containing spaces or Unicode** (e.g., `C:\Users\Rizky Pratama\ Kuliah\velox-data`) — generated `my.ini` and `php.ini` paths must be normalized to forward slashes and double-quoted so `mysqld.exe` and `php-cgi.exe` boot reliably (pinned in Task 4).
3. **Stale MariaDB PID lockfile (`mysqld.pid`) after hard power loss** — `MariaDbManager::clean_stale_pid` must remove `mysqld.pid` when the recorded PID is dead or no longer a `mysqld` process, while refusing to start a duplicate daemon if a live `mysqld` process owns that PID (pinned in Task 4).
4. **Network drop or corrupt `.zip` mid-download during 1-Click Runtime Setup** — archives must download to `.part` and extract into a staging directory before atomic rename into `bin/php/current` or `bin/mariadb/current`, leaving no half-broken runtime directory behind (pinned in Task 4).
5. **Killing Velox itself or Windows system PIDs (`0`, `4`) from Port Doctor** — `PortDoctor::kill_process` must reject `pid == 0`, `pid == 4`, and `pid == self_pid` with `PortError::ProtectedProcess(pid)` before invoking OS process termination (pinned in Task 3).

---

## File Structure

- `Cargo.toml` — Workspace manifest defining `crates/velox-engine`, `crates/velox-ui`, `crates/velox-app`, and shared dependency versions.
- `.gitignore` — Excludes `/target`, `/velox-data`, `*.part`, `.superpowers/`.
- `crates/velox-engine/Cargo.toml` — Headless engine dependencies (zero UI/WebView crates).
- `crates/velox-engine/src/lib.rs` — Exports modules and `VeloxEngine` facade (`Arc`-shared state across tray and UI).
- `crates/velox-engine/src/error.rs` — `EngineError` and `PortError` typed errors.
- `crates/velox-engine/src/config.rs` — `VeloxPaths` (portable vs `%LOCALAPPDATA%\Velox`), `ThemeMode`, `AppSettings`, atomic save & corrupt-file recovery.
- `crates/velox-engine/src/log_hub.rs` — Thread-safe bounded ring buffer + `tokio::sync::broadcast` stream of `LogEntry` items.
- `crates/velox-engine/src/supervisor.rs` — Windows Job Object wrapper (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) and managed child process spawner/stopper with hidden console (`CREATE_NO_WINDOW`).
- `crates/velox-engine/src/port_doctor.rs` — Windows IPv4/IPv6 TCP listener table inspection (`GetExtendedTcpTable`), PID-to-process enrichment (`sysinfo`), protected-PID kill guard, and next-free-port finder.
- `crates/velox-engine/src/runtimes.rs` — Atomic `.zip` runtime installer, `my.ini` / `php.ini` generator, stale-PID guard, MariaDB initializer, and `mysqladmin shutdown` graceful stopper.
- `crates/velox-engine/src/ipc.rs` — Authenticated loopback RPC server & client (`EngineSnapshot`, `IpcCommand`, `IpcResponse`, 32-byte session token) bridging the persistent Tray daemon (`velox.exe`) and the on-demand UI process (`velox.exe --studio`).
- `crates/velox-ui/Cargo.toml` — Dioxus `0.6` library crate depending on `velox-engine`.
- `crates/velox-ui/assets/input.css` & `crates/velox-ui/assets/tailwind.css` — Tailwind v4 source & compiled offline stylesheet matching `ui-sample.html`.
- `crates/velox-ui/src/lib.rs` — `StudioApp` root component, `ActiveTab` state, theme wrapper (`data-theme`), and context wiring.
- `crates/velox-ui/src/components.rs` — Owned `rust-ui`-style primitives (`TopHeader`, `FloatingRail`, `BentoKpiCard`, `RadialHealthGauge`, `StatusPill`).
- `crates/velox-ui/src/views/dashboard.rs` — Dashboard Bento KPI grid, 240° radial engine gauge, and core service control cards.
- `crates/velox-ui/src/views/port_doctor.rs` — Watched-port conflict table with `Kill Process` and `Auto-Shift Port` triggers.
- `crates/velox-ui/src/views/drawers.rs` — Slide-over `LiveLogsDrawer` and `RuntimeSetupModal` (1-click PHP/MariaDB bootstrap progress).
- `crates/velox-app/Cargo.toml` — Binary crate (`velox`) wiring `tokio`, `tray-icon`, `velox-engine`, and `velox-ui`.
- `crates/velox-app/src/single_instance.rs` — Named Windows Mutex + wakeup Event so launching `velox.exe` twice re-opens the existing Studio window.
- `crates/velox-app/src/main.rs` — Tray host & on-demand Dioxus window controller (destroys WebView2 on window close, respawns on tray click or second-instance event).

---

### Task 1: Workspace Scaffold, Data Directory Layout & Atomic Config Store

**Files:**
- Create: `Cargo.toml`
- Create: `.gitignore`
- Create: `crates/velox-engine/Cargo.toml`
- Create: `crates/velox-engine/src/error.rs`
- Create: `crates/velox-engine/src/config.rs`
- Create: `crates/velox-engine/src/lib.rs`

**Interfaces:**
- Consumes: none (foundation task).
- Produces:
  - `velox_engine::error::EngineError`
  - `velox_engine::config::ThemeMode` (`Light`, `Dark`)
  - `velox_engine::config::VeloxPaths { root, bin_php, bin_mariadb, data_mariadb, certs_dir, config_dir, collections_dir, logs_dir }` with `VeloxPaths::resolve(exe_dir: &Path, local_app_data: &Path) -> Self` and `VeloxPaths::ensure_dirs(&self) -> Result<(), EngineError>`
  - `velox_engine::config::AppSettings { http_port: u16, https_port: u16, mariadb_port: u16, php_fcgi_port: u16, idle_sleep_minutes: u32, theme: ThemeMode }`
  - `velox_engine::config::ConfigStore::load_or_recover(config_dir: &Path) -> Result<AppSettings, EngineError>`
  - `velox_engine::config::ConfigStore::save_atomic(config_dir: &Path, settings: &AppSettings) -> Result<(), EngineError>`

- [ ] **Step 1: Verify Rust MSVC toolchain, initialize Git repository, and write failing config tests**

Verify `cargo --version` and `rustc -vV` (`x86_64-pc-windows-msvc`; if missing on host, install via `winget install Rustlang.Rustup` / `rustup default stable-x86_64-pc-windows-msvc` with user permission first). Initialize git if `.git` is absent, create workspace `Cargo.toml` (starting with `members = ["crates/velox-engine"]`), stub `VeloxPaths` / `ConfigStore`, and add unit tests in `crates/velox-engine/src/config.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn resolves_portable_root_when_flag_exists_else_appdata() {
        let exe = tempdir().unwrap();
        let appdata = tempdir().unwrap();

        let standard = VeloxPaths::resolve(exe.path(), appdata.path());
        assert_eq!(standard.root, appdata.path().join("Velox"));

        std::fs::write(exe.path().join("portable.flag"), b"").unwrap();
        let portable = VeloxPaths::resolve(exe.path(), appdata.path());
        assert_eq!(portable.root, exe.path().join("velox-data"));
        assert_eq!(portable.bin_php, exe.path().join("velox-data").join("bin").join("php").join("current"));
    }

    #[test]
    fn recovers_from_corrupted_settings_json_with_backup() {
        let dir = tempdir().unwrap();
        let settings_file = dir.path().join("settings.json");
        std::fs::write(&settings_file, b"{ broken json").unwrap();

        let loaded = ConfigStore::load_or_recover(dir.path()).unwrap();
        assert_eq!(loaded.http_port, 80);
        assert_eq!(loaded.mariadb_port, 3306);
        assert_eq!(loaded.idle_sleep_minutes, 15);
        assert!(dir.path().join("settings.json.corrupt.bak").exists());
    }

    #[test]
    fn saves_and_reloads_settings_atomically() {
        let dir = tempdir().unwrap();
        let mut s = AppSettings::default();
        s.mariadb_port = 3307;
        s.theme = ThemeMode::Dark;

        ConfigStore::save_atomic(dir.path(), &s).unwrap();
        let loaded = ConfigStore::load_or_recover(dir.path()).unwrap();
        assert_eq!(loaded.mariadb_port, 3307);
        assert_eq!(loaded.theme, ThemeMode::Dark);
        assert!(!dir.path().join("settings.json.tmp").exists());
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine config::tests`
Expected: FAIL (unimplemented stubs / assertion failures).

- [ ] **Step 3: Implement `EngineError`, `VeloxPaths`, `AppSettings`, and `ConfigStore`**

Implement `crates/velox-engine/src/error.rs` and `crates/velox-engine/src/config.rs`. Default `AppSettings` values: `http_port: 80`, `https_port: 443`, `mariadb_port: 3306`, `php_fcgi_port: 9000`, `idle_sleep_minutes: 15`, `theme: ThemeMode::Light`. Write temporary file `settings.json.tmp` and `std::fs::rename` over `settings.json` for atomic saves.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine config::tests`
Expected: PASS (3 passed).

- [ ] **Step 5: Commit**

```powershell
git add .gitignore Cargo.toml Cargo.lock crates/velox-engine
git commit -m "feat(engine): add data layout resolution and atomic config persistence"
```

---

### Task 2: Ring-Buffer Log Hub & Windows Job Object Process Supervisor

**Files:**
- Create: `crates/velox-engine/src/log_hub.rs`
- Create: `crates/velox-engine/src/supervisor.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/Cargo.toml`

**Interfaces:**
- Consumes: `EngineError` (Task 1).
- Produces:
  - `velox_engine::log_hub::{ServiceId, LogEntry, LogHub}`:
    - `ServiceId { Proxy, MariaDb, PhpFastCgi, Project(String) }`
    - `LogHub::new(capacity: usize) -> Self`
    - `LogHub::push(&self, entry: LogEntry)`
    - `LogHub::recent(&self, filter: Option<&ServiceId>) -> Vec<LogEntry>`
    - `LogHub::subscribe(&self) -> tokio::sync::broadcast::Receiver<LogEntry>`
  - `velox_engine::supervisor::{ServiceState, JobSupervisor}`:
    - `ServiceState { Stopped, Starting, Running { pid: u32 }, Stopping, Failed(String) }`
    - `JobSupervisor::new(log_hub: Arc<LogHub>) -> Result<Self, EngineError>`
    - `JobSupervisor::spawn_managed(&self, id: ServiceId, cmd: tokio::process::Command) -> Result<u32, EngineError>`
    - `JobSupervisor::stop_service(&self, id: &ServiceId, timeout: Duration) -> Result<(), EngineError>`
    - `JobSupervisor::state(&self, id: &ServiceId) -> ServiceState`
    - `JobSupervisor::managed_pids(&self) -> HashSet<u32>`

- [ ] **Step 1: Write failing tests for `LogHub` ring eviction and `JobSupervisor` child lifecycle**

Add tests in `crates/velox-engine/src/log_hub.rs` and `crates/velox-engine/src/supervisor.rs` (spawning `ping.exe -t 127.0.0.1` as a real long-running Windows child process to verify stdout capture, PID tracking, and clean termination):

```rust
#[tokio::test]
async fn spawns_captures_stdout_and_stops_windows_child_process() {
    let hub = Arc::new(LogHub::new(100));
    let sup = JobSupervisor::new(hub.clone()).unwrap();

    let mut cmd = tokio::process::Command::new("cmd.exe");
    cmd.args(["/C", "echo velox-hello && ping -n 30 127.0.0.1 >NUL"]);

    let pid = sup.spawn_managed(ServiceId::PhpFastCgi, cmd).await.unwrap();
    assert!(sup.managed_pids().contains(&pid));

    tokio::time::sleep(Duration::from_millis(250)).await;
    let logs = hub.recent(Some(&ServiceId::PhpFastCgi));
    assert!(logs.iter().any(|l| l.line.contains("velox-hello")));

    sup.stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(2)).await.unwrap();
    assert_eq!(sup.state(&ServiceId::PhpFastCgi), ServiceState::Stopped);
}
```

Also include a unit test `evicts_oldest_entries_past_capacity` on `LogHub::new(3)`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine supervisor`
Expected: FAIL.

- [ ] **Step 3: Implement `LogHub` and Windows Job Object `JobSupervisor`**

Use `windows-sys` (`CreateJobObjectW`, `SetInformationJobObject` with `JobObjectExtendedLimitInformation` and `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `AssignProcessToJobObject`, `CloseHandle`) and configure `Command::creation_flags(CREATE_NO_WINDOW)` (`0x08000000`) so background daemons never flash black console windows on screen. Pipe child `stdout` and `stderr` via `tokio::io::BufReader::lines()` into `LogHub`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine
git commit -m "feat(engine): add Windows Job Object process supervisor and ring-buffer log hub"
```

---

### Task 3: Port Doctor Native TCP Scanner & Protected Kill Guard

**Files:**
- Create: `crates/velox-engine/src/port_doctor.rs`
- Modify: `crates/velox-engine/src/error.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/Cargo.toml`

**Interfaces:**
- Consumes: `EngineError` (Task 1).
- Produces:
  - `velox_engine::error::PortError` (`ProtectedProcess(u32)`, `OsError(String)`, `NoFreePortFound(u16)`)
  - `velox_engine::port_doctor::{PortOwner, PortStatus, PortDoctor}`:
    - `PortDoctor::scan_watched_ports(watched: &[(u16, &'static str)], managed_pids: &HashSet<u32>) -> Result<Vec<PortStatus>, PortError>`
    - `PortDoctor::kill_process(pid: u32, self_pid: u32) -> Result<(), PortError>`
    - `PortDoctor::find_next_free_port(start_port: u16) -> Result<u16, PortError>`

- [ ] **Step 1: Write failing tests for live TCP listener detection, protected PID guard, and free-port shifting**

Add tests in `crates/velox-engine/src/port_doctor.rs`:

```rust
#[test]
fn detects_bound_local_tcp_listener_and_marks_unmanaged_conflict() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let bound_port = listener.local_addr().unwrap().port();

    let statuses = PortDoctor::scan_watched_ports(&[(bound_port, "TestPort")], &HashSet::new()).unwrap();
    assert_eq!(statuses.len(), 1);
    let st = &statuses[0];
    assert!(st.conflict);
    assert_eq!(st.owner.as_ref().unwrap().pid, std::process::id());

    let mut managed = HashSet::new();
    managed.insert(std::process::id());
    let statuses_managed = PortDoctor::scan_watched_ports(&[(bound_port, "TestPort")], &managed).unwrap();
    assert!(!statuses_managed[0].conflict);
}

#[test]
fn refuses_to_kill_system_or_self_pids() {
    let me = std::process::id();
    assert!(matches!(PortDoctor::kill_process(0, me), Err(PortError::ProtectedProcess(0))));
    assert!(matches!(PortDoctor::kill_process(4, me), Err(PortError::ProtectedProcess(4))));
    assert!(matches!(PortDoctor::kill_process(me, me), Err(PortError::ProtectedProcess(p)) if p == me));
}

#[test]
fn finds_next_free_port_skipping_occupied_one() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let occupied = listener.local_addr().unwrap().port();
    let next = PortDoctor::find_next_free_port(occupied).unwrap();
    assert_ne!(next, occupied);
    assert!(next > occupied);
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine port_doctor`
Expected: FAIL.

- [ ] **Step 3: Implement `PortDoctor` using `GetExtendedTcpTable` (`AF_INET` & `AF_INET6`) + `sysinfo`**

Query `MIB_TCPTABLE_OWNER_PID` / `MIB_TCP6TABLE_OWNER_PID` for `MIB_TCP_STATE_LISTEN` sockets via `windows-sys`, enrich owning PIDs with `sysinfo::System::new_with_specifics` (process name and executable path), flag `conflict = owner.is_some() && !is_velox_managed`, guard `0`, `4`, and `self_pid` in `kill_process`, and probe `TcpListener::bind(("127.0.0.1", candidate))` across `start_port..=65530` in `find_next_free_port`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine port_doctor`
Expected: PASS (3 passed).

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine
git commit -m "feat(engine): add Port Doctor native TCP scanner and protected kill guard"
```

---

### Task 4: Portable PHP/MariaDB Bootstrapper, Safe MariaDB Guard & `VeloxEngine` Facade

**Files:**
- Create: `crates/velox-engine/src/runtimes.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Modify: `crates/velox-engine/Cargo.toml`

**Interfaces:**
- Consumes: `VeloxPaths`, `AppSettings`, `ConfigStore` (Task 1), `JobSupervisor`, `LogHub`, `ServiceId`, `ServiceState` (Task 2), `PortDoctor` (Task 3).
- Produces:
  - `velox_engine::runtimes::{RuntimeKind, BootstrapPhase, DownloadProgress, RuntimeBootstrapper, ConfigTemplates, MariaDbManager}`:
    - `RuntimeBootstrapper::install_from_zip_atomic(archive_path: &Path, target_dir: &Path, required_exe: &str) -> Result<(), EngineError>`
    - `RuntimeBootstrapper::download_and_install(kind: RuntimeKind, paths: &VeloxPaths, progress_tx: tokio::sync::watch::Sender<Option<DownloadProgress>>) -> Result<(), EngineError>`
    - `ConfigTemplates::render_my_ini(paths: &VeloxPaths, port: u16) -> String`
    - `ConfigTemplates::render_php_ini(paths: &VeloxPaths) -> String`
    - `MariaDbManager::clean_stale_pid(datadir: &Path, is_live_mysqld: impl Fn(u32) -> bool) -> Result<(), EngineError>`
    - `MariaDbManager::start(&self, supervisor: &JobSupervisor, paths: &VeloxPaths, port: u16) -> Result<u32, EngineError>`
    - `MariaDbManager::shutdown_graceful(&self, supervisor: &JobSupervisor, paths: &VeloxPaths, port: u16) -> Result<(), EngineError>`
  - `velox_engine::VeloxEngine`:
    - `VeloxEngine::new(paths: VeloxPaths) -> Result<Arc<Self>, EngineError>`
    - `VeloxEngine::is_runtime_installed(&self, kind: RuntimeKind) -> bool`
    - `VeloxEngine::start_core_services(&self) -> Result<(), EngineError>`
    - `VeloxEngine::stop_all_services(&self) -> Result<(), EngineError>`
    - `VeloxEngine::shift_mariadb_port(&self) -> Result<u16, EngineError>`

- [ ] **Step 1: Write failing tests for Unicode/space config paths, stale PID guard, and atomic zip extraction**

Add unit tests in `crates/velox-engine/src/runtimes.rs`:

```rust
#[test]
fn renders_quoted_forward_slash_paths_for_spaces_and_unicode() {
    let tmp = tempfile::tempdir().unwrap();
    let spaced = tmp.path().join("Folder Kuliah Rizky").join("データ");
    let paths = VeloxPaths::resolve(&spaced, &spaced);

    let my_ini = ConfigTemplates::render_my_ini(&paths, 3307);
    assert!(my_ini.contains("port=3307"));
    assert!(my_ini.contains("datadir=\""));
    assert!(!my_ini.contains('\\'), "MariaDB my.ini must use forward slashes to avoid escape bugs");
}

#[test]
fn cleans_dead_mysqld_pid_but_errors_on_live_mysqld_pid() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("mysqld.pid");
    std::fs::write(&pid_file, "99999\n").unwrap();

    MariaDbManager::clean_stale_pid(dir.path(), |_| false).unwrap();
    assert!(!pid_file.exists());

    std::fs::write(&pid_file, "4242\n").unwrap();
    let err = MariaDbManager::clean_stale_pid(dir.path(), |pid| pid == 4242);
    assert!(err.is_err());
    assert!(pid_file.exists());
}

#[test]
fn rejects_corrupt_or_incomplete_zip_without_polluting_target_dir() {
    let dir = tempfile::tempdir().unwrap();
    let bad_zip = dir.path().join("corrupt.zip");
    std::fs::write(&bad_zip, b"not a zip").unwrap();
    let target = dir.path().join("bin").join("php").join("current");

    assert!(RuntimeBootstrapper::install_from_zip_atomic(&bad_zip, &target, "php-cgi.exe").is_err());
    assert!(!target.exists());
}
```

Also test a valid in-memory generated `.zip` containing a nested `mariadb-11.4-winx64/bin/mysqld.exe` flattening cleanly so `target.join("bin/mysqld.exe")` or `target.join("php-cgi.exe")` resolves directly as expected.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine runtimes`
Expected: FAIL.

- [ ] **Step 3: Implement `RuntimeBootstrapper`, `ConfigTemplates`, `MariaDbManager`, and `VeloxEngine`**

- Stream runtime downloads to `<root>/bin/<kind>.zip.part`, verify HTTP 2xx completion, rename to `.zip`, extract into a sibling staging folder (stripping a single top-level wrapper folder inside the zip if present, as MariaDB zips wrap everything in `mariadb-<ver>-winx64/`), verify `required_exe` exists, then atomically swap into `current/`.
- In `VeloxEngine::start_core_services`: start MariaDB (`mysqld.exe --defaults-file=<my.ini>`) and PHP FastCGI (`php-cgi.exe -b 127.0.0.1:<php_fcgi_port> -c <php.ini>` with `PHP_FCGI_MAX_REQUESTS=0`) if installed; in `stop_all_services`, run `MariaDbManager::shutdown_graceful` (`mysqladmin.exe -u root --protocol=tcp --port=<port> shutdown` with 10s timeout) and stop PHP FastCGI cleanly.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine`
Expected: PASS (all `velox-engine` tests pass).

- [ ] **Step 5: Commit**

```powershell
git add crates/velox-engine
git commit -m "feat(engine): add portable PHP/MariaDB bootstrapper, safe MariaDB guard, and VeloxEngine facade"
```

---

### Task 5: Monochrome Bento Dioxus UI Shell (`velox-ui`) & Loopback Studio Client

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/velox-engine/src/ipc.rs`
- Modify: `crates/velox-engine/src/lib.rs`
- Create: `crates/velox-ui/Cargo.toml`
- Create: `crates/velox-ui/assets/input.css`
- Create: `crates/velox-ui/assets/tailwind.css`
- Create: `crates/velox-ui/src/components.rs`
- Create: `crates/velox-ui/src/views/mod.rs`
- Create: `crates/velox-ui/src/views/dashboard.rs`
- Create: `crates/velox-ui/src/views/port_doctor.rs`
- Create: `crates/velox-ui/src/views/drawers.rs`
- Create: `crates/velox-ui/src/lib.rs`

**Interfaces:**
- Consumes: `Arc<VeloxEngine>`, `ThemeMode`, `PortStatus`, `LogEntry`, `ServiceId`, `ServiceState`, `RuntimeKind`, `DownloadProgress` (Tasks 1–4).
- Produces:
  - `velox_engine::ipc::{SessionInfo, EngineSnapshot, IpcRequest, IpcResponse, IpcServer, IpcClient}`:
    - `IpcServer::bind_loopback(engine: Arc<VeloxEngine>, session_file: &Path) -> Result<Self, EngineError>` (binds `127.0.0.1:0`, writes `{ port, token }` to `session_file`)
    - `IpcClient::from_session_file(session_file: &Path) -> Result<Self, EngineError>`
    - `IpcClient::call(&self, req: IpcRequest) -> Result<IpcResponse, EngineError>`
  - `velox_ui::{ActiveTab, StudioAppProps, StudioAppHost}`:
    - `ActiveTab` (`Dashboard`, `Projects`, `ApiTester`, `Database`, `PortDoctor`)
    - `StudioAppProps { client: IpcClient, initial_snapshot: EngineSnapshot }`
    - `StudioAppHost(props: StudioAppProps) -> dioxus::prelude::Element`

- [ ] **Step 1: Write failing tests for authenticated loopback IPC and SSR smoke render of `StudioAppHost`**

Add tests in `crates/velox-engine/src/ipc.rs` and `crates/velox-ui/src/lib.rs`:

```rust
// In crates/velox-engine/src/ipc.rs
#[tokio::test]
async fn ipc_roundtrips_snapshot_and_rejects_bad_token() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
    let engine = VeloxEngine::new(paths.clone()).unwrap();
    let session_file = paths.config_dir.join("session.json");

    let _server = IpcServer::bind_loopback(engine, &session_file).await.unwrap();
    let client = IpcClient::from_session_file(&session_file).unwrap();

    let snap = client.get_snapshot().await.unwrap();
    assert_eq!(snap.settings.mariadb_port, 3306);

    let bad_client = IpcClient::new(client.port(), "wrong-token".into());
    assert!(bad_client.get_snapshot().await.is_err());
}
```

And in `crates/velox-ui/src/lib.rs`, render `StudioAppHost` via `VirtualDom` + `dioxus_ssr::render` asserting `data-theme="light"`, `bg-[#F3F4F2]`, and all 5 primary pill labels (`Dashboard`, `Projects`, `API Tester`, `Database`, `Port Doctor`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p velox-engine ipc` and `cargo test -p velox-ui`
Expected: FAIL.

- [ ] **Step 3: Implement `velox_engine::ipc`, compile offline Tailwind v4 CSS, and build `StudioAppHost`**

- Implement newline-delimited JSON RPC over `tokio::net::TcpListener` (`127.0.0.1:0`) with constant-time 32-byte hex bearer token verification on every request (`GetSnapshot`, `SetTheme(ThemeMode)`, `StartCoreServices`, `StopAllServices`, `KillPortPid(u32)`, `ShiftMariaDbPort`, `InstallRuntime(RuntimeKind)`, `RecentLogs(Option<ServiceId>)`).
- Translate `ui-sample.html` into Dioxus `0.6` RSX components embedding `include_str!("../assets/tailwind.css")` offline:
  - `FloatingRail` (`bg-[#161719] rounded-full`): Overview, Projects Board, Live Logs Drawer toggle, Runtimes & Settings modal toggle (with 1-Click Install PHP & MariaDB progress bars), and Light/Dark Theme toggle.
  - `TopHeader`: Brand mark (`Velox`), centered capsule tabs (`Dashboard`, `Projects`, `API Tester`, `Database`, `Port Doctor` with conflict badge), live services green dot pill (`● N services live`), and `Start All` / `Stop All` dark action pill.
  - `DashboardView`: 4 Bento KPI cards (`rounded-[22px]`: `#16171A` Engine & Memory card showing live daemon RSS, White Core Services PHP/MariaDB status card, White Projects ring card, `#E3E5E1` Sage Port Health card) + 12-col bottom row (`col-span-5` Dark 240° Radial Health Gauge + `col-span-7` Service & Runtime Quick Control card).
  - `PortDoctorView`: Watched ports (`80`, `443`, `3306`, `9000`, `3000`, `5173`, `8000`) with `Kill Process` and `Auto-Shift MariaDB Port` buttons wired to `IpcClient`.
  - Monochrome Bento preview cards for `Projects`, `API Tester`, and `Database` tabs ready for Milestones 2–4.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p velox-engine ipc` and `cargo test -p velox-ui`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-engine crates/velox-ui
git commit -m "feat(ui): add authenticated loopback IPC and Monochrome Bento Dioxus UI shell"
```

---

### Task 6: Single-Instance Lock, System Tray Daemon & Zero-RAM-on-Close Window Process (`velox-app`)

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/velox-app/Cargo.toml`
- Create: `crates/velox-app/src/single_instance.rs`
- Create: `crates/velox-app/src/main.rs`

**Interfaces:**
- Consumes: `VeloxEngine`, `VeloxPaths`, `IpcServer`, `IpcClient` (Tasks 1–5), `StudioAppHost`, `StudioAppProps` (Task 5).
- Produces:
  - `velox_app::single_instance::{AcquireOutcome, SingleInstanceGuard}`:
    - `SingleInstanceGuard::try_acquire(mutex_name: &str, event_name: &str) -> Result<AcquireOutcome, EngineError>`
    - `SingleInstanceGuard::poll_open_requested(&self) -> bool`
  - Binary `velox` supporting default daemon mode (`velox.exe`) and UI child window mode (`velox.exe --studio`)

- [ ] **Step 1: Write failing test for `SingleInstanceGuard` primary vs secondary wakeup**

Add `crates/velox-app` to workspace `Cargo.toml` and write unit test in `crates/velox-app/src/single_instance.rs`:

```rust
#[test]
fn second_acquire_signals_wakeup_event_and_returns_secondary() {
    let mutex = "Local\\VeloxTestMutex_M1";
    let event = "Local\\VeloxTestEvent_M1";

    let first = SingleInstanceGuard::try_acquire(mutex, event).unwrap();
    let guard = match first {
        AcquireOutcome::Primary(g) => g,
        AcquireOutcome::SecondaryNotified => panic!("expected primary"),
    };
    assert!(!guard.poll_open_requested());

    let second = SingleInstanceGuard::try_acquire(mutex, event).unwrap();
    assert!(matches!(second, AcquireOutcome::SecondaryNotified));
    assert!(guard.poll_open_requested());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p velox-app`
Expected: FAIL.

- [ ] **Step 3: Implement `SingleInstanceGuard`, System Tray Daemon, and `--studio` Child Window Mode**

- Implement `SingleInstanceGuard` using Windows `CreateMutexW` (`ERROR_ALREADY_EXISTS`) and auto-reset `CreateEventW` / `SetEvent` / `WaitForSingleObject(..., 0)`.
- In `crates/velox-app/src/main.rs`:
  - **When `--studio` flag is passed:** Read `session.json` via `IpcClient::from_session_file`, fetch initial `EngineSnapshot`, and launch `dioxus::LaunchBuilder::desktop()` with window title `"Velox"`, initial size `1360x860`, rendering `StudioAppHost`. When the user clicks Close (`X`), the `--studio` process exits cleanly—terminating `msedgewebview2.exe` completely (0 MB UI RAM) while the daemon continues running untouched.
  - **Default mode (no `--studio` flag):**
    1. Call `SingleInstanceGuard::try_acquire("Local\\VeloxDaemonMutex", "Local\\VeloxOpenWindowEvent")`; if `SecondaryNotified`, exit `0` immediately.
    2. Boot multi-threaded `tokio::runtime::Runtime`, `VeloxEngine::new`, and `IpcServer::bind_loopback`.
    3. Spawn `velox.exe --studio` once on startup (unless `--minimized` is passed) and track its `Child` handle so clicking `Open Velox Studio` while already open does not spawn duplicate windows.
    4. Run Win32 message pump + `tray-icon` menu (`Open Velox Studio`, `Start Core Services`, `Stop All Services`, `Quit Velox`), polling `guard.poll_open_requested()` and `MenuEvent::receiver()` to spawn `--studio`, start/stop services, or run `engine.stop_all_services()` and exit cleanly on `Quit Velox`.

- [ ] **Step 4: Run full workspace test suite and build verification**

Run: `cargo test --workspace`
Expected: PASS (all unit and integration tests across `velox-engine`, `velox-ui`, and `velox-app` pass).

Run: `cargo build --workspace`
Expected: `Finished` producing `target\debug\velox.exe`.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml Cargo.lock crates/velox-app
git commit -m "feat(app): add single-instance tray daemon and zero-RAM-on-close Studio window process"
```
