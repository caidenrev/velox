use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::config::VeloxPaths;
use crate::error::EngineError;
use crate::projects::{ProjectRecord, ProjectStack};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
            HttpMethod::Head => "HEAD",
            HttpMethod::Options => "OPTIONS",
        }
    }

    pub fn from_token(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "GET" => Some(HttpMethod::Get),
            "POST" => Some(HttpMethod::Post),
            "PUT" => Some(HttpMethod::Put),
            "PATCH" => Some(HttpMethod::Patch),
            "DELETE" => Some(HttpMethod::Delete),
            "HEAD" => Some(HttpMethod::Head),
            "OPTIONS" => Some(HttpMethod::Options),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredRoute {
    pub method: HttpMethod,
    pub path: String,
    pub group: String,
}

pub struct RouteScanner;

impl RouteScanner {
    /// Parses `php artisan route:list --json` output even when PHP emits deprecation warnings
    /// (including warnings containing `[0]`) before/after the JSON array.
    pub fn parse_laravel_artisan_json(raw_stdout: &str) -> Result<Vec<DiscoveredRoute>, EngineError> {
        #[derive(Deserialize)]
        struct ArtisanRouteRow {
            method: Option<String>,
            uri: Option<String>,
        }

        let end = raw_stdout.rfind(']').ok_or_else(|| {
            EngineError::Runtime(
                "Output `php artisan route:list --json` tidak mengandung array JSON valid (cek syntax routes/api.php).".into(),
            )
        })?;

        let mut parsed_rows: Option<Vec<ArtisanRouteRow>> = None;
        let mut last_err = String::new();
        for (start, _) in raw_stdout.match_indices('[') {
            if start > end {
                break;
            }
            match serde_json::from_str::<Vec<ArtisanRouteRow>>(&raw_stdout[start..=end]) {
                Ok(rows) => {
                    parsed_rows = Some(rows);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            }
        }

        let rows = parsed_rows.ok_or_else(|| {
            EngineError::Runtime(format!("Gagal membaca JSON route Laravel: {last_err}"))
        })?;

        let mut routes = Vec::new();
        for row in rows {
            let Some(uri_raw) = row.uri else {
                continue;
            };
            let trimmed_uri = uri_raw.trim_start_matches('/');
            // Skip internal Laravel/Ignition/Sanctum noise without dropping /upload or /update-*
            if trimmed_uri.starts_with("_ignition")
                || trimmed_uri == "sanctum/csrf-cookie"
                || trimmed_uri == "up"
            {
                continue;
            }
            let path = format!("/{trimmed_uri}");
            let group = if path.starts_with("/api") {
                "API".to_string()
            } else {
                "Web".to_string()
            };

            let method_field = row.method.unwrap_or_else(|| "GET".to_string());
            let mut added_for_row = false;
            for part in method_field.split('|') {
                let p = part.trim();
                if p.eq_ignore_ascii_case("HEAD") {
                    continue;
                }
                if let Some(m) = HttpMethod::from_token(p) {
                    routes.push(DiscoveredRoute {
                        method: m,
                        path: path.clone(),
                        group: group.clone(),
                    });
                    added_for_row = true;
                }
            }
            if !added_for_row {
                routes.push(DiscoveredRoute {
                    method: HttpMethod::Get,
                    path,
                    group,
                });
            }
        }

        routes.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.method.as_str().cmp(b.method.as_str())));
        routes.dedup();
        Ok(routes)
    }

    /// Scans Next.js App Router (`app/` or `src/app/`) and Pages Router (`pages/api/` or `src/pages/api/`)
    /// for exported API endpoints, stripping route groups `(group)` and normalizing `[id]` -> `:id` & `[...slug]` -> `:slug*`.
    pub fn scan_nextjs_routes(project_root: &Path) -> Result<Vec<DiscoveredRoute>, EngineError> {
        let mut routes = Vec::new();

        for app_rel in ["src/app", "app"] {
            let app_root = project_root.join(app_rel);
            if app_root.is_dir() {
                walk_nextjs_app_router(&app_root, &app_root, &mut routes);
            }
        }

        for pages_rel in ["src/pages/api", "pages/api"] {
            let pages_root = project_root.join(pages_rel);
            if pages_root.is_dir() {
                walk_nextjs_pages_api(&pages_root, &pages_root, &mut routes);
            }
        }

        routes.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.method.as_str().cmp(b.method.as_str())));
        routes.dedup();
        Ok(routes)
    }

    /// Scans a Plain PHP docroot for `.php` files while ignoring `vendor/`, `node_modules/`, and dot-directories.
    pub fn scan_plain_php_routes(docroot: &Path) -> Result<Vec<DiscoveredRoute>, EngineError> {
        let mut routes = Vec::new();
        if !docroot.is_dir() {
            return Ok(routes);
        }

        let mut stack = vec![docroot.to_path_buf()];
        let mut visited = 0usize;
        while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                visited += 1;
                if visited > 5_000 {
                    break;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.')
                    || name.eq_ignore_ascii_case("vendor")
                    || name.eq_ignore_ascii_case("node_modules")
                    || name.eq_ignore_ascii_case("storage")
                {
                    continue;
                }
                let path = entry.path();
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_dir() {
                    stack.push(path);
                } else if ft.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("php"))
                {
                    if let Ok(rel) = path.strip_prefix(docroot) {
                        let uri = format!("/{}", rel.to_string_lossy().replace('\\', "/"));
                        let group = if uri.starts_with("/api/") {
                            "API".to_string()
                        } else {
                            "PHP".to_string()
                        };
                        routes.push(DiscoveredRoute {
                            method: HttpMethod::Get,
                            path: uri,
                            group,
                        });
                    }
                }
            }
        }

        routes.sort_by(|a, b| a.path.cmp(&b.path));
        routes.dedup();
        Ok(routes)
    }

    pub async fn discover_for_project(
        project: &ProjectRecord,
        paths: &VeloxPaths,
    ) -> Result<Vec<DiscoveredRoute>, EngineError> {
        match project.stack {
            ProjectStack::Laravel => {
                let php_exe = paths.bin_php.join("php.exe");
                if !php_exe.is_file() {
                    return Err(EngineError::Runtime(
                        "PHP CLI (php.exe) belum terpasang. Install PHP dulu untuk scan route Laravel."
                            .into(),
                    ));
                }
                let output = tokio::time::timeout(
                    Duration::from_secs(10),
                    Command::new(&php_exe)
                        .kill_on_drop(true)
                        .creation_flags(CREATE_NO_WINDOW)
                        .current_dir(&project.root_path)
                        .args(["artisan", "route:list", "--json"])
                        .output(),
                )
                .await
                .map_err(|_| {
                    EngineError::Runtime(
                        "Timeout menjalankan `php artisan route:list --json` (lebih dari 10 detik)."
                            .into(),
                    )
                })??;

                let stdout = String::from_utf8_lossy(&output.stdout);
                match Self::parse_laravel_artisan_json(&stdout) {
                    Ok(routes) => Ok(routes),
                    Err(parse_err) => {
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        if !stderr.trim().is_empty() {
                            Err(EngineError::Runtime(format!(
                                "Artisan route:list gagal: {}",
                                stderr.trim()
                            )))
                        } else {
                            Err(parse_err)
                        }
                    }
                }
            }
            ProjectStack::NextJs => Self::scan_nextjs_routes(&project.root_path),
            ProjectStack::PlainPhp => Self::scan_plain_php_routes(&project.docroot),
            ProjectStack::ReactVite | ProjectStack::NodeCustom => {
                Ok(vec![DiscoveredRoute {
                    method: HttpMethod::Get,
                    path: "/".into(),
                    group: "App".into(),
                }])
            }
        }
    }
}

