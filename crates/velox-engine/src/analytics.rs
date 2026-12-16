use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const MAX_SCAN_ENTRIES_PER_DIR: usize = 50_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStorageItem {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub file_count: u64,
    pub has_node_modules: bool,
    pub has_vendor: bool,
    pub stack_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WorkspaceAnalytics {
    pub www_total_bytes: u64,
    pub www_project_count: usize,
    pub mariadb_data_bytes: u64,
    pub projects: Vec<ProjectStorageItem>,
    pub scanned_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HttpTrafficStats {
    pub total_requests: u64,
    pub status_2xx: u64,
    pub status_4xx: u64,
    pub status_5xx: u64,
    pub recent_buckets: [u32; 8],
}

pub struct HttpTrafficTracker {
    total: AtomicU64,
    ok_2xx: AtomicU64,
    client_4xx: AtomicU64,
    server_5xx: AtomicU64,
    buckets: RwLock<([u32; 8], u64)>,
}

impl Default for HttpTrafficTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpTrafficTracker {
    pub fn new() -> Self {
        Self {
            total: AtomicU64::new(0),
            ok_2xx: AtomicU64::new(0),
            client_4xx: AtomicU64::new(0),
            server_5xx: AtomicU64::new(0),
            buckets: RwLock::new(([0; 8], current_minute_bucket())),
        }
    }

    pub fn record(&self, status_code: u16) {
        self.total.fetch_add(1, Ordering::Relaxed);
        match status_code {
            200..=399 => {
                self.ok_2xx.fetch_add(1, Ordering::Relaxed);
            }
            400..=499 => {
                self.client_4xx.fetch_add(1, Ordering::Relaxed);
            }
            500..=599 => {
                self.server_5xx.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }

        let now_bucket = current_minute_bucket();
        if let Ok(mut guard) = self.buckets.write() {
            let (ref mut arr, ref mut last_bucket) = *guard;
            if now_bucket > *last_bucket {
                let shift = (now_bucket - *last_bucket).min(8) as usize;
                arr.rotate_left(shift);
                for slot in arr.iter_mut().skip(8 - shift) {
                    *slot = 0;
                }
                *last_bucket = now_bucket;
            }
            arr[7] = arr[7].saturating_add(1);
        }
    }

    pub fn snapshot(&self) -> HttpTrafficStats {
        let recent_buckets = self
            .buckets
            .read()
            .map(|g| g.0)
            .unwrap_or([0; 8]);
        HttpTrafficStats {
            total_requests: self.total.load(Ordering::Relaxed),
            status_2xx: self.ok_2xx.load(Ordering::Relaxed),
            status_4xx: self.client_4xx.load(Ordering::Relaxed),
            status_5xx: self.server_5xx.load(Ordering::Relaxed),
            recent_buckets,
        }
    }
}

fn current_minute_bucket() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 60)
        .unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn scan_workspace_analytics(www_dir: &Path, mariadb_data_dir: &Path) -> WorkspaceAnalytics {
    let mut projects = Vec::new();
    let mut www_total_bytes: u64 = 0;

    if let Ok(entries) = fs::read_dir(www_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    www_total_bytes = www_total_bytes.saturating_add(meta.len());
                }
                continue;
            }
            if !ft.is_dir() {
                continue;
            }

            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }

            let (size_bytes, file_count) = compute_dir_size(&path, MAX_SCAN_ENTRIES_PER_DIR);
            www_total_bytes = www_total_bytes.saturating_add(size_bytes);

            let has_node_modules = path.join("node_modules").is_dir();
            let has_vendor = path.join("vendor").is_dir();
            let stack_hint = detect_stack_hint(&path);

            projects.push(ProjectStorageItem {
                name,
                path,
                size_bytes,
                file_count,
                has_node_modules,
                has_vendor,
                stack_hint,
            });
        }
    }

    projects.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.name.cmp(&b.name)));
    let www_project_count = projects.len();

    let (mariadb_data_bytes, _) = compute_dir_size(mariadb_data_dir, MAX_SCAN_ENTRIES_PER_DIR);

    WorkspaceAnalytics {
        www_total_bytes,
        www_project_count,
        mariadb_data_bytes,
        projects,
        scanned_at_ms: now_ms(),
    }
}

fn detect_stack_hint(project_dir: &Path) -> String {
    if project_dir.join("artisan").is_file() {
        return "Laravel".to_string();
    }
    if project_dir.join("next.config.js").is_file()
        || project_dir.join("next.config.mjs").is_file()
        || project_dir.join("next.config.ts").is_file()
    {
        return "Next.js".to_string();
    }
    if project_dir.join("package.json").is_file() {
        return "Node / JS".to_string();
    }
    if project_dir.join("composer.json").is_file() || project_dir.join("index.php").is_file() {
        return "PHP".to_string();
    }
    "Static".to_string()
}

fn compute_dir_size(root: &Path, max_entries: usize) -> (u64, u64) {
    if !root.exists() {
        return (0, 0);
    }
    let mut total_bytes: u64 = 0;
    let mut file_count: u64 = 0;
    let mut visited: usize = 0;
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited += 1;
            if visited > max_entries {
                return (total_bytes, file_count);
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                file_count += 1;
                if let Ok(meta) = entry.metadata() {
                    total_bytes = total_bytes.saturating_add(meta.len());
                }
            }
        }
    }

    (total_bytes, file_count)
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_www_projects_sizes_bloat_and_stack_hints() {
        let tmp = tempfile::tempdir().unwrap();
        let www = tmp.path().join("www");
        let db = tmp.path().join("mariadb");
        fs::create_dir_all(www.join("web-kuliah/vendor")).unwrap();
        fs::create_dir_all(www.join("nextjs-app/node_modules")).unwrap();
        fs::create_dir_all(&db).unwrap();

        fs::write(www.join("web-kuliah/artisan"), "#!/usr/bin/env php").unwrap();
        fs::write(www.join("web-kuliah/vendor/autoload.php"), vec![b'a'; 4096]).unwrap();

        fs::write(www.join("nextjs-app/next.config.mjs"), "export default {}").unwrap();
        fs::write(www.join("nextjs-app/node_modules/pkg.js"), vec![b'b'; 8192]).unwrap();

        fs::write(db.join("ibdata1"), vec![b'c'; 2048]).unwrap();

        let report = scan_workspace_analytics(&www, &db);
        assert_eq!(report.www_project_count, 2);
        assert!(report.www_total_bytes >= 4096 + 8192);
        assert_eq!(report.mariadb_data_bytes, 2048);

        // Sorted largest first
        assert_eq!(report.projects[0].name, "nextjs-app");
        assert_eq!(report.projects[0].stack_hint, "Next.js");
        assert!(report.projects[0].has_node_modules);
        assert!(!report.projects[0].has_vendor);

        assert_eq!(report.projects[1].name, "web-kuliah");
        assert_eq!(report.projects[1].stack_hint, "Laravel");
        assert!(report.projects[1].has_vendor);
    }

    #[test]
    fn tracks_http_traffic_status_counters_and_buckets() {
        let tracker = HttpTrafficTracker::new();
        tracker.record(200);
        tracker.record(308);
        tracker.record(404);
        tracker.record(502);

        let stats = tracker.snapshot();
        assert_eq!(stats.total_requests, 4);
        assert_eq!(stats.status_2xx, 2);
        assert_eq!(stats.status_4xx, 1);
        assert_eq!(stats.status_5xx, 1);
        assert_eq!(stats.recent_buckets[7], 4);
    }
}
