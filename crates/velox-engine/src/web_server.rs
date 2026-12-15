use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::error::EngineError;
use crate::fastcgi::{resolve_www_target, FastCgiClient, FastCgiRequest, WwwTarget};
use crate::log_hub::{LogEntry, LogHub, ServiceId};

pub struct WebServerHandle {
    pub bound_addr: SocketAddr,
    stop_tx: Option<oneshot::Sender<()>>,
    join: JoinHandle<()>,
}

impl WebServerHandle {
    pub async fn stop(mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        let _ = self.join.await;
    }
}

pub struct LocalWebServer;

impl LocalWebServer {
    pub async fn start(
        bind_addr: SocketAddr,
        www_dir: PathBuf,
        php_fcgi_addr: Option<SocketAddr>,
        log_hub: Arc<LogHub>,
    ) -> Result<WebServerHandle, EngineError> {
        let listener = TcpListener::bind(bind_addr).await?;
        let bound_addr = listener.local_addr()?;

        log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            format!(
                "Web Server aktif di http://localhost:{} (folder: {})",
                bound_addr.port(),
                www_dir.display()
            ),
        ));

        let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
        let www_arc = Arc::new(www_dir);
        let hub_for_loop = log_hub.clone();

        let join = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut stop_rx => {
                        hub_for_loop.push(LogEntry::now(
                            ServiceId::Proxy,
                            false,
                            "Web Server dihentikan.".into(),
                        ));
                        break;
                    }
                    accepted = listener.accept() => {
                        let Ok((stream, _peer)) = accepted else {
                            continue;
                        };
                        let io = TokioIo::new(stream);
                        let www = www_arc.clone();
                        let hub = hub_for_loop.clone();
                        tokio::spawn(async move {
                            let svc = service_fn(move |req| {
                                handle_http_request(req, www.clone(), php_fcgi_addr, hub.clone())
                            });
                            let _ = http1::Builder::new().serve_connection(io, svc).await;
                        });
                    }
                }
            }
        });

        Ok(WebServerHandle {
            bound_addr,
            stop_tx: Some(stop_tx),
            join,
        })
    }
}

async fn handle_http_request(
    req: Request<Incoming>,
    www_dir: Arc<PathBuf>,
    php_fcgi_addr: Option<SocketAddr>,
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
        WwwTarget::StaticFile(file_path) => match tokio::fs::read(&file_path).await {
            Ok(bytes) => Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", guess_mime_type(&file_path))
                .header("Cache-Control", "no-cache")
                .body(Full::new(Bytes::from(bytes)))
                .unwrap(),
            Err(e) => html_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("<h1>Gagal membaca file</h1><p>{}</p>", escape_html(&e.to_string())),
            ),
        },
        WwwTarget::DirectoryListing(dir_path, clean_uri) => {
            let listing = render_directory_listing(&dir_path, &clean_uri);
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

            let body_bytes = match req.into_body().collect().await {
                Ok(collected) => collected.to_bytes(),
                Err(_) => Bytes::new(),
            };

            let fcgi_req = FastCgiRequest {
                method: method.clone(),
                script_filename,
                script_name,
                request_uri: full_uri,
                query_string,
                document_root: (*www_dir).clone(),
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
                    builder
                        .body(Full::new(fcgi_res.body))
                        .unwrap_or_else(|_| html_response(StatusCode::INTERNAL_SERVER_ERROR, "Invalid PHP response header"))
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
                            "<h2>PHPBelum Siap / Tidak Merespons</h2><p>{}</p>",
                            escape_html(&e.to_string())
                        ),
                    )
                }
            }
        }
    };

    log_hub.push(LogEntry::now(
        ServiceId::Proxy,
        false,
        format!("{method} {uri_path} -> {}", resp.status().as_u16()),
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

    let base_prefix = if clean_uri.ends_with('/') {
        clean_uri.to_string()
    } else {
        format!("{clean_uri}/")
    };

    let mut rows = String::new();
    for (is_dir, name) in items {
        let slash = if is_dir { "/" } else { "" };
        let icon = if is_dir { "📁" } else { "📄" };
        let esc = escape_html(&name);
        rows.push_str(&format!(
            "<li><a href=\"{base_prefix}{esc}{slash}\">{icon} {esc}{slash}</a></li>"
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

    #[tokio::test]
    async fn serves_static_files_and_blocks_traversal_over_http() {
        let www = tempfile::tempdir().unwrap();
        std::fs::write(www.path().join("hello.txt"), "halo-velox").unwrap();

        let hub = Arc::new(LogHub::new(32));
        let handle = LocalWebServer::start(
            "127.0.0.1:0".parse().unwrap(),
            www.path().to_path_buf(),
            None,
            hub,
        )
        .await
        .unwrap();

        let base = format!("http://{}", handle.bound_addr);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        let ok_resp = client.get(format!("{base}/hello.txt")).send().await.unwrap();
        assert_eq!(ok_resp.status(), 200);
        assert_eq!(ok_resp.text().await.unwrap(), "halo-velox");

        let trav_resp = {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut raw_sock = tokio::net::TcpStream::connect(handle.bound_addr)
                .await
                .unwrap();
            raw_sock
                .write_all(b"GET /../secret HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            let mut resp_bytes = Vec::new();
            raw_sock.read_to_end(&mut resp_bytes).await.unwrap();
            String::from_utf8_lossy(&resp_bytes).into_owned()
        };
        assert!(
            trav_resp.starts_with("HTTP/1.1 403"),
            "expected HTTP 403 on raw path traversal, got: {trav_resp}"
        );

        handle.stop().await;
    }
}
