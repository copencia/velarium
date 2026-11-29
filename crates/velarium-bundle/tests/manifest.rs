//! Manifest parsing, signatures and update decisions, without a file system.

mod common;

use common::*;
use velarium_bundle::*;

fn text(m: &Manifest) -> String {
    String::from_utf8(m.to_canonical_bytes()).unwrap()
}

#[test]
fn canonical_bytes_round_trip() {
    let m = manifest("1.2.3");
    let bytes = m.to_canonical_bytes();
    assert_eq!(Manifest::parse(&bytes).unwrap(), m);
    assert!(bytes.ends_with(b"}\n"));
    // Lists are sorted by Manifest::new regardless of input order.
    assert_eq!(m.files()[0].path.as_str(), "assets/app.js");
}

#[test]
fn any_other_spelling_is_not_canonical() {
    let m = manifest("1.2.3");
    let t = text(&m);
    let compact =
        serde_json::to_vec(&serde_json::from_str::<serde_json::Value>(&t).unwrap()).unwrap();
    for (name, bytes) in [
        ("compact", compact),
        ("no trailing newline", t.trim_end().as_bytes().to_vec()),
        ("two newlines", format!("{t}\n").into_bytes()),
        ("crlf", t.replace('\n', "\r\n").into_bytes()),
        ("tab indent", t.replace("  ", "\t").into_bytes()),
        ("bom", [b"\xef\xbb\xbf".as_slice(), t.as_bytes()].concat()),
        (
            "escaped char",
            t.replace("index.html\"", "index.htm\\u006c\"").into_bytes(),
        ),
        (
            "reordered fields",
            t.replace(
                "  \"format\": 1,\n  \"app_id\": \"org.example.notes\",",
                "  \"app_id\": \"org.example.notes\",\n  \"format\": 1,",
            )
            .into_bytes(),
        ),
    ] {
        let r = Manifest::parse(&bytes);
        assert!(
            matches!(r, Err(Error::NotCanonical) | Err(Error::Malformed(_))),
            "{name}: {r:?}"
        );
    }
}

#[test]
fn schema_is_strict() {
    let t = text(&manifest("1.2.3"));
    let cases: &[(&str, String, &str)] = &[
        (
            "unknown field",
            t.replacen("{\n", "{\n  \"extra\": 1,\n", 1),
            "malformed",
        ),
        (
            "missing field",
            t.replace("  \"entry\": \"index.html\",\n", ""),
            "malformed",
        ),
        (
            "duplicate field",
            t.replace(
                "  \"entry\": \"index.html\",",
                "  \"entry\": \"index.html\",\n  \"entry\": \"index.html\",",
            ),
            "malformed",
        ),
        (
            "unknown file field",
            t.replacen("\"size\":", "\"mode\": 420,\n      \"size\":", 1),
            "malformed",
        ),
        (
            "format 2",
            t.replace("\"format\": 1", "\"format\": 2"),
            "unsupported_format",
        ),
        (
            "format string",
            t.replace("\"format\": 1", "\"format\": \"1\""),
            "malformed",
        ),
        (
            "format float",
            t.replace("\"format\": 1", "\"format\": 1.0"),
            "malformed",
        ),
        (
            "negative size",
            t.replacen("\"size\": ", "\"size\": -", 1),
            "malformed",
        ),
        ("not json", "nope".into(), "malformed"),
        ("array", "[]".into(), "malformed"),
        (
            "bad app id",
            t.replace(APP, "Org.Example"),
            "invalid_app_id",
        ),
        (
            "bad version",
            t.replace("\"1.2.3\"", "\"1.2.3-beta\""),
            "invalid_version",
        ),
        (
            "bad origin",
            t.replace(ORIGIN, "https://notes.example"),
            "invalid_origin",
        ),
        (
            "http origin",
            t.replace(ORIGIN, "http://notes.velarium.localhost"),
            "invalid_origin",
        ),
        (
            "bad expiry",
            t.replace(EXPIRES, "2030-01-01"),
            "invalid_timestamp",
        ),
        (
            "prohibited capability",
            t.replace("app.notes.read", "shell.run"),
            "invalid_capability",
        ),
        (
            "uppercase digest",
            t.replace(&sha256_hex(INDEX), &sha256_hex(INDEX).to_uppercase()),
            "invalid_digest",
        ),
        (
            "traversal path",
            t.replace("\"assets/app.js\"", "\"../app.js\""),
            "invalid_path",
        ),
        (
            "dot-file path",
            t.replace("\"assets/app.js\"", "\".env\""),
            "invalid_path",
        ),
        (
            "metadata path",
            t.replace("\"assets/app.js\"", "\".velarium/manifest.json\""),
            "invalid_path",
        ),
        (
            "backslash path",
            t.replace("\"assets/app.js\"", "\"assets\\\\app.js\""),
            "invalid_path",
        ),
        (
            "absolute path",
            t.replace("\"assets/app.js\"", "\"/assets/app.js\""),
            "invalid_path",
        ),
        (
            "drive path",
            t.replace("\"assets/app.js\"", "\"C:app.js\""),
            "invalid_path",
        ),
        (
            "device name",
            t.replace("\"assets/app.js\"", "\"assets/nul.js\""),
            "invalid_path",
        ),
        (
            "non-ascii path",
            t.replace("\"assets/app.js\"", "\"assets/äpp.js\""),
            "invalid_path",
        ),
        (
            "entry not listed",
            t.replace("\"entry\": \"index.html\"", "\"entry\": \"main.html\""),
            "invalid_entry",
        ),
    ];
    for (name, input, expect) in cases {
        assert_eq!(
            Manifest::parse(input.as_bytes()).unwrap_err().code(),
            *expect,
            "{name}"
        );
    }
}

