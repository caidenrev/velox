use std::convert::Infallible;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::header::{ACCEPT, HOST};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;

use crate::analytics::HttpTrafficTracker;
use crate::error::EngineError;
use crate::fastcgi::{resolve_docroot_target, FastCgiClient, FastCgiRequest, WwwTarget};
use crate::log_hub::{LogEntry, LogHub, ServiceId};
use crate::projects::{ProjectRecord, ProjectStack};
use crate::proxy::{is_port_ready, proxy_http_or_ws, SleepWakeController};
use crate::supervisor::JobSupervisor;

const MAX_HTTP_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct ProxyRouterContext {
    pub www_dir: PathBuf,
    pub php_fcgi_addr: Arc<RwLock<Option<SocketAddr>>>,
    pub projects: Arc<RwLock<Vec<ProjectRecord>>>,
    pub sleep_wake: Arc<SleepWakeController>,
    pub supervisor: Arc<JobSupervisor>,
    pub traffic: Arc<HttpTrafficTracker>,
    pub log_hub: Arc<LogHub>,
}

pub struct WebServerHandle {
    pub bound_addr: SocketAddr,
    pub https_bound_addr: Option<SocketAddr>,
    stop_tx: watch::Sender<bool>,
    join_http: JoinHandle<()>,
    join_https: Option<JoinHandle<()>>,
    join_reaper: Option<JoinHandle<()>>,
}

impl WebServerHandle {
    pub async fn stop(self) {
        let _ = self.stop_tx.send(true);
        let _ = self.join_http.await;
        if let Some(j) = self.join_https {
            let _ = j.await;
        }
        if let Some(r) = self.join_reaper {
            let _ = r.await;
        }
    }
}

pub struct LocalWebServer;

