use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::EngineError;

pub const INTERNAL_PORT_START: u16 = 4100;
pub const INTERNAL_PORT_END: u16 = 4999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStack {
    Laravel,
    PlainPhp,
    NextJs,
    ReactVite,
    NodeCustom,
}

impl ProjectStack {
    pub fn is_js_runtime(self) -> bool {
        matches!(
            self,
            ProjectStack::NextJs | ProjectStack::ReactVite | ProjectStack::NodeCustom
        )
    }

    pub fn is_php_runtime(self) -> bool {
        matches!(self, ProjectStack::Laravel | ProjectStack::PlainPhp)
    }

    pub fn display_label(self) -> &'static str {
        match self {
            ProjectStack::Laravel => "Laravel",
            ProjectStack::PlainPhp => "PHP",
            ProjectStack::NextJs => "Next.js",
            ProjectStack::ReactVite => "React / Vite",
            ProjectStack::NodeCustom => "Node.js",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProjectRunState {
    #[default]
    Stopped,
    Sleeping,
    Waking,
    Running {
        pid: u32,
        internal_port: u16,
    },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub id: String,
    pub name: String,
    pub domain: String,
    pub root_path: PathBuf,
    pub docroot: PathBuf,
    pub stack: ProjectStack,
    pub internal_port: Option<u16>,
    pub dev_command: Option<String>,
    pub db_name: Option<String>,
    pub auto_sleep: bool,
}

impl ProjectRecord {
    pub fn slugify(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len());
        let mut prev_dash = false;
        for ch in raw.chars() {
            let lower = ch.to_ascii_lowercase();
            if lower.is_ascii_alphanumeric() {
                out.push(lower);
                prev_dash = false;
            } else if !prev_dash && !out.is_empty() {
                out.push('-');
                prev_dash = true;
            }
        }
        while out.ends_with('-') {
            out.pop();
        }
        if out.is_empty() {
            "app".to_string()
        } else {
            out
        }
    }

    pub fn normalize_domain(raw: &str) -> String {
        let trimmed = raw
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/');
        let base = trimmed.strip_suffix(".test").unwrap_or(trimmed);
        format!("{}.test", Self::slugify(base))
    }

    #[cfg(test)]
    pub fn stub_with_port(port: u16) -> Self {
        Self {
            id: format!("proj-{port}"),
            name: format!("proj-{port}"),
            domain: format!("proj-{port}.test"),
            root_path: PathBuf::from("C:\\velox\\www\\stub"),
            docroot: PathBuf::from("C:\\velox\\www\\stub"),
            stack: ProjectStack::NextJs,
            internal_port: Some(port),
            dev_command: Some("npm run dev".into()),
            db_name: None,
            auto_sleep: true,
        }
    }

    #[cfg(test)]
    pub fn sample_laravel(root: &Path, domain: &str, db_name: Option<String>) -> Self {
        Self {
            id: Self::slugify(domain),
            name: Self::slugify(domain),
            domain: Self::normalize_domain(domain),
            root_path: root.to_path_buf(),
            docroot: root.join("public"),
            stack: ProjectStack::Laravel,
            internal_port: None,
            dev_command: None,
            db_name,
            auto_sleep: false,
        }
    }

    #[cfg(test)]
    pub fn sample_nextjs(domain: &str, port: u16) -> Self {
        Self {
            id: Self::slugify(domain),
            name: Self::slugify(domain),
            domain: Self::normalize_domain(domain),
            root_path: PathBuf::from("C:\\velox\\www\\next-app"),
            docroot: PathBuf::from("C:\\velox\\www\\next-app"),
            stack: ProjectStack::NextJs,
            internal_port: Some(port),
            dev_command: Some("npm run dev".into()),
            db_name: None,
            auto_sleep: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedProject {
    pub name: String,
    pub suggested_domain: String,
    pub stack: ProjectStack,
    pub docroot: PathBuf,
    pub needs_internal_port: bool,
    pub dev_command: Option<String>,
}

pub struct StackDetector;

impl StackDetector {
    pub fn detect(project_dir: &Path) -> Result<DetectedProject, EngineError> {
        if !project_dir.is_dir() {
            return Err(EngineError::Runtime(format!(
                "Folder project tidak ditemukan: {}",
                project_dir.display()
            )));
        }

        let name = project_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| "project".to_string());
        let suggested_domain = format!("{}.test", ProjectRecord::slugify(&name));

        // 1. Laravel (artisan + composer.json)
        if project_dir.join("artisan").is_file() {
            let public_dir = project_dir.join("public");
            let docroot = if public_dir.is_dir() {
                public_dir
            } else {
                project_dir.to_path_buf()
            };
            return Ok(DetectedProject {
                name,
                suggested_domain,
                stack: ProjectStack::Laravel,
                docroot,
                needs_internal_port: false,
                dev_command: None,
            });
        }

        // 2. Next.js
        let is_next = project_dir.join("next.config.js").is_file()
            || project_dir.join("next.config.mjs").is_file()
            || project_dir.join("next.config.ts").is_file()
            || package_json_contains(project_dir, "\"next\"");
        if is_next {
            let pm_cmd = detect_js_dev_command(project_dir, ProjectStack::NextJs);
            return Ok(DetectedProject {
                name,
                suggested_domain,
                stack: ProjectStack::NextJs,
                docroot: project_dir.to_path_buf(),
                needs_internal_port: true,
                dev_command: Some(pm_cmd),
            });
        }

        // 3. React / Vite
        let is_vite = project_dir.join("vite.config.js").is_file()
            || project_dir.join("vite.config.ts").is_file()
            || project_dir.join("vite.config.mjs").is_file()
            || package_json_contains(project_dir, "\"vite\"");
        if is_vite {
            let pm_cmd = detect_js_dev_command(project_dir, ProjectStack::ReactVite);
            return Ok(DetectedProject {
                name,
                suggested_domain,
                stack: ProjectStack::ReactVite,
                docroot: project_dir.to_path_buf(),
                needs_internal_port: true,
                dev_command: Some(pm_cmd),
            });
        }

        // 4. Generic Node.js with package.json dev/start script
        if project_dir.join("package.json").is_file()
            && !project_dir.join("index.php").is_file()
            && !project_dir.join("composer.json").is_file()
        {
            let pm_cmd = detect_js_dev_command(project_dir, ProjectStack::NodeCustom);
            return Ok(DetectedProject {
                name,
                suggested_domain,
                stack: ProjectStack::NodeCustom,
                docroot: project_dir.to_path_buf(),
                needs_internal_port: true,
                dev_command: Some(pm_cmd),
            });
        }

        // 5. Plain PHP / Static HTML fallback
        let public_dir = project_dir.join("public");
        let docroot = if public_dir.join("index.php").is_file() {
            public_dir
        } else {
            project_dir.to_path_buf()
        };
        Ok(DetectedProject {
            name,
            suggested_domain,
            stack: ProjectStack::PlainPhp,
            docroot,
            needs_internal_port: false,
            dev_command: None,
        })
    }
}

fn package_json_contains(project_dir: &Path, needle: &str) -> bool {
    let pkg = project_dir.join("package.json");
    fs::read_to_string(pkg)
        .map(|s| s.contains(needle))
        .unwrap_or(false)
}

fn detect_js_dev_command(project_dir: &Path, stack: ProjectStack) -> String {
    let base = if project_dir.join("pnpm-lock.yaml").is_file() {
        "pnpm run dev"
    } else if project_dir.join("yarn.lock").is_file() {
        "yarn dev"
    } else if project_dir.join("bun.lockb").is_file() || project_dir.join("bun.lock").is_file() {
        "bun run dev"
    } else {
        "npm run dev"
    };

    match stack {
        ProjectStack::ReactVite => format!("{base} -- --port {{PORT}} --host 127.0.0.1"),
        _ => base.to_string(),
    }
}

pub struct ProjectStore;

impl ProjectStore {
    const FILE_NAME: &'static str = "projects.json";
    const TMP_NAME: &'static str = "projects.json.tmp";
    const CORRUPT_BAK_NAME: &'static str = "projects.json.corrupt.bak";

    pub fn allocate_internal_port(existing: &[ProjectRecord]) -> u16 {
        let used: HashSet<u16> = existing.iter().filter_map(|p| p.internal_port).collect();
        for port in INTERNAL_PORT_START..=INTERNAL_PORT_END {
            if !used.contains(&port) {
                return port;
            }
        }
        INTERNAL_PORT_END
    }

    pub fn unique_id(existing: &[ProjectRecord], base_slug: &str) -> String {
        let used: HashSet<&str> = existing.iter().map(|p| p.id.as_str()).collect();
        if !used.contains(base_slug) {
            return base_slug.to_string();
        }
        for i in 2..=999 {
            let candidate = format!("{base_slug}-{i}");
            if !used.contains(candidate.as_str()) {
                return candidate;
            }
        }
        format!("{base_slug}-extra")
    }

    pub fn load_or_recover(config_dir: &Path) -> Result<Vec<ProjectRecord>, EngineError> {
        let path = config_dir.join(Self::FILE_NAME);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(EngineError::Io(e)),
        };

        match serde_json::from_slice::<Vec<ProjectRecord>>(&bytes) {
            Ok(list) => Ok(list),
            Err(_) => {
                let bak = config_dir.join(Self::CORRUPT_BAK_NAME);
                let _ = fs::remove_file(&bak);
                fs::rename(&path, &bak)?;
                Ok(Vec::new())
            }
        }
    }

    pub fn save_atomic(config_dir: &Path, projects: &[ProjectRecord]) -> Result<(), EngineError> {
        fs::create_dir_all(config_dir)?;
        let tmp_path = config_dir.join(Self::TMP_NAME);
        let dest_path = config_dir.join(Self::FILE_NAME);
        let payload = serde_json::to_vec_pretty(projects)?;
        {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&payload)?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, &dest_path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_laravel_nextjs_vite_and_plain_php_layouts() {
        let laravel = tempfile::tempdir().unwrap();
        fs::create_dir_all(laravel.path().join("public")).unwrap();
        fs::write(laravel.path().join("artisan"), "<?php").unwrap();
        fs::write(laravel.path().join("composer.json"), "{}").unwrap();
        fs::write(laravel.path().join("public/index.php"), "<?php").unwrap();
        let d1 = StackDetector::detect(laravel.path()).unwrap();
        assert_eq!(d1.stack, ProjectStack::Laravel);
        assert_eq!(d1.docroot, laravel.path().join("public"));
        assert!(!d1.needs_internal_port);

        let next = tempfile::tempdir().unwrap();
        fs::write(next.path().join("next.config.mjs"), "export default {}").unwrap();
        fs::write(
            next.path().join("package.json"),
            r#"{"scripts":{"dev":"next dev"}}"#,
        )
        .unwrap();
        fs::write(next.path().join("pnpm-lock.yaml"), "").unwrap();
        let d2 = StackDetector::detect(next.path()).unwrap();
        assert_eq!(d2.stack, ProjectStack::NextJs);
        assert!(d2.needs_internal_port);
        assert_eq!(d2.dev_command.as_deref(), Some("pnpm run dev"));

        let vite = tempfile::tempdir().unwrap();
        fs::write(vite.path().join("vite.config.ts"), "export default {}").unwrap();
        fs::write(vite.path().join("package.json"), r#"{"dependencies":{"vite":"^6"}}"#).unwrap();
        let d3 = StackDetector::detect(vite.path()).unwrap();
        assert_eq!(d3.stack, ProjectStack::ReactVite);
        assert!(d3.dev_command.as_deref().unwrap().contains("--port {PORT}"));

        let php = tempfile::tempdir().unwrap();
        fs::write(php.path().join("index.php"), "<?php echo 1;").unwrap();
        let d4 = StackDetector::detect(php.path()).unwrap();
        assert_eq!(d4.stack, ProjectStack::PlainPhp);
        assert_eq!(d4.docroot, php.path());
    }

    #[test]
    fn allocates_unique_ports_from_4100_range_and_persists_projects_atomically() {
        let mut list = Vec::new();
        let p1 = ProjectStore::allocate_internal_port(&list);
        assert_eq!(p1, 4100);
        list.push(ProjectRecord::stub_with_port(4100));
        assert_eq!(ProjectStore::allocate_internal_port(&list), 4101);

        let cfg = tempfile::tempdir().unwrap();
        ProjectStore::save_atomic(cfg.path(), &list).unwrap();
        let reloaded = ProjectStore::load_or_recover(cfg.path()).unwrap();
        assert_eq!(reloaded, list);
    }

    #[test]
    fn normalizes_and_slugifies_custom_test_domains() {
        assert_eq!(ProjectRecord::normalize_domain("Kampus #1"), "kampus-1.test");
        assert_eq!(
            ProjectRecord::normalize_domain("https://my_app.test/"),
            "my-app.test"
        );
    }
}
