//! Bundles on disk: packing, signing and verifying a directory.
//!
//! ```text
//! <bundle>/
//!   .velarium/manifest.json     canonical manifest (the signed bytes)
//!   .velarium/signatures.json   detached signatures
//!   index.html, assets/...      application files, every one listed
//! ```
//!
//! The metadata lives in a dot-directory, which the host's app origin never
//! serves (ADR 0003), so the directory can be mounted as is.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{io, Error};
use crate::fields::{
    AppId, AppOrigin, BundlePath, CapabilityName, Sha256Digest, Timestamp, Version,
};
use crate::keys::{SecretKey, TrustRoot};
use crate::manifest::{
    FileEntry, Manifest, ManifestFields, MAX_FILES, MAX_FILE_BYTES, MAX_MANIFEST_BYTES,
};
use crate::signature::{verify_manifest, SignatureFile, MAX_SIGNATURE_FILE_BYTES};

/// The bundle's metadata directory.
pub const META_DIR: &str = ".velarium";
/// The manifest's file name inside [`META_DIR`].
pub const MANIFEST_FILE: &str = "manifest.json";
/// The signature file's name inside [`META_DIR`].
pub const SIGNATURES_FILE: &str = "signatures.json";

const MAX_DEPTH: usize = 32;

/// Everything in a manifest except the file list, which [`pack_dir`] fills
/// in from the directory.
#[derive(Debug, Clone)]
pub struct PackOptions {
    pub app_id: AppId,
    pub version: Version,
    pub origin: AppOrigin,
    pub entry: BundlePath,
    pub expires: Timestamp,
    pub capabilities: Vec<CapabilityName>,
}

/// Copies the application files in `src` into a new directory `out`, hashes
/// them and writes an unsigned manifest. `out` must not exist. `src` must
/// contain only regular files and directories with valid [`BundlePath`]
/// names: dot-files, symbolic links and junctions are refused, not skipped,
/// so nothing is left out silently.
pub fn pack_dir(src: &Path, out: &Path, options: PackOptions) -> Result<Manifest, Error> {
    let found = scan(src, false)?;
    let mut paths = Vec::with_capacity(found.len());
    for (rel, abs) in found {
        paths.push((BundlePath::parse(&rel)?, abs));
    }
    match fs::create_dir(out) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(Error::AlreadyExists(out.display().to_string()))
        }
        Err(e) => return Err(io(out, e)),
    }
    let result = pack_into(out, paths, options);
    if result.is_err() {
        // `out` did not exist before this call, so everything in it is ours.
        let _ = fs::remove_dir_all(out);
    }
    result
}

fn pack_into(
    out: &Path,
    paths: Vec<(BundlePath, PathBuf)>,
    options: PackOptions,
) -> Result<Manifest, Error> {
    let mut files = Vec::with_capacity(paths.len());
    for (path, abs) in paths {
        let dest = native_path(out, &path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
        }
        let mut input = open_regular(&abs)?;
        let mut output = create_new(&dest)?;
        let (size, sha256) = hash_bounded(&mut input, MAX_FILE_BYTES, Some(&mut output))
            .map_err(|e| io(&abs, e))?
            .ok_or(Error::LimitExceeded("file size"))?;
        output.sync_all().map_err(|e| io(&dest, e))?;
        files.push(FileEntry { path, size, sha256 });
    }
    let manifest = Manifest::new(ManifestFields {
        app_id: options.app_id,
        version: options.version,
        origin: options.origin,
        entry: options.entry,
        expires: options.expires,
        capabilities: options.capabilities,
        files,
    })?;
    let meta = out.join(META_DIR);
    fs::create_dir(&meta).map_err(|e| io(&meta, e))?;
    write_new(&meta.join(MANIFEST_FILE), &manifest.to_canonical_bytes())?;
    Ok(manifest)
}

