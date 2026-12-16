use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use rcgen::{BasicConstraints, Certificate, CertificateParams, DnType, IsCa, KeyPair};
use rustls::crypto::ring::sign::any_supported_type;
use rustls::pki_types::PrivateKeyDer;
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;

use crate::error::EngineError;

const BEGIN_VELOX_MARKER: &str = "# BEGIN VELOX";
const END_VELOX_MARKER: &str = "# END VELOX";
const MAX_CERT_CACHE_ENTRIES: usize = 128;

pub struct HostsFileEditor;

impl HostsFileEditor {
    /// Updates only lines between `# BEGIN VELOX` and `# END VELOX`, preserving
    /// all user/Docker/WSL entries and original CRLF/LF line endings intact.
    pub fn apply_velox_block(existing_hosts: &str, domains: &[String]) -> String {
        let eol = if existing_hosts.contains("\r\n") || existing_hosts.is_empty() {
            "\r\n"
        } else {
            "\n"
        };

        let mut kept_lines: Vec<&str> = Vec::new();
        let mut inside_velox = false;
        for line in existing_hosts.lines() {
            let trimmed = line.trim();
            if trimmed == BEGIN_VELOX_MARKER {
                inside_velox = true;
                continue;
            }
            if trimmed == END_VELOX_MARKER {
                inside_velox = false;
                continue;
            }
            if !inside_velox {
                kept_lines.push(line);
            }
        }

        while kept_lines.last().is_some_and(|l| l.trim().is_empty()) {
            kept_lines.pop();
        }

        let mut out = kept_lines.join(eol);
        if !out.is_empty() {
            out.push_str(eol);
        }

        let mut clean_domains: Vec<String> = domains
            .iter()
            .filter_map(|d| validate_local_domain(d))
            .collect();
        clean_domains.sort();
        clean_domains.dedup();

        if !clean_domains.is_empty() {
            out.push_str(BEGIN_VELOX_MARKER);
            out.push_str(eol);
            for d in clean_domains {
                out.push_str(&format!("127.0.0.1 {d}{eol}"));
            }
            out.push_str(END_VELOX_MARKER);
            out.push_str(eol);
        }

        out
    }

    /// Parses active (non-comment) `hosts` entries and returns true if every domain
    /// is explicitly mapped to `127.0.0.1` as an exact hostname token.
    pub fn contains_all_domains(hosts_text: &str, domains: &[String]) -> bool {
        if domains.is_empty() {
            return true;
        }
        let mut mapped = std::collections::HashSet::new();
        for raw_line in hosts_text.lines() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let Some(ip) = parts.next() else {
                continue;
            };
            if ip == "127.0.0.1" {
                for host in parts {
                    mapped.insert(host.to_ascii_lowercase());
                }
            }
        }
        domains
            .iter()
            .all(|d| mapped.contains(&d.trim().to_ascii_lowercase()))
    }

    pub fn windows_hosts_path() -> PathBuf {
        PathBuf::from(r"C:\Windows\System32\drivers\etc\hosts")
    }

    pub fn launch_elevated_net_setup(config_dir: &Path, certs_dir: &Path) -> Result<(), EngineError> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

        let exe_path = std::env::current_exe()?;
        let args_str = format!(
            "--elevated-net-setup --config-dir \"{}\" --certs-dir \"{}\"",
            config_dir.display(),
            certs_dir.display()
        );
        let verb: Vec<u16> = std::ffi::OsStr::new("runas")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let file: Vec<u16> = exe_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let params: Vec<u16> = std::ffi::OsStr::new(&args_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                SW_HIDE,
            )
        };
        if (rc as isize) <= 32 {
            return Err(EngineError::Runtime(
                "Permintaan izin Administrator (UAC) dibatalkan atau gagal dijalankan.".into(),
            ));
        }
        Ok(())
    }
}

pub struct CertManager {
    certs_dir: PathBuf,
    ca_cert_pem: String,
    ca_key_pem: String,
    cache: RwLock<HashMap<String, Arc<CertifiedKey>>>,
}

impl std::fmt::Debug for CertManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CertManager")
            .field("certs_dir", &self.certs_dir)
            .finish()
    }
}

impl CertManager {
    pub fn root_ca_cert_path(certs_dir: &Path) -> PathBuf {
        certs_dir.join("velox-root-ca.pem")
    }

