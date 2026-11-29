use std::collections::HashMap;
use std::fmt;

use crate::origin::Origin;

/// Host-assigned identifier of a webview (top-level browsing context).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WebViewId(pub u64);

/// A 256-bit random token that binds messages to one committed document.
///
/// The host injects it into the document it opened the session for. It is
/// not a secret from that document; it proves that a message comes from the
/// document generation the host attested, not from a stale or other one.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken(String);

impl SessionToken {
    const BYTES: usize = 32;

    fn generate() -> Result<SessionToken, SessionError> {
        let mut bytes = [0u8; Self::BYTES];
        getrandom::fill(&mut bytes).map_err(|_| SessionError::RandomUnavailable)?;
        let mut hex = String::with_capacity(Self::BYTES * 2);
        for b in bytes {
            hex.push(char::from(b"0123456789abcdef"[usize::from(b >> 4)]));
            hex.push(char::from(b"0123456789abcdef"[usize::from(b & 0x0f)]));
        }
        Ok(SessionToken(hex))
    }

    /// The value to inject into the document.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(..)")
    }
}

/// Why a session could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    /// The operating system random source failed. The webview has no session.
    RandomUnavailable,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("operating system random source unavailable")
    }
}

impl std::error::Error for SessionError {}

struct Session {
    origin: Origin,
    token: SessionToken,
}

/// One active session per webview.
///
/// The host calls [`SessionTable::open`] when a navigation commits a document
/// with an eligible origin, and [`SessionTable::close`] when the webview
/// navigates to an ineligible origin or is destroyed. Opening replaces, and
/// therefore revokes, the previous session for that webview.
#[derive(Default)]
pub struct SessionTable {
    sessions: HashMap<WebViewId, Session>,
}

impl SessionTable {
    pub fn new() -> SessionTable {
        SessionTable::default()
    }

    /// Opens a session for the document just committed in `webview`. The
    /// previous session is revoked first, so it stays revoked even if this
    /// fails.
    pub fn open(
        &mut self,
        webview: WebViewId,
        origin: Origin,
    ) -> Result<SessionToken, SessionError> {
        self.sessions.remove(&webview);
        let token = SessionToken::generate()?;
        self.sessions.insert(
            webview,
            Session {
                origin,
                token: token.clone(),
            },
        );
        Ok(token)
    }

    pub fn close(&mut self, webview: WebViewId) {
        self.sessions.remove(&webview);
    }

    /// True only if `webview` has an open session for exactly `origin` whose
    /// token equals `presented`.
    pub(crate) fn validate(&self, webview: WebViewId, origin: &Origin, presented: &str) -> bool {
        let Some(session) = self.sessions.get(&webview) else {
            return false;
        };
        // Evaluate both checks so timing does not reveal which one failed.
        let token_ok = constant_time_eq(session.token.0.as_bytes(), presented.as_bytes());
        let origin_ok = session.origin == *origin;
        token_ok & origin_ok
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(s: &str) -> Origin {
        Origin::parse(s).unwrap()
    }

    #[test]
    fn tokens_are_random_hex() {
        let a = SessionToken::generate().unwrap();
        let b = SessionToken::generate().unwrap();
        assert_eq!(a.as_str().len(), 64);
        assert!(a.as_str().bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert_eq!(format!("{a:?}"), "SessionToken(..)");
    }

    #[test]
    fn binds_webview_origin_and_token() {
        let mut table = SessionTable::new();
        let app = origin("https://app.example");
        let token = table.open(WebViewId(1), app.clone()).unwrap();
        assert!(table.validate(WebViewId(1), &app, token.as_str()));
        assert!(!table.validate(WebViewId(2), &app, token.as_str()));
        assert!(!table.validate(
            WebViewId(1),
            &origin("https://evil.example"),
            token.as_str()
        ));
        assert!(!table.validate(WebViewId(1), &app, ""));
        assert!(!table.validate(WebViewId(1), &app, &token.as_str()[1..]));
    }

    #[test]
    fn navigation_revokes_previous_session() {
        let mut table = SessionTable::new();
        let app = origin("https://app.example");
        let first = table.open(WebViewId(1), app.clone()).unwrap();
        let second = table.open(WebViewId(1), app.clone()).unwrap();
        assert!(!table.validate(WebViewId(1), &app, first.as_str()));
        assert!(table.validate(WebViewId(1), &app, second.as_str()));
        table.close(WebViewId(1));
        assert!(!table.validate(WebViewId(1), &app, second.as_str()));
    }
}
