//! Shared framework metadata. Rendering is not yet implemented.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_available() {
        assert!(!super::VERSION.is_empty());
    }
}