/// Adds a signature by `key` to the bundle in `dir`, after checking that
/// the files match the manifest. Existing signatures by other keys are kept,
/// so a bundle can carry signatures from an old and a new key during
/// rotation. Signing twice with the same key is refused.
pub fn sign_bundle_dir(dir: &Path, key: &SecretKey) -> Result<Manifest, Error> {
    let meta = dir.join(META_DIR);
    let manifest = Manifest::parse(&read_bounded(
        &meta.join(MANIFEST_FILE),
        MAX_MANIFEST_BYTES,
    )?)?;
    check_files(dir, &manifest)?;
    let sig_path = meta.join(SIGNATURES_FILE);
    let mut signatures = match read_bounded(&sig_path, MAX_SIGNATURE_FILE_BYTES) {
        Ok(bytes) => SignatureFile::parse(&bytes)?,
        Err(Error::MissingFile(_)) => SignatureFile::default(),
        Err(e) => return Err(e),
    };
    signatures.add(&manifest, key)?;
    let tmp = meta.join(format!("{SIGNATURES_FILE}.tmp"));
    write_new(&tmp, &signatures.to_bytes())?;
    fs::rename(&tmp, &sig_path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io(&sig_path, e)
    })?;
    Ok(manifest)
}

/// Verifies the bundle in `dir` against `trust`:
///
/// 1. the manifest is signed by the trust root's threshold of pinned keys
///    and is for its application ([`verify_manifest`]);
/// 2. every listed file exists as a regular file with the listed size and
///    SHA-256 digest;
/// 3. nothing else exists: no unlisted file, dot-file, symbolic link or
///    junction anywhere, and nothing in `.velarium` but the manifest and
///    signatures.
///
/// It does not check expiry or versions; pass the result to
/// [`crate::check_update`] before installing it.
///
/// Verification reads the directory as it is now. A host must verify a copy
/// it controls (see ADR 0004), not a directory another process can still
/// change.
pub fn verify_bundle_dir(dir: &Path, trust: &TrustRoot) -> Result<Manifest, Error> {
    let meta = dir.join(META_DIR);
    let manifest_bytes = read_bounded(&meta.join(MANIFEST_FILE), MAX_MANIFEST_BYTES)?;
    let signature_bytes = read_bounded(&meta.join(SIGNATURES_FILE), MAX_SIGNATURE_FILE_BYTES)?;
    let manifest = verify_manifest(trust, &manifest_bytes, &signature_bytes)?;
    check_files(dir, &manifest)?;
    Ok(manifest)
}

/// Checks the directory's files against the manifest's list, exactly.
fn check_files(dir: &Path, manifest: &Manifest) -> Result<(), Error> {
    let found: BTreeMap<String, PathBuf> = scan(dir, true)?.into_iter().collect();
    for entry in manifest.files() {
        if !found.contains_key(entry.path.as_str()) {
            return Err(Error::MissingFile(entry.path.to_string()));
        }
    }
    if found.len() != manifest.files().len() {
        let unlisted = found
            .keys()
            .find(|p| {
                !manifest
                    .files()
                    .iter()
                    .any(|f| f.path.as_str() == p.as_str())
            })
            .expect("more files found than listed");
        return Err(Error::UnlistedFile(unlisted.clone()));
    }
    for entry in manifest.files() {
        let abs = &found[entry.path.as_str()];
        let mut file = open_regular(abs)?;
        let len = file.metadata().map_err(|e| io(abs, e))?.len();
        if len != entry.size {
            return Err(Error::SizeMismatch(entry.path.to_string()));
        }
        match hash_bounded(&mut file, entry.size, None).map_err(|e| io(abs, e))? {
            Some((size, digest)) if size == entry.size => {
                if digest != entry.sha256 {
                    return Err(Error::DigestMismatch(entry.path.to_string()));
                }
            }
            // The file grew or shrank while it was read.
            _ => return Err(Error::SizeMismatch(entry.path.to_string())),
        }
    }
    Ok(())
}