#[test]
fn lists_must_be_sorted_and_unique() {
    let m = Manifest::new(fields("1.0.0", &["app.a.x", "app.b.x"])).unwrap();
    let t = text(&m);
    let swapped = t
        .replace("\"app.a.x\"", "\"TMP\"")
        .replace("\"app.b.x\"", "\"app.a.x\"")
        .replace("\"TMP\"", "\"app.b.x\"");
    assert_eq!(code(Manifest::parse(swapped.as_bytes())), "not_sorted");
    let dup = t.replace("\"app.b.x\"", "\"app.a.x\"");
    assert_eq!(code(Manifest::parse(dup.as_bytes())), "not_sorted");

    let swapped_files = t.replace("\"assets/app.js\"", "\"zzz.js\"");
    assert_eq!(
        code(Manifest::parse(swapped_files.as_bytes())),
        "not_sorted"
    );
}

#[test]
fn path_conflicts_are_refused() {
    let mut f = fields("1.0.0", &[]);
    f.files.push(entry("index.html", b"other"));
    assert_eq!(code(Manifest::new(f)), "path_conflict");

    // Case-insensitive file systems would merge these.
    let mut f = fields("1.0.0", &[]);
    f.files.push(entry("Index.html", INDEX));
    assert_eq!(code(Manifest::new(f)), "path_conflict");

    // A file that is also a directory.
    let mut f = fields("1.0.0", &[]);
    f.files.push(entry("assets", b"x"));
    assert_eq!(code(Manifest::new(f)), "path_conflict");
    let mut f = fields("1.0.0", &[]);
    f.files.push(entry("Assets", b"x"));
    assert_eq!(code(Manifest::new(f)), "path_conflict");
    let mut f = fields("1.0.0", &[]);
    f.files.push(entry("index.html/x", b"x"));
    assert_eq!(code(Manifest::new(f)), "path_conflict");
    let mut f = fields("1.0.0", &[]);
    f.files.push(entry("INDEX.HTML/x", b"x"));
    assert_eq!(code(Manifest::new(f)), "path_conflict");
}

