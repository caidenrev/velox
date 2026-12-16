# Velox — Panduan Lengkap Pengguna (User Guide / Manual Book)

**Velox** adalah local web server & development studio all-in-one berbasis **100% Pure Rust** untuk Windows 10/11 — pengganti XAMPP & Laragon tanpa Apache/Nginx, tanpa lisensi berbayar, dan hemat RAM.

---

## Daftar Fitur Utama

| Modul | Ringkasan Fungsi |
| :--- | :--- |
| **Control Panel** | Start/Stop Web Server (Rust + PHP FastCGI) & MySQL (MariaDB), **Start All / Stop All**, Live Console Log real-time, Storage Analytics, Quick Actions (Terminal, MySQL CLI, Folders & Configs). |
| **Multi-PHP Switcher** | Install & ganti versi PHP portable (**8.1 / 8.2 / 8.3 / 8.4**) dalam 1 klik. |
| **Projects Kanban & Generator** | Auto-deteksi project di `C:\velox\www`, domain lokal `https://nama.test` otomatis, **+ Create New Project** (PHP Polos, Laravel, Next.js, React + Vite), auto-sleep/wake Next.js, `.env` sync. |
| **1-Click Share URL** | Bagikan project lokal ke HP atau internet secara gratis tanpa login via Cloudflare Quick Tunnel (`https://xxx.trycloudflare.com`). |
| **Database Studio** | Pengganti phpMyAdmin/HeidiSQL bawaan: Table Editor (CRUD, sort, pagination), SQL Editor, **Interactive Auto-ERD Diagram** (drag kartu + auto-deteksi relasi + buat FK), Import/Export `.sql`. |
| **API Tester** | Mini-Postman bawaan bebas CORS, otomatis percaya SSL `*.test`, auto-scan route Laravel/Next.js/PHP, JSON syntax highlight & formatter, Collections & History. |
| **Storage** | Analisis ukuran penyimpanan project di `C:\velox\www` dan pintasan folder/konfigurasi (`php.ini`, `my.ini`, `logs`, `www`). |
| **Netstat / Port Doctor** | Deteksi bentrok port (`80`, `443`, `3306`, `9000`, `3000`), tombol **Kill Process**, **Switch Port**, dan **Reset Default Port**. |
| **System Tray & UX** | Tutup jendela (`X`) agar server tetap jalan hemat di System Tray, tema Light/Dark dengan transisi morph, animasi capsule, dan suara klik taktil. |

---

## 1. Setup Awal & Menjalankan Server

1. Buka aplikasi **Velox** (`velox.exe`).
2. Jika **PHP** dan **MySQL (MariaDB)** belum terpasang:
   - Klik tombol **Runtimes** (ikon slider di rail kiri) atau klik **Install All** pada banner di Control Panel.
   - Tunggu proses download & ekstrak portable selesai (progress bar berjalan otomatis).
3. Untuk menyalakan semua service sekaligus:
   - Klik tombol **Start All** di pojok kanan atas header (atau nyalakan **Web Server** dan **MySQL** satu per satu di kartu **Modules**).
4. Untuk menutup tampilan tanpa mematikan server:
   - Klik tombol **`X`** di jendela — Velox tetap berjalan ringan di **System Tray** (pojok kanan bawah Windows).
   - Klik kanan ikon Velox di System Tray untuk **Open Studio**, **Start/Stop All**, atau **Quit Velox** (matikan total semua service).

---

## 2. Cara Ganti Versi PHP (`8.1` / `8.2` / `8.3` / `8.4`)

Cocok saat ada project lama (misal tugas kuliah PHP 8.1) dan project baru (Laravel PHP 8.3/8.4):

1. Klik ikon **Runtimes** (ikon slider di Floating Rail sebelah kiri) untuk membuka modal **Runtime Manager**.
2. Di bagian **PHP Versions (Multi-PHP Switcher)**, pilih versi yang diinginkan (`8.1`, `8.2`, `8.3`, atau `8.4`):
   - Jika belum terpasang, klik **Install** → tunggu download portable selesai.
   - Jika sudah terpasang, klik tombol **Use** / **Aktifkan**.
3. Velox otomatis:
   - Mengarahkan PHP FastCGI ke versi baru,
   - Menyinkronkan `php.ini` (termasuk `mysqli.default_port` agar langsung cocok dengan port MySQL aktif),
   - Me-restart PHP FastCGI bila Web Server sedang berjalan.

---

## 3. Cara Ganti Port, Atasi Port Bentrok, & Reset Port Default

