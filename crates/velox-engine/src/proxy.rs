use std::collections::HashMap;
use std::net::SocketAddr;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::header::{HeaderValue, CONNECTION, HOST, RETRY_AFTER, UPGRADE};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::Mutex;

use crate::error::EngineError;
use crate::log_hub::{LogEntry, LogHub, ServiceId};
use crate::projects::{ProjectRecord, ProjectRunState};
use crate::supervisor::{JobSupervisor, ServiceState};

const MAX_PROXY_BODY_BYTES: usize = 64 * 1024 * 1024;
const PROXY_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const PROXY_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

type TestSpawner = Arc<dyn Fn(&ProjectRecord) -> Result<u32, EngineError> + Send + Sync>;

pub struct SleepWakeController {
    states: RwLock<HashMap<String, ProjectRunState>>,
    last_activity: RwLock<HashMap<String, Instant>>,
    wake_locks: RwLock<HashMap<String, Arc<Mutex<()>>>>,
    test_spawner: Option<TestSpawner>,
}

impl Default for SleepWakeController {
    fn default() -> Self {
        Self::new()
    }
}

impl SleepWakeController {
    pub fn new() -> Self {
        Self {
            states: RwLock::new(HashMap::new()),
            last_activity: RwLock::new(HashMap::new()),
            wake_locks: RwLock::new(HashMap::new()),
            test_spawner: None,
        }
    }

    #[cfg(test)]
    pub fn with_test_spawner(counter: Arc<AtomicUsize>) -> Self {
        let spawner: TestSpawner = Arc::new(move |_proj| {
            let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(50_000 + n as u32)
        });
        Self {
            states: RwLock::new(HashMap::new()),
            last_activity: RwLock::new(HashMap::new()),
            wake_locks: RwLock::new(HashMap::new()),
            test_spawner: Some(spawner),
        }
    }

    pub fn project_state(&self, project: &ProjectRecord) -> ProjectRunState {
        self.project_state_with_supervisor(project, None)
    }

    /// Returns the authoritative run state of a project, reconciling with `JobSupervisor`
    /// so crashed/exited dev servers never remain stuck in `Running` or `Waking`.
    pub fn project_state_with_supervisor(
        &self,
        project: &ProjectRecord,
        supervisor: Option<&JobSupervisor>,
    ) -> ProjectRunState {
        let stored = self
            .states
            .read()
            .ok()
            .and_then(|g| g.get(&project.id).cloned());

        if let Some(sup) = supervisor {
            let svc_id = ServiceId::Project(project.id.clone());
            match sup.state(&svc_id) {
                ServiceState::Failed(err) => {
                    let failed = ProjectRunState::Failed(err);
                    self.set_state(&project.id, failed.clone());
                    return failed;
                }
                ServiceState::Stopped => {
                    if matches!(
                        stored,
                        Some(ProjectRunState::Running { .. } | ProjectRunState::Waking)
                    ) {
                        let next = if project.stack.is_js_runtime() && project.auto_sleep {
                            ProjectRunState::Sleeping
                        } else {
                            ProjectRunState::Stopped
                        };
                        self.set_state(&project.id, next.clone());
                        return next;
                    }
                }
                ServiceState::Running { pid } => {
                    if let Some(ProjectRunState::Running { internal_port, .. }) = stored {
                        return ProjectRunState::Running { pid, internal_port };
                    }
                }
                _ => {}
            }
        }

        if let Some(st) = stored {
            return st;
        }
        if project.stack.is_js_runtime() && project.auto_sleep {
            ProjectRunState::Sleeping
        } else {
            ProjectRunState::Stopped
        }
    }

    pub fn mark_ready_if_waking(&self, project: &ProjectRecord, supervisor: &JobSupervisor) {
        let Some(port) = project.internal_port else {
            return;
        };
        if matches!(
            self.project_state_with_supervisor(project, Some(supervisor)),
            ProjectRunState::Waking
        ) {
            let pid = match supervisor.state(&ServiceId::Project(project.id.clone())) {
                ServiceState::Running { pid } => pid,
                _ => 0,
            };
            self.set_state(
                &project.id,
                ProjectRunState::Running {
                    pid,
                    internal_port: port,
                },
            );
        }
    }

