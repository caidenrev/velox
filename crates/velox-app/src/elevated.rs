use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use velox_engine::error::EngineError;
use velox_engine::net_trust::{CertManager, HostsFileEditor};
use velox_engine::projects::ProjectStore;

/// Runs inside the elevated helper process (`velox.exe --elevated-net-setup`)
/// to sync Velox's fenced `# BEGIN VELOX` block in Windows `hosts` and trust
/// `velox-root-ca.pem` into the Windows Trusted Root Certification Authorities store.
pub fn run_elevated_net_setup(config_dir: &Path, certs_dir: &Path) -> Result<(), EngineError> {
    let projects = ProjectStore::load_or_recover(config_dir)?;
    let domains: Vec<String> = projects.into_iter().map(|p| p.domain).collect();

    let hosts_path = HostsFileEditor::windows_hosts_path();
    let existing = match fs::read(&hosts_path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(EngineError::Runtime(format!(
                "Gagal membaca file hosts Windows (dibatalkan demi keamanan): {e}"
            )));
        }
    };

    // Backup existing hosts before modifying
    if hosts_path.is_file() {
        let bak_path = config_dir.join("hosts.velox.bak");
        let _ = fs::write(&bak_path, existing.as_bytes());
    }

    let updated = HostsFileEditor::apply_velox_block(&existing, &domains);
    fs::write(&hosts_path, updated.as_bytes())?;

    let ca_path = CertManager::root_ca_cert_path(certs_dir);
    if ca_path.is_file() {
        let status = Command::new("certutil.exe")
            .args(["-addstore", "-f", "Root"])
            .arg(&ca_path)
            .status()?;
        if !status.success() {
            return Err(EngineError::Runtime(format!(
                "certutil gagal memasang Root CA ({status})"
            )));
        }
    }

    Ok(())
}
