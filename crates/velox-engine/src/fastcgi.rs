use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::error::EngineError;

const FCGI_VERSION_1: u8 = 1;
const FCGI_BEGIN_REQUEST: u8 = 1;
const FCGI_END_REQUEST: u8 = 3;
const FCGI_PARAMS: u8 = 4;
const FCGI_STDIN: u8 = 5;
const FCGI_STDOUT: u8 = 6;
const FCGI_STDERR: u8 = 7;
const FCGI_RESPONDER: u16 = 1;

const FCGI_EXCHANGE_TIMEOUT: Duration = Duration::from_secs(130);
const MAX_FCGI_STDOUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_FCGI_STDERR_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WwwTarget {
    StaticFile(PathBuf),
    PhpScript {
        script_filename: PathBuf,
        script_name: String,
    },
    DirectoryListing(PathBuf, String),
    Redirect(String),
    NotFound,
    Forbidden,
}

pub fn resolve_www_target(www_root: &Path, uri_path: &str) -> WwwTarget {
    resolve_docroot_target(www_root, uri_path, false)
}

/// Traversal-safe docroot resolver supporting both static/PHP directory sites and
/// Laravel-style front-controller fallback (`public/index.php`) for clean URLs.
pub fn resolve_docroot_target(
    www_root: &Path,
    uri_path: &str,
    front_controller_fallback: bool,
) -> WwwTarget {
    let Some(decoded) = percent_decode_path(uri_path) else {
        return WwwTarget::Forbidden;
    };
    if decoded.contains('\0') || decoded.contains('\\') {
        return WwwTarget::Forbidden;
    }

    let mut clean_segments: Vec<&str> = Vec::new();
    for seg in decoded.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if !is_safe_win32_segment(seg) {
            return WwwTarget::Forbidden;
        }
        clean_segments.push(seg);
    }

    let Ok(canon_root) = std::fs::canonicalize(www_root) else {
        return WwwTarget::NotFound;
    };

    let mut candidate_path = www_root.to_path_buf();
    for seg in &clean_segments {
        candidate_path.push(seg);
    }

    let canon_path = match std::fs::canonicalize(&candidate_path) {
        Ok(p) => p,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if front_controller_fallback {
                let idx_php = canon_root.join("index.php");
                if let Ok(canon_idx) = std::fs::canonicalize(&idx_php) {
                    if canon_idx.starts_with(&canon_root) && canon_idx.is_file() {
                        return WwwTarget::PhpScript {
                            script_filename: strip_verbatim_prefix(&canon_idx),
                            script_name: "/index.php".to_string(),
                        };
                    }
                }
            }
            return WwwTarget::NotFound;
        }
        Err(_) => return WwwTarget::Forbidden,
    };

    if !canon_path.starts_with(&canon_root) {
        return WwwTarget::Forbidden;
    }

    let clean_uri = if clean_segments.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", clean_segments.join("/"))
    };

    if canon_path.is_dir() {
        if !clean_segments.is_empty() && !decoded.ends_with('/') {
            return WwwTarget::Redirect(format!("{clean_uri}/"));
        }

        let idx_php = canon_path.join("index.php");
        if let Ok(canon_idx_php) = std::fs::canonicalize(&idx_php) {
            if canon_idx_php.starts_with(&canon_root) && canon_idx_php.is_file() {
                let script_name = if clean_uri == "/" {
                    "/index.php".to_string()
                } else {
                    format!("{clean_uri}/index.php")
                };
                return WwwTarget::PhpScript {
                    script_filename: strip_verbatim_prefix(&canon_idx_php),
                    script_name,
                };
            }
        }

        let idx_html = canon_path.join("index.html");
        if let Ok(canon_idx_html) = std::fs::canonicalize(&idx_html) {
            if canon_idx_html.starts_with(&canon_root) && canon_idx_html.is_file() {
                return WwwTarget::StaticFile(strip_verbatim_prefix(&canon_idx_html));
            }
        }

        if front_controller_fallback {
            let root_idx = canon_root.join("index.php");
            if let Ok(canon_root_idx) = std::fs::canonicalize(&root_idx) {
                if canon_root_idx.starts_with(&canon_root) && canon_root_idx.is_file() {
                    return WwwTarget::PhpScript {
                        script_filename: strip_verbatim_prefix(&canon_root_idx),
                        script_name: "/index.php".to_string(),
                    };
                }
            }
            return WwwTarget::Forbidden;
        }

        return WwwTarget::DirectoryListing(strip_verbatim_prefix(&canon_path), clean_uri);
    }

    if canon_path.is_file() {
        let is_php = canon_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("php") || e.eq_ignore_ascii_case("phtml"));
        let clean_fs_path = strip_verbatim_prefix(&canon_path);
        if is_php {
            return WwwTarget::PhpScript {
                script_filename: clean_fs_path,
                script_name: clean_uri,
            };
        }
        return WwwTarget::StaticFile(clean_fs_path);
    }

    WwwTarget::NotFound
}

