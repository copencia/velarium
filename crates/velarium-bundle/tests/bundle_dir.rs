//! Packing, signing and verifying bundles on disk.

mod common;

use std::fs;

use common::*;
use velarium_bundle::*;

#[test]
fn pack_sign_verify_round_trip() {
    let tmp = TempDir::new("round-trip");
    let dir = signed_bundle(&tmp, "1.0.0");
    let m = verify_bundle_dir(&dir, &trust(1)).unwrap();
    assert_eq!(m.version().to_string(), "1.0.0");
    assert_eq!(m.files().len(), 2);
    assert_eq!(fs::read(dir.join("index.html")).unwrap(), INDEX);
    assert_eq!(
        check_update(None, &m, now()).unwrap(),
        UpdateDecision::Install {
            added_capabilities: vec![CapabilityName::parse("app.notes.read").unwrap()]
        }
    );
}

#[test]
fn unsigned_bundle_is_refused() {
    let tmp = TempDir::new("unsigned");
    let out = tmp.path().join("b");
    pack_dir(&app_source(&tmp), &out, pack_options("1.0.0")).unwrap();
    assert_eq!(code(verify_bundle_dir(&out, &trust(1))), "missing_file");
}

#[test]
fn second_signature_supports_rotation_and_thresholds() {
    let tmp = TempDir::new("rotation");
    let dir = signed_bundle(&tmp, "1.0.0");
    assert_eq!(code(verify_bundle_dir(&dir, &trust(2))), "untrusted");
    sign_bundle_dir(&dir, &key_b()).unwrap();
    assert!(verify_bundle_dir(&dir, &trust(2)).is_ok());
    // A host that pins only the new key accepts the dual-signed bundle.
    let only_b = TrustRoot::new(app(), vec![key_b().public_key()], 1).unwrap();
    assert!(verify_bundle_dir(&dir, &only_b).is_ok());
    assert_eq!(code(sign_bundle_dir(&dir, &key_a())), "already_exists");
    // No temporary file is left behind.
    assert!(verify_bundle_dir(&dir, &trust(1)).is_ok());
}

#[test]
fn pack_refuses_existing_output() {
    let tmp = TempDir::new("exists");
    let src = app_source(&tmp);
    let out = tmp.path().join("out");
    fs::create_dir(&out).unwrap();
    assert_eq!(
        code(pack_dir(&src, &out, pack_options("1.0.0"))),
        "already_exists"
    );
    assert!(fs::read_dir(&out).unwrap().next().is_none());
}

#[test]
fn pack_refuses_bad_sources_and_cleans_up() {
    let mut cases = vec![
        ("dot-file", ".DS_Store", "invalid_path"),
        ("nested dot-file", "assets/.env", "invalid_path"),
        ("space", "my file.js", "invalid_path"),
        ("comma", "a,b.js", "invalid_path"),
        ("non-ascii", "café.js", "invalid_path"),
        ("metadata dir", ".velarium/manifest.json", "invalid_path"),
    ];
    // Windows cannot create these names at all; elsewhere they are refused.
    if !cfg!(windows) {
        cases.push(("device name", "aux.js", "invalid_path"));
        cases.push(("trailing dot", "x.", "invalid_path"));
        cases.push(("backslash", r"a\b.js", "invalid_path"));
    }
    for (name, rel, expect) in cases {
        let tmp = TempDir::new("bad-src");
        let src = app_source(&tmp);
        write(&src, rel, b"x");
        let out = tmp.path().join("out");
        assert_eq!(
            code(pack_dir(&src, &out, pack_options("1.0.0"))),
            expect,
            "{name}"
        );
        assert!(!out.exists(), "{name}: output left behind");
    }
    // Entry must be one of the files.
    let tmp = TempDir::new("bad-entry");
    let src = app_source(&tmp);
    let mut options = pack_options("1.0.0");
    options.entry = BundlePath::parse("missing.html").unwrap();
    let out = tmp.path().join("out");
    assert_eq!(code(pack_dir(&src, &out, options)), "invalid_entry");
    assert!(!out.exists());
}

