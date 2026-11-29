use std::fmt;

use url::{Host, Url};

/// A WHATWG tuple origin that is eligible to hold capabilities.
///
/// Only `https` origins, and `http` origins on loopback hosts (for local
/// development servers), can be constructed. Opaque origins (`file:`,
/// `data:`, `blob:`, `about:`, sandboxed documents, custom schemes) cannot,
/// so they can never be granted a capability or open a session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Origin(String);

/// Why a URL does not yield an eligible origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginError {
    /// The input is not an absolute URL.
    InvalidUrl,
    /// The URL has an opaque origin.
    Opaque,
    /// The scheme is not `https`, or `http` on a non-loopback host.
    InsecureScheme,
    /// The URL carries a username or password.
    Credentials,
}

impl fmt::Display for OriginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OriginError::InvalidUrl => "not an absolute URL",
            OriginError::Opaque => "URL has an opaque origin",
            OriginError::InsecureScheme => "only https, or http on loopback, is allowed",
            OriginError::Credentials => "URL must not contain credentials",
        })
    }
}

impl std::error::Error for OriginError {}

impl Origin {
    /// Derives the origin of a document URL. Path, query and fragment are
    /// ignored; the result is the serialized origin, e.g. `https://a.example`.
    pub fn from_url(input: &str) -> Result<Origin, OriginError> {
        let url = Url::parse(input).map_err(|_| OriginError::InvalidUrl)?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(OriginError::Credentials);
        }
        let origin = url.origin();
        if !origin.is_tuple() {
            return Err(OriginError::Opaque);
        }
        match url.scheme() {
            "https" => {}
            "http" if is_loopback(url.host()) => {}
            _ => return Err(OriginError::InsecureScheme),
        }
        Ok(Origin(origin.ascii_serialization()))
    }

    /// Parses an already-serialized origin such as `https://a.example:8443`.
    /// Anything other than the canonical serialization is rejected, so policy
    /// files cannot contain look-alike entries.
    pub fn parse(serialized: &str) -> Result<Origin, OriginError> {
        let origin = Origin::from_url(serialized)?;
        if origin.0 != serialized {
            return Err(OriginError::InvalidUrl);
        }
        Ok(origin)
    }

    /// The canonical serialization.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_loopback(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(d)) => d == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_tuple_origins() {
        let o = Origin::from_url("https://App.Example:443/path?q#f").unwrap();
        assert_eq!(o.as_str(), "https://app.example");
        let o = Origin::from_url("https://app.example:8443/").unwrap();
        assert_eq!(o.as_str(), "https://app.example:8443");
        assert_eq!(
            Origin::from_url("http://localhost:5173/").unwrap().as_str(),
            "http://localhost:5173"
        );
        assert_eq!(
            Origin::from_url("http://127.0.0.1:8080").unwrap().as_str(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            Origin::from_url("http://[::1]:3000").unwrap().as_str(),
            "http://[::1]:3000"
        );
    }

    #[test]
    fn rejects_ineligible_origins() {
        use OriginError::*;
        let cases = [
            ("not a url", InvalidUrl),
            ("/relative", InvalidUrl),
            ("file:///etc/passwd", Opaque),
            ("data:text/html,hi", Opaque),
            ("about:blank", Opaque),
            ("javascript:alert(1)", Opaque),
            ("velarium://app/index.html", Opaque),
            ("blob:null/abc", Opaque),
            ("http://app.example", InsecureScheme),
            ("http://localhost.evil.example", InsecureScheme),
            ("http://127.0.0.1.nip.io", InsecureScheme),
            ("ws://localhost", InsecureScheme),
            ("ftp://localhost", InsecureScheme),
            ("https://user:pw@app.example", Credentials),
            ("https://user@app.example", Credentials),
        ];
        for (input, expected) in cases {
            assert_eq!(Origin::from_url(input), Err(expected), "{input}");
        }
    }

    #[test]
    fn parse_requires_canonical_form() {
        assert!(Origin::parse("https://app.example").is_ok());
        for bad in [
            "https://App.example",
            "https://app.example/",
            "https://app.example:443",
            "https://app.example/path",
            " https://app.example",
        ] {
            assert!(Origin::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn idn_is_punycode() {
        let o = Origin::from_url("https://bücher.example").unwrap();
        assert_eq!(o.as_str(), "https://xn--bcher-kva.example");
    }
}