impl LocalWebServer {
    pub async fn start(
        bind_addr: SocketAddr,
        https_config: Option<(SocketAddr, Arc<rustls::ServerConfig>)>,
        idle_sleep_minutes: u32,
        ctx: ProxyRouterContext,
    ) -> Result<WebServerHandle, EngineError> {
        let listener = TcpListener::bind(bind_addr).await?;
        let bound_addr = listener.local_addr()?;
        let server_port = bound_addr.port();

        ctx.log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            format!(
                "Web Server aktif di http://localhost:{} (folder: {})",
                server_port,
                ctx.www_dir.display()
            ),
        ));

        let (stop_tx, stop_rx) = watch::channel(false);

        // Optional HTTPS (:443) listener with dynamic SNI *.test certificates
        let (https_bound_addr, join_https) = if let Some((https_addr, tls_cfg)) = https_config {
            match TcpListener::bind(https_addr).await {
                Ok(https_listener) => {
                    let actual_https = https_listener.local_addr().ok();
                    if let Some(a) = actual_https {
                        ctx.log_hub.push(LogEntry::now(
                            ServiceId::Proxy,
                            false,
                            format!("HTTPS Proxy aktif di https://*.test (port {})", a.port()),
                        ));
                    }
                    let acceptor = TlsAcceptor::from(tls_cfg);
                    let https_port = actual_https.map(|a| a.port()).unwrap_or(443);
                    let https_ctx = ctx.clone();
                    let mut https_stop_rx = stop_rx.clone();
                    let handle = tokio::spawn(async move {
                        loop {
                            tokio::select! {
                                _ = https_stop_rx.changed() => {
                                    if *https_stop_rx.borrow() {
                                        break;
                                    }
                                }
                                accepted = https_listener.accept() => {
                                    let Ok((stream, peer_addr)) = accepted else {
                                        continue;
                                    };
                                    let acc = acceptor.clone();
                                    let req_ctx = https_ctx.clone();
                                    let mut conn_stop = https_stop_rx.clone();
                                    tokio::spawn(async move {
                                        let Ok(tls_stream) = acc.accept(stream).await else {
                                            return;
                                        };
                                        let io = TokioIo::new(tls_stream);
                                        let svc = service_fn(move |req| {
                                            handle_http_request(
                                                req,
                                                req_ctx.clone(),
                                                https_port,
                                                true,
                                                peer_addr,
                                            )
                                        });
                                        let conn = http1::Builder::new()
                                            .serve_connection(io, svc)
                                            .with_upgrades();
                                        tokio::pin!(conn);
                                        let mut shutting_down = false;
                                        loop {
                                            tokio::select! {
                                                res = conn.as_mut() => {
                                                    let _ = res;
                                                    break;
                                                }
                                                _ = conn_stop.changed(), if !shutting_down => {
                                                    if *conn_stop.borrow() {
                                                        shutting_down = true;
                                                        conn.as_mut().graceful_shutdown();
                                                    }
                                                }
                                                _ = tokio::time::sleep(Duration::from_secs(2)), if shutting_down => {
                                                    break;
                                                }
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
                    (actual_https, Some(handle))
                }
                Err(e) => {
                    ctx.log_hub.push(LogEntry::now(
                        ServiceId::Proxy,
                        true,
                        format!(
                            "Port HTTPS {} tidak tersedia ({e}) — mode HTTP tetap berjalan normal.",
                            https_addr.port()
                        ),
                    ));
                    (None, None)
                }
            }
        } else {
            (None, None)
        };

        // Background Idle Reaper for Next.js / Vite On-Demand Sleep
        let join_reaper = if idle_sleep_minutes > 0 {
            let reaper_ctx = ctx.clone();
            let mut reaper_stop = stop_rx.clone();
            let idle_dur = Duration::from_secs((idle_sleep_minutes as u64) * 60);
            Some(tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(60));
                tick.tick().await;
                loop {
                    tokio::select! {
                        _ = reaper_stop.changed() => {
                            if *reaper_stop.borrow() {
                                break;
                            }
                        }
                        _ = tick.tick() => {
                            let snapshot_projects = reaper_ctx
                                .projects
                                .read()
                                .map(|g| g.clone())
                                .unwrap_or_default();
                            reaper_ctx
                                .sleep_wake
                                .reap_idle_projects(
                                    &snapshot_projects,
                                    &reaper_ctx.supervisor,
                                    &reaper_ctx.log_hub,
                                    idle_dur,
                                )
                                .await;
                        }
                    }
                }
            }))
        } else {
            None
        };

        let mut http_stop_rx = stop_rx;
        let http_ctx = ctx;
        let join_http = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = http_stop_rx.changed() => {
                        if *http_stop_rx.borrow() {
                            http_ctx.log_hub.push(LogEntry::now(
                                ServiceId::Proxy,
                                false,
                                "Web Server dihentikan.".into(),
                            ));
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        let Ok((stream, peer_addr)) = accepted else {
                            continue;
                        };
                        let io = TokioIo::new(stream);
                        let req_ctx = http_ctx.clone();
                        let mut conn_stop_rx = http_stop_rx.clone();
                        tokio::spawn(async move {
                            let svc = service_fn(move |req| {
                                handle_http_request(
                                    req,
                                    req_ctx.clone(),
                                    server_port,
                                    false,
                                    peer_addr,
                                )
                            });
                            let conn = http1::Builder::new()
                                .serve_connection(io, svc)
                                .with_upgrades();
                            tokio::pin!(conn);
                            let mut shutting_down = false;
                            loop {
                                tokio::select! {
                                    res = conn.as_mut() => {
                                        let _ = res;
                                        break;
                                    }
                                    _ = conn_stop_rx.changed(), if !shutting_down => {
                                        if *conn_stop_rx.borrow() {
                                            shutting_down = true;
                                            conn.as_mut().graceful_shutdown();
                                        }
                                    }
                                    _ = tokio::time::sleep(Duration::from_secs(2)), if shutting_down => {
                                        break;
                                    }
                                }
                            }
                        });
                    }
                }
            }
        });

        Ok(WebServerHandle {
            bound_addr,
            https_bound_addr,
            stop_tx,
            join_http,
            join_https,
            join_reaper,
        })
    }
}

fn extract_host_without_port(req: &Request<Incoming>) -> String {
    req.headers()
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.uri().host())
        .unwrap_or("localhost")
        .split(':')
        .next()
        .unwrap_or("localhost")
        .trim()
        .to_ascii_lowercase()
}

async fn handle_http_request(
    req: Request<Incoming>,
    ctx: ProxyRouterContext,
    server_port: u16,
    is_https: bool,
    peer_addr: SocketAddr,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let method = req.method().as_str().to_string();
    let uri_path = req.uri().path().to_string();
    let host_name = extract_host_without_port(&req);

    let matched_project: Option<ProjectRecord> = ctx
        .projects
        .read()
        .ok()
        .and_then(|list| list.iter().find(|p| p.domain == host_name).cloned());

    let resp = if let Some(proj) = matched_project {
        if proj.stack.is_js_runtime() {
            handle_js_project_request(req, &proj, &ctx).await
        } else {
            let is_laravel = proj.stack == ProjectStack::Laravel;
            handle_php_or_static_request(
                req,
                &proj.docroot,
                is_laravel,
                &ctx,
                server_port,
                is_https,
                peer_addr,
            )
            .await
        }
    } else {
        handle_php_or_static_request(
            req,
            &ctx.www_dir,
            false,
            &ctx,
            server_port,
            is_https,
            peer_addr,
        )
        .await
    };

    let status_u16 = resp.status().as_u16();
    ctx.traffic.record(status_u16);
    ctx.log_hub.push(LogEntry::now(
        ServiceId::Proxy,
        false,
        format!("{method} {host_name}{uri_path} -> {status_u16}"),
    ));
    Ok(resp)
}

