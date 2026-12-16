use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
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
        paths: &VeloxPaths,
        log_hub: &LogHub,
    ) -> Result<PathBuf, EngineError> {
        if let Some(exe) = Self::resolve_cloudflared(paths) {
            return Ok(exe);
        }

        let target_dir = paths.bin_dir().join("cloudflared");
        fs::create_dir_all(&target_dir)?;
        let dest = target_dir.join("cloudflared.exe");
        let tmp = target_dir.join("cloudflared.exe.tmp");

        log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            "Mengunduh cloudflared.exe portable untuk 1-Click Share Tunnel...".into(),
        ));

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

        let mut out = tokio::fs::File::create(&tmp).await?;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| EngineError::Runtime(format!("Stream download cloudflared gagal: {e}")))?
        {
            out.write_all(&chunk).await?;
        }
        out.flush().await?;
        drop(out);

        fs::rename(&tmp, &dest)?;
        log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            "cloudflared.exe portable siap digunakan.".into(),
        ));
        Ok(dest)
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

        let exe = Self::ensure_cloudflared(paths, log_hub).await?;
        let target_url = format!("http://127.0.0.1:{target_port}");
        let args = build_cloudflared_args(&target_url, host_header);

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

        let found_url = tokio::time::timeout(TUNNEL_STARTUP_TIMEOUT, async {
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
        .map_err(|_| {
            EngineError::Runtime(
                "Timeout menunggu URL publik Cloudflare Tunnel (28 detik).".into(),
            )
        })?;

        let public_url = match found_url {
            Ok(u) => u,
            Err(e) => {
                let _ = child.kill().await;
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

        if let Ok(mut guard) = self.active.lock() {
            guard.insert(
                project_id.to_string(),
                ActiveTunnel {
                    info: info.clone(),
                    child,
                },
            );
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

pub fn build_cloudflared_args(target_url: &str, host_header: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "tunnel".to_string(),
        "--no-autoupdate".to_string(),
        "--url".to_string(),
        target_url.to_string(),
    ];
    if let Some(host) = host_header.map(str::trim).filter(|h| !h.is_empty()) {
        args.push("--http-host-header".to_string());
        args.push(host.to_string());
    }
    args
}

pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '|' | '"' | '\'' | ')' | ']'))
        .unwrap_or(rest.len());
    let cand = &rest[..end];
    if cand.ends_with(".trycloudflare.com") && cand.len() > "https://.trycloudflare.com".len() {
        Some(cand.to_string())
    } else {
        None
    }
}

pub fn is_cloudflared_installed(paths: &VeloxPaths) -> bool {
    TunnelManager::resolve_cloudflared(paths).is_some()
}

#[allow(dead_code)]
fn _keep_path_import(_: &Path) {}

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
        assert_eq!(extract_trycloudflare_url("https://example.com"), None);
        assert_eq!(extract_trycloudflare_url("no url here"), None);
    }

    #[test]
    fn builds_cloudflared_args_with_optional_vhost_header() {
        let args = build_cloudflared_args("http://127.0.0.1:80", Some("kampus.test"));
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
    }
}
