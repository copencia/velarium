// SPDX-License-Identifier: MIT OR Apache-2.0
//! Serves application directories at virtual `https` origins.
//!
//! The host answers these requests itself through Servo's request
//! interception, so no socket is opened and DNS and TLS are never reached.
//! Any host under [`RESERVED_SUFFIX`] that is not mounted is answered with
//! 404 rather than falling through to the network.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use http::{HeaderMap, HeaderValue, Method, StatusCode};
use percent_encoding::percent_decode_str;
use url::Url;
use velarium_ipc::Origin;

/// Hosts Velarium owns. `.localhost` names never resolve to a remote machine.
pub const RESERVED_SUFFIX: &str = "velarium.localhost";

/// Largest file served, to bound memory use.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

#[derive(Default)]
pub struct AppOrigins {
    mounts: Vec<(Origin, PathBuf)>,
}

impl AppOrigins {
    /// Serves `dir` at `origin`, which must be an `https` origin under
    /// [`RESERVED_SUFFIX`].
    pub fn mount(&mut self, origin: Origin, dir: &Path) -> Result<(), String> {
        let url = Url::parse(origin.as_str()).map_err(|e| e.to_string())?;
        if url.scheme() != "https" || !is_reserved_host(url.host_str().unwrap_or_default()) {
            return Err(format!("{origin} must be https://*.{RESERVED_SUFFIX}"));
        }
        if self.mounts.iter().any(|(o, _)| *o == origin) {
            return Err(format!("{origin} is mounted twice"));
        }
        let root = fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !root.is_dir() {
            return Err(format!("{} is not a directory", dir.display()));
        }
        self.mounts.push((origin, root));
        Ok(())
    }

    pub fn is_mounted(&self, origin: &Origin) -> bool {
        self.mounts.iter().any(|(o, _)| o == origin)
    }

    /// `None` means the request is not for a Velarium-owned host and should
    /// load normally.
    pub fn respond(&self, url: &Url, method: &Method) -> Option<Reply> {
        let host = url.host_str()?;
        if !is_reserved_host(host) {
            return None;
        }
        let root = Origin::from_url(url.as_str())
            .ok()
            .and_then(|o| self.mounts.iter().find(|(m, _)| *m == o))
            .map(|(_, root)| root);
        let Some(root) = root else {
            return Some(error(StatusCode::NOT_FOUND));
        };
        if method != Method::GET && method != Method::HEAD {
            return Some(error(StatusCode::METHOD_NOT_ALLOWED));
        }
        let Some(path) = resolve(root, url) else {
            return Some(error(StatusCode::NOT_FOUND));
        };
        match read_bounded(&path) {
            Ok(bytes) => {
                let mut headers = base_headers();
                headers.insert(http::header::CONTENT_TYPE, content_type(&path));
                let body = if method == Method::HEAD {
                    Vec::new()
                } else {
                    bytes
                };
                Some(Reply {
                    status: StatusCode::OK,
                    headers,
                    body,
                })
            }
            Err(_) => Some(error(StatusCode::NOT_FOUND)),
        }
    }
}

fn is_reserved_host(host: &str) -> bool {
    host == RESERVED_SUFFIX || host.ends_with(&format!(".{RESERVED_SUFFIX}"))
}

/// Maps a URL path to a file inside `root`, or `None` if it would escape the
/// root or names something that is not a regular file.
fn resolve(root: &Path, url: &Url) -> Option<PathBuf> {
    let mut path = root.to_path_buf();
    let segments: Vec<&str> = url.path_segments()?.collect();
    let last = segments.len().saturating_sub(1);
    for (i, raw) in segments.iter().enumerate() {
        let segment = percent_decode_str(raw).decode_utf8().ok()?;
        if segment.is_empty() {
            if i == last {
                break;
            }
            return None;
        }
        if segment == "."
            || segment == ".."
            || segment.contains(['/', '\\', ':', '\0'])
            || segment.starts_with('.')
        {
            return None;
        }
        path.push(segment.as_ref());
    }
    if url.path().ends_with('/') {
        path.push("index.html");
    }
    // Canonicalize to resolve symlinks, then require the result to stay
    // inside the root.
    let canonical = fs::canonicalize(&path).ok()?;
    let inside = canonical.strip_prefix(root).ok()?;
    // Check dot-files again on the resolved name: a symlink, or on Windows an
    // 8.3 short name such as `ENV~1` for `.env`, can reach one without a
    // dot in the URL.
    let hidden = inside
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    (!hidden && canonical.is_file()).then_some(canonical)
}

fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    if fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(io::Error::other("file too large"));
    }
    fs::read(path)
}

fn base_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    headers
}

fn error(status: StatusCode) -> Reply {
    let mut headers = base_headers();
    headers.insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    Reply {
        status,
        headers,
        body: status
            .canonical_reason()
            .unwrap_or("Error")
            .as_bytes()
            .to_vec(),
    }
}

