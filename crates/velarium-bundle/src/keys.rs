use std::collections::BTreeMap;
use std::fmt;

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::Error;
use crate::fields::{hex_decode, hex_encode, AppId};

/// Domain separation for key ids, so a key id can never collide with any
/// other SHA-256 value Velarium computes.
const KEY_ID_CONTEXT: &[u8] = b"velarium.bundle.key.v1\n";

/// Largest key file accepted, checked before parsing.
pub const MAX_KEY_FILE_BYTES: usize = 4096;
/// Most keys one trust root may pin.
pub const MAX_TRUSTED_KEYS: usize = 32;

const KEY_FILE_FORMAT: u64 = 1;
const ALGORITHM: &str = "ed25519";

/// Identifies a public key: the first 16 bytes of
/// `SHA-256("velarium.bundle.key.v1\n" || public key)`, as 32 hex digits.
///
/// It is derived from the key, so it cannot be chosen independently of it.
/// It only selects which pinned key to try; trust always comes from the key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct KeyId([u8; 16]);

impl KeyId {
    fn of(key: &VerifyingKey) -> KeyId {
        let digest = Sha256::new()
            .chain_update(KEY_ID_CONTEXT)
            .chain_update(key.as_bytes())
            .finalize();
        let mut id = [0u8; 16];
        id.copy_from_slice(&digest[..16]);
        KeyId(id)
    }

    pub fn parse(s: &str) -> Result<KeyId, Error> {
        hex_decode::<16>(s)
            .map(KeyId)
            .ok_or_else(|| Error::InvalidKey("key id must be 32 lowercase hex digits".into()))
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex_encode(&self.0))
    }
}

impl fmt::Debug for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyId({self})")
    }
}

impl TryFrom<String> for KeyId {
    type Error = Error;
    fn try_from(s: String) -> Result<KeyId, Error> {
        KeyId::parse(&s)
    }
}

impl From<KeyId> for String {
    fn from(id: KeyId) -> String {
        id.to_string()
    }
}

/// An Ed25519 public key that may verify bundle signatures.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicKey {
    key: VerifyingKey,
    id: KeyId,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicKeyFile {
    format: u64,
    algorithm: String,
    key_id: KeyId,
    public_key: String,
}

impl PublicKey {
    /// Accepts 32 raw bytes. Points of small order ("weak" keys) are
    /// rejected, since a signature under them can verify for many messages.
    pub fn from_bytes(bytes: &[u8; 32]) -> Result<PublicKey, Error> {
        let key = VerifyingKey::from_bytes(bytes)
            .map_err(|_| Error::InvalidKey("not a valid Ed25519 point".into()))?;
        if key.is_weak() {
            return Err(Error::InvalidKey("weak Ed25519 public key".into()));
        }
        Ok(PublicKey {
            id: KeyId::of(&key),
            key,
        })
    }

    pub fn id(&self) -> KeyId {
        self.id
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.key.to_bytes()
    }

    /// Parses a public key file. The file's `key_id` must match the key.
    pub fn from_file_bytes(bytes: &[u8]) -> Result<PublicKey, Error> {
        if bytes.len() > MAX_KEY_FILE_BYTES {
            return Err(Error::TooLarge("public key file"));
        }
        let file: PublicKeyFile =
            serde_json::from_slice(bytes).map_err(|e| Error::Malformed(e.to_string()))?;
        if file.format != KEY_FILE_FORMAT || file.algorithm != ALGORITHM {
            return Err(Error::InvalidKey("unsupported key file format".into()));
        }
        let raw = hex_decode::<32>(&file.public_key).ok_or_else(|| {
            Error::InvalidKey("public key must be 64 lowercase hex digits".into())
        })?;
        let key = PublicKey::from_bytes(&raw)?;
        if key.id != file.key_id {
            return Err(Error::InvalidKey("key id does not match the key".into()));
        }
        Ok(key)
    }

    pub fn to_file_bytes(&self) -> Vec<u8> {
        let file = PublicKeyFile {
            format: KEY_FILE_FORMAT,
            algorithm: ALGORITHM.into(),
            key_id: self.id,
            public_key: hex_encode(self.key.as_bytes()),
        };
        let mut out = serde_json::to_vec_pretty(&file).expect("serializes");
        out.push(b'\n');
        out
    }

