use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::fields::{
    AppId, AppOrigin, BundlePath, CapabilityName, Sha256Digest, Timestamp, Version,
};

/// The manifest format this crate reads and writes.
pub const FORMAT_VERSION: u64 = 1;

/// Largest manifest accepted, checked before parsing.
pub const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
/// Most files one bundle may list.
pub const MAX_FILES: usize = 10_000;
/// Largest single file. Matches the host's per-file serving limit.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest total of all listed file sizes.
pub const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Most capabilities one bundle may request.
pub const MAX_CAPABILITIES: usize = 64;

/// One file in a bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileEntry {
    pub path: BundlePath,
    pub size: u64,
    pub sha256: Sha256Digest,
}

/// The fields a publisher chooses. [`Manifest::new`] validates them, sorts
/// the lists and checks every cross-field rule.
#[derive(Debug, Clone)]
pub struct ManifestFields {
    pub app_id: AppId,
    pub version: Version,
    pub origin: AppOrigin,
    pub entry: BundlePath,
    pub expires: Timestamp,
    pub capabilities: Vec<CapabilityName>,
    pub files: Vec<FileEntry>,
}

/// A validated bundle manifest (format 1).
///
/// Its only byte representation is [`Manifest::to_canonical_bytes`]; parsing
/// rejects any other spelling, so the signed bytes and the parsed meaning
/// cannot diverge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Manifest {
    format: u64,
    app_id: AppId,
    version: Version,
    origin: AppOrigin,
    entry: BundlePath,
    expires: Timestamp,
    capabilities: Vec<CapabilityName>,
    files: Vec<FileEntry>,
}

impl Manifest {
    pub fn new(mut fields: ManifestFields) -> Result<Manifest, Error> {
        fields.files.sort_by(|a, b| a.path.cmp(&b.path));
        fields.capabilities.sort();
        let manifest = Manifest {
            format: FORMAT_VERSION,
            app_id: fields.app_id,
            version: fields.version,
            origin: fields.origin,
            entry: fields.entry,
            expires: fields.expires,
            capabilities: fields.capabilities,
            files: fields.files,
        };
        manifest.validate()?;
        Ok(manifest)
    }

    /// Strictly parses manifest bytes. Unknown, missing or duplicate fields,
    /// unsorted lists, broken limits and non-canonical spellings are all
    /// errors.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, Error> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(Error::TooLarge("manifest"));
        }
        // Read the format first so a future format gets a clear error rather
        // than a schema mismatch.
        #[derive(Deserialize)]
        struct FormatOnly {
            format: serde_json::Value,
        }
        let probe: FormatOnly =
            serde_json::from_slice(bytes).map_err(|e| Error::Malformed(e.to_string()))?;
        match probe.format.as_u64() {
            Some(FORMAT_VERSION) => {}
            Some(other) => return Err(Error::UnsupportedFormat(other)),
            None => return Err(Error::Malformed("format must be an integer".into())),
        }
        let raw: RawManifest =
            serde_json::from_slice(bytes).map_err(|e| Error::Malformed(e.to_string()))?;
        let manifest = raw.into_manifest()?;
        manifest.validate()?;
        if manifest.to_canonical_bytes() != bytes {
            return Err(Error::NotCanonical);
        }
        Ok(manifest)
    }

    /// The exact bytes that are signed: pretty-printed JSON with two-space
    /// indentation, fields in schema order, lists sorted, and one trailing
    /// newline.
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec_pretty(self).expect("manifest serializes");
        out.push(b'\n');
        out
    }

    fn validate(&self) -> Result<(), Error> {
        if self.format != FORMAT_VERSION {
            return Err(Error::UnsupportedFormat(self.format));
        }
        if self.capabilities.len() > MAX_CAPABILITIES {
            return Err(Error::LimitExceeded("capabilities"));
        }
        if !self.capabilities.windows(2).all(|w| w[0] < w[1]) {
            return Err(Error::NotSorted("capabilities"));
        }
        if self.files.is_empty() {
            return Err(Error::InvalidEntry(self.entry.to_string()));
        }
        if self.files.len() > MAX_FILES {
            return Err(Error::LimitExceeded("files"));
        }
        let mut total: u64 = 0;
        for file in &self.files {
            if file.size > MAX_FILE_BYTES {
                return Err(Error::LimitExceeded("file size"));
            }
            total += file.size;
        }
        if total > MAX_TOTAL_BYTES {
            return Err(Error::LimitExceeded("total size"));
        }
        // Duplicate paths fall out of the ordering check.
        if !self.files.windows(2).all(|w| w[0].path < w[1].path) {
            return Err(
                match self.files.windows(2).find(|w| w[0].path == w[1].path) {
                    Some(w) => Error::PathConflict(w[0].path.to_string()),
                    None => Error::NotSorted("files"),
                },
            );
        }
        check_conflicts(&self.files)?;
        if !self.files.iter().any(|f| f.path == self.entry) {
            return Err(Error::InvalidEntry(self.entry.to_string()));
        }
        Ok(())
    }

    pub fn app_id(&self) -> &AppId {
        &self.app_id
    }
    pub fn version(&self) -> Version {
        self.version
    }
    pub fn origin(&self) -> &AppOrigin {
        &self.origin
    }
    pub fn entry(&self) -> &BundlePath {
        &self.entry
    }
    pub fn expires(&self) -> Timestamp {
        self.expires
    }
    pub fn capabilities(&self) -> &[CapabilityName] {
        &self.capabilities
    }
    pub fn files(&self) -> &[FileEntry] {
        &self.files
    }

    /// The ADR 0002 policy this bundle asks for: each requested capability
    /// granted to the bundle's origin. A host may grant less; it must never
    /// grant more on the bundle's behalf.
    pub fn requested_policy(&self) -> velarium_ipc::Policy {
        let origin = self.origin.to_ipc();
        self.capabilities
            .iter()
            .fold(velarium_ipc::Policy::new(), |p, c| {
                p.grant(origin.clone(), c.to_ipc())
            })
    }
}