    pub fn load_or_init(certs_dir: &Path) -> Result<Arc<Self>, EngineError> {
        fs::create_dir_all(certs_dir.join("sites"))?;
        let ca_cert_path = Self::root_ca_cert_path(certs_dir);
        let ca_key_path = certs_dir.join("velox-root-ca.key");

        let (ca_cert_pem, ca_key_pem) = if ca_cert_path.is_file() && ca_key_path.is_file() {
            (
                fs::read_to_string(&ca_cert_path)?,
                fs::read_to_string(&ca_key_path)?,
            )
        } else {
            let params = build_velox_ca_params();
            let key_pair = KeyPair::generate()
                .map_err(|e| EngineError::Runtime(format!("Gagal membuat kunci CA: {e}")))?;
            let cert = params
                .self_signed(&key_pair)
                .map_err(|e| EngineError::Runtime(format!("Gagal membuat sertifikat CA: {e}")))?;

            let cert_pem = cert.pem();
            let key_pem = key_pair.serialize_pem();
            fs::write(&ca_cert_path, cert_pem.as_bytes())?;
            fs::write(&ca_key_path, key_pem.as_bytes())?;
            (cert_pem, key_pem)
        };

        Ok(Arc::new(Self {
            certs_dir: certs_dir.to_path_buf(),
            ca_cert_pem,
            ca_key_pem,
            cache: RwLock::new(HashMap::new()),
        }))
    }

    pub fn root_ca_path(&self) -> PathBuf {
        Self::root_ca_cert_path(&self.certs_dir)
    }

    /// Mints or loads a cached leaf certificate strictly for `localhost` or valid `*.test` domains.
    pub fn resolve_or_mint_domain(&self, raw_domain: &str) -> Result<Arc<CertifiedKey>, EngineError> {
        let domain = validate_local_domain(raw_domain).ok_or_else(|| {
            EngineError::Runtime(format!(
                "Domain TLS ditolak (hanya localhost atau *.test yang diizinkan): {raw_domain}"
            ))
        })?;

        if let Ok(guard) = self.cache.read() {
            if let Some(existing) = guard.get(&domain) {
                return Ok(existing.clone());
            }
        }

        let site_cert_path = self.certs_dir.join("sites").join(format!("{domain}.crt"));
        let site_key_path = self.certs_dir.join("sites").join(format!("{domain}.key"));

        let (leaf_cert_pem, leaf_key_pem) = if site_cert_path.is_file() && site_key_path.is_file() {
            (
                fs::read_to_string(&site_cert_path)?,
                fs::read_to_string(&site_key_path)?,
            )
        } else {
            let (ca_cert, ca_key) = self.reconstruct_ca()?;
            let mut leaf_params = CertificateParams::new(vec![domain.clone()])
                .map_err(|e| EngineError::Runtime(format!("Domain TLS tidak valid: {e}")))?;
            leaf_params
                .distinguished_name
                .push(DnType::CommonName, domain.clone());
            let now = rcgen::date_time_ymd(2025, 1, 1);
            let exp = rcgen::date_time_ymd(2027, 12, 31);
            leaf_params.not_before = now;
            leaf_params.not_after = exp;

            let leaf_key = KeyPair::generate()
                .map_err(|e| EngineError::Runtime(format!("Gagal membuat kunci situs: {e}")))?;
            let leaf_cert = leaf_params
                .signed_by(&leaf_key, &ca_cert, &ca_key)
                .map_err(|e| EngineError::Runtime(format!("Gagal menandatangani cert: {e}")))?;

            let cert_pem = leaf_cert.pem();
            let key_pem = leaf_key.serialize_pem();
            let _ = fs::write(&site_cert_path, cert_pem.as_bytes());
            let _ = fs::write(&site_key_path, key_pem.as_bytes());
            (cert_pem, key_pem)
        };

        let certified = build_certified_key(&leaf_cert_pem, &self.ca_cert_pem, &leaf_key_pem)?;
        let arc_key = Arc::new(certified);
        if let Ok(mut guard) = self.cache.write() {
            if guard.len() >= MAX_CERT_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(domain, arc_key.clone());
        }
        Ok(arc_key)
    }

    pub fn rustls_server_config(self: &Arc<Self>) -> Result<Arc<rustls::ServerConfig>, EngineError> {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| EngineError::Runtime(format!("TLS protocol config error: {e}")))?
            .with_no_client_auth()
            .with_cert_resolver(self.clone());
        Ok(Arc::new(cfg))
    }

    fn reconstruct_ca(&self) -> Result<(Certificate, KeyPair), EngineError> {
        let ca_key = KeyPair::from_pem(&self.ca_key_pem)
            .map_err(|e| EngineError::Runtime(format!("Gagal memuat kunci CA: {e}")))?;
        let ca_cert = build_velox_ca_params()
            .self_signed(&ca_key)
            .map_err(|e| EngineError::Runtime(format!("Gagal merekonstruksi CA: {e}")))?;
        Ok((ca_cert, ca_key))
    }
}