fn walk_nextjs_app_router(app_root: &Path, current: &Path, out: &mut Vec<DiscoveredRoute>) {
    let Ok(rd) = fs::read_dir(current) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == ".next" {
            continue;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk_nextjs_app_router(app_root, &path, out);
        } else if ft.is_file()
            && matches!(
                name.as_str(),
                "route.ts" | "route.tsx" | "route.js" | "route.mjs"
            )
        {
            if let Ok(rel_dir) = current.strip_prefix(app_root) {
                let uri = map_nextjs_segments(rel_dir, false);
                let src = fs::read_to_string(&path).unwrap_or_default();
                let verbs = extract_exported_nextjs_verbs(&src);
                for method in verbs {
                    out.push(DiscoveredRoute {
                        method,
                        path: uri.clone(),
                        group: "App Router".to_string(),
                    });
                }
            }
        }
    }
}

fn walk_nextjs_pages_api(pages_api_root: &Path, current: &Path, out: &mut Vec<DiscoveredRoute>) {
    let Ok(rd) = fs::read_dir(current) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == ".next" {
            continue;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk_nextjs_pages_api(pages_api_root, &path, out);
        } else if ft.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e, "ts" | "tsx" | "js" | "mjs"))
        {
            if let Ok(rel) = path.strip_prefix(pages_api_root) {
                let sub = map_nextjs_segments(rel, true);
                let full_uri = if sub == "/" {
                    "/api".to_string()
                } else {
                    format!("/api{sub}")
                };
                out.push(DiscoveredRoute {
                    method: HttpMethod::Get,
                    path: full_uri.clone(),
                    group: "Pages API".to_string(),
                });
                out.push(DiscoveredRoute {
                    method: HttpMethod::Post,
                    path: full_uri,
                    group: "Pages API".to_string(),
                });
            }
        }
    }
}

