use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::error::EngineError;
use crate::log_hub::{LogEntry, LogHub, ServiceId};

const SCAFFOLD_TIMEOUT: Duration = Duration::from_secs(1200); // 20 menit untuk koneksi lambat Laravel/Next.js

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectTemplate {
    PlainPhp,
    Laravel,
    NextJs,
    ReactVite,
}

impl ProjectTemplate {
    pub fn label(&self) -> &'static str {
        match self {
            Self::PlainPhp => "PHP Polos",
            Self::Laravel => "Laravel",
            Self::NextJs => "Next.js",
            Self::ReactVite => "React + Vite",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    pub template: ProjectTemplate,
    pub create_database: bool,
    pub db_name: Option<String>,
}

/// Normalizes and validates a project folder / `.test` slug.
pub fn validate_project_slug(raw: &str) -> Result<String, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::Runtime(
            "Nama project tidak boleh kosong.".into(),
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err(EngineError::Runtime(
            "Nama project tidak boleh mengandung karakter path (/ \\ ..).".into(),
        ));
    }

    let mut slug = String::with_capacity(trimmed.len());
    let mut last_dash = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if (ch == '-' || ch == '_' || ch == ' ') && !slug.is_empty() && !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }

    if slug.is_empty() || slug.len() > 48 {
        return Err(EngineError::Runtime(
            "Nama project harus menghasilkan 1–48 karakter huruf/angka.".into(),
        ));
    }
    if WINDOWS_RESERVED_NAMES.contains(&slug.as_str()) {
        return Err(EngineError::Runtime(format!(
            "Nama `{slug}` adalah nama sistem Windows yang tidak bisa dipakai."
        )));
    }
    Ok(slug)
}

pub fn default_db_name_for_slug(slug: &str) -> String {
    let mut out = format!("db_{}", slug.replace('-', "_"));
    if out.len() > 48 {
        out.truncate(48);
    }
    out
}

