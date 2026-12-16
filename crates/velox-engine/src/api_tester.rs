use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::header::{HeaderName, HeaderValue, CONTENT_TYPE};
use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::route_scanner::HttpMethod;

pub const MAX_API_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_API_HISTORY_ITEMS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValueRow {
    pub key: String,
    pub value: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ApiAuth {
    #[default]
    None,
    Bearer {
        token: String,
    },
    Basic {
        username: String,
        password: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiRequestSpec {
    pub id: String,
    pub name: String,
    pub method: HttpMethod,
    pub url: String,
    pub query_params: Vec<KeyValueRow>,
    pub headers: Vec<KeyValueRow>,
    pub auth: ApiAuth,
    pub body_json: String,
}

impl ApiRequestSpec {
    pub fn simple_get(url: &str) -> Self {
        Self {
            id: format!("req-{}", now_ms()),
            name: url.to_string(),
            method: HttpMethod::Get,
            url: url.to_string(),
            query_params: Vec::new(),
            headers: vec![KeyValueRow {
                key: "Accept".into(),
                value: "application/json".into(),
                enabled: true,
            }],
            auth: ApiAuth::None,
            body_json: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiResponseSnapshot {
    pub status_code: u16,
    pub status_text: String,
    pub elapsed_ms: u64,
    pub size_bytes: usize,
    pub headers: Vec<(String, String)>,
    pub body_pretty: String,
    pub is_json: bool,
    pub is_binary: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCollection {
    pub name: String,
    pub requests: Vec<ApiRequestSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp_ms: u64,
    pub request: ApiRequestSpec,
    pub status_code: u16,
    pub elapsed_ms: u64,
}

pub struct ApiRunner {
    client: reqwest::Client,
}

impl ApiRunner {
    pub fn new(root_ca_pem_path: Option<&Path>) -> Result<Self, EngineError> {
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(30));

        if let Some(ca_path) = root_ca_pem_path {
            if let Ok(pem_bytes) = fs::read(ca_path) {
                if let Ok(cert) = reqwest::Certificate::from_pem(&pem_bytes) {
                    builder = builder.add_root_certificate(cert);
                }
            }
        }

        let client = builder
            .build()
            .map_err(|e| EngineError::Runtime(format!("Gagal menginisialisasi HTTP client: {e}")))?;
        Ok(Self { client })
    }

    pub fn normalize_url(raw: &str) -> Result<reqwest::Url, EngineError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(EngineError::Runtime("URL tidak boleh kosong.".into()));
        }
        let with_scheme = if trimmed.contains("://") {
            trimmed.to_string()
        } else {
            let host_part = trimmed
                .split('/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if host_part.starts_with("localhost")
                || host_part.starts_with("127.0.0.1")
                || host_part.starts_with("[::1]")
            {
                format!("http://{trimmed}")
            } else {
                format!("https://{trimmed}")
            }
        };

        reqwest::Url::parse(&with_scheme)
            .map_err(|e| EngineError::Runtime(format!("Format URL tidak valid ({trimmed}): {e}")))
    }

    pub async fn execute(&self, spec: &ApiRequestSpec) -> Result<ApiResponseSnapshot, EngineError> {
        let mut url = Self::normalize_url(&spec.url)?;
        {
            let mut pairs = url.query_pairs_mut();
            for row in &spec.query_params {
                if row.enabled && !row.key.trim().is_empty() {
                    pairs.append_pair(row.key.trim(), &row.value);
                }
            }
        }

        let method = reqwest::Method::from_bytes(spec.method.as_str().as_bytes())
            .map_err(|e| EngineError::Runtime(format!("HTTP method tidak valid: {e}")))?;

        let mut req_builder = self.client.request(method, url);
        let mut has_content_type = false;

        for row in &spec.headers {
            if !row.enabled || row.key.trim().is_empty() {
                continue;
            }
            if row.key.trim().eq_ignore_ascii_case("content-type") {
                has_content_type = true;
            }
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(row.key.trim().as_bytes()),
                HeaderValue::from_str(row.value.trim()),
            ) {
                req_builder = req_builder.header(name, val);
            }
        }

        match &spec.auth {
            ApiAuth::None => {}
            ApiAuth::Bearer { token } if !token.trim().is_empty() => {
                req_builder = req_builder.bearer_auth(token.trim());
            }
            ApiAuth::Basic { username, password } if !username.is_empty() => {
                req_builder = req_builder.basic_auth(username, Some(password));
            }
            _ => {}
        }

        if !spec.body_json.trim().is_empty()
            && !matches!(spec.method, HttpMethod::Get | HttpMethod::Head)
        {
            if !has_content_type {
                req_builder = req_builder.header(CONTENT_TYPE, "application/json");
            }
            req_builder = req_builder.body(spec.body_json.clone());
        }

        let started = Instant::now();
        let mut resp = req_builder
            .send()
            .await
            .map_err(|e| EngineError::Runtime(format!("Request gagal: {e}")))?;

        let status = resp.status();
        let status_code = status.as_u16();
        let status_text = status
            .canonical_reason()
            .unwrap_or("Unknown")
            .to_string();

        let headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();

        let mut raw_bytes = Vec::new();
        let mut truncated = false;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| EngineError::Runtime(format!("Gagal membaca body response: {e}")))?
        {
            if raw_bytes.len().saturating_add(chunk.len()) > MAX_API_PREVIEW_BYTES {
                let remaining = MAX_API_PREVIEW_BYTES.saturating_sub(raw_bytes.len());
                raw_bytes.extend_from_slice(&chunk[..remaining]);
                truncated = true;
                break;
            }
            raw_bytes.extend_from_slice(&chunk);
        }

        let elapsed_ms = started.elapsed().as_millis() as u64;
        let size_bytes = raw_bytes.len();

        let (body_pretty, is_json, is_binary) = match std::str::from_utf8(&raw_bytes) {
            Ok(text) if !text.contains('\0') => {
                if !truncated {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(text) {
                        if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                            (pretty, true, false)
                        } else {
                            (text.to_string(), false, false)
                        }
                    } else {
                        (text.to_string(), false, false)
                    }
                } else {
                    (
                        format!("{text}\n\n... [Response dipotong pada batas preview 2 MB]"),
                        false,
                        false,
                    )
                }
            }
            _ => (
                format!("[Binary payload: {size_bytes} bytes]"),
                false,
                true,
            ),
        };

        Ok(ApiResponseSnapshot {
            status_code,
            status_text,
            elapsed_ms,
            size_bytes,
            headers,
            body_pretty,
            is_json,
            is_binary,
            truncated,
        })
    }
}

pub struct CollectionStore;

impl CollectionStore {
    const COLLECTIONS_FILE: &'static str = "collections.json";
    const HISTORY_FILE: &'static str = "history.json";

    pub fn load_all(collections_dir: &Path) -> Result<Vec<SavedCollection>, EngineError> {
        let path = collections_dir.join(Self::COLLECTIONS_FILE);
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(EngineError::Io(e)),
        }
    }

    pub fn save_request(
        collections_dir: &Path,
        collection_name: &str,
        mut req: ApiRequestSpec,
    ) -> Result<Vec<SavedCollection>, EngineError> {
        let col_name = if collection_name.trim().is_empty() {
            "Default".to_string()
        } else {
            collection_name.trim().to_string()
        };
        if req.id.trim().is_empty() {
            req.id = format!("req-{}", now_ms());
        }
        if req.name.trim().is_empty() {
            req.name = format!("{} {}", req.method.as_str(), req.url);
        }

        let mut cols = Self::load_all(collections_dir)?;
        if let Some(col) = cols.iter_mut().find(|c| c.name == col_name) {
            if let Some(existing) = col.requests.iter_mut().find(|r| r.id == req.id) {
                *existing = req;
            } else {
                col.requests.push(req);
            }
        } else {
            cols.push(SavedCollection {
                name: col_name,
                requests: vec![req],
            });
        }

        save_json_atomic(&collections_dir.join(Self::COLLECTIONS_FILE), &cols)?;
        Ok(cols)
    }

    pub fn delete_request(
        collections_dir: &Path,
        collection_name: &str,
        request_id: &str,
    ) -> Result<Vec<SavedCollection>, EngineError> {
        let mut cols = Self::load_all(collections_dir)?;
        for col in cols.iter_mut() {
            if col.name == collection_name {
                col.requests.retain(|r| r.id != request_id);
            }
        }
        cols.retain(|c| !c.requests.is_empty());
        save_json_atomic(&collections_dir.join(Self::COLLECTIONS_FILE), &cols)?;
        Ok(cols)
    }

    pub fn load_history(collections_dir: &Path) -> Result<Vec<HistoryEntry>, EngineError> {
        let path = collections_dir.join(Self::HISTORY_FILE);
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(EngineError::Io(e)),
        }
    }

    pub fn record_history(
        collections_dir: &Path,
        req: ApiRequestSpec,
        status_code: u16,
        elapsed_ms: u64,
    ) -> Result<Vec<HistoryEntry>, EngineError> {
        let mut hist = Self::load_history(collections_dir)?;
        let ts = now_ms();
        hist.insert(
            0,
            HistoryEntry {
                id: format!("hist-{ts}"),
                timestamp_ms: ts,
                request: req,
                status_code,
                elapsed_ms,
            },
        );
        if hist.len() > MAX_API_HISTORY_ITEMS {
            hist.truncate(MAX_API_HISTORY_ITEMS);
        }
        save_json_atomic(&collections_dir.join(Self::HISTORY_FILE), &hist)?;
        Ok(hist)
    }
}