/// The wire schema, with strings left unparsed so each field's own error
/// code survives (serde would fold them all into one message).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    format: u64,
    app_id: String,
    version: String,
    origin: String,
    entry: String,
    expires: String,
    capabilities: Vec<String>,
    files: Vec<RawFileEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFileEntry {
    path: String,
    size: u64,
    sha256: String,
}

impl RawManifest {
    fn into_manifest(self) -> Result<Manifest, Error> {
        if self.capabilities.len() > MAX_CAPABILITIES {
            return Err(Error::LimitExceeded("capabilities"));
        }
        if self.files.len() > MAX_FILES {
            return Err(Error::LimitExceeded("files"));
        }
        Ok(Manifest {
            format: self.format,
            app_id: AppId::parse(&self.app_id)?,
            version: Version::parse(&self.version)?,
            origin: AppOrigin::parse(&self.origin)?,
            entry: BundlePath::parse(&self.entry)?,
            expires: Timestamp::parse(&self.expires)?,
            capabilities: self
                .capabilities
                .iter()
                .map(|c| CapabilityName::parse(c))
                .collect::<Result<_, _>>()?,
            files: self
                .files
                .into_iter()
                .map(|f| {
                    Ok(FileEntry {
                        path: BundlePath::parse(&f.path)?,
                        size: f.size,
                        sha256: Sha256Digest::parse(&f.sha256)?,
                    })
                })
                .collect::<Result<_, Error>>()?,
        })
    }
}

/// Rejects paths that would be the same file on a case-insensitive file
/// system, and files that are also used as a directory (`a` and `a/b`).
fn check_conflicts(files: &[FileEntry]) -> Result<(), Error> {
    let mut seen_files = BTreeSet::new();
    let mut seen_dirs = BTreeSet::new();
    for file in files {
        let folded = file.path.as_str().to_ascii_lowercase();
        if !seen_files.insert(folded.clone()) || seen_dirs.contains(&folded) {
            return Err(Error::PathConflict(file.path.to_string()));
        }
        let mut prefix = String::new();
        let segments: Vec<&str> = folded.split('/').collect();
        for segment in &segments[..segments.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(segment);
            if seen_files.contains(&prefix) {
                return Err(Error::PathConflict(file.path.to_string()));
            }
            seen_dirs.insert(prefix.clone());
        }
    }
    Ok(())
}
