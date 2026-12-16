use std::fs;
use std::path::PathBuf;

use crate::error::EngineError;
use crate::projects::{ProjectRecord, ProjectStack};

pub struct EnvSync;

impl EnvSync {
    /// Non-destructively synchronizes targeted environment variables for a project:
    /// - Bootstraps `.env` from `.env.example` if `.env` does not exist.
    /// - Preserves comments, blank lines, CRLF/LF line endings, `base64:...=` values, and `#` inside quotes.
    pub fn sync_project_env(
        project: &ProjectRecord,
        mariadb_port: u16,
    ) -> Result<PathBuf, EngineError> {
        let env_path = project.root_path.join(".env");
        let example_path = project.root_path.join(".env.example");

        let existing = if env_path.is_file() {
            fs::read_to_string(&env_path)?
        } else if example_path.is_file() {
            fs::read_to_string(&example_path)?
        } else {
            String::new()
        };

        let app_url = format!("https://{}", project.domain);
        let port_str = mariadb_port.to_string();

        let mut updates: Vec<(&str, String)> = Vec::new();
        match project.stack {
            ProjectStack::Laravel | ProjectStack::PlainPhp => {
                updates.push(("APP_URL", app_url));
                updates.push(("DB_CONNECTION", "mysql".into()));
                updates.push(("DB_HOST", "127.0.0.1".into()));
                updates.push(("DB_PORT", port_str));
                if let Some(ref db) = project.db_name {
                    if !db.trim().is_empty() {
                        updates.push(("DB_DATABASE", db.trim().to_string()));
                    }
                }
                updates.push(("DB_USERNAME", "root".into()));
            }
            ProjectStack::NextJs => {
                updates.push(("NEXT_PUBLIC_APP_URL", app_url.clone()));
                updates.push(("NEXTAUTH_URL", app_url));
                if let Some(ref db) = project.db_name {
                    if !db.trim().is_empty() {
                        updates.push((
                            "DATABASE_URL",
                            format!("mysql://root@127.0.0.1:{mariadb_port}/{}", db.trim()),
                        ));
                    }
                }
            }
            ProjectStack::ReactVite => {
                updates.push(("VITE_APP_URL", app_url));
            }
            ProjectStack::NodeCustom => {
                updates.push(("APP_URL", app_url));
                updates.push(("DB_HOST", "127.0.0.1".into()));
                updates.push(("DB_PORT", port_str));
            }
        }

        let updated = apply_env_updates(&existing, &updates);
        fs::write(&env_path, updated.as_bytes())?;
        Ok(env_path)
    }
}

pub fn apply_env_updates(existing: &str, updates: &[(&str, String)]) -> String {
    let eol = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut seen: Vec<bool> = vec![false; updates.len()];
    let mut out_lines: Vec<String> = Vec::new();

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            out_lines.push(raw_line.to_string());
            continue;
        }

        if let Some((raw_key, _)) = trimmed.split_once('=') {
            let key = raw_key.trim();
            if let Some(idx) = updates.iter().position(|(k, _)| *k == key) {
                seen[idx] = true;
                out_lines.push(format!("{}={}", updates[idx].0, updates[idx].1));
                continue;
            }
        }
        out_lines.push(raw_line.to_string());
    }

    for (idx, (k, v)) in updates.iter().enumerate() {
        if !seen[idx] {
            out_lines.push(format!("{k}={v}"));
        }
    }

    let mut joined = out_lines.join(eol);
    if !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_comments_base64_equals_and_quoted_hashes_during_env_sync() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".env.example"),
            "# App Settings\r\nAPP_NAME=\"Kampus #1\"\r\nAPP_KEY=base64:abcd1234==\r\nAPP_URL=http://localhost\r\nDB_PORT=3306\r\nDB_DATABASE=laravel\r\n",
        )
        .unwrap();

        let proj =
            ProjectRecord::sample_laravel(dir.path(), "kampus.test", Some("kampus_db".into()));
        EnvSync::sync_project_env(&proj, 3307).unwrap();

        let out = std::fs::read_to_string(dir.path().join(".env")).unwrap();
        assert!(out.contains("# App Settings\r\n"));
        assert!(out.contains("APP_NAME=\"Kampus #1\"\r\n"));
        assert!(out.contains("APP_KEY=base64:abcd1234==\r\n"));
        assert!(out.contains("APP_URL=https://kampus.test\r\n"));
        assert!(out.contains("DB_PORT=3307\r\n"));
        assert!(out.contains("DB_DATABASE=kampus_db\r\n"));
    }

    #[test]
    fn syncs_nextjs_env_without_clobbering_existing_secrets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".env"),
            "JWT_SECRET=super=secret==\nNEXT_PUBLIC_APP_URL=http://localhost:3000\n",
        )
        .unwrap();

        let mut proj = ProjectRecord::sample_nextjs("portfolio.test", 4100);
        proj.root_path = dir.path().to_path_buf();
        EnvSync::sync_project_env(&proj, 3306).unwrap();

        let out = std::fs::read_to_string(dir.path().join(".env")).unwrap();
        assert!(out.contains("JWT_SECRET=super=secret==\n"));
        assert!(out.contains("NEXT_PUBLIC_APP_URL=https://portfolio.test\n"));
        assert!(out.contains("NEXTAUTH_URL=https://portfolio.test\n"));
    }
}