fn map_nextjs_segments(rel: &Path, strip_file_ext: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    let comps: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();

    for (idx, raw) in comps.iter().enumerate() {
        let mut seg = raw.clone();
        if strip_file_ext && idx + 1 == comps.len() {
            if let Some((stem, _)) = seg.rsplit_once('.') {
                seg = stem.to_string();
            }
            if seg == "index" {
                continue;
            }
        }
        // Strip Next.js route groups like (v1) or (marketing)
        if seg.starts_with('(') && seg.ends_with(')') {
            continue;
        }
        // Map [[...slug]] or [...slug] -> :slug* and [id] -> :id
        if let Some(inner) = seg
            .strip_prefix("[[...")
            .and_then(|s| s.strip_suffix("]]"))
            .or_else(|| seg.strip_prefix("[...").and_then(|s| s.strip_suffix(']')))
        {
            parts.push(format!(":{inner}*"));
        } else if let Some(inner) = seg.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            parts.push(format!(":{inner}"));
        } else if !seg.is_empty() {
            parts.push(seg);
        }
    }

    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

fn extract_exported_nextjs_verbs(source: &str) -> Vec<HttpMethod> {
    let candidates = [
        ("GET", HttpMethod::Get),
        ("POST", HttpMethod::Post),
        ("PUT", HttpMethod::Put),
        ("PATCH", HttpMethod::Patch),
        ("DELETE", HttpMethod::Delete),
        ("HEAD", HttpMethod::Head),
        ("OPTIONS", HttpMethod::Options),
    ];

    let mut found = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("export") {
            continue;
        }
        for (verb, method) in candidates {
            let fn_pat = format!("function {verb}");
            let const_pat = format!("const {verb}");
            let let_pat = format!("let {verb}");
            if has_export_decl(trimmed, &fn_pat)
                || has_export_decl(trimmed, &const_pat)
                || has_export_decl(trimmed, &let_pat)
            {
                if !found.contains(&method) {
                    found.push(method);
                }
            }
        }
    }
    found
}

fn has_export_decl(line: &str, pattern: &str) -> bool {
    let Some(pos) = line.find(pattern) else {
        return false;
    };
    let after = &line[pos + pattern.len()..];
    match after.chars().next() {
        None => true,
        Some(ch) => !ch.is_ascii_alphanumeric() && ch != '_',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_laravel_routes_even_with_leading_php_warning_noise() {
        let noisy = "PHP Warning: Undefined array key [0] in vendor.php on line 4\n\
                     [{\"method\":\"GET|HEAD\",\"uri\":\"api/mahasiswa\"},\
                      {\"method\":\"POST\",\"uri\":\"api/upload\"},\
                      {\"method\":\"GET|HEAD\",\"uri\":\"up\"},\
                      {\"method\":\"GET|HEAD\",\"uri\":\"_ignition/health-check\"}]";
        let routes = RouteScanner::parse_laravel_artisan_json(noisy).unwrap();
        assert_eq!(routes.len(), 2);
        assert!(routes
            .iter()
            .any(|r| r.method == HttpMethod::Get && r.path == "/api/mahasiswa"));
        assert!(routes
            .iter()
            .any(|r| r.method == HttpMethod::Post && r.path == "/api/upload"));
    }

    #[test]
    fn scans_nextjs_app_router_groups_dynamic_params_and_exported_verbs() {
        let dir = tempfile::tempdir().unwrap();
        let route_dir = dir.path().join("src/app/(v1)/api/users/[id]");
        fs::create_dir_all(&route_dir).unwrap();
        fs::write(
            route_dir.join("route.ts"),
            "export async function GET() {}\nexport const DELETE = async () => {};\n",
        )
        .unwrap();

        let catch_all = dir.path().join("src/app/api/docs/[...slug]");
        fs::create_dir_all(&catch_all).unwrap();
        fs::write(catch_all.join("route.ts"), "export function POST() {}\n").unwrap();

        let routes = RouteScanner::scan_nextjs_routes(dir.path()).unwrap();
        assert!(routes
            .iter()
            .any(|r| r.method == HttpMethod::Get && r.path == "/api/users/:id"));
        assert!(routes
            .iter()
            .any(|r| r.method == HttpMethod::Delete && r.path == "/api/users/:id"));
        assert!(routes
            .iter()
            .any(|r| r.method == HttpMethod::Post && r.path == "/api/docs/:slug*"));
        assert_eq!(routes.len(), 3);
    }

    #[test]
    fn scans_plain_php_routes_ignoring_vendor_and_hidden_dirs() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("api")).unwrap();
        fs::create_dir_all(dir.path().join("vendor/lib")).unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();

        fs::write(dir.path().join("proses_login.php"), "<?php").unwrap();
        fs::write(dir.path().join("api/nilai.php"), "<?php").unwrap();
        fs::write(dir.path().join("vendor/lib/autoload.php"), "<?php").unwrap();
        fs::write(dir.path().join(".git/hook.php"), "<?php").unwrap();

        let routes = RouteScanner::scan_plain_php_routes(dir.path()).unwrap();
        let paths: Vec<&str> = routes.iter().map(|r| r.path.as_str()).collect();
        assert!(paths.contains(&"/proses_login.php"));
        assert!(paths.contains(&"/api/nilai.php"));
        assert!(!paths.iter().any(|p| p.contains("vendor") || p.contains(".git")));
    }
}