/// Lists every regular file under `root` as a `/`-joined relative path.
/// Symbolic links (and Windows junctions, which the standard library also
/// reports as links) and other special files are errors. With
/// `allow_meta`, a top-level [`META_DIR`] holding only the manifest and
/// signature files is skipped.
fn scan(root: &Path, allow_meta: bool) -> Result<Vec<(String, PathBuf)>, Error> {
    let meta = fs::symlink_metadata(root).map_err(|e| io(root, e))?;
    if !meta.is_dir() {
        return Err(Error::UnsupportedFileType(root.display().to_string()));
    }
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((dir, prefix, depth)) = stack.pop() {
        if depth >= MAX_DEPTH {
            return Err(Error::InvalidPath(prefix));
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| io(&dir, e))? {
            let entry = entry.map_err(|e| io(&dir, e))?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|name| Error::InvalidPath(name.to_string_lossy().into_owned()))?;
            entries.push((name, entry.path()));
        }
        entries.sort();
        for (name, path) in entries {
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let file_type = fs::symlink_metadata(&path)
                .map_err(|e| io(&path, e))?
                .file_type();
            if file_type.is_symlink() {
                return Err(Error::UnsupportedFileType(rel));
            }
            if allow_meta && depth == 0 && name == META_DIR && file_type.is_dir() {
                check_meta_dir(&path)?;
                continue;
            }
            if file_type.is_dir() {
                stack.push((path, rel, depth + 1));
            } else if file_type.is_file() {
                out.push((rel, path));
                if out.len() > MAX_FILES {
                    return Err(Error::LimitExceeded("files"));
                }
            } else {
                return Err(Error::UnsupportedFileType(rel));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn check_meta_dir(meta: &Path) -> Result<(), Error> {
    for entry in fs::read_dir(meta).map_err(|e| io(meta, e))? {
        let entry = entry.map_err(|e| io(meta, e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = fs::symlink_metadata(entry.path())
            .map_err(|e| io(&entry.path(), e))?
            .file_type();
        if !file_type.is_file() || (name != MANIFEST_FILE && name != SIGNATURES_FILE) {
            return Err(Error::UnlistedFile(format!("{META_DIR}/{name}")));
        }
    }
    Ok(())
}

fn native_path(root: &Path, path: &BundlePath) -> PathBuf {
    path.segments().fold(root.to_path_buf(), |p, s| p.join(s))
}

fn open_regular(path: &Path) -> Result<File, Error> {
    let meta = fs::symlink_metadata(path).map_err(|e| io(path, e))?;
    if !meta.is_file() {
        return Err(Error::UnsupportedFileType(path.display().to_string()));
    }
    let file = File::open(path).map_err(|e| io(path, e))?;
    if !file.metadata().map_err(|e| io(path, e))?.is_file() {
        return Err(Error::UnsupportedFileType(path.display().to_string()));
    }
    Ok(file)
}

/// Streams at most `limit` bytes through SHA-256 (and optionally a copy).
/// Returns `None` if the input is longer than `limit`.
fn hash_bounded(
    input: &mut File,
    limit: u64,
    mut copy: Option<&mut File>,
) -> io::Result<Option<(u64, Sha256Digest)>> {
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    let mut reader = input.take(limit + 1);
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > limit {
            return Ok(None);
        }
        hasher.update(&buf[..n]);
        if let Some(out) = copy.as_deref_mut() {
            out.write_all(&buf[..n])?;
        }
    }
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&hasher.finalize());
    Ok(Some((total, Sha256Digest(digest))))
}

/// Reads a metadata file, which must be a regular file of at most `limit`
/// bytes.
fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, Error> {
    let display = || {
        let mut parts = path.iter().rev().take(2).collect::<Vec<_>>();
        parts.reverse();
        parts
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    };
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Error::MissingFile(display())),
        Err(e) => return Err(io(path, e)),
    };
    if !meta.is_file() {
        return Err(Error::UnsupportedFileType(display()));
    }
    let file = File::open(path).map_err(|e| io(path, e))?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| io(path, e))?;
    if bytes.len() > limit {
        return Err(Error::TooLarge("metadata file"));
    }
    Ok(bytes)
}

fn create_new(path: &Path) -> Result<File, Error> {
    create_new_with(path, false)
}

fn create_new_with(path: &Path, private: bool) -> Result<File, Error> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    options.open(path).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => Error::AlreadyExists(path.display().to_string()),
        _ => io(path, e),
    })
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let mut file = create_new(path)?;
    file.write_all(bytes).map_err(|e| io(path, e))?;
    file.sync_all().map_err(|e| io(path, e))
}

/// Writes a new secret key file, refusing to overwrite anything. On Unix the
/// file is created with mode 0600; on Windows it inherits the directory's
/// access control list, so keep keys in a directory only you can read.
pub fn write_secret_key_file(path: &Path, key: &SecretKey) -> Result<(), Error> {
    let bytes = key.to_file_bytes();
    let mut file = create_new_with(path, true)?;
    file.write_all(&bytes).map_err(|e| io(path, e))?;
    file.sync_all().map_err(|e| io(path, e))
}

/// Writes a new public key file, refusing to overwrite anything.
pub fn write_public_key_file(path: &Path, key: &crate::keys::PublicKey) -> Result<(), Error> {
    write_new(path, &key.to_file_bytes())
}
