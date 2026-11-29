use std::fmt;

/// Namespaces no command or capability may use. Velarium does not expose
/// generic shell, process, filesystem, network or device primitives to web
/// content. A narrowly scoped alternative (for example a user-chosen file
/// picker) needs its own design record and a distinct, specific namespace.
pub const PROHIBITED_NAMESPACES: &[&str] = &[
    "shell",
    "process",
    "exec",
    "fs",
    "filesystem",
    "net",
    "socket",
    "http",
    "usb",
    "hid",
    "serial",
    "bluetooth",
    "device",
    "env",
];

/// Namespace reserved for commands that Velarium itself provides.
pub const RESERVED_NAMESPACE: &str = "velarium";

const MAX_NAME_LEN: usize = 128;
const MAX_SEGMENTS: usize = 8;

/// Why a command or capability name was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    /// The name does not match `segment(.segment)+`, where a segment is
    /// `[a-z][a-z0-9_]*`, or exceeds the length or segment limits.
    Malformed,
    /// The first segment is in [`PROHIBITED_NAMESPACES`].
    Prohibited,
    /// The first segment is [`RESERVED_NAMESPACE`].
    Reserved,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NameError::Malformed => "name must be dotted lowercase segments",
            NameError::Prohibited => "name is in a prohibited namespace",
            NameError::Reserved => "name is in the reserved velarium namespace",
        })
    }
}

impl std::error::Error for NameError {}

/// Checks grammar only. Used for names arriving in messages.
pub(crate) fn is_well_formed(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return false;
    }
    let mut segments = 0;
    for segment in name.split('.') {
        segments += 1;
        let mut chars = segment.chars();
        match chars.next() {
            Some(c) if c.is_ascii_lowercase() => {}
            _ => return false,
        }
        if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            return false;
        }
    }
    (2..=MAX_SEGMENTS).contains(&segments)
}

/// Checks grammar and namespace policy. Used when registering or granting.
pub(crate) fn validate(name: &str, allow_reserved: bool) -> Result<(), NameError> {
    if !is_well_formed(name) {
        return Err(NameError::Malformed);
    }
    let first = name.split('.').next().unwrap_or_default();
    if PROHIBITED_NAMESPACES.contains(&first) {
        return Err(NameError::Prohibited);
    }
    if first == RESERVED_NAMESPACE && !allow_reserved {
        return Err(NameError::Reserved);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar() {
        assert!(is_well_formed("app.echo"));
        assert!(is_well_formed("app.v2.get_item"));
        for bad in [
            "", "app", ".app", "app.", "app..x", "App.x", "app.X", "1app.x", "app.x-y", "app.x y",
            "app.é", "_app.x",
        ] {
            assert!(!is_well_formed(bad), "{bad:?}");
        }
        assert!(!is_well_formed(&format!("a.{}", "b".repeat(MAX_NAME_LEN))));
        assert!(!is_well_formed("a.b.c.d.e.f.g.h.i"));
    }

    #[test]
    fn namespaces() {
        assert_eq!(validate("shell.run", false), Err(NameError::Prohibited));
        assert_eq!(validate("fs.read", true), Err(NameError::Prohibited));
        assert_eq!(
            validate("velarium.runtime.info", false),
            Err(NameError::Reserved)
        );
        assert_eq!(validate("velarium.runtime.info", true), Ok(()));
        // Only the first segment is a namespace.
        assert_eq!(validate("app.fs.status", false), Ok(()));
        assert_eq!(validate("shellfish.count", false), Ok(()));
    }
}
