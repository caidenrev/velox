use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::config::VeloxPaths;
use crate::error::EngineError;
use crate::log_hub::{LogEntry, LogHub, ServiceId};

const CLOUDFLARED_WIN_URL: &str =
    "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe";
const TUNNEL_STARTUP_TIMEOUT: Duration = Duration::from_secs(28);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelInfo {
    pub project_id: String,
    pub public_url: String,
    pub target_url: String,
}

struct ActiveTunnel {
    info: TunnelInfo,
    child: Child,
}

pub struct TunnelManager {
    active: Mutex<HashMap<String, ActiveTunnel>>,
    download_lock: tokio::sync::Mutex<()>,
}

impl Default for TunnelManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TunnelManager {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(HashMap::new()),
            download_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn active_tunnels(&self) -> HashMap<String, TunnelInfo> {
        let mut guard = match self.active.lock() {
            Ok(g) => g,
            Err(_) => return HashMap::new(),
        };
        // Prune any tunnel child that has exited on its own
        guard.retain(|_, t| matches!(t.child.try_wait(), Ok(None)));
        guard
            .iter()
            .map(|(k, v)| (k.clone(), v.info.clone()))
            .collect()
    }

    pub fn resolve_cloudflared(paths: &VeloxPaths) -> Option<PathBuf> {
        let portable = paths
            .bin_dir()
            .join("cloudflared")
            .join("cloudflared.exe");
        if portable.is_file() {
            return Some(portable);
        }
        if let Ok(path_env) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_env) {
                let cand = dir.join("cloudflared.exe");
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
        None
    }

    pub async fn ensure_cloudflared(
        &self,
        paths: &VeloxPaths,
        log_hub: &LogHub,
    ) -> Result<PathBuf, EngineError> {
        if let Some(exe) = Self::resolve_cloudflared(paths) {
            return Ok(exe);
        }

        let _dl_guard = self.download_lock.lock().await;
        if let Some(exe) = Self::resolve_cloudflared(paths) {
            return Ok(exe);
        }

        let target_dir = paths.bin_dir().join("cloudflared");
        fs::create_dir_all(&target_dir)?;
        let dest = target_dir.join("cloudflared.exe");
        let tmp = target_dir.join("cloudflared.exe.tmp");
        let _ = fs::remove_file(&tmp);

        log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            "Mengunduh cloudflared.exe portable untuk 1-Click Share Tunnel...".into(),
        ));

        let dl_res: Result<PathBuf, EngineError> = async {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .user_agent("Velox-Local-Studio/1.1")
                .build()
                .map_err(|e| EngineError::Runtime(format!("Gagal init HTTP client: {e}")))?;

            let mut resp = client
                .get(CLOUDFLARED_WIN_URL)
                .send()
                .await
                .map_err(|e| EngineError::Runtime(format!("Gagal mengunduh cloudflared: {e}")))?;

            if !resp.status().is_success() {
                return Err(EngineError::Runtime(format!(
                    "Download cloudflared gagal (HTTP {}).",
                    resp.status()
                )));
            }

            let expected_len = resp.content_length();
            let mut out = tokio::fs::File::create(&tmp).await?;
            let mut written: u64 = 0;
            while let Some(chunk) = resp.chunk().await.map_err(|e| {
                EngineError::Runtime(format!("Stream download cloudflared gagal: {e}"))
            })? {
                out.write_all(&chunk).await?;
                written += chunk.len() as u64;
            }
            out.flush().await?;
            out.sync_all().await?;
            drop(out);

            if written == 0 || expected_len.is_some_and(|exp| written != exp) {
                return Err(EngineError::Runtime(
                    "Download cloudflared terputus / tidak lengkap.".into(),
                ));
            }
            if dest.exists() {
                let _ = fs::remove_file(&dest);
            }
            fs::rename(&tmp, &dest)?;
            Ok(dest)
        }
        .await;

        match dl_res {
            Ok(p) => {
                log_hub.push(LogEntry::now(
                    ServiceId::Proxy,
                    false,
                    "cloudflared.exe portable siap digunakan.".into(),
                ));
                Ok(p)
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                Err(e)
            }
        }
    }

    pub async fn start_tunnel(
        &self,
        paths: &VeloxPaths,
        project_id: &str,
        target_port: u16,
        host_header: Option<&str>,
        log_hub: &LogHub,
    ) -> Result<TunnelInfo, EngineError> {
        self.stop_tunnel(project_id).await;

        let exe = self.ensure_cloudflared(paths, log_hub).await?;
        let target_url = format!("http://127.0.0.1:{target_port}");
        let args = build_cloudflared_args(&target_url, host_header)?;

        let mut cmd = Command::new(&exe);
        cmd.kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .args(&args);

        let mut child = cmd.spawn().map_err(|e| {
            EngineError::Runtime(format!("Gagal menjalankan cloudflared: {e}"))
        })?;

        let stderr = child.stderr.take().ok_or_else(|| {
            EngineError::Runtime("Gagal membaca output stderr cloudflared.".into())
        })?;
        let mut lines = BufReader::new(stderr).lines();

        let found_url = match tokio::time::timeout(TUNNEL_STARTUP_TIMEOUT, async {
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(url) = extract_trycloudflare_url(&line) {
                    return Ok(url);
                }
            }
            Err(EngineError::Runtime(
                "Cloudflare Tunnel berhenti sebelum menghasilkan URL publik (cek koneksi internet)."
                    .into(),
            ))
        })
        .await
        {
            Ok(res) => res,
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(EngineError::Runtime(
                    "Timeout menunggu URL publik Cloudflare Tunnel (28 detik).".into(),
                ));
            }
        };

        let public_url = match found_url {
            Ok(u) => u,
            Err(e) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(e);
            }
        };

        // Drain remaining stderr in background so cloudflared never blocks on full pipe buffer
        tokio::spawn(async move {
            while let Ok(Some(_)) = lines.next_line().await {}
        });

        let info = TunnelInfo {
            project_id: project_id.to_string(),
            public_url: public_url.clone(),
            target_url,
        };

        log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            format!("Tunnel publik aktif: {public_url}"),
        ));

        let store_failed = {
            match self.active.lock() {
                Ok(mut guard) => {
                    guard.insert(
                        project_id.to_string(),
                        ActiveTunnel {
                            info: info.clone(),
                            child,
                        },
                    );
                    None
                }
                Err(_) => Some(child),
            }
        };
        if let Some(mut orphan) = store_failed {
            let _ = orphan.kill().await;
            let _ = orphan.wait().await;
            return Err(EngineError::Runtime(
                "Gagal menyimpan state tunnel aktif.".into(),
            ));
        }
        Ok(info)
    }

    pub async fn stop_tunnel(&self, project_id: &str) {
        let removed = self
            .active
            .lock()
            .ok()
            .and_then(|mut g| g.remove(project_id));
        if let Some(mut t) = removed {
            let _ = t.child.kill().await;
            let _ = t.child.wait().await;
        }
    }

    pub async fn stop_all(&self) {
        let drained: Vec<ActiveTunnel> = self
            .active
            .lock()
            .ok()
            .map(|mut g| g.drain().map(|(_, v)| v).collect())
            .unwrap_or_default();
        for mut t in drained {
            let _ = t.child.kill().await;
            let _ = t.child.wait().await;
        }
    }
}