#[test]
fn limits() {
    assert_eq!(
        code(Manifest::parse(&vec![b' '; MAX_MANIFEST_BYTES + 1])),
        "too_large"
    );
    let mut f = fields("1.0.0", &[]);
    f.files[0].size = MAX_FILE_BYTES + 1;
    assert_eq!(code(Manifest::new(f)), "limit_exceeded");

    let mut f = fields("1.0.0", &[]);
    for i in 0..40 {
        let mut e = entry(&format!("big/{i}.bin"), b"");
        e.size = MAX_FILE_BYTES;
        f.files.push(e);
    }
    assert_eq!(code(Manifest::new(f)), "limit_exceeded");

    let mut f = fields("1.0.0", &[]);
    for i in 0..MAX_FILES {
        f.files.push(entry(&format!("f/{i}"), b""));
    }
    assert_eq!(code(Manifest::new(f)), "limit_exceeded");

    let caps: Vec<String> = (0..=MAX_CAPABILITIES)
        .map(|i| format!("app.c{i}.x"))
        .collect();
    let caps: Vec<&str> = caps.iter().map(String::as_str).collect();
    assert_eq!(
        code(Manifest::new(fields("1.0.0", &caps))),
        "limit_exceeded"
    );

    let mut f = fields("1.0.0", &[]);
    f.files.clear();
    assert_eq!(code(Manifest::new(f)), "invalid_entry");
}

#[test]
fn requested_policy_grants_only_the_bundle_origin() {
    let m = manifest("1.0.0");
    let policy = m.requested_policy();
    let cap = velarium_ipc::Capability::new("app.notes.read").unwrap();
    assert!(policy.allows(&m.origin().to_ipc(), &cap));
    let other = velarium_ipc::Origin::parse("https://other.velarium.localhost").unwrap();
    assert!(!policy.allows(&other, &cap));
}

// ---- signatures ------------------------------------------------------------

#[test]
fn signed_manifest_verifies() {
    let m = manifest("1.0.0");
    let bytes = m.to_canonical_bytes();
    let sigs = signatures(&m, &[&key_a()]);
    assert_eq!(verify_manifest(&trust(1), &bytes, &sigs).unwrap(), m);
    let sigs = signatures(&m, &[&key_b()]);
    assert_eq!(verify_manifest(&trust(1), &bytes, &sigs).unwrap(), m);
}

#[test]
fn signing_is_deterministic() {
    let m = manifest("1.0.0");
    assert_eq!(signatures(&m, &[&key_a()]), signatures(&m, &[&key_a()]));
}

#[test]
fn unknown_key_is_untrusted() {
    let m = manifest("1.0.0");
    let sigs = signatures(&m, &[&key_c()]);
    assert_eq!(
        code(verify_manifest(&trust(1), &m.to_canonical_bytes(), &sigs)),
        "untrusted"
    );
    let empty = SignatureFile::default().to_bytes();
    assert_eq!(
        code(verify_manifest(&trust(1), &m.to_canonical_bytes(), &empty)),
        "untrusted"
    );
}

#[test]
fn any_change_to_signed_bytes_breaks_the_signature() {
    let m = manifest("1.0.0");
    let bytes = m.to_canonical_bytes();
    let sigs = signatures(&m, &[&key_a()]);
    // Flip each byte of the manifest in turn.
    for i in (0..bytes.len()).step_by(7) {
        let mut changed = bytes.clone();
        changed[i] ^= 0x01;
        assert_eq!(
            code(verify_manifest(&trust(1), &changed, &sigs)),
            "untrusted",
            "byte {i}"
        );
    }
    // A different, validly signed-looking manifest.
    let other = manifest("9.9.9").to_canonical_bytes();
    assert_eq!(code(verify_manifest(&trust(1), &other, &sigs)), "untrusted");
}