async fn handle_js_project_request(
    req: Request<Incoming>,
    proj: &ProjectRecord,
    ctx: &ProxyRouterContext,
) -> Response<Full<Bytes>> {
    let Some(port) = proj.internal_port else {
        return html_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "<h2>Port internal project belum dikonfigurasi.</h2>",
        );
    };

    if req.uri().path() == "/__velox_wake_status" {
        let ready = is_port_ready(port).await;
        if ready {
            ctx.sleep_wake.mark_ready_if_waking(proj, &ctx.supervisor);
        }
        let body = format!("{{\"ready\":{ready}}}");
        return Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "application/json; charset=utf-8")
            .header("Cache-Control", "no-store")
            .body(Full::new(Bytes::from(body)))
            .unwrap();
    }

    if is_port_ready(port).await {
        ctx.sleep_wake.mark_ready_if_waking(proj, &ctx.supervisor);
        ctx.sleep_wake.touch_activity(&proj.id);
        let backend_addr = SocketAddr::from(([127, 0, 0, 1], port));
        match proxy_http_or_ws(req, backend_addr).await {
            Ok(resp) => resp,
            Err(e) => html_response(
                StatusCode::BAD_GATEWAY,
                &format!(
                    "<h2>Gagal meneruskan ke {}</h2><p>{}</p>",
                    escape_html(&proj.name),
                    escape_html(&e.to_string())
                ),
            ),
        }
    } else {
        let accept = req
            .headers()
            .get(ACCEPT)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        ctx.sleep_wake
            .classify_sleeping_response(
                proj,
                accept.as_deref(),
                Some(&ctx.supervisor),
                Some(&ctx.log_hub),
            )
            .await
            .unwrap_or_else(|e| {
                html_response(
                    StatusCode::BAD_GATEWAY,
                    &format!("<h2>Gagal membangunkan project</h2><p>{}</p>", escape_html(&e.to_string())),
                )
            })
    }
}