#[test]
fn modified_file_is_detected() {
    let tmp = TempDir::new("modified");
    let dir = signed_bundle(&tmp, "1.0.0");
    // Same length, different content.
    let mut changed = APP_JS.to_vec();
    changed[0] ^= 1;
    fs::write(dir.join("assets/app.js"), &changed).unwrap();
    assert_eq!(code(verify_bundle_dir(&dir, &trust(1))), "digest_mismatch");
    fs::write(dir.join("assets/app.js"), b"short").unwrap();
    assert_eq!(code(verify_bundle_dir(&dir, &trust(1))), "size_mismatch");
}

#[test]
fn missing_and_unlisted_files_are_detected() {
    let tmp = TempDir::new("missing");
    let dir = signed_bundle(&tmp, "1.0.0");
    fs::remove_file(dir.join("assets/app.js")).unwrap();
    assert_eq!(code(verify_bundle_dir(&dir, &trust(1))), "missing_file");

    for rel in [
        "extra.js",
        "assets/extra.js",
        ".DS_Store",
        "assets/.hidden",
        ".velarium/extra.json",
        ".velarium/signatures.json.tmp",
        "Index.html",
    ] {
        let tmp = TempDir::new("unlisted");
        let dir = signed_bundle(&tmp, "1.0.0");
        write(&dir, rel, b"x");
        let r = verify_bundle_dir(&dir, &trust(1));
        // On a case-insensitive file system "Index.html" overwrites the
        // listed file instead of adding one; either way it is refused.
        assert!(
            matches!(r, Err(Error::UnlistedFile(_)) | Err(Error::SizeMismatch(_))),
            "{rel}: {r:?}"
        );
    }
}

#[test]
fn tampered_manifest_is_untrusted() {
    let tmp = TempDir::new("tampered");
    let dir = signed_bundle(&tmp, "1.0.0");
    let path = dir.join(META_DIR).join(MANIFEST_FILE);
    let text = fs::read_to_string(&path).unwrap();
    // Raise the version and keep everything else.
    fs::write(&path, text.replace("\"1.0.0\"", "\"9.0.0\"")).unwrap();
    assert_eq!(code(verify_bundle_dir(&dir, &trust(1))), "untrusted");
}

#[test]
fn mix_and_match_across_bundles_is_refused() {
    // Files of one signed release cannot be combined with the manifest of
    // another: the manifest's digests pin the exact files.
    let tmp = TempDir::new("mix");
    let v1 = signed_bundle(&tmp, "1.0.0");
    let tmp2 = TempDir::new("mix2");
    let src = tmp2.path().join("src");
    write(&src, "index.html", INDEX);
    write(&src, "assets/app.js", b"evil();\n");
    let v2 = tmp2.path().join("v2");
    pack_dir(&src, &v2, pack_options("2.0.0")).unwrap();
    sign_bundle_dir(&v2, &key_a()).unwrap();
    fs::copy(v2.join("assets/app.js"), v1.join("assets/app.js")).unwrap();
    assert!(verify_bundle_dir(&v1, &trust(1)).is_err());
}

#[test]
fn sign_refuses_mismatched_files() {
    let tmp = TempDir::new("sign-mismatch");
    let out = tmp.path().join("b");
    pack_dir(&app_source(&tmp), &out, pack_options("1.0.0")).unwrap();
    fs::write(out.join("index.html"), b"changed after packing").unwrap();
    assert_eq!(code(sign_bundle_dir(&out, &key_a())), "size_mismatch");
    assert!(!out.join(META_DIR).join(SIGNATURES_FILE).exists());
}

