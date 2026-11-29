# Architecture

Velarium is a framework, not an operating system. Downstream applications own business logic, device enrollment and fleet policies. Station OS is a potential downstream consumer, not a dependency.

## Boundaries

- Core: platform-independent application configuration and contracts.
- Renderer: Servo embedding, event loop, resource loading and lifecycle.
- Host: native windows, input, platform services and process supervision.
- IPC: explicit command registration, origin and capability checks, bounded typed messages.
- SDK: TypeScript client matching versioned native contracts.
- Bundler/CLI: development tools and platform installers.

Today the workspace has core and CLI metadata, the IPC contract crate (`crates/velarium-ipc`) and its TypeScript SDK (`sdk/typescript`). Both follow [ADR 0002](adr/0002-ipc-capabilities.md). The IPC crate is not yet wired to a renderer. The bundle crate (`crates/velarium-bundle`) and the `velarium bundle` CLI commands define signed app bundles and update checks ([ADR 0004](adr/0004-bundles-and-signed-updates.md)); the host does not load bundles yet. Add modules when a vertical slice justifies them, rather than precreating empty crates.

## Security

Treat web content as untrusted. Deny native capabilities by default; do not expose arbitrary shell, filesystem, USB or network primitives. Validate caller origin and session at the host boundary. Require a process isolation and threat-model review before claiming production readiness. Remote pages get no privileged bridge by default. No production credentials in examples or CI.

## Upstream strategy

Use Servo's public embedding APIs, starting evaluation with release [v0.8.0](https://github.com/servo/servo/releases/tag/v0.8.0). Pin the exact dependency and toolchain in the integration PR after build validation. Avoid a permanent fork; contribute fixes upstream. Preserve third-party notices and licenses.