async fn handle_php_or_static_request(
    req: Request<Incoming>,
    docroot: &Path,
    front_controller_fallback: bool,
    ctx: &ProxyRouterContext,
    server_port: u16,
    is_https: bool,
    peer_addr: SocketAddr,
) -> Response<Full<Bytes>> {
    let method = req.method().as_str().to_string();
    let uri_path = req.uri().path().to_string();
    let query_string = req.uri().query().unwrap_or("").to_string();
    let full_uri = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| uri_path.clone());

    match resolve_docroot_target(docroot, &uri_path, front_controller_fallback) {
        WwwTarget::Forbidden => html_response(
            StatusCode::FORBIDDEN,
            "<h1>403 Forbidden</h1><p>Akses keluar folder project ditolak.</p>",
        ),
        WwwTarget::NotFound => html_response(
            StatusCode::NOT_FOUND,
            &format!(
                "<h1>404 Not Found</h1><p>File <code>{}</code> tidak ditemukan.</p>",
                escape_html(&uri_path)
            ),
        ),
        WwwTarget::Redirect(target_path) => {
            let encoded_target = percent_encode_uri_path(&target_path);
            let location = if query_string.is_empty() {
                encoded_target
            } else {
                format!("{encoded_target}?{query_string}")
            };
            Response::builder()
                .status(StatusCode::PERMANENT_REDIRECT)
                .header("Location", location)
                .body(Full::new(Bytes::new()))
                .unwrap()
        }
        WwwTarget::StaticFile(file_path) => match tokio::fs::read(&file_path).await {
            Ok(bytes) => Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", guess_mime_type(&file_path))
                .header("Cache-Control", "no-cache")
                .body(Full::new(Bytes::from(bytes)))
                .unwrap(),
            Err(e) => html_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!(
                    "<h1>Gagal membaca file</h1><p>{}</p>",
                    escape_html(&e.to_string())
                ),
            ),
        },
        WwwTarget::DirectoryListing(dir_path, clean_uri) => {
            let listing = tokio::task::spawn_blocking(move || {
                render_directory_listing(&dir_path, &clean_uri)
            })
            .await
            .unwrap_or_else(|_| "<h1>Gagal membaca isi folder</h1>".to_string());
            html_response(StatusCode::OK, &listing)
        }
        WwwTarget::PhpScript {
            script_filename,
            script_name,
        } => {
            let php_fcgi_addr = ctx.php_fcgi_addr.read().ok().and_then(|g| *g);
            let Some(fcgi_addr) = php_fcgi_addr else {
                return html_response(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "<h2>PHP Belum Aktif</h2><p>Buka <b>Velox Control Panel</b> lalu klik <b>Install PHP &amp; MySQL</b> agar file <code>.php</code> bisa dijalankan.</p>",
                );
            };

            let content_type = req
                .headers()
                .get(hyper::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let headers: Vec<(String, String)> = req
                .headers()
                .iter()
                .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
                .collect();

            let body_bytes = match Limited::new(req.into_body(), MAX_HTTP_BODY_BYTES)
                .collect()
                .await
            {
                Ok(collected) => collected.to_bytes(),
                Err(err) => {
                    if err.downcast_ref::<LengthLimitError>().is_some() {
                        return html_response(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "<h1>413 Payload Too Large</h1><p>Ukuran request melebihi batas upload 64 MB.</p>",
                        );
                    }
                    return html_response(
                        StatusCode::BAD_REQUEST,
                        "<h1>400 Bad Request</h1><p>Koneksi body request terputus sebelum selesai dikirim.</p>",
                    );
                }
            };

            let fcgi_req = FastCgiRequest {
                method,
                script_filename,
                script_name,
                request_uri: full_uri,
                query_string,
                document_root: docroot.to_path_buf(),
                server_port,
                is_https,
                remote_addr: Some(peer_addr),
                content_type,
                headers,
                body: body_bytes,
            };

            match FastCgiClient::execute(fcgi_addr, fcgi_req).await {
                Ok(fcgi_res) => {
                    if !fcgi_res.stderr.trim().is_empty() {
                        ctx.log_hub.push(LogEntry::now(
                            ServiceId::PhpFastCgi,
                            true,
                            fcgi_res.stderr.trim().to_string(),
                        ));
                    }
                    let status = StatusCode::from_u16(fcgi_res.status).unwrap_or(StatusCode::OK);
                    let mut builder = Response::builder().status(status);
                    let mut has_ct = false;
                    for (k, v) in fcgi_res.headers {
                        if k.eq_ignore_ascii_case("content-type") {
                            has_ct = true;
                        }
                        builder = builder.header(k, v);
                    }
                    if !has_ct {
                        builder = builder.header("Content-Type", "text/html; charset=utf-8");
                    }
                    builder.body(Full::new(fcgi_res.body)).unwrap_or_else(|_| {
                        html_response(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "Invalid PHP response header",
                        )
                    })
                }
                Err(e) => {
                    ctx.log_hub.push(LogEntry::now(
                        ServiceId::Proxy,
                        true,
                        format!("PHP FastCGI gagal merespons: {e}"),
                    ));
                    html_response(
                        StatusCode::BAD_GATEWAY,
                        &format!(
                            "<h2>PHP Belum Siap / Tidak Merespons</h2><p>{}</p>",
                            escape_html(&e.to_string())
                        ),
                    )
                }
            }
        }
    }
}