pub fn build_cloudflared_args(
    target_url: &str,
    host_header: Option<&str>,
) -> Result<Vec<String>, EngineError> {
    let mut args = vec![
        "tunnel".to_string(),
        "--no-autoupdate".to_string(),
        "--url".to_string(),
        target_url.to_string(),
    ];
    if let Some(host) = host_header.map(str::trim).filter(|h| !h.is_empty()) {
        if host.starts_with('-')
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        {
            return Err(EngineError::Runtime(format!(
                "Host header tunnel tidak valid: {host}"
            )));
        }
        args.push("--http-host-header".to_string());
        args.push(host.to_string());
    }
    Ok(args)
}

pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    const PREFIX: &str = "https://";
    const SUFFIX: &str = ".trycloudflare.com";
    for (start, _) in line.match_indices(PREFIX) {
        let rest = &line[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '|' | '"' | '\'' | ')' | ']'))
            .unwrap_or(rest.len());
        let cand = rest[..end].trim_end_matches('/');
        if let Some(sub) = cand
            .strip_prefix(PREFIX)
            .and_then(|s| s.strip_suffix(SUFFIX))
        {
            if !sub.is_empty()
                && !sub.starts_with('-')
                && !sub.ends_with('-')
                && sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                return Some(cand.to_string());
            }
        }
    }
    None
}

pub fn is_cloudflared_installed(paths: &VeloxPaths) -> bool {
    TunnelManager::resolve_cloudflared(paths).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_trycloudflare_url_from_cloudflared_banner_lines() {
        let banner = "2026-12-16T13:50:00Z INF |  https://velox-demo-fast.trycloudflare.com  |";
        assert_eq!(
            extract_trycloudflare_url(banner).as_deref(),
            Some("https://velox-demo-fast.trycloudflare.com")
        );
        let with_docs = "See https://developers.cloudflare.com then https://my-app-99.trycloudflare.com/";
        assert_eq!(
            extract_trycloudflare_url(with_docs).as_deref(),
            Some("https://my-app-99.trycloudflare.com")
        );
        assert_eq!(extract_trycloudflare_url("https://evil.com/x.trycloudflare.com"), None);
        assert_eq!(extract_trycloudflare_url("https://example.com"), None);
        assert_eq!(extract_trycloudflare_url("no url here"), None);
    }

    #[test]
    fn builds_cloudflared_args_with_optional_vhost_header() {
        let args = build_cloudflared_args("http://127.0.0.1:80", Some("kampus.test")).unwrap();
        assert_eq!(
            args,
            vec![
                "tunnel",
                "--no-autoupdate",
                "--url",
                "http://127.0.0.1:80",
                "--http-host-header",
                "kampus.test",
            ]
        );
        assert!(build_cloudflared_args("http://127.0.0.1:80", Some("--evil")).is_err());
    }
}
