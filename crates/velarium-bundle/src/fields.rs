//! Validated field types. Each parses strictly and displays back to exactly
//! the string it was parsed from, so a parsed manifest re-serializes to the
//! same bytes.

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Serialize};
use velarium_ipc::Capability;

use crate::error::Error;

/// Hosts Velarium serves application bundles under (ADR 0003).
pub const ORIGIN_SUFFIX: &str = "velarium.localhost";

const MAX_APP_ID_LEN: usize = 128;
const MAX_PATH_LEN: usize = 1024;
const MAX_SEGMENT_LEN: usize = 255;
const MAX_PATH_DEPTH: usize = 32;

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 0xf)] as char);
    }
    out
}

/// Decodes lowercase hex of exactly `N` bytes. Uppercase is rejected so each
/// value has one spelling.
pub(crate) fn hex_decode<const N: usize>(s: &str) -> Option<[u8; N]> {
    fn nibble(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        }
    }
    let s = s.as_bytes();
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = (nibble(s[2 * i])? << 4) | nibble(s[2 * i + 1])?;
    }
    Some(out)
}

macro_rules! string_newtype {
    ($name:ident) => {
        impl TryFrom<String> for $name {
            type Error = Error;
            fn try_from(s: String) -> Result<Self, Error> {
                $name::parse(&s)
            }
        }
        impl From<$name> for String {
            fn from(v: $name) -> String {
                v.to_string()
            }
        }
        impl std::str::FromStr for $name {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self, Error> {
                $name::parse(s)
            }
        }
    };
}

/// A reverse-DNS application identifier, e.g. `org.example.notes`: 2 to 8
/// dot-separated segments of `[a-z][a-z0-9-]*`, at most 128 characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppId(String);