fn html_response(status: StatusCode, body_html: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("Content-Type", "text/html; charset=utf-8")
        .body(Full::new(Bytes::from(body_html.to_string())))
        .unwrap()
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn percent_encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for &b in seg.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn percent_encode_uri_path(path: &str) -> String {
    let trailing_slash = path.ends_with('/') && path != "/";
    let encoded_parts: Vec<String> = path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(percent_encode_segment)
        .collect();
    if encoded_parts.is_empty() {
        "/".to_string()
    } else if trailing_slash {
        format!("/{}/", encoded_parts.join("/"))
    } else {
        format!("/{}", encoded_parts.join("/"))
    }
}

fn render_directory_listing(dir_path: &Path, clean_uri: &str) -> String {
    let mut items = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir_path) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            items.push((is_dir, name));
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let encoded_base = {
        let p = percent_encode_uri_path(clean_uri);
        if p.ends_with('/') {
            p
        } else {
            format!("{p}/")
        }
    };

    let mut rows = String::new();
    for (is_dir, name) in items {
        let slash = if is_dir { "/" } else { "" };
        let tag = if is_dir { "DIR" } else { "FILE" };
        let esc_label = escape_html(&name);
        let enc_href = percent_encode_segment(&name);
        rows.push_str(&format!(
            "<li><a href=\"{encoded_base}{enc_href}{slash}\"><span style=\"display:inline-block;width:44px;font-size:11px;color:#6B7077;font-weight:600;\">{tag}</span> {esc_label}{slash}</a></li>"
        ));
    }
    if rows.is_empty() {
        rows.push_str("<li style=\"color:#6B7077;\">(Folder kosong)</li>");
    }

    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Index of {uri}</title>\
         <style>body{{font-family:Inter,Segoe UI,sans-serif;background:#F3F4F2;color:#141517;padding:36px;}}\
         .box{{max-width:760px;margin:0 auto;background:#FFF;padding:24px 28px;border-radius:20px;}}\
         ul{{list-style:none;padding:0;margin:16px 0 0;}}li{{padding:8px 0;border-bottom:1px solid #F1F2F0;}}\
         a{{color:#141517;text-decoration:none;font-weight:500;}}a:hover{{text-decoration:underline;}}</style>\
         </head><body><div class=\"box\"><h2>Index of {uri}</h2><ul>{rows}</ul></div></body></html>",
        uri = escape_html(clean_uri)
    )
}

fn guess_mime_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "pdf" => "application/pdf",
        _ => "text/plain; charset=utf-8",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn serves_static_files_redirects_subdirs_encodes_listings_and_hot_plugs_php() {
        let www = tempfile::tempdir().unwrap();
        std::fs::write(www.path().join("hello.txt"), "halo-velox").unwrap();
        std::fs::write(www.path().join("index.php"), "<?php echo 'ok';").unwrap();
        std::fs::create_dir_all(www.path().join("kuliah")).unwrap();
        std::fs::write(www.path().join("kuliah/tugas #1%final.html"), "<h1>A</h1>").unwrap();

        let php_slot = Arc::new(RwLock::new(None));
        let traffic = Arc::new(HttpTrafficTracker::new());
        let hub = Arc::new(LogHub::new(32));
        let sup = Arc::new(JobSupervisor::new(hub.clone()).unwrap());
        let ctx = ProxyRouterContext {
            www_dir: www.path().to_path_buf(),
            php_fcgi_addr: php_slot.clone(),
            projects: Arc::new(RwLock::new(Vec::new())),
            sleep_wake: Arc::new(SleepWakeController::new()),
            supervisor: sup,
            traffic,
            log_hub: hub,
        };
        let handle = LocalWebServer::start("127.0.0.1:0".parse().unwrap(), None, 0, ctx)
            .await
            .unwrap();

        let base = format!("http://{}", handle.bound_addr);
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        let ok_resp = client.get(format!("{base}/hello.txt")).send().await.unwrap();
        assert_eq!(ok_resp.status(), 200);
        assert_eq!(ok_resp.text().await.unwrap(), "halo-velox");

        let redir = client
            .get(format!("{base}/kuliah?nim=123"))
            .send()
            .await
            .unwrap();
        assert_eq!(redir.status(), 308);
        assert_eq!(
            redir.headers().get("location").unwrap().to_str().unwrap(),
            "/kuliah/?nim=123"
        );

        let listing = client
            .get(format!("{base}/kuliah/"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(listing.contains("href=\"/kuliah/tugas%20%231%25final.html\""));

        let pre_php = client.get(format!("{base}/")).send().await.unwrap();
        assert_eq!(pre_php.status(), 503);

        let fcgi_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fcgi_addr = fcgi_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = fcgi_listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await.unwrap();
            let cgi_out = b"Content-Type: text/plain\r\n\r\nhot-plugged-php";
            let mut frame = vec![1, 6, 0, 1, 0, cgi_out.len() as u8, 0, 0];
            frame.extend_from_slice(cgi_out);
            frame.extend_from_slice(&[1, 6, 0, 1, 0, 0, 0, 0]);
            frame.extend_from_slice(&[1, 3, 0, 1, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            sock.write_all(&frame).await.unwrap();
        });
        *php_slot.write().unwrap() = Some(fcgi_addr);

        let post_php = client.get(format!("{base}/")).send().await.unwrap();
        assert_eq!(post_php.status(), 200);
        assert_eq!(post_php.text().await.unwrap(), "hot-plugged-php");

        for attack in ["/../secret", "/C:/Windows/win.ini", "/index.php::$DATA"] {
            let mut raw_sock = tokio::net::TcpStream::connect(handle.bound_addr)
                .await
                .unwrap();
            raw_sock
                .write_all(
                    format!("GET {attack} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
            let mut resp_bytes = Vec::new();
            raw_sock.read_to_end(&mut resp_bytes).await.unwrap();
            let text = String::from_utf8_lossy(&resp_bytes);
            assert!(
                text.starts_with("HTTP/1.1 403"),
                "expected HTTP 403 on {attack}, got: {text}"
            );
        }

        handle.stop().await;
    }
}