    pub(crate) fn verify(&self, message: &[u8], signature: &[u8; 64]) -> bool {
        let signature = ed25519_dalek::Signature::from_bytes(signature);
        // verify_strict rejects non-canonical and small-order components,
        // so a valid signature cannot be mauled into a second valid one.
        self.key.verify_strict(message, &signature).is_ok()
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.id)
    }
}

/// An Ed25519 signing key. It is zeroized on drop, has no `Display`, and its
/// `Debug` output shows only the key id.
pub struct SecretKey {
    key: SigningKey,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretKeyFile {
    format: u64,
    algorithm: String,
    key_id: KeyId,
    secret_key: String,
}

impl SecretKey {
    /// Generates a key from the operating system's random number generator.
    pub fn generate() -> Result<SecretKey, Error> {
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::fill(seed.as_mut()).map_err(|_| Error::RandomUnavailable)?;
        Ok(SecretKey::from_seed(&seed))
    }

    /// Builds a key from a 32-byte seed. Use only with a seed from a secure
    /// random source, or with the published test seeds in tests.
    pub fn from_seed(seed: &[u8; 32]) -> SecretKey {
        SecretKey {
            key: SigningKey::from_bytes(seed),
        }
    }

    pub fn public_key(&self) -> PublicKey {
        let key = self.key.verifying_key();
        PublicKey {
            id: KeyId::of(&key),
            key,
        }
    }

    pub(crate) fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }

    pub fn from_file_bytes(bytes: &[u8]) -> Result<SecretKey, Error> {
        if bytes.len() > MAX_KEY_FILE_BYTES {
            return Err(Error::TooLarge("secret key file"));
        }
        let file: SecretKeyFile = serde_json::from_slice(bytes)
            .map_err(|_| Error::InvalidKey("not a Velarium secret key file".into()))?;
        let encoded = Zeroizing::new(file.secret_key);
        if file.format != KEY_FILE_FORMAT || file.algorithm != ALGORITHM {
            return Err(Error::InvalidKey("unsupported key file format".into()));
        }
        let seed = Zeroizing::new(hex_decode::<32>(&encoded).ok_or_else(|| {
            Error::InvalidKey("secret key must be 64 lowercase hex digits".into())
        })?);
        let key = SecretKey::from_seed(&seed);
        if key.public_key().id != file.key_id {
            return Err(Error::InvalidKey("key id does not match the key".into()));
        }
        Ok(key)
    }

    /// The secret key file contents. Callers must write these only to a file
    /// the user named, never to standard output or logs.
    pub fn to_file_bytes(&self) -> Zeroizing<Vec<u8>> {
        #[derive(Serialize)]
        struct Out<'a> {
            format: u64,
            algorithm: &'a str,
            key_id: KeyId,
            secret_key: &'a str,
        }
        let encoded = Zeroizing::new(hex_encode(self.key.as_bytes()));
        // Preallocate so the buffer never reallocates and leaves copies.
        let mut out = Zeroizing::new(Vec::with_capacity(MAX_KEY_FILE_BYTES));
        let file = Out {
            format: KEY_FILE_FORMAT,
            algorithm: ALGORITHM,
            key_id: self.public_key().id,
            secret_key: &encoded,
        };
        serde_json::to_writer_pretty(&mut *out, &file).expect("serializes");
        out.push(b'\n');
        out
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretKey({}, redacted)", self.public_key().id)
    }
}

/// The keys a host pins for one application, and how many of them must sign.
///
/// Trust roots are configured out of band (shipped with the host or its
/// installer). A bundle cannot add or change keys; see ADR 0004 for rotation.
#[derive(Debug, Clone)]
pub struct TrustRoot {
    app_id: AppId,
    keys: BTreeMap<KeyId, PublicKey>,
    threshold: usize,
}

impl TrustRoot {
    pub fn new(app_id: AppId, keys: Vec<PublicKey>, threshold: usize) -> Result<TrustRoot, Error> {
        if keys.is_empty() {
            return Err(Error::InvalidTrustRoot("no keys".into()));
        }
        if keys.len() > MAX_TRUSTED_KEYS {
            return Err(Error::InvalidTrustRoot("too many keys".into()));
        }
        let mut map = BTreeMap::new();
        for key in keys {
            if map.insert(key.id, key).is_some() {
                return Err(Error::InvalidTrustRoot("duplicate key".into()));
            }
        }
        if threshold == 0 || threshold > map.len() {
            return Err(Error::InvalidTrustRoot(
                "threshold must be between 1 and the number of keys".into(),
            ));
        }
        Ok(TrustRoot {
            app_id,
            keys: map,
            threshold,
        })
    }

