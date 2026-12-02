//! Versioned application bundles with signed manifests, and the checks a
//! host makes before installing or updating one.
//!
//! A bundle is a directory of application files plus `.velarium/manifest.json`
//! (what the files are, which app and version they belong to, the origin
//! they are served at and the capabilities they request) and
//! `.velarium/signatures.json` (detached Ed25519 signatures over the
//! manifest's canonical bytes).
//!
//! A host installs or updates a bundle only if, in order:
//!
//! 1. enough pinned keys for the app signed the manifest
//!    ([`verify_manifest`]);
//! 2. the manifest parses strictly and canonically and names the expected
//!    app;
//! 3. the directory holds exactly the listed files with the listed sizes
//!    and SHA-256 digests, and nothing else ([`verify_bundle_dir`]);
//! 4. the offer has not expired, is not older than what is installed and
//!    keeps the same origin ([`check_update`]).
//!
//! This crate does not depend on Servo. See
//! `docs/adr/0004-bundles-and-signed-updates.md` for the design record and
//! the threats it does and does not cover.

mod bundle;
mod error;
mod fields;
mod keys;
mod manifest;
mod signature;
mod update;

pub use bundle::{
    pack_dir, sign_bundle_dir, verify_bundle_dir, write_public_key_file, write_secret_key_file,
    PackOptions, MANIFEST_FILE, META_DIR, SIGNATURES_FILE,
};
pub use error::Error;
pub use fields::{
    AppId, AppOrigin, BundlePath, CapabilityName, Sha256Digest, Timestamp, Version, ORIGIN_SUFFIX,
};
pub use keys::{KeyId, PublicKey, SecretKey, TrustRoot, MAX_KEY_FILE_BYTES, MAX_TRUSTED_KEYS};
pub use manifest::{
    FileEntry, Manifest, ManifestFields, FORMAT_VERSION, MAX_CAPABILITIES, MAX_FILES,
    MAX_FILE_BYTES, MAX_MANIFEST_BYTES, MAX_TOTAL_BYTES,
};
pub use signature::{
    verify_manifest, SignatureFile, MAX_SIGNATURES, MAX_SIGNATURE_FILE_BYTES, SIGNING_CONTEXT,
};
pub use update::{check_update, UpdateDecision};