fn escape_php_single_quoted(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn scaffold_plain_php(
    dest_dir: &Path,
    slug: &str,
    db_name: Option<&str>,
    mariadb_port: u16,
) -> Result<(), EngineError> {
    fs::create_dir_all(dest_dir)?;

    let db_val = escape_php_single_quoted(db_name.unwrap_or("test"));
    let koneksi_php = format!(
        r#"<?php
$host = '127.0.0.1';
$user = 'root';
$pass = '';
$db   = '{db_val}';
$port = {mariadb_port};

$conn = @mysqli_connect($host, $user, $pass, $db, $port);
"#
    );
    fs::write(dest_dir.join("koneksi.php"), koneksi_php)?;

    let index_php = format!(
        r#"<?php
require_once __DIR__ . '/koneksi.php';
$dbStatus = $conn ? 'Terhubung ke MySQL (:' . $port . ' · ' . $db . ')' : 'MySQL belum aktif / DB belum dibuat';
?>
<!doctype html>
<html lang="id">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{slug} — Velox</title>
  <style>
    body {{ font-family: Inter, system-ui, sans-serif; background: #111214; color: #F4F5F6; margin: 0; display: grid; place-items: center; min-height: 100vh; }}
    .card {{ background: #18191C; border: 1px solid rgba(255,255,255,0.08); border-radius: 20px; padding: 28px 32px; max-width: 520px; width: 90%; }}
    h1 {{ margin: 0 0 8px; font-size: 22px; }}
    p {{ margin: 6px 0; color: #9CA3AF; font-size: 14px; }}
    code {{ background: rgba(255,255,255,0.08); padding: 2px 7px; border-radius: 6px; color: #FFFFFF; }}
  </style>
</head>
<body>
  <div class="card">
    <h1>{slug}</h1>
    <p>PHP <code><?= PHP_VERSION ?></code> · <?= htmlspecialchars($dbStatus) ?></p>
    <p>Edit <code>index.php</code> dan <code>koneksi.php</code> di folder project kamu untuk mulai ngoding.</p>
  </div>
</body>
</html>
"#
    );
    fs::write(dest_dir.join("index.php"), index_php)?;
    Ok(())
}

pub struct ProjectCreator;

impl ProjectCreator {
    pub async fn create_project(
        www_dir: &Path,
        php_bin_dir: &Path,
        mariadb_port: u16,
        req: &CreateProjectRequest,
        log_hub: &Arc<LogHub>,
    ) -> Result<(String, PathBuf), EngineError> {
        let slug = validate_project_slug(&req.name)?;
        fs::create_dir_all(www_dir)?;
        let dest = www_dir.join(&slug);
        if dest.exists() {
            return Err(EngineError::Runtime(format!(
                "Folder project `{}` sudah ada di {}.",
                slug,
                www_dir.display()
            )));
        }

        let db_name = req
            .db_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_db_name_for_slug(&slug));

        if db_name.len() > 64
            || !db_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(EngineError::Runtime(
                "Nama database hanya boleh berisi huruf, angka, dan underscore (maks 64 karakter)."
                    .into(),
            ));
        }

        log_hub.push(LogEntry::now(
            ServiceId::Project("terminal".into()),
            false,
            format!("$ Membuat project {} ({})...", slug, req.template.label()),
        ));

        match req.template {
            ProjectTemplate::PlainPhp => {
                scaffold_plain_php(&dest, &slug, Some(&db_name), mariadb_port)?;
            }
            ProjectTemplate::Laravel => {
                Self::run_scaffold_cmd(
                    www_dir,
                    php_bin_dir,
                    "cmd.exe",
                    &[
                        "/C",
                        "composer",
                        "create-project",
                        "laravel/laravel",
                        &slug,
                        "--no-interaction",
                        "--prefer-dist",
                    ],
                    "Composer tidak ditemukan di PATH. Install Composer dulu (getcomposer.org) untuk generate Laravel.",
                    log_hub,
                )
                .await?;
            }
            ProjectTemplate::NextJs => {
                Self::run_scaffold_cmd(
                    www_dir,
                    php_bin_dir,
                    "cmd.exe",
                    &[
                        "/C",
                        "npx",
                        "--yes",
                        "create-next-app@latest",
                        &slug,
                        "--ts",
                        "--tailwind",
                        "--eslint",
                        "--app",
                        "--use-npm",
                        "--yes",
                    ],
                    "Node.js / npx tidak ditemukan di PATH. Install Node.js LTS dulu untuk generate Next.js.",
                    log_hub,
                )
                .await?;
            }
            ProjectTemplate::ReactVite => {
                Self::run_scaffold_cmd(
                    www_dir,
                    php_bin_dir,
                    "cmd.exe",
                    &[
                        "/C",
                        "npx",
                        "--yes",
                        "create-vite@latest",
                        &slug,
                        "--template",
                        "react",
                    ],
                    "Node.js / npx tidak ditemukan di PATH. Install Node.js LTS dulu untuk generate React + Vite.",
                    log_hub,
                )
                .await?;
                if dest.is_dir() {
                    log_hub.push(LogEntry::now(
                        ServiceId::Project("terminal".into()),
                        false,
                        format!("$ npm install (di {})...", dest.display()),
                    ));
                    Self::run_scaffold_cmd(
                        &dest,
                        php_bin_dir,
                        "cmd.exe",
                        &["/C", "npm", "install", "--no-audit", "--no-fund"],
                        "npm tidak ditemukan di PATH.",
                        log_hub,
                    )
                    .await?;
                }
            }
        }

        log_hub.push(LogEntry::now(
            ServiceId::Project("terminal".into()),
            false,
            format!("Project `{slug}` selesai dibuat di {}", dest.display()),
        ));
        Ok((slug, dest))
    }

    async fn run_scaffold_cmd(
        cwd: &Path,
        php_bin_dir: &Path,
        program: &str,
        args: &[&str],
        missing_hint: &str,
        log_hub: &Arc<LogHub>,
    ) -> Result<(), EngineError> {
        let mut cmd = Command::new(program);
        cmd.current_dir(cwd)
            .kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("COMPOSER_NO_INTERACTION", "1")
            .env("CI", "true")
            .env("npm_config_yes", "true")
            .args(args);

        if php_bin_dir.is_dir() {
            let cur_path = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{};{cur_path}", php_bin_dir.display()));
        }

        let mut child = cmd.spawn().map_err(|e| {
            EngineError::Runtime(format!("Gagal menjalankan `{program}`: {e}"))
        })?;

        let stdout_task = child.stdout.take().map(|out| {
            let hub = Arc::clone(log_hub);
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                let mut tail = String::new();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        tail = trimmed.to_string();
                        hub.push(LogEntry::now(
                            ServiceId::Project("terminal".into()),
                            false,
                            trimmed.to_string(),
                        ));
                    }
                }
                tail
            })
        });

        let stderr_task = child.stderr.take().map(|err| {
            let hub = Arc::clone(log_hub);
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                let mut tail = String::new();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        tail = trimmed.to_string();
                        let lower = trimmed.to_ascii_lowercase();
                        let is_real_err = lower.contains("error")
                            || lower.contains("not recognized")
                            || lower.contains("tidak dikenali")
                            || lower.contains("failed");
                        hub.push(LogEntry::now(
                            ServiceId::Project("terminal".into()),
                            is_real_err,
                            trimmed.to_string(),
                        ));
                    }
                }
                tail
            })
        });

        let status = match tokio::time::timeout(SCAFFOLD_TIMEOUT, child.wait()).await {
            Ok(res) => res?,
            Err(_) => {
                let _ = child.kill().await;
                return Err(EngineError::Runtime(
                    "Pembuatan project timeout (>20 menit). Coba jalankan manual di Project Terminal di bawah."
                        .into(),
                ));
            }
        };

        let out_tail = match stdout_task {
            Some(t) => t.await.unwrap_or_default(),
            None => String::new(),
        };
        let err_tail = match stderr_task {
            Some(t) => t.await.unwrap_or_default(),
            None => String::new(),
        };

        if !status.success() {
            let combined = format!("{err_tail} {out_tail}").to_ascii_lowercase();
            if combined.contains("not recognized") || combined.contains("tidak dikenali") {
                return Err(EngineError::Runtime(missing_hint.into()));
            }
            let detail = if !err_tail.is_empty() {
                err_tail
            } else if !out_tail.is_empty() {
                out_tail
            } else {
                format!("Exit code: {status}")
            };
            return Err(EngineError::Runtime(format!(
                "Gagal membuat project (cek Project Terminal): {detail}"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_project_slugs_and_blocks_traversal_or_reserved_names() {
        assert_eq!(
            validate_project_slug("Sistem Kampus 2026!").unwrap(),
            "sistem-kampus-2026"
        );
        assert_eq!(default_db_name_for_slug("sistem-kampus"), "db_sistem_kampus");
        assert!(validate_project_slug("../evil").is_err());
        assert!(validate_project_slug("con").is_err());
        assert!(validate_project_slug("   ").is_err());
    }

    #[test]
    fn scaffolds_plain_php_starter_with_index_and_koneksi() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("tugas-web");
        scaffold_plain_php(&dest, "tugas-web", Some("db_tugas_web"), 3308).unwrap();

        let koneksi = fs::read_to_string(dest.join("koneksi.php")).unwrap();
        assert!(koneksi.contains("$db   = 'db_tugas_web';"));
        assert!(koneksi.contains("$port = 3308;"));

        let index = fs::read_to_string(dest.join("index.php")).unwrap();
        assert!(index.contains("tugas-web"));
        assert!(index.contains("koneksi.php"));

        // Defensively escapes single quotes & backslashes in db_name
        let dest2 = tmp.path().join("escape-check");
        scaffold_plain_php(&dest2, "escape-check", Some("evil'; system('x'); //"), 3306).unwrap();
        let koneksi2 = fs::read_to_string(dest2.join("koneksi.php")).unwrap();
        assert!(koneksi2.contains("$db   = 'evil\\'; system(\\'x\\'); //';"));
    }
}