fn is_safe_win32_segment(seg: &str) -> bool {
    if seg.is_empty() || seg == "." || seg == ".." {
        return false;
    }
    // Block sensitive dotfiles (.env, .git, .htaccess) while allowing .well-known
    if seg.starts_with('.') && !seg.eq_ignore_ascii_case(".well-known") {
        return false;
    }
    if seg.ends_with('.') || seg.ends_with(' ') {
        return false;
    }
    for ch in seg.chars() {
        if (ch as u32) < 0x20
            || matches!(
                ch,
                ':' | '\\' | '/' | '<' | '>' | '"' | '|' | '?' | '*'
            )
        {
            return false;
        }
    }

    let stem = seg.split('.').next().unwrap_or(seg).trim();
    let upper = stem.to_ascii_uppercase();
    !matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(plain) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(plain)
    } else {
        path.to_path_buf()
    }
}

fn percent_decode_path(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct FastCgiRequest {
    pub method: String,
    pub script_filename: PathBuf,
    pub script_name: String,
    pub request_uri: String,
    pub query_string: String,
    pub document_root: PathBuf,
    pub server_port: u16,
    pub is_https: bool,
    pub remote_addr: Option<SocketAddr>,
    pub content_type: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

#[derive(Debug, Clone)]
pub struct FastCgiResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    pub stderr: String,
}

pub struct FastCgiClient;

impl FastCgiClient {
    pub async fn execute(
        addr: SocketAddr,
        req: FastCgiRequest,
    ) -> Result<FastCgiResponse, EngineError> {
        let mut stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
            .await
            .map_err(|_| EngineError::Runtime("Koneksi ke PHP FastCGI timeout".into()))??;

        tokio::time::timeout(FCGI_EXCHANGE_TIMEOUT, async move {
            let req_id: u16 = 1;
            let mut wire = BytesMut::with_capacity(1024 + req.body.len());

            // 1. FCGI_BEGIN_REQUEST (role = FCGI_RESPONDER, flags = 0 close after request)
            let mut begin_body = [0u8; 8];
            begin_body[0] = (FCGI_RESPONDER >> 8) as u8;
            begin_body[1] = (FCGI_RESPONDER & 0xFF) as u8;
            write_record(&mut wire, FCGI_BEGIN_REQUEST, req_id, &begin_body);

            // 2. FCGI_PARAMS
            let script_fn = req.script_filename.to_string_lossy().into_owned();
            let doc_root = req.document_root.to_string_lossy().into_owned();
            let content_len = req.body.len().to_string();
            let server_port = req.server_port.to_string();
            let server_name = req
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("host"))
                .and_then(|(_, v)| v.split(':').next())
                .filter(|s| !s.is_empty())
                .unwrap_or("localhost")
                .to_string();
            let (remote_ip, remote_port) = match req.remote_addr {
                Some(peer) => (peer.ip().to_string(), peer.port().to_string()),
                None => ("127.0.0.1".to_string(), "0".to_string()),
            };

            let mut params_buf = Vec::with_capacity(768);
            encode_nv_pair(&mut params_buf, "GATEWAY_INTERFACE", "CGI/1.1");
            encode_nv_pair(&mut params_buf, "SERVER_SOFTWARE", "Velox/0.1");
            encode_nv_pair(&mut params_buf, "SERVER_PROTOCOL", "HTTP/1.1");
            encode_nv_pair(&mut params_buf, "SERVER_NAME", &server_name);
            encode_nv_pair(&mut params_buf, "SERVER_ADDR", "127.0.0.1");
            encode_nv_pair(&mut params_buf, "SERVER_PORT", &server_port);
            encode_nv_pair(
                &mut params_buf,
                "REQUEST_SCHEME",
                if req.is_https { "https" } else { "http" },
            );
            if req.is_https {
                encode_nv_pair(&mut params_buf, "HTTPS", "on");
            }
            encode_nv_pair(&mut params_buf, "REMOTE_ADDR", &remote_ip);
            encode_nv_pair(&mut params_buf, "REMOTE_PORT", &remote_port);
            encode_nv_pair(&mut params_buf, "REDIRECT_STATUS", "200");
            encode_nv_pair(&mut params_buf, "REQUEST_METHOD", &req.method);
            encode_nv_pair(&mut params_buf, "SCRIPT_FILENAME", &script_fn);
            encode_nv_pair(&mut params_buf, "SCRIPT_NAME", &req.script_name);
            encode_nv_pair(&mut params_buf, "PHP_SELF", &req.script_name);
            encode_nv_pair(&mut params_buf, "DOCUMENT_ROOT", &doc_root);
            encode_nv_pair(&mut params_buf, "REQUEST_URI", &req.request_uri);
            encode_nv_pair(&mut params_buf, "QUERY_STRING", &req.query_string);
            encode_nv_pair(&mut params_buf, "CONTENT_LENGTH", &content_len);
            encode_nv_pair(
                &mut params_buf,
                "CONTENT_TYPE",
                req.content_type.as_deref().unwrap_or(""),
            );

            for (k, v) in &req.headers {
                // Prevent httpoxy vulnerability (CVE-2016-5385)
                if k.eq_ignore_ascii_case("proxy") {
                    continue;
                }
                let env_key = format!(
                    "HTTP_{}",
                    k.chars()
                        .map(|c| if c == '-' { '_' } else { c.to_ascii_uppercase() })
                        .collect::<String>()
                );
                encode_nv_pair(&mut params_buf, &env_key, v);
            }

            for chunk in params_buf.chunks(65535) {
                write_record(&mut wire, FCGI_PARAMS, req_id, chunk);
            }
            write_record(&mut wire, FCGI_PARAMS, req_id, &[]);

            // 3. FCGI_STDIN
            for chunk in req.body.chunks(65535) {
                write_record(&mut wire, FCGI_STDIN, req_id, chunk);
            }
            write_record(&mut wire, FCGI_STDIN, req_id, &[]);

            stream.write_all(&wire).await?;
            stream.flush().await?;

            // 4. Read FCGI_STDOUT / FCGI_STDERR until FCGI_END_REQUEST
            let mut stdout_raw = Vec::new();
            let mut stderr_raw = Vec::new();
            let mut hdr = [0u8; 8];

            loop {
                match stream.read_exact(&mut hdr).await {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(e) => return Err(EngineError::Io(e)),
                }

                let rec_type = hdr[1];
                let content_length = u16::from_be_bytes([hdr[4], hdr[5]]) as usize;
                let padding_length = hdr[6] as usize;

                let mut content = vec![0u8; content_length];
                if content_length > 0 {
                    stream.read_exact(&mut content).await?;
                }
                if padding_length > 0 {
                    let mut pad = vec![0u8; padding_length];
                    stream.read_exact(&mut pad).await?;
                }

                match rec_type {
                    FCGI_STDOUT => {
                        if stdout_raw.len().saturating_add(content.len()) > MAX_FCGI_STDOUT_BYTES {
                            return Err(EngineError::Runtime(
                                "Output PHP melebihi batas 64 MB.".into(),
                            ));
                        }
                        stdout_raw.extend_from_slice(&content);
                    }
                    FCGI_STDERR => {
                        if stderr_raw.len() < MAX_FCGI_STDERR_BYTES {
                            let avail = MAX_FCGI_STDERR_BYTES - stderr_raw.len();
                            stderr_raw.extend_from_slice(&content[..content.len().min(avail)]);
                        }
                    }
                    FCGI_END_REQUEST => break,
                    _ => {}
                }
            }

            let (status, headers, body) = parse_cgi_output(&stdout_raw);
            let stderr = String::from_utf8_lossy(&stderr_raw).into_owned();

            Ok(FastCgiResponse {
                status,
                headers,
                body,
                stderr,
            })
        })
        .await
        .map_err(|_| {
            EngineError::Runtime("Eksekusi script PHP melebihi batas waktu (timeout 130s)".into())
        })?
    }
}

