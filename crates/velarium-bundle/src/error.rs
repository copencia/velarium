use std::fmt;

/// Why a manifest, signature, bundle or update was refused.
///
/// Every variant has a stable [`Error::code`], which the conformance vectors
/// in `contracts/bundle/v1/` use. Details in the [`fmt::Display`] text are for
/// developers and logs; they never contain key material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A file exceeds its size bound before it is parsed.
    TooLarge(&'static str),
    /// The JSON is not valid for its schema (unknown, missing, duplicate or
    /// mistyped fields).
    Malformed(String),
    /// The manifest parsed, but its bytes are not its canonical serialization.
    NotCanonical,
    /// The `format` field names a version this crate does not implement.
    UnsupportedFormat(u64),
    InvalidAppId(String),
    InvalidVersion(String),
    InvalidOrigin(String),
    InvalidPath(String),
    InvalidCapability(String),
    InvalidDigest,
    InvalidTimestamp(String),
    /// A path is listed twice, or two paths collide on a case-insensitive
    /// file system, or a file is also used as a directory.
    PathConflict(String),
    /// Files or capabilities are not in strictly ascending order.
    NotSorted(&'static str),
    /// The entry document is not one of the listed files.
    InvalidEntry(String),
    /// A count or size limit was exceeded.
    LimitExceeded(&'static str),
    /// A key file or key is unusable (wrong encoding, mismatched key id, weak
    /// key).
    InvalidKey(String),
    /// The trust root is not usable (no keys, threshold out of range).
    InvalidTrustRoot(String),
    /// Fewer distinct trusted keys produced valid signatures than the trust
    /// root's threshold.
    Untrusted,
    /// The manifest is for a different application than the trust root.
    WrongApp {
        expected: String,
        found: String,
    },
    /// A file the manifest lists is missing.
    MissingFile(String),
    /// A file exists in the bundle that the manifest does not list.
    UnlistedFile(String),
    SizeMismatch(String),
    DigestMismatch(String),
    /// The bundle contains a symbolic link, or something that is neither a
    /// regular file nor a directory.
    UnsupportedFileType(String),
    /// The update metadata has expired: a possible freeze attack.
    Expired {
        expires: String,
        now: String,
    },
    /// The offered version is older than the installed one.
    Rollback {
        installed: String,
        offered: String,
    },
    /// The same version has a different signed manifest.
    VersionConflict(String),
    /// An update tried to move the application to a different origin.
    OriginChanged {
        installed: String,
        offered: String,
    },
    /// The destination of a write already exists.
    AlreadyExists(String),
    /// The system random number generator failed.
    RandomUnavailable,
    Io(String),
}

impl Error {
    /// A stable, machine-readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            Error::TooLarge(_) => "too_large",
            Error::Malformed(_) => "malformed",
            Error::NotCanonical => "not_canonical",
            Error::UnsupportedFormat(_) => "unsupported_format",
            Error::InvalidAppId(_) => "invalid_app_id",
            Error::InvalidVersion(_) => "invalid_version",
            Error::InvalidOrigin(_) => "invalid_origin",
            Error::InvalidPath(_) => "invalid_path",
            Error::InvalidCapability(_) => "invalid_capability",
            Error::InvalidDigest => "invalid_digest",
            Error::InvalidTimestamp(_) => "invalid_timestamp",
            Error::PathConflict(_) => "path_conflict",
            Error::NotSorted(_) => "not_sorted",
            Error::InvalidEntry(_) => "invalid_entry",
            Error::LimitExceeded(_) => "limit_exceeded",
            Error::InvalidKey(_) => "invalid_key",
            Error::InvalidTrustRoot(_) => "invalid_trust_root",
            Error::Untrusted => "untrusted",
            Error::WrongApp { .. } => "wrong_app",
            Error::MissingFile(_) => "missing_file",
            Error::UnlistedFile(_) => "unlisted_file",
            Error::SizeMismatch(_) => "size_mismatch",
            Error::DigestMismatch(_) => "digest_mismatch",
            Error::UnsupportedFileType(_) => "unsupported_file_type",
            Error::Expired { .. } => "expired",
            Error::Rollback { .. } => "rollback",
            Error::VersionConflict(_) => "version_conflict",
            Error::OriginChanged { .. } => "origin_changed",
            Error::AlreadyExists(_) => "already_exists",
            Error::RandomUnavailable => "random_unavailable",
            Error::Io(_) => "io",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooLarge(what) => write!(f, "{what} exceeds its size limit"),
            Error::Malformed(why) => write!(f, "malformed JSON: {why}"),
            Error::NotCanonical => f.write_str("manifest is not in canonical form"),
            Error::UnsupportedFormat(v) => write!(f, "unsupported format version {v}"),
            Error::InvalidAppId(s) => write!(f, "invalid app id {s:?}"),
            Error::InvalidVersion(s) => write!(f, "invalid version {s:?}"),
            Error::InvalidOrigin(s) => write!(f, "invalid origin {s:?}"),
            Error::InvalidPath(s) => write!(f, "invalid bundle path {s:?}"),
            Error::InvalidCapability(s) => write!(f, "invalid capability {s:?}"),
            Error::InvalidDigest => f.write_str("invalid SHA-256 digest"),
            Error::InvalidTimestamp(s) => write!(f, "invalid timestamp {s:?}"),
            Error::PathConflict(s) => write!(f, "conflicting bundle path {s:?}"),
            Error::NotSorted(what) => write!(f, "{what} must be sorted and unique"),
            Error::InvalidEntry(s) => write!(f, "entry {s:?} is not a listed file"),
            Error::LimitExceeded(what) => write!(f, "limit exceeded: {what}"),
            Error::InvalidKey(why) => write!(f, "invalid key: {why}"),
            Error::InvalidTrustRoot(why) => write!(f, "invalid trust root: {why}"),
            Error::Untrusted => f.write_str("not signed by enough trusted keys"),
            Error::WrongApp { expected, found } => {
                write!(f, "bundle is for app {found:?}, expected {expected:?}")
            }
            Error::MissingFile(s) => write!(f, "listed file {s:?} is missing"),
            Error::UnlistedFile(s) => write!(f, "file {s:?} is not listed in the manifest"),
            Error::SizeMismatch(s) => write!(f, "file {s:?} does not have the listed size"),
            Error::DigestMismatch(s) => write!(f, "file {s:?} does not match its digest"),
            Error::UnsupportedFileType(s) => {
                write!(f, "{s:?} is a symbolic link or not a regular file")
            }
            Error::Expired { expires, now } => {
                write!(f, "metadata expired at {expires} (now {now})")
            }
            Error::Rollback { installed, offered } => {
                write!(
                    f,
                    "offered version {offered} is older than installed {installed}"
                )
            }
            Error::VersionConflict(version) => {
                write!(
                    f,
                    "different manifest for already trusted version {version}"
                )
            }
            Error::OriginChanged { installed, offered } => {
                write!(f, "update changes origin from {installed} to {offered}")
            }
            Error::AlreadyExists(s) => write!(f, "{s} already exists; refusing to overwrite"),
            Error::RandomUnavailable => f.write_str("system random number generator failed"),
            Error::Io(s) => write!(f, "I/O error: {s}"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn io(context: &std::path::Path, e: std::io::Error) -> Error {
    Error::Io(format!("{}: {e}", context.display()))
}
