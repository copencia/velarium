#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use velarium_bundle::*;

/// TEST ONLY. These seeds are published in this repository and in
/// contracts/bundle/v1/vectors.json. Anything they sign is worthless.
pub const TEST_SEED_A: &[u8; 32] = b"TEST-ONLY-velarium-bundle-key-A!";
pub const TEST_SEED_B: &[u8; 32] = b"TEST-ONLY-velarium-bundle-key-B!";
pub const TEST_SEED_C: &[u8; 32] = b"TEST-ONLY-velarium-bundle-key-C!";

pub const APP: &str = "org.example.notes";
pub const ORIGIN: &str = "https://notes.velarium.localhost";
pub const EXPIRES: &str = "2030-01-01T00:00:00Z";
pub const NOW: &str = "2026-11-29T12:00:00Z";

pub fn key_a() -> SecretKey {
    SecretKey::from_seed(TEST_SEED_A)
}
pub fn key_b() -> SecretKey {
    SecretKey::from_seed(TEST_SEED_B)
}
pub fn key_c() -> SecretKey {
    SecretKey::from_seed(TEST_SEED_C)
}

pub fn app() -> AppId {
    AppId::parse(APP).unwrap()
}

pub fn now() -> Timestamp {
    Timestamp::parse(NOW).unwrap()
}

/// Trusts A and B for [`APP`], with the given threshold.
pub fn trust(threshold: usize) -> TrustRoot {
    TrustRoot::new(
        app(),
        vec![key_a().public_key(), key_b().public_key()],
        threshold,
    )
    .unwrap()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn entry(path: &str, contents: &[u8]) -> FileEntry {
    FileEntry {
        path: BundlePath::parse(path).unwrap(),
        size: contents.len() as u64,
        sha256: Sha256Digest::parse(&sha256_hex(contents)).unwrap(),
    }
}

pub fn fields(version: &str, capabilities: &[&str]) -> ManifestFields {
    ManifestFields {
        app_id: app(),
        version: Version::parse(version).unwrap(),
        origin: AppOrigin::parse(ORIGIN).unwrap(),
        entry: BundlePath::parse("index.html").unwrap(),
        expires: Timestamp::parse(EXPIRES).unwrap(),
        capabilities: capabilities
            .iter()
            .map(|c| CapabilityName::parse(c).unwrap())
            .collect(),
        files: vec![entry("index.html", INDEX), entry("assets/app.js", APP_JS)],
    }
}

pub const INDEX: &[u8] = b"<!doctype html><script src=assets/app.js></script>\n";
pub const APP_JS: &[u8] = b"document.body.textContent = 'hi';\n";

pub fn manifest(version: &str) -> Manifest {
    Manifest::new(fields(version, &["app.notes.read"])).unwrap()
}

pub fn signatures(manifest: &Manifest, keys: &[&SecretKey]) -> Vec<u8> {
    let mut file = SignatureFile::default();
    for key in keys {
        file.add(manifest, key).unwrap();
    }
    file.to_bytes()
}

/// A temporary directory removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(label: &str) -> TempDir {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "velarium-bundle-test-{}-{label}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn write(root: &Path, rel: &str, contents: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// A source directory with the two standard files.
pub fn app_source(tmp: &TempDir) -> PathBuf {
    let src = tmp.path().join("src");
    write(&src, "index.html", INDEX);
    write(&src, "assets/app.js", APP_JS);
    src
}

pub fn pack_options(version: &str) -> PackOptions {
    let f = fields(version, &["app.notes.read"]);
    PackOptions {
        app_id: f.app_id,
        version: f.version,
        origin: f.origin,
        entry: f.entry,
        expires: f.expires,
        capabilities: f.capabilities,
    }
}

/// Packs and signs with key A; returns the bundle directory.
pub fn signed_bundle(tmp: &TempDir, version: &str) -> PathBuf {
    let src = app_source(tmp);
    let out = tmp.path().join(format!("bundle-{version}"));
    pack_dir(&src, &out, pack_options(version)).unwrap();
    sign_bundle_dir(&out, &key_a()).unwrap();
    out
}

pub fn code<T: std::fmt::Debug>(r: Result<T, Error>) -> &'static str {
    r.unwrap_err().code()
}