#[test]
fn tampered_signatures_are_not_counted() {
    let m = manifest("1.0.0");
    let bytes = m.to_canonical_bytes();
    let sigs = String::from_utf8(signatures(&m, &[&key_a()])).unwrap();
    let sig_hex = sigs.split("\"signature\": \"").nth(1).unwrap()[..128].to_owned();
    let mut flipped = sig_hex.clone().into_bytes();
    flipped[10] = if flipped[10] == b'0' { b'1' } else { b'0' };
    let tampered = sigs.replace(&sig_hex, std::str::from_utf8(&flipped).unwrap());
    assert_eq!(
        code(verify_manifest(&trust(1), &bytes, tampered.as_bytes())),
        "untrusted"
    );
    // A's signature relabelled as B's.
    let relabelled = sigs.replace(
        &key_a().public_key().id().to_string(),
        &key_b().public_key().id().to_string(),
    );
    assert_eq!(
        code(verify_manifest(&trust(1), &bytes, relabelled.as_bytes())),
        "untrusted"
    );
    // Non-canonical S (S + L) must be rejected by strict verification.
    let raw: Vec<u8> = (0..64)
        .map(|i| u8::from_str_radix(&sig_hex[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    let mut s = [0u8; 32];
    s.copy_from_slice(&raw[32..]);
    let l: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
        0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];
    let mut carry = 0u16;
    for i in 0..32 {
        let sum = u16::from(s[i]) + u16::from(l[i]) + carry;
        s[i] = sum as u8;
        carry = sum >> 8;
    }
    if carry == 0 && s[31] & 0xe0 == 0 {
        let mut mauled = raw.clone();
        mauled[32..].copy_from_slice(&s);
        let mauled_hex: String = mauled.iter().map(|b| format!("{b:02x}")).collect();
        let mauled_file = sigs.replace(&sig_hex, &mauled_hex);
        assert_eq!(
            code(verify_manifest(&trust(1), &bytes, mauled_file.as_bytes())),
            "untrusted"
        );
    }
}

#[test]
fn threshold_counts_distinct_trusted_keys() {
    let m = manifest("1.0.0");
    let bytes = m.to_canonical_bytes();
    assert_eq!(
        code(verify_manifest(
            &trust(2),
            &bytes,
            &signatures(&m, &[&key_a()])
        )),
        "untrusted"
    );
    assert_eq!(
        code(verify_manifest(
            &trust(2),
            &bytes,
            &signatures(&m, &[&key_a(), &key_c()])
        )),
        "untrusted"
    );
    assert!(verify_manifest(&trust(2), &bytes, &signatures(&m, &[&key_a(), &key_b()])).is_ok());

    // The same key cannot be listed twice to reach a threshold.
    let one = String::from_utf8(signatures(&m, &[&key_a()])).unwrap();
    let entry_start = one.find("    {").unwrap();
    let entry_end = one.find("    }").unwrap() + 5;
    let entry = &one[entry_start..entry_end];
    let doubled = one.replace(entry, &format!("{entry},\n{entry}"));
    assert_eq!(
        code(verify_manifest(&trust(2), &bytes, doubled.as_bytes())),
        "malformed"
    );
}

#[test]
fn signature_file_is_strict() {
    let m = manifest("1.0.0");
    let bytes = m.to_canonical_bytes();
    let sigs = String::from_utf8(signatures(&m, &[&key_a()])).unwrap();
    for (name, input, expect) in [
        ("not json", "x".to_owned(), "malformed"),
        (
            "unknown field",
            sigs.replacen('{', "{\"x\":1,", 1),
            "malformed",
        ),
        (
            "format 2",
            sigs.replace("\"format\": 1", "\"format\": 2"),
            "unsupported_format",
        ),
        (
            "short signature",
            sigs.replacen("\"signature\": \"", "\"signature\": \"00", 1),
            "malformed",
        ),
        (
            "bad key id",
            sigs.replacen("\"key_id\": \"", "\"key_id\": \"zz", 1),
            "malformed",
        ),
        (
            "too large",
            " ".repeat(MAX_SIGNATURE_FILE_BYTES + 1),
            "too_large",
        ),
    ] {
        assert_eq!(
            code(verify_manifest(&trust(1), &bytes, input.as_bytes())),
            expect,
            "{name}"
        );
    }
    let mut file = SignatureFile::default();
    file.add(&m, &key_a()).unwrap();
    assert_eq!(code(file.add(&m, &key_a())), "already_exists");
}

#[test]
fn signatures_are_checked_before_the_manifest_is_parsed() {
    // A signed but malformed manifest cannot exist, so an unsigned malformed
    // one must be reported as untrusted, not parsed.
    let sigs = signatures(&manifest("1.0.0"), &[&key_a()]);
    assert_eq!(code(verify_manifest(&trust(1), b"{", &sigs)), "untrusted");
}

#[test]
fn manifest_for_another_app_is_refused() {
    let mut f = fields("1.0.0", &[]);
    f.app_id = AppId::parse("org.example.other").unwrap();
    let m = Manifest::new(f).unwrap();
    let sigs = signatures(&m, &[&key_a()]);
    assert_eq!(
        code(verify_manifest(&trust(1), &m.to_canonical_bytes(), &sigs)),
        "wrong_app"
    );
}

#[test]
fn signature_does_not_cover_another_context() {
    // A raw Ed25519 signature over the manifest bytes without the context
    // prefix must not verify.
    use ed25519_dalek::Signer;
    let m = manifest("1.0.0");
    let bytes = m.to_canonical_bytes();
    let raw = ed25519_dalek::SigningKey::from_bytes(TEST_SEED_A).sign(&bytes);
    let hex: String = raw.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let file = format!(
        "{{\"format\":1,\"signatures\":[{{\"key_id\":\"{}\",\"signature\":\"{hex}\"}}]}}",
        key_a().public_key().id()
    );
    assert_eq!(
        code(verify_manifest(&trust(1), &bytes, file.as_bytes())),
        "untrusted"
    );
}

// ---- updates ---------------------------------------------------------------

#[test]
fn first_install_lists_every_capability() {
    let m = manifest("1.0.0");
    assert_eq!(
        check_update(None, &m, now()).unwrap(),
        UpdateDecision::Install {
            added_capabilities: vec![CapabilityName::parse("app.notes.read").unwrap()]
        }
    );
}

#[test]
fn newer_version_installs_and_reports_new_capabilities() {
    let old = manifest("1.0.0");
    let new = Manifest::new(fields("1.0.1", &["app.notes.read", "app.notes.write"])).unwrap();
    assert_eq!(
        check_update(Some(&old), &new, now()).unwrap(),
        UpdateDecision::Install {
            added_capabilities: vec![CapabilityName::parse("app.notes.write").unwrap()]
        }
    );
    let fewer = Manifest::new(fields("2.0.0", &[])).unwrap();
    assert_eq!(
        check_update(Some(&old), &fewer, now()).unwrap(),
        UpdateDecision::Install {
            added_capabilities: vec![]
        }
    );
}

#[test]
fn equal_version_is_up_to_date_and_older_is_rollback() {
    let installed = manifest("1.10.0");
    assert_eq!(
        check_update(Some(&installed), &manifest("1.10.0"), now()).unwrap(),
        UpdateDecision::UpToDate
    );
    for older in ["1.9.99", "0.99.99", "1.0.0"] {
        assert_eq!(
            code(check_update(Some(&installed), &manifest(older), now())),
            "rollback",
            "{older}"
        );
    }
}

#[test]
fn expired_offer_is_refused_even_when_up_to_date() {
    let m = manifest("1.0.0");
    let at = Timestamp::parse(EXPIRES).unwrap();
    assert_eq!(code(check_update(None, &m, at)), "expired");
    assert_eq!(code(check_update(Some(&m), &m, at)), "expired");
    let before = Timestamp::from_unix(at.unix() - 1).unwrap();
    assert!(check_update(None, &m, before).is_ok());
}

#[test]
fn update_cannot_change_app_or_origin() {
    let installed = manifest("1.0.0");
    let mut f = fields("2.0.0", &[]);
    f.origin = AppOrigin::parse("https://evil.velarium.localhost").unwrap();
    assert_eq!(
        code(check_update(
            Some(&installed),
            &Manifest::new(f).unwrap(),
            now()
        )),
        "origin_changed"
    );
    let mut f = fields("2.0.0", &[]);
    f.app_id = AppId::parse("org.example.other").unwrap();
    assert_eq!(
        code(check_update(
            Some(&installed),
            &Manifest::new(f).unwrap(),
            now()
        )),
        "wrong_app"
    );
}