#[test]
fn metadata_must_be_regular_bounded_files() {
    let tmp = TempDir::new("meta");
    let dir = signed_bundle(&tmp, "1.0.0");
    let sig = dir.join(META_DIR).join(SIGNATURES_FILE);
    fs::write(&sig, vec![b' '; MAX_SIGNATURE_FILE_BYTES + 1]).unwrap();
    assert_eq!(code(verify_bundle_dir(&dir, &trust(1))), "too_large");
    fs::remove_file(&sig).unwrap();
    fs::create_dir(&sig).unwrap();
    assert!(verify_bundle_dir(&dir, &trust(1)).is_err());
}

#[test]
fn key_files_refuse_to_overwrite() {
    let tmp = TempDir::new("keys");
    let secret = tmp.path().join("k.secret.json");
    let key = SecretKey::from_seed(TEST_SEED_A);
    write_secret_key_file(&secret, &key).unwrap();
    assert_eq!(code(write_secret_key_file(&secret, &key)), "already_exists");
    let parsed = SecretKey::from_file_bytes(&fs::read(&secret).unwrap()).unwrap();
    assert_eq!(parsed.public_key(), key.public_key());
    let public = tmp.path().join("k.pub.json");
    write_public_key_file(&public, &key.public_key()).unwrap();
    assert_eq!(
        code(write_public_key_file(&public, &key.public_key())),
        "already_exists"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&secret).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "secret key readable by others: {mode:o}");
    }
}

#[cfg(unix)]
#[test]
fn symlinks_are_refused() {
    use std::os::unix::fs::symlink;
    // A link to a file outside the bundle.
    let tmp = TempDir::new("symlink");
    let dir = signed_bundle(&tmp, "1.0.0");
    fs::remove_file(dir.join("assets/app.js")).unwrap();
    write(tmp.path(), "outside.js", APP_JS);
    symlink(tmp.path().join("outside.js"), dir.join("assets/app.js")).unwrap();
    assert_eq!(
        code(verify_bundle_dir(&dir, &trust(1))),
        "unsupported_file_type"
    );

    // A directory link.
    let tmp = TempDir::new("symlink-dir");
    let dir = signed_bundle(&tmp, "1.0.0");
    symlink(tmp.path(), dir.join("up")).unwrap();
    assert_eq!(
        code(verify_bundle_dir(&dir, &trust(1))),
        "unsupported_file_type"
    );

    // Packing refuses links rather than following or skipping them.
    let tmp = TempDir::new("symlink-pack");
    let src = app_source(&tmp);
    symlink(tmp.path().join("src/index.html"), src.join("link.html")).unwrap();
    let out = tmp.path().join("out");
    assert_eq!(
        code(pack_dir(&src, &out, pack_options("1.0.0"))),
        "unsupported_file_type"
    );
    assert!(!out.exists());
}

#[cfg(windows)]
#[test]
fn junctions_are_refused() {
    // Junctions need no privilege, so this always runs on Windows.
    let tmp = TempDir::new("junction");
    let dir = signed_bundle(&tmp, "1.0.0");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(dir.join("up"))
        .arg(tmp.path())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        code(verify_bundle_dir(&dir, &trust(1))),
        "unsupported_file_type"
    );
}

#[cfg(windows)]
#[test]
fn symlinks_are_refused() {
    // Creating symbolic links on Windows needs developer mode or a privilege,
    // so skip quietly when it is unavailable.
    let tmp = TempDir::new("symlink");
    let dir = signed_bundle(&tmp, "1.0.0");
    let target = tmp.path().join("outside.js");
    write(tmp.path(), "outside.js", APP_JS);
    fs::remove_file(dir.join("assets/app.js")).unwrap();
    if std::os::windows::fs::symlink_file(&target, dir.join("assets/app.js")).is_err() {
        eprintln!("skipping: cannot create symbolic links here");
        return;
    }
    assert_eq!(
        code(verify_bundle_dir(&dir, &trust(1))),
        "unsupported_file_type"
    );
}