Jika port `80` (Web) atau `3306` (MySQL) bentrok dengan XAMPP, IIS, atau aplikasi lain:

### A. Lewat Tab **Netstat** (Port Doctor)
1. Buka tab **Netstat** di navigasi atas (jika ada bentrok, muncul angka badge merah).
2. Di baris port yang bentrok, tersedia 2 opsi cepat:
   - **Kill PID** — menghentikan proses lain yang memakai port tersebut (kecuali proses sistem Windows PID 4).
   - **Switch Port** — memindahkan port Velox otomatis ke port kosong terdekat (misal Web `80` → `8080`, MySQL `3306` → `3307`/`3308`).

### B. Reset ke Port Default (`Web :80` & `MySQL :3306`)
1. Pastikan aplikasi lain yang memakai port `80`/`3306` (seperti XAMPP) sudah dimatikan.
2. Di tab **Netstat**, klik tombol **Reset Default (80 / 3306)**.
3. Velox otomatis mengembalikan port ke `80` & `3306`, memperbarui `mariadb-my.ini` dan `php.ini` (`mysqli.default_port`), lalu siap dipakai lagi.

> **Catatan:** Setiap kali port MySQL berubah, Velox otomatis memperbarui `mysqli.default_port` di `php.ini` sehingga script PHP biasa (`mysqli_connect("localhost", "root", "", "db")`) tetap konek tanpa perlu ubah kode!

---

## 4. Cara Buat Project Baru, Domain `.test`, & Share URL

### A. Buat Project Baru 1-Klik
1. Buka tab **Projects** → klik tombol **+ Create New Project**.
2. Isi:
   - **Nama Project** (contoh: `toko-kampus`),
   - **Template**: `PHP Polos`, `Laravel`, `Next.js`, atau `React + Vite`,
   - Centang **Buat Database Otomatis** bila ingin Velox langsung membuatkan database MySQL + file koneksi (`koneksi.php` / `.env`).
3. Klik **Create Project**. Folder otomatis dibuat di `C:\velox\www\<nama>` dan terdaftar dengan domain `https://<nama>.test`.

### B. Aktifkan Domain `https://nama.test`
- Jika domain `.test` baru pertama kali dipakai di Windows, klik tombol **Trust HTTPS & Sync hosts** di tab **Projects** (meminta izin Administrator satu kali untuk mendaftarkan sertifikat lokal & `hosts` Windows).
- Setelah itu, klik link `https://nama.test` di kartu project untuk langsung membukanya di browser tanpa peringatan SSL.

### C. Sinkronkan `.env` (Laravel / Next.js)
- Di kartu project, klik **Sync .env** agar `APP_URL`, `DB_HOST`, `DB_PORT`, dan `DB_DATABASE` otomatis sesuai dengan konfigurasi Velox aktif.

### D. Bagikan Localhost ke HP / Dosen (**Share URL**)
1. Pastikan project/Web Server sedang aktif.
2. Di kartu project, klik **Share URL**.
3. Jika `cloudflared.exe` belum ada, Velox otomatis mengunduhnya secara portable (1 kali saja, tanpa perlu akun Cloudflare).
4. Setelah aktif, link publik `https://xxxx.trycloudflare.com` muncul dan bisa langsung dibuka di HP atau dikirim untuk demo.
5. Klik **Stop Share** untuk menutup tunnel saat selesai.

---

## 5. Cara Menggunakan Database Studio (Buat DB, Tabel, SQL, ERD, Import/Export)

Buka tab **Database** di navigasi atas (atau ikon silinder di Rail kiri). Pastikan **MySQL** dalam status Running.

### A. Buat Database Baru
1. Klik tombol **+ New DB** di bagian atas.
2. Masukkan nama database (contoh: `db_kampus`) → klik **Buat Database**.

### B. Buat Tabel & Kelola Data (Table Editor)
1. Pilih database di sidebar kiri, lalu klik **+ Table** untuk membuka **Table Designer** (isi nama tabel, daftar kolom, tipe data, centang `PK`, `AI`, `NULL`, lalu **Simpan Tabel**).
2. Klik nama tabel di sidebar kiri untuk melihat isi data di **Table Editor**:
   - **+ Insert Row**: tambah data baru.
   - **Edit / Hapus**: ubah atau hapus baris (membutuhkan Primary Key).
   - Klik judul kolom untuk **Sort** (`ASC`/`DESC`) dan gunakan **Prev / Next** untuk navigasi halaman.