    pub fn app_id(&self) -> &AppId {
        &self.app_id
    }

    pub fn threshold(&self) -> usize {
        self.threshold
    }

    pub(crate) fn key(&self, id: &KeyId) -> Option<&PublicKey> {
        self.keys.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_files_round_trip() {
        let secret = SecretKey::from_seed(&[7; 32]);
        let public = secret.public_key();
        let parsed = PublicKey::from_file_bytes(&public.to_file_bytes()).unwrap();
        assert_eq!(parsed, public);
        let reparsed = SecretKey::from_file_bytes(&secret.to_file_bytes()).unwrap();
        assert_eq!(reparsed.public_key(), public);
    }

    #[test]
    fn debug_never_shows_secret_material() {
        let secret = SecretKey::from_seed(&[7; 32]);
        let debug = format!("{secret:?}");
        assert!(debug.contains("redacted"));
        assert!(!debug.contains(&hex_encode(&[7; 32])));
    }

    #[test]
    fn key_file_with_wrong_id_is_rejected() {
        let a = SecretKey::from_seed(&[1; 32]).public_key();
        let b = SecretKey::from_seed(&[2; 32]).public_key();
        let text = String::from_utf8(a.to_file_bytes())
            .unwrap()
            .replace(&a.id().to_string(), &b.id().to_string());
        assert_eq!(
            PublicKey::from_file_bytes(text.as_bytes())
                .unwrap_err()
                .code(),
            "invalid_key"
        );
    }

    #[test]
    fn key_file_strictness() {
        let a = SecretKey::from_seed(&[1; 32]).public_key();
        let text = String::from_utf8(a.to_file_bytes()).unwrap();
        let extra = text.replacen('{', "{\"comment\":\"x\",", 1);
        assert_eq!(
            PublicKey::from_file_bytes(extra.as_bytes())
                .unwrap_err()
                .code(),
            "malformed"
        );
        let upper = text.replace(
            &hex_encode(&a.to_bytes()),
            &hex_encode(&a.to_bytes()).to_uppercase(),
        );
        assert!(PublicKey::from_file_bytes(upper.as_bytes()).is_err());
        let alg = text.replace("ed25519", "rsa");
        assert!(PublicKey::from_file_bytes(alg.as_bytes()).is_err());
        assert_eq!(
            PublicKey::from_file_bytes(&vec![b' '; MAX_KEY_FILE_BYTES + 1])
                .unwrap_err()
                .code(),
            "too_large"
        );
        // A secret key file is not a public key file and vice versa.
        let secret = SecretKey::from_seed(&[1; 32]);
        assert!(PublicKey::from_file_bytes(&secret.to_file_bytes()).is_err());
        assert!(SecretKey::from_file_bytes(&a.to_file_bytes()).is_err());
    }

    #[test]
    fn weak_and_invalid_public_keys_are_rejected() {
        // The identity point (small order).
        let mut identity = [0u8; 32];
        identity[0] = 1;
        assert!(PublicKey::from_bytes(&identity).is_err());
        // All-zero encodes a small-order point too.
        assert!(PublicKey::from_bytes(&[0; 32]).is_err());
    }

    #[test]
    fn trust_root_rules() {
        let app = AppId::parse("org.example.app").unwrap();
        let a = SecretKey::from_seed(&[1; 32]).public_key();
        let b = SecretKey::from_seed(&[2; 32]).public_key();
        assert!(TrustRoot::new(app.clone(), vec![], 1).is_err());
        assert!(TrustRoot::new(app.clone(), vec![a.clone()], 0).is_err());
        assert!(TrustRoot::new(app.clone(), vec![a.clone()], 2).is_err());
        assert!(TrustRoot::new(app.clone(), vec![a.clone(), a.clone()], 1).is_err());
        let root = TrustRoot::new(app, vec![a, b], 2).unwrap();
        assert_eq!(root.threshold(), 2);
    }

    #[test]
    fn generated_keys_differ() {
        let a = SecretKey::generate().unwrap().public_key();
        let b = SecretKey::generate().unwrap().public_key();
        assert_ne!(a.id(), b.id());
    }
}
