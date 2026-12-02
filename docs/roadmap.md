# Roadmap

- M0: foundation, workspace, CI, licensing, contribution policy.
- M1: native Linux window hosting Servo; deterministic local HTML/CSS/JS fixture; clean shutdown.
- M2: React fixture and downstream SPA compatibility (navigation, input, storage, network, fonts).
- M3: native macOS and Windows build and smoke tests; ARM64 feasibility. See [m3-platforms](m3-platforms.md).
- M4: versioned, deny-by-default IPC and TypeScript SDK, with negative security tests.
- M5: packaging and signed updates; embedded Linux integration. First slice: signed app bundles and update verification, see [ADR 0004](adr/0004-bundles-and-signed-updates.md).
- M6: security review, reproducible performance benchmarks and developer alpha.

M1 acceptance: documented pinned dependencies, native window, visible fixture, JavaScript DOM interaction, resize and input, clean exit, repeatable build and test evidence. No general availability or production payment use until compatibility and security gates pass.
