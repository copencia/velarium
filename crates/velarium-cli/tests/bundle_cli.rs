//! End-to-end tests of `velarium bundle ...` through the built binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const APP: &str = "org.example.notes";
const ORIGIN: &str = "https://notes.velarium.localhost";
const EXPIRES: &str = "2030-01-01T00:00:00Z";
const NOW: &str = "2026-11-29T12:00:00Z";

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> TempDir {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "velarium-cli-test-{}-{label}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn join(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn velarium(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_velarium"))
        .args(args)
        .output()
        .unwrap()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn keygen(tmp: &TempDir, name: &str) -> (PathBuf, PathBuf) {
    let secret = tmp.join(&format!("{name}.secret.json"));
    let public = tmp.join(&format!("{name}.pub.json"));
    let out = velarium(&[
        "bundle",
        "keygen",
        "--secret-key",
        s(&secret),
        "--public-key",
        s(&public),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    (secret, public)
}

fn source(tmp: &TempDir) -> PathBuf {
    let src = tmp.join("src");
    fs::create_dir_all(src.join("assets")).unwrap();
    fs::write(
        src.join("index.html"),
        "<!doctype html><title>notes</title>",
    )
    .unwrap();
    fs::write(src.join("assets/app.js"), "console.log('hi');").unwrap();
    src
}

fn pack(tmp: &TempDir, version: &str, out_name: &str) -> PathBuf {
    let out = tmp.join(out_name);
    let o = velarium(&[
        "bundle",
        "pack",
        "--src",
        s(&source(tmp)),
        "--out",
        s(&out),
        "--app-id",
        APP,
        "--version",
        version,
        "--origin",
        ORIGIN,
        "--expires",
        EXPIRES,
        "--capability",
        "app.notes.read",
    ]);
    assert!(o.status.success(), "{}", stderr(&o));
    out
}

fn verify(bundle: &Path, public: &Path, extra: &[&str]) -> Output {
    let mut args = vec![
        "bundle",
        "verify",
        "--bundle",
        s(bundle),
        "--app-id",
        APP,
        "--public-key",
        s(public),
        "--now",
        NOW,
    ];
    args.extend_from_slice(extra);
    velarium(&args)
}

#[test]
fn keygen_pack_sign_verify() {
    let tmp = TempDir::new("e2e");
    let (secret, public) = keygen(&tmp, "release");
    let bundle = pack(&tmp, "1.0.0", "b1");

    let unsigned = verify(&bundle, &public, &[]);
    assert_eq!(unsigned.status.code(), Some(1));
    assert!(
        stderr(&unsigned).contains("[missing_file]"),
        "{}",
        stderr(&unsigned)
    );

    let o = velarium(&[
        "bundle",
        "sign",
        "--bundle",
        s(&bundle),
        "--secret-key",
        s(&secret),
    ]);
    assert!(o.status.success(), "{}", stderr(&o));

    let o = verify(&bundle, &public, &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let text = stdout(&o);
    assert!(text.contains("Verified org.example.notes 1.0.0"), "{text}");
    assert!(
        text.contains("requests new capabilities: app.notes.read"),
        "{text}"
    );
}

#[test]
fn keygen_never_prints_or_overwrites_secrets() {
    let tmp = TempDir::new("keygen");
    let secret = tmp.join("k.secret.json");
    let public = tmp.join("k.pub.json");
    let o = velarium(&[
        "bundle",
        "keygen",
        "--secret-key",
        s(&secret),
        "--public-key",
        s(&public),
    ]);
    assert!(o.status.success());
    let secret_text = fs::read_to_string(&secret).unwrap();
    let secret_hex = secret_text
        .split("\"secret_key\": \"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    assert_eq!(secret_hex.len(), 64);
    assert!(!stdout(&o).contains(secret_hex));
    assert!(!stderr(&o).contains(secret_hex));

    let before = fs::read(&secret).unwrap();
    let again = velarium(&[
        "bundle",
        "keygen",
        "--secret-key",
        s(&secret),
        "--public-key",
        s(&tmp.join("other.pub.json")),
    ]);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("already_exists"));
    assert_eq!(fs::read(&secret).unwrap(), before);
    assert!(!tmp.join("other.pub.json").exists());

    // An existing public key path also blocks generation.
    let fresh = tmp.join("fresh.secret.json");
    let o = velarium(&[
        "bundle",
        "keygen",
        "--secret-key",
        s(&fresh),
        "--public-key",
        s(&public),
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!fresh.exists());

    let same = velarium(&[
        "bundle",
        "keygen",
        "--secret-key",
        s(&fresh),
        "--public-key",
        s(&fresh),
    ]);
    assert_eq!(same.status.code(), Some(2));
}

#[test]
fn wrong_key_and_tampering_are_refused() {
    let tmp = TempDir::new("wrong-key");
    let (secret, _) = keygen(&tmp, "a");
    let (_, other_public) = keygen(&tmp, "b");
    let bundle = pack(&tmp, "1.0.0", "b1");
    assert!(velarium(&[
        "bundle",
        "sign",
        "--bundle",
        s(&bundle),
        "--secret-key",
        s(&secret)
    ])
    .status
    .success());

    let o = verify(&bundle, &other_public, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("[untrusted]"), "{}", stderr(&o));

    let (_, public) = (secret.clone(), tmp.join("a.pub.json"));
    fs::write(bundle.join("assets/app.js"), "console.log('HI');").unwrap();
    let o = verify(&bundle, &public, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("[digest_mismatch]"), "{}", stderr(&o));

    let o = velarium(&[
        "bundle",
        "verify",
        "--bundle",
        s(&bundle),
        "--app-id",
        "org.example.other",
        "--public-key",
        s(&public),
        "--now",
        NOW,
    ]);
    assert_eq!(o.status.code(), Some(1));
}

#[test]
fn verify_checks_updates_against_installed() {
    let tmp = TempDir::new("update");
    let (secret, public) = keygen(&tmp, "a");
    let sign = |b: &Path| {
        let o = velarium(&[
            "bundle",
            "sign",
            "--bundle",
            s(b),
            "--secret-key",
            s(&secret),
        ]);
        assert!(o.status.success(), "{}", stderr(&o));
    };
    let v1 = pack(&tmp, "1.0.0", "v1");
    let v2 = pack(&tmp, "1.1.0", "v2");
    sign(&v1);
    sign(&v2);

    let o = verify(&v2, &public, &["--installed", s(&v1)]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(
        stdout(&o).contains("Decision: install\n") || stdout(&o).contains("Decision: install\r\n")
    );

    let o = verify(&v1, &public, &["--installed", s(&v2)]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("[rollback]"), "{}", stderr(&o));

    let o = verify(&v1, &public, &["--installed", s(&v1)]);
    assert!(o.status.success());
    assert!(stdout(&o).contains("up to date"));

    let late = velarium(&[
        "bundle",
        "verify",
        "--bundle",
        s(&v2),
        "--app-id",
        APP,
        "--public-key",
        s(&public),
        "--now",
        "2030-01-01T00:00:00Z",
    ]);
    assert_eq!(late.status.code(), Some(1));
    assert!(stderr(&late).contains("[expired]"));
}

#[test]
fn pack_refuses_existing_output_and_bad_fields() {
    let tmp = TempDir::new("pack");
    let src = source(&tmp);
    let out = tmp.join("out");
    fs::create_dir(&out).unwrap();
    let base = |out: &Path, version: &str, origin: &str| {
        velarium(&[
            "bundle",
            "pack",
            "--src",
            s(&src),
            "--out",
            s(out),
            "--app-id",
            APP,
            "--version",
            version,
            "--origin",
            origin,
            "--expires",
            EXPIRES,
        ])
    };
    let o = base(&out, "1.0.0", ORIGIN);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("already_exists"));

    let fresh = tmp.join("fresh");
    assert_eq!(base(&fresh, "1.0", ORIGIN).status.code(), Some(2));
    assert_eq!(
        base(&fresh, "1.0.0", "https://example.com").status.code(),
        Some(2)
    );
    assert!(!fresh.exists());
}

#[test]
fn usage_errors() {
    for args in [
        vec!["bundle"],
        vec!["bundle", "frobnicate"],
        vec!["bundle", "keygen"],
        vec!["bundle", "keygen", "--secret-key"],
        vec!["bundle", "keygen", "--bogus", "x"],
        vec![
            "bundle",
            "sign",
            "--bundle",
            "a",
            "--bundle",
            "b",
            "--secret-key",
            "k",
        ],
        vec!["bundle", "verify", "--bundle", "b", "--app-id", APP],
    ] {
        let o = velarium(&args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
    }
    let help = velarium(&["bundle", "--help"]);
    assert!(help.status.success());
    assert!(stdout(&help).contains("velarium bundle keygen"));
}