### C. Jalankan Query SQL (SQL Editor)
1. Pindah ke sub-tab **SQL Editor**.
2. Ketik query SQL (atau gunakan tombol template cepat `SHOW TABLES`, `SELECT * LIMIT 50`, `CREATE TABLE Template`).
3. Klik **Run SQL**. Hasil tabel dan waktu eksekusi langsung tampil, sekaligus otomatis me-refresh daftar tabel & ERD Diagram.

### D. Interactive Auto-ERD Diagram
1. Pindah ke sub-tab **ERD Diagram**.
2. Relasi antar tabel otomatis terhubung:
   - **Garis Solid**: relasi `FOREIGN KEY` asli dari MySQL.
   - **Garis Putus-putus**: relasi **Auto-Detected** (misal kolom `daftar_ulang_id` → `daftar_ulang.id` atau `id_mahasiswa` → `mahasiswa.id`) meskipun belum dibuat constraint FK.
3. **Drag / Grab Kartu**: tahan bagian header hitam kartu tabel lalu geser sesuka hati — garis relasi otomatis ikut melengkung real-time. Klik **Reset Posisi** untuk merapikan ulang.
4. **Tarik Relasi Manual**: arahkan kursor ke kolom → tarik dari titik port bulat kiri/kanan ke kolom tujuan → pilih **Buat Foreign Key** (`CASCADE` / `SET NULL` / `RESTRICT`) atau **Link Visual Saja**.
5. **Klik Garis Relasi**: klik garis mana saja untuk menjadikan relasi auto sebagai **Foreign Key permanen** atau menghapusnya.
6. Klik **Export SVG** untuk menyimpan gambar ERD ke folder `C:\velox\www` (siap tempel ke laporan/skripsi).

### E. Import & Export `.sql`
1. Klik tombol **Import / Export .sql** di header Database Studio.
2. **Import**: masukkan path file `.sql` (mendukung dump besar hingga 200MB+) → klik **Import .sql**.
3. **Export**: masukkan path file tujuan → klik **Export .sql** (atomic export via `mariadb-dump`).

---

## 6. Cara Menggunakan API Tester (Mini-Postman)

1. Buka tab **API Tester** di navigasi atas (atau ikon petir di Rail kiri).
2. (Opsional) Pilih project di dropdown kiri lalu klik **Scan Routes** — Velox otomatis mendeteksi daftar endpoint dari Laravel (`artisan route:list`), Next.js (`app/api` / `pages/api`), atau file `.php`.
3. Pilih method (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`), masukkan URL (contoh: `https://toko.test/api/products` atau `http://localhost/api.php`).
4. Atur **Params**, **Headers**, **Auth** (Bearer Token / Basic), atau **JSON Body** (ada tombol **Format JSON** + deteksi baris error JSON otomatis).
5. Klik **Send** → lihat status code, waktu respon (ms), ukuran respon, dan **Body** dengan syntax highlighting.
6. Klik **Save** untuk menyimpan request ke **Collections**, atau cek tab **History** untuk memanggil ulang request sebelumnya.

---

## 7. Storage, Config, Terminal, & Ganti Tema

- **Storage**: buka tab **Storage** untuk melihat total ukuran folder `C:\velox\www`, breakdown penyimpanan per project, serta tombol pintasan ke folder `www`, `bin`, `logs`, `php.ini`, dan `my.ini`.
- **Quick Actions** (di Control Panel): akses 1-klik ke **Database**, **Terminal (www)**, **MySQL CLI** (langsung login ke MySQL Velox), **Open Web**, **Storage & Folders**, dan **Netstat**.
- **Ganti Tema Light / Dark**: klik tombol **Bulan / Matahari** di bagian bawah Floating Rail sebelah kiri.

---

## Troubleshooting Cepat

| Masalah | Solusi |
| :--- | :--- |
| `mysqli_connect: Connection refused` | Pastikan **MySQL** di Control Panel sudah **Running**. Jika port MySQL bukan `3306` (misal `3308`), buka tab **Netstat** → **Reset Default** (setelah mematikan XAMPP), atau restart Web Server agar `php.ini` sinkron ke port baru. |
| `https://nama.test` tidak bisa dibuka | Buka tab **Projects** → klik **Trust HTTPS & Sync hosts** lalu refresh browser. |
| Port `80` atau `3306` dipakai proses lain | Buka tab **Netstat** → klik **Kill PID** pada proses bentrok, atau klik **Switch Port**. |
| Aplikasi masih berjalan saat mau update | Klik kanan ikon **Velox** di System Tray Windows → pilih **Quit Velox**. |