impl ResolvesServerCert for CertManager {
    fn resolve(&self, client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let host = client_hello.server_name().unwrap_or("localhost");
        self.resolve_or_mint_domain(host).ok()
    }
}

fn build_velox_ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.not_before = rcgen::date_time_ymd(2025, 1, 1);
    params.not_after = rcgen::date_time_ymd(2035, 12, 31);
    params
        .distinguished_name
        .push(DnType::CommonName, "Velox Local Development Root CA");
    params
        .distinguished_name
        .push(DnType::OrganizationName, "Velox Local Dev");
    params
}

/// Validates that a hostname is strictly `localhost` or a well-formed `*.test` local domain
/// (no public domains, no traversal/whitespace, no Windows reserved device names).
pub fn validate_local_domain(raw: &str) -> Option<String> {
    let domain = raw.trim().to_ascii_lowercase();
    if domain.is_empty() || domain.len() > 253 {
        return None;
    }
    if domain == "localhost" {
        return Some(domain);
    }
    if !domain.ends_with(".test") || domain == ".test" {
        return None;
    }
    for label in domain.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return None;
        }
    }
    let first_label = domain.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(
        first_label.as_str(),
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
    ) {
        return None;
    }
    Some(domain)
}

fn build_certified_key(
    leaf_cert_pem: &str,
    ca_cert_pem: &str,
    leaf_key_pem: &str,
) -> Result<CertifiedKey, EngineError> {
    let mut chain_reader = Cursor::new(format!("{leaf_cert_pem}\n{ca_cert_pem}"));
    let certs: Vec<_> = rustls_pemfile::certs(&mut chain_reader)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| EngineError::Runtime(format!("Invalid cert PEM: {e}")))?;

    let mut key_reader = Cursor::new(leaf_key_pem.as_bytes());
    let key_der: PrivateKeyDer<'static> = rustls_pemfile::private_key(&mut key_reader)
        .map_err(|e| EngineError::Runtime(format!("Invalid key PEM: {e}")))?
        .ok_or_else(|| EngineError::Runtime("Private key tidak ditemukan di PEM".into()))?;

    let signing_key = any_supported_type(&key_der)
        .map_err(|e| EngineError::Runtime(format!("Unsupported TLS signing key: {e}")))?;

    Ok(CertifiedKey::new(certs, signing_key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_only_fenced_velox_hosts_block_preserving_outside_entries() {
        let original = "127.0.0.1 localhost\r\n127.0.0.1 host.docker.internal\r\n# BEGIN VELOX\r\n127.0.0.1 old.test\r\n# END VELOX\r\n";
        let updated = HostsFileEditor::apply_velox_block(
            original,
            &[
                "kampus.test".into(),
                "fe.test".into(),
                "evil.com\n127.0.0.1 injected".into(),
            ],
        );
        assert!(updated.contains("127.0.0.1 host.docker.internal\r\n"));
        assert!(!updated.contains("old.test"));
        assert!(!updated.contains("evil.com"));
        assert!(updated.contains("127.0.0.1 fe.test\r\n127.0.0.1 kampus.test\r\n"));

        assert!(HostsFileEditor::contains_all_domains(
            &updated,
            &["kampus.test".into(), "fe.test".into()]
        ));
        assert!(!HostsFileEditor::contains_all_domains(
            "# 127.0.0.1 kampus.test\r\n127.0.0.1 kampus.test.old\r\n",
            &["kampus.test".into()]
        ));
    }

    #[test]
    fn initializes_root_ca_mints_test_domain_cert_and_rejects_public_domains() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = CertManager::load_or_init(tmp.path()).unwrap();
        assert!(tmp.path().join("velox-root-ca.pem").is_file());

        let certified = mgr.resolve_or_mint_domain("kampus.test").unwrap();
        assert_eq!(certified.cert.len(), 2);
        assert!(tmp.path().join("sites").join("kampus.test.crt").is_file());

        assert!(mgr.resolve_or_mint_domain("google.com").is_err());
        assert!(mgr.resolve_or_mint_domain("con.test").is_err());

        let _tls_cfg = mgr.rustls_server_config().unwrap();
    }
}
