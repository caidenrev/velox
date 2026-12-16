<p align="center">
  <img src="assets/brand/velox-logo-3d.svg" width="88" height="88" alt="Velox Logo" />
</p>

<h1 align="center">Velox</h1>

<p align="center">
  <strong>Local Web Server & All-in-One Dev Studio for Windows — 100% Pure Rust.</strong><br/>
  Zero Apache · Zero Nginx · Zero Electron · Free & Portable alternative to XAMPP and Laragon.
</p>

---

## Features

- **Control Panel & System Tray** — Start/Stop Web Server (Rust HTTP/HTTPS + PHP FastCGI) & MySQL (MariaDB) with 1 click (**Start All / Stop All**), Live Console Log, Quick Actions (Terminal, MySQL CLI, Configs), and low-RAM background tray mode.
- **Multi-PHP Version Switcher (`8.1` / `8.2` / `8.3` / `8.4`)** — Install portable PHP runtimes and switch versions in 1 click with automatic `php.ini` & `mysqli.default_port` sync.
- **Projects Kanban & 1-Click Generator** — Auto-scans `C:\velox\www`, creates new **PHP**, **Laravel**, **Next.js**, or **React + Vite** projects with auto-DB & `.env` sync, automatic `https://*.test` local SSL proxy, and on-demand Sleep/Wake for JS dev servers.
- **1-Click Share Localhost** — Built-in Cloudflare Quick Tunnel (`https://xxx.trycloudflare.com`) with zero login required for mobile testing or live demos.
- **Database Studio** — Built-in phpMyAdmin/HeidiSQL replacement: Table Editor (CRUD, sort, pagination), SQL Editor, **Interactive Auto-ERD Diagram** (auto-detected relations + draggable cards + 1-click Foreign Key + SVG export), and streaming `.sql` Import/Export.
- **API Tester (Mini-Postman)** — CORS-free local HTTP client that trusts `*.test` HTTPS automatically, with Laravel/Next.js/PHP Route Auto-Scanner, JSON highlighter/formatter, Collections, and History.
- **Netstat (Port Doctor)** — Detects port conflicts (`80`, `443`, `3306`, `9000`, `3000`) with 1-click **Kill PID**, **Switch Port**, and **Reset Default Ports**.
- **Storage Analytics** — Per-project disk usage breakdown and instant shortcuts to `www`, `bin`, `logs`, `php.ini`, and `my.ini`.

---

## Quick Start

### Option 1: Download Pre-built Release (Recommended)
1. Download **`Velox-v1.1.0-Full-Portable-win64.zip`** (~93 MB, includes PHP 8.3 + MariaDB 11.4 — zero extra downloads) or **`Velox-v1.1.0-Lite-win64.zip`** (~4.7 MB) from **Releases**.
2. Extract and run `velox.exe`.
3. Click **Start All**.

### Option 2: Build from Source (Windows 10/11)
Requires Rust (MSVC toolchain):
```powershell
cargo build --release --workspace
.\target\release\velox.exe
```

To package both Lite and Full Portable release bundles into `dist/`:
```powershell
.\scripts\build-release-bundle.ps1 -Version "1.1.0"
```

---

## Documentation

- Full User Guide / Manual Book (Bahasa Indonesia): [docs/USER_GUIDE.md](docs/USER_GUIDE.md)

---

## Tech Stack

- **Language:** 100% Pure Rust (`velox-engine`, `velox-ui`, `velox-app`)
- **Desktop GUI:** Dioxus 0.6 Desktop (WebView2) + Monochrome Bento UI
- **Networking & Runtime:** Tokio, Hyper, Rustls, rcgen, Windows Job Objects, System Tray (`tray-icon`)
