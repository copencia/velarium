use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::name::{self, NameError};
use crate::origin::Origin;

/// A named permission a command requires, e.g. `app.orders.read`.
///
/// Capability names follow the same grammar and namespace rules as command
/// names, so a prohibited capability such as `shell.run` cannot exist.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Capability(String);

impl Capability {
    /// Creates an application capability. The reserved `velarium` namespace
    /// and the prohibited namespaces are rejected.
    pub fn new(name: &str) -> Result<Capability, NameError> {
        name::validate(name, false)?;
        Ok(Capability(name.to_owned()))
    }

    /// Creates a framework capability in the `velarium` namespace.
    pub fn builtin(name: &str) -> Result<Capability, NameError> {
        name::validate(name, true)?;
        if !name.starts_with("velarium.") {
            return Err(NameError::Malformed);
        }
        Ok(Capability(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which origins hold which capabilities. Empty by default: nothing is
/// permitted until the application grants it. Grants are exact; there are
/// no wildcard origins and no wildcard capabilities.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    grants: BTreeMap<Origin, BTreeSet<Capability>>,
}

impl Policy {
    pub fn new() -> Policy {
        Policy::default()
    }

    /// Grants `capability` to exactly `origin`.
    pub fn grant(mut self, origin: Origin, capability: Capability) -> Policy {
        self.grants.entry(origin).or_default().insert(capability);
        self
    }

    pub fn allows(&self, origin: &Origin, capability: &Capability) -> bool {
        self.grants
            .get(origin)
            .is_some_and(|caps| caps.contains(capability))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(s: &str) -> Origin {
        Origin::parse(s).unwrap()
    }

    #[test]
    fn deny_by_default() {
        let cap = Capability::new("app.echo").unwrap();
        assert!(!Policy::new().allows(&origin("https://app.example"), &cap));
    }

    #[test]
    fn grants_are_exact() {
        let read = Capability::new("app.orders.read").unwrap();
        let write = Capability::new("app.orders.write").unwrap();
        let policy = Policy::new().grant(origin("https://app.example"), read.clone());
        assert!(policy.allows(&origin("https://app.example"), &read));
        assert!(!policy.allows(&origin("https://app.example"), &write));
        assert!(!policy.allows(&origin("https://app.example:8443"), &read));
        assert!(!policy.allows(&origin("https://sub.app.example"), &read));
        assert!(!policy.allows(&origin("http://localhost"), &read));
    }

    #[test]
    fn prohibited_capabilities_cannot_exist() {
        assert_eq!(Capability::new("shell.run"), Err(NameError::Prohibited));
        assert_eq!(Capability::new("usb.claim"), Err(NameError::Prohibited));
        assert_eq!(
            Capability::new("velarium.runtime.info"),
            Err(NameError::Reserved)
        );
        assert!(Capability::builtin("velarium.runtime.info").is_ok());
        assert_eq!(Capability::builtin("app.echo"), Err(NameError::Malformed));
    }
}