impl AppId {
    pub fn parse(s: &str) -> Result<AppId, Error> {
        let bad = || Error::InvalidAppId(s.to_owned());
        if s.is_empty() || s.len() > MAX_APP_ID_LEN {
            return Err(bad());
        }
        let mut count = 0;
        for segment in s.split('.') {
            count += 1;
            let mut chars = segment.chars();
            if !chars.next().is_some_and(|c| c.is_ascii_lowercase()) {
                return Err(bad());
            }
            if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                return Err(bad());
            }
            if segment.ends_with('-') {
                return Err(bad());
            }
        }
        if !(2..=8).contains(&count) {
            return Err(bad());
        }
        Ok(AppId(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
string_newtype!(AppId);

/// `MAJOR.MINOR.PATCH`, each a decimal `u32` without leading zeros. Ordered
/// numerically. Pre-release and build suffixes are not supported in format 1,
/// so ordering never depends on SemVer's pre-release rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub fn parse(s: &str) -> Result<Version, Error> {
        let bad = || Error::InvalidVersion(s.to_owned());
        let mut parts = s.split('.');
        let mut next = || -> Result<u32, Error> {
            let p = parts.next().ok_or_else(bad)?;
            let leading_zero = p.len() > 1 && p.starts_with('0');
            if p.is_empty() || leading_zero || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            p.parse().map_err(|_| bad())
        };
        let v = Version {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        if parts.next().is_some() {
            return Err(bad());
        }
        Ok(v)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}
string_newtype!(Version);

/// The origin a bundle is served at: exactly `https://<label>.velarium.localhost`
/// with one lowercase DNS label, no port and no path. This is the origin the
/// host mounts (ADR 0003) and grants capabilities to (ADR 0002).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppOrigin(String);

impl AppOrigin {
    pub fn parse(s: &str) -> Result<AppOrigin, Error> {
        let bad = || Error::InvalidOrigin(s.to_owned());
        let label = s
            .strip_prefix("https://")
            .and_then(|rest| rest.strip_suffix(ORIGIN_SUFFIX))
            .and_then(|rest| rest.strip_suffix('.'))
            .ok_or_else(bad)?;
        let ok_label = !label.is_empty()
            && label.len() <= 63
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-');
        if !ok_label {
            return Err(bad());
        }
        // Belt and braces: the IPC crate must agree this is a canonical,
        // eligible origin.
        velarium_ipc::Origin::parse(s).map_err(|_| bad())?;
        Ok(AppOrigin(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The same origin as the IPC crate's type, for building a `Policy`.
    pub fn to_ipc(&self) -> velarium_ipc::Origin {
        velarium_ipc::Origin::parse(&self.0).expect("validated at parse time")
    }
}

impl fmt::Display for AppOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
string_newtype!(AppOrigin);

/// A relative path to a file inside a bundle, using `/` separators.
///
/// The rules are stricter than the host's request path rules (ADR 0003), so
/// every listed file can be served, and they are chosen to mean the same file
/// on every supported file system:
///
/// - 1 to 32 non-empty segments, at most 1024 bytes in total and 255 per
///   segment;
/// - only ASCII letters, digits and `-_.~+@`, so there is nothing to
///   percent-decode or Unicode-normalize, and no separators, drive letters,
///   colons (NTFS streams) or NUL;
/// - no segment starts with `.` (which covers `.`, `..` and dot-files, and
///   keeps the bundle's `.velarium` metadata directory unlisted) or ends with
///   `.` (Windows drops trailing dots);
/// - no Windows device names (`CON`, `NUL`, `COM1`, ... with any extension).
///
/// Case-insensitive collisions between paths are checked per manifest.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BundlePath(String);

impl BundlePath {
    pub fn parse(s: &str) -> Result<BundlePath, Error> {
        let bad = || Error::InvalidPath(s.to_owned());
        if s.is_empty() || s.len() > MAX_PATH_LEN {
            return Err(bad());
        }
        let mut depth = 0;
        for segment in s.split('/') {
            depth += 1;
            if !valid_segment(segment) {
                return Err(bad());
            }
        }
        if depth > MAX_PATH_DEPTH {
            return Err(bad());
        }
        Ok(BundlePath(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

fn valid_segment(segment: &str) -> bool {
    if segment.is_empty() || segment.len() > MAX_SEGMENT_LEN {
        return false;
    }
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-_.~+@".contains(&b);
    if !segment.bytes().all(allowed) || segment.starts_with('.') || segment.ends_with('.') {
        return false;
    }
    let stem = segment.split('.').next().unwrap_or_default();
    !is_windows_device_name(stem)
}

fn is_windows_device_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
}

impl fmt::Display for BundlePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
string_newtype!(BundlePath);

/// A SHA-256 digest, serialized as 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256Digest(pub [u8; 32]);

impl Sha256Digest {
    pub fn parse(s: &str) -> Result<Sha256Digest, Error> {
        hex_decode::<32>(s)
            .map(Sha256Digest)
            .ok_or(Error::InvalidDigest)
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex_encode(&self.0))
    }
}

impl fmt::Debug for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sha256Digest({self})")
    }
}
string_newtype!(Sha256Digest);

/// A UTC time with one-second precision, written exactly as
/// `YYYY-MM-DDTHH:MM:SSZ` (the TUF `expires` form), years 1970 to 9999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Timestamp(i64);

impl Timestamp {
    pub fn from_unix(secs: i64) -> Result<Timestamp, Error> {
        // 9999-12-31T23:59:59Z
        if (0..=253_402_300_799).contains(&secs) {
            Ok(Timestamp(secs))
        } else {
            Err(Error::InvalidTimestamp(secs.to_string()))
        }
    }

    pub fn unix(self) -> i64 {
        self.0
    }

    /// The current system time. Hosts should pass this to
    /// [`crate::check_update`]; tests pass fixed times.
    pub fn now() -> Result<Timestamp, Error> {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::InvalidTimestamp("system clock before 1970".into()))?
            .as_secs();
        Timestamp::from_unix(i64::try_from(secs).unwrap_or(i64::MAX))
    }

    pub fn parse(s: &str) -> Result<Timestamp, Error> {
        let bad = || Error::InvalidTimestamp(s.to_owned());
        let b = s.as_bytes();
        if b.len() != 20
            || b[4] != b'-'
            || b[7] != b'-'
            || b[10] != b'T'
            || b[13] != b':'
            || b[16] != b':'
            || b[19] != b'Z'
        {
            return Err(bad());
        }
        let num = |range: std::ops::Range<usize>| -> Result<i64, Error> {
            let part = &b[range];
            if !part.iter().all(u8::is_ascii_digit) {
                return Err(bad());
            }
            Ok(part
                .iter()
                .fold(0i64, |acc, d| acc * 10 + i64::from(d - b'0')))
        };
        let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
        let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
        if year < 1970
            || !(1..=12).contains(&month)
            || day < 1
            || day > days_in_month(year, month)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return Err(bad());
        }
        let days = days_from_civil(year, month, day);
        Timestamp::from_unix(days * 86_400 + hour * 3600 + minute * 60 + second)
    }
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// Howard Hinnant's days_from_civil / civil_from_days, valid for the proleptic
// Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = civil_from_days(self.0.div_euclid(86_400));
        let rem = self.0.rem_euclid(86_400);
        write!(
            f,
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
            rem / 3600,
            rem % 3600 / 60,
            rem % 60
        )
    }
}
string_newtype!(Timestamp);

/// A capability the bundle asks the host to grant its origin. It follows
/// ADR 0002's grammar; prohibited namespaces are rejected, and the reserved
/// `velarium.*` namespace may be requested.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CapabilityName(String);

impl CapabilityName {
    pub fn parse(s: &str) -> Result<CapabilityName, Error> {
        CapabilityName::to_capability(s)?;
        Ok(CapabilityName(s.to_owned()))
    }

    fn to_capability(s: &str) -> Result<Capability, Error> {
        Capability::new(s)
            .or_else(|_| Capability::builtin(s))
            .map_err(|_| Error::InvalidCapability(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The IPC crate's capability type, for building a `Policy`.
    pub fn to_ipc(&self) -> Capability {
        CapabilityName::to_capability(&self.0).expect("validated at parse time")
    }
}

impl fmt::Display for CapabilityName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
string_newtype!(CapabilityName);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_strictness() {
        let bytes = [0u8, 1, 0xab, 0xff];
        assert_eq!(hex_encode(&bytes), "0001abff");
        assert_eq!(hex_decode::<4>("0001abff"), Some(bytes));
        assert_eq!(hex_decode::<4>("0001ABFF"), None);
        assert_eq!(hex_decode::<4>("0001abf"), None);
        assert_eq!(hex_decode::<4>("0001abfg"), None);
        assert_eq!(hex_decode::<4>("0001abff00"), None);
    }

    #[test]
    fn app_ids() {
        for ok in ["org.example", "org.example.notes", "a.b", "io.x-y.app2"] {
            assert!(AppId::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "example",
            "Org.example",
            "org..example",
            ".org.example",
            "org.example.",
            "org.1example",
            "org.example-",
            "org.exa_mple",
            "org.ex ample",
            "org.exämple",
            "a.b.c.d.e.f.g.h.i",
        ] {
            assert!(AppId::parse(bad).is_err(), "{bad:?}");
        }
        assert!(AppId::parse(&format!("a.{}", "b".repeat(127))).is_err());
    }

    #[test]
    fn versions_parse_and_order_numerically() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("1.10.0") > v("1.9.9"));
        assert!(v("2.0.0") > v("1.99.99"));
        assert_eq!(v("0.0.0").to_string(), "0.0.0");
        assert_eq!(v("4294967295.0.1").major, u32::MAX);
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3-beta",
            "1.2.3+build",
            "v1.2.3",
            "1.2.-3",
            "1.2.+3",
            " 1.2.3",
            "4294967296.0.0",
            "1..3",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn origins() {
        let o = AppOrigin::parse("https://notes.velarium.localhost").unwrap();
        assert_eq!(o.to_ipc().as_str(), "https://notes.velarium.localhost");
        assert!(AppOrigin::parse("https://my-app2.velarium.localhost").is_ok());
        for bad in [
            "https://velarium.localhost",
            "https://.velarium.localhost",
            "http://notes.velarium.localhost",
            "https://notes.velarium.localhost/",
            "https://notes.velarium.localhost:443",
            "https://Notes.velarium.localhost",
            "https://a.b.velarium.localhost",
            "https://-a.velarium.localhost",
            "https://a-.velarium.localhost",
            "https://notes.velarium.localhost.evil.example",
            "https://notesvelarium.localhost",
            "https://notes.example",
            "https://user@notes.velarium.localhost",
            "https://xn--nts-5ma.velarium.localhost.",
            "https://nötes.velarium.localhost",
        ] {
            assert!(AppOrigin::parse(bad).is_err(), "{bad:?}");
        }
        assert!(
            AppOrigin::parse(&format!("https://{}.velarium.localhost", "a".repeat(64))).is_err()
        );
    }

    #[test]
    fn bundle_paths() {
        for ok in [
            "index.html",
            "assets/index-AbC_123.js",
            "a/b/c/d.css",
            "fonts/Inter~v4@2x+bold.woff2",
            "CONFIG.json",
            "console.js",
            "com10.txt",
            "a.b.c",
        ] {
            assert!(BundlePath::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "/index.html",
            "index.html/",
            "a//b",
            ".",
            "..",
            "../x",
            "a/../b",
            "a/./b",
            ".env",
            "a/.git/config",
            ".velarium/manifest.json",
            "a\\b",
            "C:/x",
            "c:x",
            "file:stream",
            "a b",
            "a%2fb",
            "a\0b",
            "a?b",
            "a#b",
            "a*b",
            "é.js",
            "e\u{301}.js",
            "trailing.",
            "dir./x",
            "CON",
            "con.txt",
            "a/Nul.js",
            "aux.tar.gz",
            "COM1",
            "lpt9.log",
        ] {
            assert!(BundlePath::parse(bad).is_err(), "{bad:?}");
        }
        assert!(BundlePath::parse(&"a".repeat(256)).is_err());
        assert!(BundlePath::parse(&"a".repeat(255)).is_ok());
        assert!(BundlePath::parse(&vec!["a"; 33].join("/")).is_err());
        assert!(BundlePath::parse(&vec!["a"; 32].join("/")).is_ok());
        assert!(BundlePath::parse(&vec!["abcdefghi"; 110].join("/")).is_err());
    }

    #[test]
    fn digests() {
        let hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(Sha256Digest::parse(hex).unwrap().to_string(), hex);
        assert!(Sha256Digest::parse(&hex.to_uppercase()).is_err());
        assert!(Sha256Digest::parse(&hex[1..]).is_err());
    }

    #[test]
    fn timestamps_round_trip() {
        for s in [
            "1970-01-01T00:00:00Z",
            "2000-02-29T12:34:56Z",
            "2026-11-29T23:59:59Z",
            "9999-12-31T23:59:59Z",
        ] {
            assert_eq!(Timestamp::parse(s).unwrap().to_string(), s);
        }
        assert_eq!(
            Timestamp::parse("1970-01-02T00:00:01Z").unwrap().unix(),
            86_401
        );
        assert_eq!(
            Timestamp::parse("2026-01-01T00:00:00Z").unwrap().unix(),
            1_767_225_600
        );
        for bad in [
            "",
            "2026-11-29",
            "2026-11-29T00:00:00",
            "2026-11-29T00:00:00+00:00",
            "2026-11-29t00:00:00Z",
            "2026-11-29 00:00:00Z",
            "2026-11-29T00:00:00.5Z",
            "1969-12-31T23:59:59Z",
            "2026-13-01T00:00:00Z",
            "2026-00-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-11-29T24:00:00Z",
            "2026-11-29T00:60:00Z",
            "2026-11-29T00:00:60Z",
            "2026-1-29T00:00:00ZZ",
            "+026-11-29T00:00:00Z",
        ] {
            assert!(Timestamp::parse(bad).is_err(), "{bad:?}");
        }
        assert!(Timestamp::from_unix(-1).is_err());
        assert!(Timestamp::from_unix(253_402_300_800).is_err());
    }

    #[test]
    fn capabilities() {
        assert!(CapabilityName::parse("app.notes.read").is_ok());
        assert!(CapabilityName::parse("velarium.runtime.info").is_ok());
        for bad in ["shell.run", "fs.read", "app", "App.x", "velarium"] {
            assert!(CapabilityName::parse(bad).is_err(), "{bad:?}");
        }
    }
}