fn content_type(path: &Path) -> HeaderValue {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    HeaderValue::from_static(match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (PathBuf, AppOrigins) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "velarium-app-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("app/assets")).unwrap();
        fs::write(dir.join("app/index.html"), "<p>hi</p>").unwrap();
        fs::write(dir.join("app/assets/app.js"), "1").unwrap();
        fs::write(dir.join("app/.env"), "SECRET").unwrap();
        fs::write(dir.join("secret.txt"), "outside").unwrap();
        let mut apps = AppOrigins::default();
        apps.mount(
            Origin::parse("https://velarium.localhost").unwrap(),
            &dir.join("app"),
        )
        .unwrap();
        (dir, apps)
    }

    fn get(apps: &AppOrigins, url: &str) -> Option<StatusCode> {
        apps.respond(&Url::parse(url).unwrap(), &Method::GET)
            .map(|r| r.status)
    }

    #[test]
    fn serves_files_with_types() {
        let (_dir, apps) = fixture();
        let r = apps
            .respond(
                &Url::parse("https://velarium.localhost/").unwrap(),
                &Method::GET,
            )
            .unwrap();
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.body, b"<p>hi</p>");
        assert_eq!(
            r.headers[http::header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        assert_eq!(r.headers[http::header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(
            get(&apps, "https://velarium.localhost/assets/app.js?v=1#x"),
            Some(StatusCode::OK)
        );
    }

    #[test]
    fn never_escapes_the_root() {
        let (_dir, apps) = fixture();
        for url in [
            "https://velarium.localhost/../secret.txt",
            "https://velarium.localhost/%2e%2e/secret.txt",
            "https://velarium.localhost/assets/%2e%2e%2f%2e%2e%2fsecret.txt",
            "https://velarium.localhost/assets/..%5c..%5csecret.txt",
            "https://velarium.localhost/.env",
            "https://velarium.localhost/assets//app.js",
            "https://velarium.localhost/missing.html",
            "https://velarium.localhost/assets",
        ] {
            assert_eq!(get(&apps, url), Some(StatusCode::NOT_FOUND), "{url}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_to_dot_files_are_refused() {
        let (dir, apps) = fixture();
        std::os::unix::fs::symlink(dir.join("app/.env"), dir.join("app/env.txt")).unwrap();
        assert_eq!(
            get(&apps, "https://velarium.localhost/env.txt"),
            Some(StatusCode::NOT_FOUND)
        );
    }

    /// The 8.3 short name of `.env` (for example `ENV~1`) has no leading dot.
    #[cfg(windows)]
    #[test]
    fn short_names_of_dot_files_are_refused() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        #[link(name = "kernel32")]
        extern "system" {
            fn GetShortPathNameW(long: *const u16, short: *mut u16, len: u32) -> u32;
        }
        let (dir, apps) = fixture();
        let long: Vec<u16> = dir
            .join("app/.env")
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let mut short = vec![0u16; 1024];
        // SAFETY: `long` is NUL-terminated and `short` holds `short.len()` units.
        let n = unsafe { GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), 1024) };
        assert!(
            n > 0 && (n as usize) < short.len(),
            "GetShortPathNameW failed"
        );
        let short = PathBuf::from(std::ffi::OsString::from_wide(&short[..n as usize]));
        let name = short.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with('.') {
            // 8.3 names are disabled on this volume; nothing to bypass.
            eprintln!("no 8.3 short name for .env on this volume; skipped");
            return;
        }
        assert_eq!(
            get(&apps, &format!("https://velarium.localhost/{name}")),
            Some(StatusCode::NOT_FOUND),
            "{name}"
        );
    }

    #[test]
    fn reserved_hosts_never_reach_the_network() {
        let (_dir, apps) = fixture();
        assert_eq!(
            get(&apps, "https://other.velarium.localhost/"),
            Some(StatusCode::NOT_FOUND)
        );
        assert_eq!(
            get(&apps, "http://velarium.localhost/"),
            Some(StatusCode::NOT_FOUND)
        );
        assert_eq!(get(&apps, "https://example.com/"), None);
        assert_eq!(get(&apps, "https://velarium.localhost.example.com/"), None);
    }

    #[test]
    fn only_get_and_head() {
        let (_dir, apps) = fixture();
        let url = Url::parse("https://velarium.localhost/").unwrap();
        assert_eq!(
            apps.respond(&url, &Method::POST).unwrap().status,
            StatusCode::METHOD_NOT_ALLOWED
        );
        let head = apps.respond(&url, &Method::HEAD).unwrap();
        assert_eq!(head.status, StatusCode::OK);
        assert!(head.body.is_empty());
    }

    #[test]
    fn mount_rules() {
        let (dir, mut apps) = fixture();
        let app = dir.join("app");
        for bad in [
            "https://example.com",
            "http://localhost",
            "https://velarium.localhost",
        ] {
            assert!(
                apps.mount(Origin::parse(bad).unwrap(), &app).is_err(),
                "{bad}"
            );
        }
        assert!(apps
            .mount(
                Origin::parse("https://two.velarium.localhost").unwrap(),
                &dir.join("missing")
            )
            .is_err());
    }
}