fn write_record(out: &mut BytesMut, rec_type: u8, req_id: u16, content: &[u8]) {
    let len = content.len() as u16;
    let pad = (8 - (len % 8)) % 8;
    out.extend_from_slice(&[
        FCGI_VERSION_1,
        rec_type,
        (req_id >> 8) as u8,
        (req_id & 0xFF) as u8,
        (len >> 8) as u8,
        (len & 0xFF) as u8,
        pad as u8,
        0,
    ]);
    out.extend_from_slice(content);
    for _ in 0..pad {
        out.extend_from_slice(&[0]);
    }
}

fn encode_nv_pair(out: &mut Vec<u8>, name: &str, value: &str) {
    encode_fcgi_len(out, name.len());
    encode_fcgi_len(out, value.len());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(value.as_bytes());
}

fn encode_fcgi_len(out: &mut Vec<u8>, len: usize) {
    if len < 128 {
        out.push(len as u8);
    } else {
        let encoded = (len as u32) | 0x8000_0000;
        out.extend_from_slice(&encoded.to_be_bytes());
    }
}

fn parse_cgi_output(raw: &[u8]) -> (u16, Vec<(String, String)>, Bytes) {
    let (hdr_slice, body_slice) = if let Some(pos) = find_subslice(raw, b"\r\n\r\n") {
        (&raw[..pos], &raw[pos + 4..])
    } else if let Some(pos) = find_subslice(raw, b"\n\n") {
        (&raw[..pos], &raw[pos + 2..])
    } else {
        return (200, Vec::new(), Bytes::copy_from_slice(raw));
    };

    let mut status: u16 = 200;
    let mut headers = Vec::new();
    let hdr_text = String::from_utf8_lossy(hdr_slice);
    for line in hdr_text.lines() {
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        let key = name.trim();
        let value = val.trim();
        if key.eq_ignore_ascii_case("status") {
            if let Some(code_str) = value.split_whitespace().next() {
                if let Ok(code) = code_str.parse::<u16>() {
                    status = code;
                }
            }
        } else {
            headers.push((key.to_string(), value.to_string()));
        }
    }

    (status, headers, Bytes::copy_from_slice(body_slice))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn blocks_path_traversal_and_resolves_php_and_static_targets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("tugas1")).unwrap();
        std::fs::write(dir.path().join("tugas1/index.php"), "<?php echo 1;").unwrap();
        std::fs::write(dir.path().join("style.css"), "body{}").unwrap();

        assert_eq!(
            resolve_www_target(dir.path(), "/../../Windows/win.ini"),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_www_target(dir.path(), "/%2e%2e/secret"),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_www_target(dir.path(), "/C:/Windows/win.ini"),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_www_target(dir.path(), "/tugas1/index.php::$DATA"),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_www_target(dir.path(), "/tugas1/index.php."),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_www_target(dir.path(), "/tugas1/index.php%20"),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_www_target(dir.path(), "/CON.php"),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_www_target(dir.path(), "/tugas1"),
            WwwTarget::Redirect("/tugas1/".into())
        );
        assert!(matches!(
            resolve_www_target(dir.path(), "/style.css"),
            WwwTarget::StaticFile(ref p) if !p.to_string_lossy().starts_with(r"\\?\")
        ));
        assert!(matches!(
            resolve_www_target(dir.path(), "/tugas1/"),
            WwwTarget::PhpScript { ref script_name, ref script_filename }
                if script_name == "/tugas1/index.php"
                && !script_filename.to_string_lossy().starts_with(r"\\?\")
        ));

        // Laravel front-controller fallback routes missing clean paths to /index.php
        std::fs::write(dir.path().join("index.php"), "<?php echo 'laravel';").unwrap();
        assert!(matches!(
            resolve_docroot_target(dir.path(), "/api/mahasiswa/12", true),
            WwwTarget::PhpScript { ref script_name, .. } if script_name == "/index.php"
        ));
        // Sensitive dotfiles (.env, .git) must be blocked
        std::fs::write(dir.path().join(".env"), "APP_KEY=secret").unwrap();
        assert_eq!(
            resolve_docroot_target(dir.path(), "/.env", false),
            WwwTarget::Forbidden
        );
        assert_eq!(
            resolve_docroot_target(dir.path(), "/.git/config", true),
            WwwTarget::Forbidden
        );
        // Traversal MUST still be blocked even with front_controller_fallback=true
        assert_eq!(
            resolve_docroot_target(dir.path(), "/../../Windows/win.ini", true),
            WwwTarget::Forbidden
        );
    }

    #[tokio::test]
    async fn exchanges_fastcgi_records_and_parses_cgi_status_and_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let (wire_tx, wire_rx) = tokio::sync::oneshot::channel::<Vec<u8>>();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let _ = wire_tx.send(buf[..n].to_vec());

            let cgi_out =
                b"Status: 201 Created\r\nContent-Type: application/json\r\n\r\n{\"ok\":true}";
            let mut frame = Vec::new();
            frame.extend_from_slice(&[
                1,
                6,
                0,
                1,
                ((cgi_out.len() >> 8) & 0xFF) as u8,
                (cgi_out.len() & 0xFF) as u8,
                0,
                0,
            ]);
            frame.extend_from_slice(cgi_out);
            frame.extend_from_slice(&[1, 6, 0, 1, 0, 0, 0, 0]);
            frame.extend_from_slice(&[1, 3, 0, 1, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            sock.write_all(&frame).await.unwrap();
        });

        let req = FastCgiRequest {
            method: "GET".into(),
            script_filename: PathBuf::from("D:/www/index.php"),
            script_name: "/index.php".into(),
            request_uri: "/index.php".into(),
            query_string: String::new(),
            document_root: PathBuf::from("D:/www"),
            server_port: 443,
            is_https: true,
            remote_addr: Some("127.0.0.1:51234".parse().unwrap()),
            content_type: None,
            headers: vec![
                ("Host".into(), "localhost:8080".into()),
                ("Proxy".into(), "http://attacker.invalid:9999".into()),
            ],
            body: Bytes::new(),
        };

        let res = FastCgiClient::execute(addr, req).await.unwrap();
        assert_eq!(res.status, 201);
        assert_eq!(res.body.as_ref(), br#"{"ok":true}"#);

        let sent = wire_rx.await.unwrap();
        let sent_lossy = String::from_utf8_lossy(&sent);
        assert!(sent_lossy.contains("REMOTE_ADDR127.0.0.1"));
        assert!(sent_lossy.contains("SERVER_NAMElocalhost"));
        assert!(sent_lossy.contains("SERVER_PORT443"));
        assert!(sent_lossy.contains("HTTPSon"));
        assert!(sent_lossy.contains("REQUEST_SCHEMEhttps"));
        assert!(sent_lossy.contains("PHP_SELF/index.php"));
        assert!(!sent_lossy.contains("HTTP_PROXY"));
    }
}