fn save_json_atomic<T: Serialize>(dest: &Path, value: &T) -> Result<(), EngineError> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("json.tmp");
    let payload = serde_json::to_vec_pretty(value)?;
    {
        let mut f = File::create(&tmp)?;
        f.write_all(&payload)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, dest)?;
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn normalizes_scheme_for_dot_test_and_localhost_urls() {
        assert_eq!(
            ApiRunner::normalize_url("kampus.test/api/users")
                .unwrap()
                .as_str(),
            "https://kampus.test/api/users"
        );
        assert_eq!(
            ApiRunner::normalize_url("localhost:3000/api/ping")
                .unwrap()
                .as_str(),
            "http://localhost:3000/api/ping"
        );
    }

    #[tokio::test]
    async fn truncates_oversized_payloads_at_2mb_and_pretty_prints_json() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            let huge = "x".repeat(3 * 1024 * 1024);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                huge.len(),
                huge
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });

        let runner = ApiRunner::new(None).unwrap();
        let spec = ApiRequestSpec::simple_get(&format!("http://{addr}/huge"));
        let snap = runner.execute(&spec).await.unwrap();
        assert_eq!(snap.status_code, 200);
        assert!(snap.truncated);
        assert!(snap.body_pretty.len() <= MAX_API_PREVIEW_BYTES + 128);
    }

    #[test]
    fn caps_api_history_ring_at_50_entries_and_persists_collections() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..55 {
            let req = ApiRequestSpec::simple_get(&format!("https://kampus.test/api/item/{i}"));
            CollectionStore::record_history(dir.path(), req, 200, 12).unwrap();
        }
        let hist = CollectionStore::load_history(dir.path()).unwrap();
        assert_eq!(hist.len(), MAX_API_HISTORY_ITEMS);
        assert!(hist[0].request.url.ends_with("/54"));

        let saved = CollectionStore::save_request(
            dir.path(),
            "Kuliah",
            ApiRequestSpec::simple_get("https://kampus.test/api/mahasiswa"),
        )
        .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].requests.len(), 1);
    }
}