    pub fn set_state(&self, project_id: &str, state: ProjectRunState) {
        if let Ok(mut guard) = self.states.write() {
            guard.insert(project_id.to_string(), state);
        }
    }

    pub fn touch_activity(&self, project_id: &str) {
        if let Ok(mut guard) = self.last_activity.write() {
            guard.insert(project_id.to_string(), Instant::now());
        }
    }

    fn wake_lock_for(&self, project_id: &str) -> Arc<Mutex<()>> {
        if let Ok(guard) = self.wake_locks.read() {
            if let Some(lock) = guard.get(project_id) {
                return lock.clone();
            }
        }
        let mut guard = self.wake_locks.write().unwrap();
        guard
            .entry(project_id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    /// Single-flight wake: concurrent requests for the same JS project coalesce under a per-project lock
    /// so `npm run dev` is spawned strictly once.
    pub async fn wake_project(
        &self,
        project: &ProjectRecord,
        supervisor: Option<&JobSupervisor>,
        log_hub: Option<&Arc<LogHub>>,
    ) -> Result<(), EngineError> {
        let port = project.internal_port.ok_or_else(|| {
            EngineError::Runtime(format!(
                "Project {} tidak memiliki internal port JS",
                project.name
            ))
        })?;

        let lock = self.wake_lock_for(&project.id);
        let _guard = lock.lock().await;

        let current = self.project_state_with_supervisor(project, supervisor);
        if matches!(
            current,
            ProjectRunState::Waking | ProjectRunState::Running { .. }
        ) {
            return Ok(());
        }

        self.set_state(&project.id, ProjectRunState::Waking);
        self.touch_activity(&project.id);

        if let Some(ref test_spawn) = self.test_spawner {
            match test_spawn(project) {
                Ok(_pid) => return Ok(()),
                Err(e) => {
                    self.set_state(&project.id, ProjectRunState::Failed(e.to_string()));
                    return Err(e);
                }
            }
        }

        let Some(sup) = supervisor else {
            return Err(EngineError::Runtime("Supervisor tidak tersedia".into()));
        };

        let raw_cmd = project
            .dev_command
            .clone()
            .unwrap_or_else(|| "npm run dev".to_string());
        let resolved_cmd = raw_cmd.replace("{PORT}", &port.to_string());

        if let Some(hub) = log_hub {
            hub.push(LogEntry::now(
                ServiceId::Project(project.id.clone()),
                false,
                format!(
                    "Membangunkan {} ({}) di port :{} -> {}",
                    project.name, project.domain, port, resolved_cmd
                ),
            ));
        }

        let mut cmd = Command::new("cmd.exe");
        cmd.current_dir(&project.root_path)
            .env("PORT", port.to_string())
            .env("BROWSER", "none")
            .args(["/C", &resolved_cmd]);

        match sup
            .spawn_managed(ServiceId::Project(project.id.clone()), cmd)
            .await
        {
            Ok(pid) => {
                // Keep Waking until TCP probe succeeds; transition immediately only if already listening.
                if is_port_ready(port).await {
                    self.set_state(
                        &project.id,
                        ProjectRunState::Running {
                            pid,
                            internal_port: port,
                        },
                    );
                }
                Ok(())
            }
            Err(e) => {
                self.set_state(&project.id, ProjectRunState::Failed(e.to_string()));
                Err(e)
            }
        }
    }

    pub async fn sleep_or_stop_project(
        &self,
        project: &ProjectRecord,
        supervisor: &JobSupervisor,
        to_sleep: bool,
    ) -> Result<(), EngineError> {
        let lock = self.wake_lock_for(&project.id);
        let _guard = lock.lock().await;
        let _ = supervisor
            .stop_service(
                &ServiceId::Project(project.id.clone()),
                Duration::from_secs(3),
            )
            .await;
        let next = if to_sleep && project.stack.is_js_runtime() {
            ProjectRunState::Sleeping
        } else {
            ProjectRunState::Stopped
        };
        self.set_state(&project.id, next);
        Ok(())
    }

    pub async fn reap_idle_projects(
        &self,
        projects: &[ProjectRecord],
        supervisor: &JobSupervisor,
        log_hub: &Arc<LogHub>,
        idle_timeout: Duration,
    ) {
        let now = Instant::now();
        for proj in projects {
            if !proj.stack.is_js_runtime() || !proj.auto_sleep {
                continue;
            }
            if !matches!(self.project_state(proj), ProjectRunState::Running { .. }) {
                continue;
            }
            let last = self
                .last_activity
                .read()
                .ok()
                .and_then(|g| g.get(&proj.id).copied())
                .unwrap_or(now);
            if now.duration_since(last) >= idle_timeout {
                log_hub.push(LogEntry::now(
                    ServiceId::Project(proj.id.clone()),
                    false,
                    format!(
                        "{} idle selama {}m — ditidurkan otomatis untuk hemat RAM.",
                        proj.name,
                        idle_timeout.as_secs() / 60
                    ),
                ));
                let _ = self.sleep_or_stop_project(proj, supervisor, true).await;
            }
        }
    }

    /// Triggers single-flight wake for a sleeping/waking JS project and returns either
    /// an auto-reloading Monochrome Bento HTML splash (for browser `Accept: text/html`)
    /// or `503 Service Unavailable` JSON with `Retry-After: 2` (for API/XHR callers).
    pub async fn classify_sleeping_response(
        &self,
        project: &ProjectRecord,
        accept_header: Option<&str>,
        supervisor: Option<&JobSupervisor>,
        log_hub: Option<&Arc<LogHub>>,
    ) -> Result<Response<Full<Bytes>>, EngineError> {
        self.wake_project(project, supervisor, log_hub).await?;

        let wants_html = accept_header
            .map(|h| h.to_ascii_lowercase().contains("text/html"))
            .unwrap_or(false);

        if wants_html {
            let html = render_wake_splash_html(&project.name, &project.domain);
            Ok(Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "text/html; charset=utf-8")
                .header("Cache-Control", "no-store")
                .body(Full::new(Bytes::from(html)))
                .unwrap())
        } else {
            let json = format!(
                "{{\"status\":\"waking\",\"domain\":\"{}\",\"retry_after\":2}}",
                project.domain
            );
            Ok(Response::builder()
                .status(StatusCode::SERVICE_UNAVAILABLE)
                .header("Content-Type", "application/json; charset=utf-8")
                .header(RETRY_AFTER, "2")
                .header("Cache-Control", "no-store")
                .body(Full::new(Bytes::from(json)))
                .unwrap())
        }
    }
}

pub async fn is_port_ready(port: u16) -> bool {
    tokio::time::timeout(
        Duration::from_millis(220),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .is_ok_and(|res| res.is_ok())
}

pub fn render_wake_splash_html(project_name: &str, domain: &str) -> String {
    let safe_name = project_name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let safe_domain = domain
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<!DOCTYPE html>
<html lang="id">
<head>
  <meta charset="UTF-8" />
  <title>Membangunkan {safe_name} — Velox</title>
  <style>
    body {{ margin:0; min-height:100vh; display:flex; align-items:center; justify-content:center;
           background:#111214; color:#F4F5F6; font-family:Inter,-apple-system,Segoe UI,sans-serif; }}
    .card {{ width:min(440px,92vw); background:#18191C; border:1px solid rgba(255,255,255,0.08);
             border-radius:22px; padding:28px 30px; }}
    .bar {{ height:6px; border-radius:999px; background:rgba(255,255,255,0.1); overflow:hidden; margin-top:18px; }}
    .fill {{ height:100%; width:42%; background:#FFFFFF; border-radius:999px; animation:slide 1.2s ease-in-out infinite; }}
    @keyframes slide {{ 0% {{ transform:translateX(-100%); }} 100% {{ transform:translateX(260%); }} }}
    h1 {{ margin:0 0 6px; font-size:20px; letter-spacing:-0.02em; }}
    p {{ margin:0; color:rgba(255,255,255,0.62); font-size:13px; line-height:1.5; }}
    code {{ background:rgba(255,255,255,0.08); padding:2px 6px; border-radius:6px; color:#FFF; }}
  </style>
</head>
<body>
  <div class="card">
    <h1>Membangunkan {safe_name}...</h1>
    <p>Dev server untuk <code>{safe_domain}</code> sedang dinyalakan otomatis oleh Velox. Halaman akan dimuat ulang begitu siap.</p>
    <div class="bar"><div class="fill"></div></div>
  </div>
  <script>
    async function poll() {{
      try {{
        const r = await fetch('/__velox_wake_status', {{ cache: 'no-store' }});
        const j = await r.json();
        if (j && j.ready) {{ window.location.reload(); return; }}
      }} catch (_) {{}}
      setTimeout(poll, 700);
    }}
    setTimeout(poll, 600);
  </script>
</body>
</html>"#
    )
}

/// Forwards an HTTP/1.1 request (or upgrades a WebSocket tunnel for Next.js/Vite HMR)
/// to a local backend listening on `backend_addr`.
pub async fn proxy_http_or_ws(
    req: Request<Incoming>,
    backend_addr: SocketAddr,
) -> Result<Response<Full<Bytes>>, EngineError> {
    let is_ws = req
        .headers()
        .get(UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));

    if is_ws {
        return proxy_websocket_upgrade(req, backend_addr).await;
    }

    let method = req.method().clone();
    let uri = req.uri().clone();
    let headers = req.headers().clone();

    let body_bytes = match Limited::new(req.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
    {
        Ok(c) => c.to_bytes(),
        Err(err) => {
            if err.downcast_ref::<LengthLimitError>().is_some() {
                return Ok(Response::builder()
                    .status(StatusCode::PAYLOAD_TOO_LARGE)
                    .body(Full::new(Bytes::from("413 Payload Too Large")))
                    .unwrap());
            }
            return Ok(Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .body(Full::new(Bytes::from("400 Bad Request")))
                .unwrap());
        }
    };

    let stream = tokio::time::timeout(PROXY_CONNECT_TIMEOUT, TcpStream::connect(backend_addr))
        .await
        .map_err(|_| EngineError::Runtime("Koneksi ke backend JS timeout".into()))??;
    let io = TokioIo::new(stream);
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| EngineError::Runtime(format!("Upstream handshake error: {e}")))?;

    tokio::spawn(async move {
        let _ = conn.await;
    });

    let path_and_query = uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let mut out_req = Request::builder().method(method).uri(path_and_query);
    for (k, v) in headers.iter() {
        if k == HOST {
            out_req = out_req.header(k, v);
        } else if !k.as_str().eq_ignore_ascii_case("connection") {
            out_req = out_req.header(k, v);
        }
    }
    let built = out_req
        .body(Full::new(body_bytes))
        .map_err(|e| EngineError::Runtime(format!("Proxy request build error: {e}")))?;

    let upstream_res = tokio::time::timeout(PROXY_REQUEST_TIMEOUT, sender.send_request(built))
        .await
        .map_err(|_| EngineError::Runtime("Backend JS melebihi batas waktu respons (120s)".into()))?
        .map_err(|e| EngineError::Runtime(format!("Upstream proxy error: {e}")))?;

    let status = upstream_res.status();
    let resp_headers = upstream_res.headers().clone();
    let resp_body = tokio::time::timeout(
        PROXY_REQUEST_TIMEOUT,
        Limited::new(upstream_res.into_body(), MAX_PROXY_BODY_BYTES).collect(),
    )
    .await
    .map_err(|_| EngineError::Runtime("Timeout membaca respons backend JS".into()))?
    .map_err(|e| EngineError::Runtime(format!("Upstream body read error: {e}")))?
    .to_bytes();

    let mut builder = Response::builder().status(status);
    for (k, v) in resp_headers.iter() {
        if !k.as_str().eq_ignore_ascii_case("transfer-encoding") {
            builder = builder.header(k, v);
        }
    }
    Ok(builder.body(Full::new(resp_body)).unwrap())
}

async fn proxy_websocket_upgrade(
    mut req: Request<Incoming>,
    backend_addr: SocketAddr,
) -> Result<Response<Full<Bytes>>, EngineError> {
    let mut upstream = tokio::time::timeout(PROXY_CONNECT_TIMEOUT, TcpStream::connect(backend_addr))
        .await
        .map_err(|_| EngineError::Runtime("WebSocket connect timeout".into()))??;

    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let mut raw_req = format!("{} {} HTTP/1.1\r\n", req.method(), path_and_query);
    for (k, v) in req.headers().iter() {
        if let Ok(val) = v.to_str() {
            raw_req.push_str(&format!("{}: {}\r\n", k.as_str(), val));
        }
    }
    raw_req.push_str("\r\n");

    upstream.write_all(raw_req.as_bytes()).await?;
    upstream.flush().await?;

    // Read upstream 101 Switching Protocols response header block with timeout
    let mut resp_buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 512];
    let header_end = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let n = upstream.read(&mut chunk).await?;
            if n == 0 {
                return Err(EngineError::Runtime(
                    "Upstream menutup koneksi sebelum WebSocket upgrade selesai".into(),
                ));
            }
            resp_buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = resp_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                return Ok(pos + 4);
            }
            if resp_buf.len() > 16_384 {
                return Err(EngineError::Runtime(
                    "Header upgrade WebSocket terlalu besar".into(),
                ));
            }
        }
    })
    .await
    .map_err(|_| EngineError::Runtime("WebSocket handshake timeout".into()))??;

    let header_text = String::from_utf8_lossy(&resp_buf[..header_end]);
    let trailing_bytes = resp_buf[header_end..].to_vec();
    let mut lines = header_text.lines();
    let status_line = lines.next().unwrap_or("HTTP/1.1 502 Bad Gateway");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(502);

    if status_code != 101 {
        return Ok(Response::builder()
            .status(StatusCode::from_u16(status_code).unwrap_or(StatusCode::BAD_GATEWAY))
            .body(Full::new(Bytes::from(trailing_bytes)))
            .unwrap());
    }

    let mut client_resp = Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(CONNECTION, HeaderValue::from_static("Upgrade"))
        .header(UPGRADE, HeaderValue::from_static("websocket"));
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            if !key.eq_ignore_ascii_case("connection") && !key.eq_ignore_ascii_case("upgrade") {
                client_resp = client_resp.header(key, v.trim());
            }
        }
    }

    tokio::spawn(async move {
        if let Ok(upgraded) = hyper::upgrade::on(&mut req).await {
            let mut client_io = TokioIo::new(upgraded);
            if !trailing_bytes.is_empty() {
                let _ = client_io.write_all(&trailing_bytes).await;
            }
            let _ = tokio::io::copy_bidirectional(&mut client_io, &mut upstream).await;
        }
    });

    Ok(client_resp.body(Full::new(Bytes::new())).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn coalesces_concurrent_wake_calls_and_serves_splash_for_html_or_503_for_json() {
        let spawn_counter = Arc::new(AtomicUsize::new(0));
        let ctrl = SleepWakeController::with_test_spawner(spawn_counter.clone());
        let proj = ProjectRecord::sample_nextjs("fe.test", 4123);

        let (r_html, r_json) = tokio::join!(
            ctrl.classify_sleeping_response(
                &proj,
                Some("text/html,application/xhtml+xml"),
                None,
                None
            ),
            ctrl.classify_sleeping_response(&proj, Some("application/json"), None, None),
        );

        let html_resp = r_html.unwrap();
        assert_eq!(html_resp.status(), 200);
        let html_body = html_resp.into_body().collect().await.unwrap().to_bytes();
        assert!(String::from_utf8_lossy(&html_body).contains("/__velox_wake_status"));

        let json_resp = r_json.unwrap();
        assert_eq!(json_resp.status(), 503);
        assert_eq!(
            json_resp.headers().get(RETRY_AFTER).unwrap().to_str().unwrap(),
            "2"
        );
        assert_eq!(
            spawn_counter.load(Ordering::SeqCst),
            1,
            "dev server must only spawn once across concurrent requests"
        );
    }

    #[tokio::test]
    async fn tunnels_websocket_upgrade_frames_bidirectionally() {
        // 1. Mock upstream WebSocket echo server
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = upstream_listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            sock.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: test-accept\r\n\r\n",
            )
            .await
            .unwrap();
            let mut msg = [0u8; 64];
            let n = sock.read(&mut msg).await.unwrap();
            sock.write_all(&msg[..n]).await.unwrap();
        });

        // 2. Proxy HTTP server forwarding through proxy_http_or_ws
        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = proxy_listener.accept().await.unwrap();
            let io = TokioIo::new(stream);
            let svc = hyper::service::service_fn(move |req| async move {
                Ok::<_, std::convert::Infallible>(
                    proxy_http_or_ws(req, upstream_addr)
                        .await
                        .unwrap_or_else(|_| {
                            Response::builder()
                                .status(StatusCode::BAD_GATEWAY)
                                .body(Full::new(Bytes::new()))
                                .unwrap()
                        }),
                )
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(io, svc)
                .with_upgrades()
                .await;
        });

        // 3. Raw client performing WebSocket upgrade & verifying bidirectional echo
        let mut client = TcpStream::connect(proxy_addr).await.unwrap();
        client
            .write_all(
                b"GET /_next/webpack-hmr HTTP/1.1\r\nHost: fe.test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            )
            .await
            .unwrap();

        let mut hdr_buf = [0u8; 512];
        let n = client.read(&mut hdr_buf).await.unwrap();
        let hdr_str = String::from_utf8_lossy(&hdr_buf[..n]);
        assert!(hdr_str.starts_with("HTTP/1.1 101"));

        client.write_all(b"hmr-ping").await.unwrap();
        let mut echo = [0u8; 8];
        client.read_exact(&mut echo).await.unwrap();
        assert_eq!(&echo, b"hmr-ping");
    }

    #[tokio::test]
    async fn reaps_idle_js_projects_back_to_sleeping_while_preserving_active_ones() {
        let hub = Arc::new(LogHub::new(16));
        let sup = JobSupervisor::new(hub.clone()).unwrap();
        let ctrl = SleepWakeController::new();

        let idle_proj = ProjectRecord::sample_nextjs("idle.test", 4150);
        let active_proj = ProjectRecord::sample_nextjs("active.test", 4151);

        ctrl.set_state(
            &idle_proj.id,
            ProjectRunState::Running {
                pid: 1111,
                internal_port: 4150,
            },
        );
        ctrl.set_state(
            &active_proj.id,
            ProjectRunState::Running {
                pid: 2222,
                internal_port: 4151,
            },
        );

        // Simulate idle_proj last active 20 minutes ago, active_proj just now
        if let Ok(mut guard) = ctrl.last_activity.write() {
            guard.insert(
                idle_proj.id.clone(),
                Instant::now() - Duration::from_secs(20 * 60),
            );
            guard.insert(active_proj.id.clone(), Instant::now());
        }

        ctrl.reap_idle_projects(
            &[idle_proj.clone(), active_proj.clone()],
            &sup,
            &hub,
            Duration::from_secs(15 * 60),
        )
        .await;

        assert_eq!(ctrl.project_state(&idle_proj), ProjectRunState::Sleeping);
        assert!(matches!(
            ctrl.project_state(&active_proj),
            ProjectRunState::Running { .. }
        ));
    }
}
