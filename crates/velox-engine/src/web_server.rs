use std::convert::Infallible;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::analytics::HttpTrafficTracker;
use crate::error::EngineError;
use crate::fastcgi::{resolve_www_target, FastCgiClient, FastCgiRequest, WwwTarget};
use crate::log_hub::{LogEntry, LogHub, ServiceId};

const MAX_HTTP_BODY_BYTES: usize = 64 * 1024 * 1024;

pub struct WebServerHandle {
    pub bound_addr: SocketAddr,
    stop_tx: watch::Sender<bool>,
    join: JoinHandle<()>,
}

impl WebServerHandle {
    pub async fn stop(self) {
        let _ = self.stop_tx.send(true);
        let _ = self.join.await;
    }
}

pub struct LocalWebServer;

impl LocalWebServer {
    pub async fn start(
        bind_addr: SocketAddr,
        www_dir: PathBuf,
        php_fcgi_addr: Arc<RwLock<Option<SocketAddr>>>,
        traffic: Arc<HttpTrafficTracker>,
        log_hub: Arc<LogHub>,
    ) -> Result<WebServerHandle, EngineError> {
        let listener = TcpListener::bind(bind_addr).await?;
        let bound_addr = listener.local_addr()?;
        let server_port = bound_addr.port();

        log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            format!(
                "Web Server aktif di http://localhost:{} (folder: {})",
                server_port,
                www_dir.display()
            ),
        ));

        let (stop_tx, mut stop_rx) = watch::channel(false);
        let www_arc = Arc::new(www_dir);
        let hub_for_loop = log_hub.clone();

        let join = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => {
                        if *stop_rx.borrow() {
                            hub_for_loop.push(LogEntry::now(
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
                        let www = www_arc.clone();
                        let hub = hub_for_loop.clone();
                        let fcgi_slot = php_fcgi_addr.clone();
                        let traffic_clone = traffic.clone();
                        let mut conn_stop_rx = stop_rx.clone();
                        tokio::spawn(async move {
                            let svc = service_fn(move |req| {
                                let current_fcgi = fcgi_slot.read().ok().and_then(|g| *g);
                                handle_http_request(
                                    req,
                                    www.clone(),
                                    current_fcgi,
                                    server_port,
                                    peer_addr,
                                    traffic_clone.clone(),
                                    hub.clone(),
                                )
                            });
                            let conn = http1::Builder::new().serve_connection(io, svc);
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
            stop_tx,
            join,
        })
    }
}

async fn handle_http_request(
    req: Request<Incoming>,
    www_dir: Arc<PathBuf>,
    php_fcgi_addr: Option<SocketAddr>,
    server_port: u16,
    peer_addr: SocketAddr,
    traffic: Arc<HttpTrafficTracker>,
    log_hub: Arc<LogHub>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let method = req.method().as_str().to_string();
    let uri_path = req.uri().path().to_string();
    let query_string = req.uri().query().unwrap_or("").to_string();
    let full_uri = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| uri_path.clone());

    let resp = match resolve_www_target(&www_dir, &uri_path) {
        WwwTarget::Forbidden => html_response(
            StatusCode::FORBIDDEN,
            "<h1>403 Forbidden</h1><p>Akses keluar folder www ditolak.</p>",
        ),
        WwwTarget::NotFound => html_response(
            StatusCode::NOT_FOUND,
            &format!(
                "<h1>404 Not Found</h1><p>File <code>{}</code> tidak ditemukan di folder <code>www</code>.</p>",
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
            let Some(fcgi_addr) = php_fcgi_addr else {
                return Ok(html_response(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "<h2>PHP Belum Aktif</h2><p>Buka <b>Velox Control Panel</b> lalu klik <b>Install PHP &amp; MySQL</b> agar file <code>.php</code> bisa dijalankan.</p>",
                ));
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
                        return Ok(html_response(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "<h1>413 Payload Too Large</h1><p>Ukuran request melebihi batas upload 64 MB.</p>",
                        ));
                    }
                    return Ok(html_response(
                        StatusCode::BAD_REQUEST,
                        "<h1>400 Bad Request</h1><p>Koneksi body request terputus sebelum selesai dikirim.</p>",
                    ));
                }
            };

            let fcgi_req = FastCgiRequest {
                method: method.clone(),
                script_filename,
                script_name,
                request_uri: full_uri,
                query_string,
                document_root: (*www_dir).clone(),
                server_port,
                remote_addr: Some(peer_addr),
                content_type,
                headers,
                body: body_bytes,
            };

            match FastCgiClient::execute(fcgi_addr, fcgi_req).await {
                Ok(fcgi_res) => {
                    if !fcgi_res.stderr.trim().is_empty() {
                        log_hub.push(LogEntry::now(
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
                    log_hub.push(LogEntry::now(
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
    };

    let status_u16 = resp.status().as_u16();
    traffic.record(status_u16);
    log_hub.push(LogEntry::now(
        ServiceId::Proxy,
        false,
        format!("{method} {uri_path} -> {status_u16}"),
    ));
    Ok(resp)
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
        let handle = LocalWebServer::start(
            "127.0.0.1:0".parse().unwrap(),
            www.path().to_path_buf(),
            php_slot.clone(),
            traffic.clone(),
            hub,
        )
        .await
        .unwrap();

        let base = format!("http://{}", handle.bound_addr);
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // 1. Static file
        let ok_resp = client.get(format!("{base}/hello.txt")).send().await.unwrap();
        assert_eq!(ok_resp.status(), 200);
        assert_eq!(ok_resp.text().await.unwrap(), "halo-velox");

        // 2. Trailing-slash redirect preserving query string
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

        // 3. Directory listing percent-encodes #, %, spaces in href
        let listing = client
            .get(format!("{base}/kuliah/"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(
            listing.contains("href=\"/kuliah/tugas%20%231%25final.html\""),
            "expected percent-encoded href, got: {listing}"
        );

        // 4. Before PHP installed -> 503; hot-plugging php_slot -> 200 live without restarting server!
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

        // 5. Raw path traversal & drive prefix escape over socket -> 403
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
