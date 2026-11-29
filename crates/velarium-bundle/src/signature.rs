use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::fields::{hex_decode, hex_encode};
use crate::keys::{KeyId, SecretKey, TrustRoot};
use crate::manifest::{Manifest, MAX_MANIFEST_BYTES};

/// Prefixed to the manifest bytes before signing, so a bundle signature can
/// never be valid as a signature over anything else Velarium signs later.
pub const SIGNING_CONTEXT: &[u8] = b"velarium.bundle.manifest.v1\n";

/// Largest signature file accepted, checked before parsing.
pub const MAX_SIGNATURE_FILE_BYTES: usize = 16 * 1024;
/// Most signatures one signature file may carry.
pub const MAX_SIGNATURES: usize = 16;

const SIGNATURE_FORMAT: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignatureEntry {
    key_id: KeyId,
    signature: String,
}

/// Detached Ed25519 signatures over one manifest's canonical bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureFile {
    format: u64,
    signatures: Vec<SignatureEntry>,
}

impl Default for SignatureFile {
    fn default() -> SignatureFile {
        SignatureFile {
            format: SIGNATURE_FORMAT,
            signatures: Vec::new(),
        }
    }
}

impl SignatureFile {
    pub fn parse(bytes: &[u8]) -> Result<SignatureFile, Error> {
        if bytes.len() > MAX_SIGNATURE_FILE_BYTES {
            return Err(Error::TooLarge("signature file"));
        }
        let file: SignatureFile =
            serde_json::from_slice(bytes).map_err(|e| Error::Malformed(e.to_string()))?;
        if file.format != SIGNATURE_FORMAT {
            return Err(Error::UnsupportedFormat(file.format));
        }
        if file.signatures.len() > MAX_SIGNATURES {
            return Err(Error::LimitExceeded("signatures"));
        }
        let mut ids = BTreeSet::new();
        for entry in &file.signatures {
            if !ids.insert(entry.key_id) {
                return Err(Error::Malformed(format!(
                    "key {} signs more than once",
                    entry.key_id
                )));
            }
            if hex_decode::<64>(&entry.signature).is_none() {
                return Err(Error::Malformed(
                    "signature must be 128 lowercase hex digits".into(),
                ));
            }
        }
        Ok(file)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec_pretty(self).expect("serializes");
        out.push(b'\n');
        out
    }

    /// The ids of the keys that signed, in file order.
    pub fn key_ids(&self) -> impl Iterator<Item = KeyId> + '_ {
        self.signatures.iter().map(|e| e.key_id)
    }

    /// Adds a signature by `key` over `manifest`. Signing twice with the same
    /// key is an error.
    pub fn add(&mut self, manifest: &Manifest, key: &SecretKey) -> Result<(), Error> {
        let key_id = key.public_key().id();
        if self.signatures.iter().any(|e| e.key_id == key_id) {
            return Err(Error::AlreadyExists(format!("a signature by key {key_id}")));
        }
        if self.signatures.len() >= MAX_SIGNATURES {
            return Err(Error::LimitExceeded("signatures"));
        }
        let signature = key.sign(&signing_message(&manifest.to_canonical_bytes()));
        self.signatures.push(SignatureEntry {
            key_id,
            signature: hex_encode(&signature),
        });
        Ok(())
    }
}

fn signing_message(manifest_bytes: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(SIGNING_CONTEXT.len() + manifest_bytes.len());
    message.extend_from_slice(SIGNING_CONTEXT);
    message.extend_from_slice(manifest_bytes);
    message
}

/// Verifies signatures before parsing the manifest, then parses it and
/// checks it belongs to the trust root's application.
///
/// Order, stopping at the first failure:
///
/// 1. size bounds on both inputs;
/// 2. strict signature file parsing;
/// 3. at least `threshold` distinct pinned keys must have a valid strict
///    Ed25519 signature over `SIGNING_CONTEXT || manifest_bytes`. Entries
///    from unknown keys, and invalid entries, are not counted;
/// 4. strict, canonical manifest parsing;
/// 5. the manifest's `app_id` must equal the trust root's.
///
/// This does not look at files or expiry: see [`crate::verify_bundle_dir`]
/// and [`crate::check_update`].
pub fn verify_manifest(
    trust: &TrustRoot,
    manifest_bytes: &[u8],
    signature_bytes: &[u8],
) -> Result<Manifest, Error> {
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(Error::TooLarge("manifest"));
    }
    let signatures = SignatureFile::parse(signature_bytes)?;
    let message = signing_message(manifest_bytes);
    let valid = signatures
        .signatures
        .iter()
        .filter(|entry| {
            let Some(key) = trust.key(&entry.key_id) else {
                return false;
            };
            let raw = hex_decode::<64>(&entry.signature).expect("checked at parse");
            key.verify(&message, &raw)
        })
        .count();
    // Entries are unique per key id, so `valid` counts distinct keys.
    if valid < trust.threshold() {
        return Err(Error::Untrusted);
    }
    let manifest = Manifest::parse(manifest_bytes)?;
    if manifest.app_id() != trust.app_id() {
        return Err(Error::WrongApp {
            expected: trust.app_id().to_string(),
            found: manifest.app_id().to_string(),
        });
    }
    Ok(manifest)
}
