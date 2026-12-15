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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WwwTarget {
    StaticFile(PathBuf),
    PhpScript {
        script_filename: PathBuf,
        script_name: String,
    },
    DirectoryListing(PathBuf, String),
    NotFound,
    Forbidden,
}

pub fn resolve_www_target(www_root: &Path, uri_path: &str) -> WwwTarget {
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
        if seg == ".." {
            return WwwTarget::Forbidden;
        }
        clean_segments.push(seg);
    }

    let mut fs_path = www_root.to_path_buf();
    for seg in &clean_segments {
        fs_path.push(seg);
    }

    let clean_uri = if clean_segments.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", clean_segments.join("/"))
    };

    if fs_path.is_dir() {
        let idx_php = fs_path.join("index.php");
        if idx_php.is_file() {
            let script_name = if clean_uri == "/" {
                "/index.php".to_string()
            } else {
                format!("{clean_uri}/index.php")
            };
            return WwwTarget::PhpScript {
                script_filename: idx_php,
                script_name,
            };
        }
        let idx_html = fs_path.join("index.html");
        if idx_html.is_file() {
            return WwwTarget::StaticFile(idx_html);
        }
        return WwwTarget::DirectoryListing(fs_path, clean_uri);
    }

    if fs_path.is_file() {
        let is_php = fs_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("php"));
        if is_php {
            return WwwTarget::PhpScript {
                script_filename: fs_path,
                script_name: clean_uri,
            };
        }
        return WwwTarget::StaticFile(fs_path);
    }

    WwwTarget::NotFound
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
            .map_err(|_| EngineError::Runtime("PHP FastCGI connection timed out".into()))??;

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

        let mut params_buf = Vec::with_capacity(512);
        encode_nv_pair(&mut params_buf, "GATEWAY_INTERFACE", "CGI/1.1");
        encode_nv_pair(&mut params_buf, "SERVER_SOFTWARE", "Velox/0.1");
        encode_nv_pair(&mut params_buf, "SERVER_PROTOCOL", "HTTP/1.1");
        encode_nv_pair(&mut params_buf, "REDIRECT_STATUS", "200");
        encode_nv_pair(&mut params_buf, "REQUEST_METHOD", &req.method);
        encode_nv_pair(&mut params_buf, "SCRIPT_FILENAME", &script_fn);
        encode_nv_pair(&mut params_buf, "SCRIPT_NAME", &req.script_name);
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
                FCGI_STDOUT => stdout_raw.extend_from_slice(&content),
                FCGI_STDERR => stderr_raw.extend_from_slice(&content),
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
        assert!(matches!(
            resolve_www_target(dir.path(), "/style.css"),
            WwwTarget::StaticFile(_)
        ));
        assert!(matches!(
            resolve_www_target(dir.path(), "/tugas1/"),
            WwwTarget::PhpScript { ref script_name, .. } if script_name == "/tugas1/index.php"
        ));
    }

    #[tokio::test]
    async fn exchanges_fastcgi_records_and_parses_cgi_status_and_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await.unwrap();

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
            content_type: None,
            headers: Vec::new(),
            body: Bytes::new(),
        };

        let res = FastCgiClient::execute(addr, req).await.unwrap();
        assert_eq!(res.status, 201);
        assert_eq!(res.body.as_ref(), br#"{"ok":true}"#);
    }
}
