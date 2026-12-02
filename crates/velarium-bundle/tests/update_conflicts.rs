mod common;

use common::*;
use velarium_bundle::*;

#[test]
fn same_version_requires_identical_manifest() {
    let installed = manifest("1.2.3");
    assert_eq!(
        check_update(Some(&installed), &installed, now()),
        Ok(UpdateDecision::UpToDate)
    );

    let changed_caps = Manifest::new(fields("1.2.3", &[])).unwrap();
    assert_eq!(
        code(check_update(Some(&installed), &changed_caps, now())),
        "version_conflict"
    );

    let mut changed_file = fields("1.2.3", &["app.notes.read"]);
    changed_file.files[0] = entry("index.html", b"changed content");
    let changed_file = Manifest::new(changed_file).unwrap();
    assert_eq!(
        code(check_update(Some(&installed), &changed_file, now())),
        "version_conflict"
    );

    let mut changed_expiry = fields("1.2.3", &["app.notes.read"]);
    changed_expiry.expires = Timestamp::parse("2031-01-01T00:00:00Z").unwrap();
    let changed_expiry = Manifest::new(changed_expiry).unwrap();
    assert_eq!(
        code(check_update(Some(&installed), &changed_expiry, now())),
        "version_conflict"
    );
}

#[test]
fn same_version_cannot_change_origin() {
    let installed = manifest("1.2.3");
    let mut changed = fields("1.2.3", &["app.notes.read"]);
    changed.origin = AppOrigin::parse("https://other.velarium.localhost").unwrap();
    let changed = Manifest::new(changed).unwrap();
    assert_eq!(
        code(check_update(Some(&installed), &changed, now())),
        "origin_changed"
    );
}
