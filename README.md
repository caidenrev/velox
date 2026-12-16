<p align="center">
  <img src="assets/brand/velox-logo-3d.svg" width="88" height="88" alt="Velox Logo" />
</p>

<h1 align="center">Velox</h1>

<p align="center">
  <strong>Local Web Server &amp; All-in-One Dev Studio untuk Windows &mdash; 100% Pure Rust.</strong><br/>
  Nol Apache &middot; Nol Nginx &middot; Nol Electron &middot; Pengganti XAMPP &amp; Laragon yang cepat, ringan, dan gratis selamanya.
</p>

<p align="center">
  <a href="https://github.com/caidenrev/velox/releases/tag/v1.1.0"><strong>Download v1.1.0</strong></a> &middot;
  <a href="#daftar-isi"><strong>Dokumentasi Lengkap</strong></a> &middot;
  <a href="docs/USER_GUIDE.md"><strong>Manual Book (PDF/MD)</strong></a> &middot;
  <a href="https://github.com/caidenrev/velox/issues"><strong>Lapor Bug</strong></a>
</p>

<p align="center">
  <img src="landing-page/assets/velox-dashboard.png" alt="Velox Control Panel Dashboard" width="900" />
</p>

---

## Daftar Isi

1. [Mengapa Velox? (Perbandingan vs XAMPP & Laragon)](#1-mengapa-velox-perbandingan-vs-xampp--laragon)
2. [Instalasi & Quick Start](#2-instalasi--quick-start)
   - [2.1 Velox Full Portable (Rekomendasi — Zero Download)](#21-velox-full-portable-rekomendasi--zero-download)
   - [2.2 Velox Lite (4.69 MB)](#22-velox-lite-469-mb)
   - [2.3 Build dari Source](#23-build-dari-source)
3. [Panduan Penggunaan Fitur](#3-panduan-penggunaan-fitur)
   - [3.1 Control Panel & System Tray](#31-control-panel--system-tray)
   - [3.2 Multi-PHP Version Switcher (8.1 / 8.2 / 8.3 / 8.4)](#32-multi-php-version-switcher-81--82--83--84)
   - [3.3 Port Doctor (Netstat), Switch Port & Reset Default](#33-port-doctor-netstat-switch-port--reset-default)
   - [3.4 Projects Kanban, 1-Click Project Generator & Domain `*.test`](#34-projects-kanban-1-click-project-generator--domain-test)
   - [3.5 1-Click Share Localhost (Cloudflare Quick Tunnel)](#35-1-click-share-localhost-cloudflare-quick-tunnel)
   - [3.6 Database Studio & Interactive Auto-ERD Diagram](#36-database-studio--interactive-auto-erd-diagram)
   - [3.7 API Tester (Mini-Postman Bawaan)](#37-api-tester-mini-postman-bawaan)
   - [3.8 Storage Analytics & Pintasan Config](#38-storage-analytics--pintasan-config)
4. [Arsitektur 100% Pure Rust](#4-arsitektur-100-pure-rust)
5. [Packaging & Update Versi](#5-packaging--update-versi)
6. [Troubleshooting](#6-troubleshooting)

---

## 1. Mengapa Velox? (Perbandingan vs XAMPP & Laragon)

| Aspek | **Velox v1.1 (100% Rust)** | XAMPP | Laragon (Terbaru) |
| :--- | :--- | :--- | :--- |
| **Engine Web Server** | **100% Rust (Tokio + Hyper + FastCGI)** | Apache + C++ | Apache / Nginx + Delphi |
| **Lisensi** | **Gratis & Open Source** | Gratis | Berbayar / Lisensi Pro |
| **Ukuran Paket** | **40.3 MB (`.exe` Full) / 4.69 MB (Lite)** | ~150 MB (>700 MB ekstrak) | ~170 MB (Full) |
| **Auto-HTTPS `*.test`** | **Otomatis + 1-Klik Trust SSL** | Manual edit vhosts & SSL | Otomatis |
| **Multi-PHP (8.1–8.4)** | **1-Klik Install & Switch di UI** | Tidak ada | Download & ekstrak manual |
| **Database & Auto-ERD** | **Bawaan (CRUD, SQL, Auto-ERD, `.sql`)** | phpMyAdmin di browser | HeidiSQL terpisah |
| **API Tester** | **Mini-Postman + Auto-Scan Route** | Tidak ada | Tidak ada |
| **Share Localhost** | **1-Klik Cloudflare Quick Tunnel (Gratis)** | Tidak ada | Ngrok (butuh akun & token) |
| **Port Doctor** | **Kill PID, Switch Port & Reset Default** | Pesan error teks saja | Edit manual di Preferences |
| **Next.js / Vite** | **On-Demand Auto Sleep & Wake** | Tidak didukung | Jalan manual di terminal |

---

## 2. Instalasi & Quick Start

### 2.1 Velox Setup Installer (Rekomendasi — `.exe` 40.3 MB)
Cocok untuk pemula, mahasiswa, dan penggunaan offline tanpa perlu ekstrak manual:
1. Download **`Velox-Setup-v1.1.0.exe`** (40.36 MB) di halaman [Releases](https://github.com/caidenrev/velox/releases/tag/v1.1.0).
2. Klik 2x → **Next → Install** (otomatis terpasang di `C:\velox` lengkap dengan **PHP 8.3**, **MariaDB 11.4**, shortcut Desktop & Start Menu).
3. Buka **Velox** → langsung klik **Start All**.

*(Tersedia juga `Velox-v1.1.0-Full-Portable-win64.zip` 92.68 MB bila ingin versi portable tanpa install.)*

### 2.2 Velox Lite (4.69 MB)
Cocok untuk kamu yang ingin file super kecil atau hanya butuh runtime tertentu:
1. Download **`Velox-v1.1.0-Lite-win64.zip`** (4.69 MB) dari [Releases](https://github.com/caidenrev/velox/releases/tag/v1.1.0).
2. Ekstrak dan jalankan `velox.exe`.
3. Buka menu **Runtimes** (ikon slider di rail kiri) → klik **Install All** untuk mengunduh PHP & MariaDB portable otomatis.

### 2.3 Build dari Source
Membutuhkan Rust toolchain (`x86_64-pc-windows-msvc`):
```powershell
git clone https://github.com/caidenrev/velox.git
cd velox
cargo build --release --workspace
.\target\release\velox.exe
```

---

## 3. Panduan Penggunaan Fitur

### 3.1 Control Panel & System Tray
- Klik **Start All / Stop All** di pojok kanan atas untuk menyalakan atau mematikan Web Server & MySQL sekaligus.
- Pantau **Workspace Storage (`C:\velox\www`)**, **Database Storage**, **Local HTTP Activity**, dan **Live Console Log** secara real-time.
- Tutup jendela (`X`) agar Velox tetap berjalan ringan di **System Tray Windows**. Klik kanan ikon Velox di tray untuk **Open Studio**, **Start/Stop All**, atau **Quit Velox**.
- Ganti tema **Light / Dark Mode** lewat tombol Matahari/Bulan di bagian bawah Floating Rail kiri.

### 3.2 Multi-PHP Version Switcher (`8.1` / `8.2` / `8.3` / `8.4`)
1. Klik ikon **Runtimes** (ikon slider) di Floating Rail kiri.
2. Pada bagian **PHP Versions**, pilih versi yang diinginkan (`8.1`, `8.2`, `8.3`, atau `8.4`).
3. Klik **Install** (jika belum terpasang), lalu klik **Aktifkan / Use**.
4. Velox otomatis menyinkronkan `php.ini` (termasuk `mysqli.default_port`) dan me-restart PHP FastCGI.

### 3.3 Port Doctor (Netstat), Switch Port & Reset Default
1. Buka tab **Netstat** di navigasi atas (angka merah muncul jika ada port bentrok).
2. Pilih aksi langsung di baris port bermasalah:
   - **Kill PID**: menghentikan proses lain yang memakai port tersebut.
   - **Switch Port**: memindahkan port Velox otomatis ke port kosong terdekat (misal `:80` → `:8080`, `:3306` → `:3307`/`3308`).
   - **Reset Default (80 / 3306)**: mengembalikan port ke standar setelah aplikasi lain (seperti XAMPP) dimatikan.

### 3.4 Projects Kanban, 1-Click Project Generator & Domain `*.test`
1. Buka tab **Projects** → klik **+ Create New Project**.
2. Isi nama project dan pilih template: **PHP Polos**, **Laravel**, **Next.js**, atau **React + Vite**.
3. Centang **Buat Database Otomatis** agar Velox langsung membuat database MySQL + menyinkronkan `koneksi.php` / `.env`.
4. Klik **Trust HTTPS & Sync hosts** (1 kali saja) untuk mengaktifkan domain lokal `https://nama-project.test` tanpa peringatan SSL.
5. Untuk project **Next.js / Vite**, Velox otomatis menidurkan dev server saat idle (**Auto Sleep**) dan membangunkannya otomatis saat domain dibuka di browser (**Auto Wake**).

### 3.5 1-Click Share Localhost (Cloudflare Quick Tunnel)
1. Pastikan project / Web Server sudah aktif.
2. Di kartu project, klik **Share URL**.
3. Velox otomatis mengunduh `cloudflared.exe` portable (jika belum ada) tanpa perlu login/akun Cloudflare, lalu memberikan link publik `https://xxxx.trycloudflare.com`.
4. Klik **Stop Share** untuk mematikan tunnel saat selesai.

### 3.6 Database Studio & Interactive Auto-ERD Diagram
Buka tab **Database** (pastikan MySQL aktif):
- **+ New DB**: buat database baru.
- **+ Table**: buat tabel melalui Table Designer (`PK`, `AI`, `NULL`).
- **Table Editor**: tambah baris (`+ Insert Row`), edit, hapus, sort kolom, dan pagination.
- **SQL Editor**: jalankan query SQL bebas; hasil, daftar tabel, dan ERD otomatis di-refresh.
- **Interactive Auto-ERD Diagram**:
  - Relasi `FOREIGN KEY` asli tampil dengan **garis solid**.
  - Relasi implisit (`daftar_ulang_id` → `daftar_ulang.id`, `id_mahasiswa` → `mahasiswa.id`) otomatis terhubung dengan **garis putus-putus** (bisa diklik lalu klik **Jadikan Foreign Key**).
  - Header kartu tabel bisa di-**drag/grab** bebas, dan titik port kolom bisa ditarik untuk membuat relasi Foreign Key baru.
  - Klik **Export SVG** untuk menyimpan diagram ke folder `C:\velox\www`.
- **Import / Export `.sql`**: mendukung file dump besar (streaming stdin ke `mariadb.exe` & atomic export via `mariadb-dump`).

### 3.7 API Tester (Mini-Postman Bawaan)
1. Buka tab **API Tester**.
2. Pilih project di sidebar kiri → klik **Scan Routes** untuk mendeteksi otomatis endpoint Laravel (`artisan route:list`), Next.js (`app/api`), atau file `.php`.
3. Kirim request `GET / POST / PUT / PATCH / DELETE` dengan **Params**, **Headers**, **Auth**, dan **JSON Body** (lengkap dengan **Format JSON** & deteksi baris error).
4. Bebas CORS dan otomatis percaya sertifikat SSL `*.test`. Simpan request ke **Collections** atau buka ulang lewat **History**.

### 3.8 Storage Analytics & Pintasan Config
- Buka tab **Storage** untuk melihat total penggunaan disk `C:\velox\www` beserta breakdown ukuran per project.
- Akses 1-klik ke folder `www`, `bin`, `logs`, serta buka langsung file `php.ini` dan `my.ini`.

---

## 4. Arsitektur 100% Pure Rust

Workspace Cargo terdiri dari 3 crate utama:
- `crates/velox-engine` — HTTP/HTTPS Reverse Proxy (`tokio`, `hyper`, `rustls`, `rcgen`), PHP FastCGI client, Process Supervisor (Windows Job Objects), Port Doctor, Database Studio CLI bridge, API Tester HTTP client, Project Creator, dan Cloudflare Quick Tunnel manager.
- `crates/velox-ui` — Desktop UI berbasis **Dioxus 0.6 Desktop** (WebView2) dengan Monochrome Bento stylesheet (Light & Dark Mode).
- `crates/velox-app` — Entrypoint single-instance Windows, System Tray daemon (`tray-icon`), dan launcher jendela `--studio`.

---

## 5. Packaging & Update Versi

Untuk membangun paket rilis **Lite** dan **Full Portable** secara otomatis ke folder `dist/`:
```powershell
cargo build --release --workspace
.\scripts\build-release-bundle.ps1 -Version "1.1.0"
```

---

## 6. Troubleshooting

| Masalah | Solusi |
| :--- | :--- |
| `mysqli_connect: Connection refused` | Pastikan **MySQL** sudah Running di Control Panel. Jika port MySQL berpindah (misal `:3308`), restart Web Server agar `php.ini` sinkron, atau buka **Netstat → Reset Default** setelah mematikan XAMPP. |
| `https://nama.test` tidak terbuka | Buka tab **Projects** → klik **Trust HTTPS & Sync hosts** lalu refresh browser. |
| Port `80` / `3306` bentrok | Buka tab **Netstat** → klik **Kill PID** pada proses bentrok atau **Switch Port**. |
| Gagal overwrite `velox.exe` saat update | Klik kanan ikon **Velox** di System Tray Windows → pilih **Quit Velox**. |

---

<p align="center">
  Dibuat oleh <strong>Eka Revandi</strong> (<a href="https://github.com/caidenrev">@caidenrev</a>) &mdash; 100% Pure Rust.
</p>
