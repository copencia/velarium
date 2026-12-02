# Velarium

An experimental open-source application framework powered by Rust and Servo, targeting desktop and embedded applications.

**Status: pre-alpha.** The initial workspace is a foundation, not a working browser or production runtime. No performance, compatibility or security guarantees are made.

## Goals

- Embed a consistent web engine, with Servo as the primary target.
- Host existing web applications without requiring Electron or Tauri.
- Provide a narrowly scoped, typed native API and application packaging.
- Support Windows, macOS and Linux, with x86-64 and ARM64 embedded Linux as targets.
- Remain independent of any downstream application or device management system.

## Development

Install stable Rust and run:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p velarium-cli -- --version
```

### App bundles

`crates/velarium-bundle` defines signed, versioned app bundles ([ADR 0004](docs/adr/0004-bundles-and-signed-updates.md)). The host does not load them yet. The CLI creates and checks them (from a checkout, use `cargo run -p velarium-cli --` in place of `velarium`):

```sh
velarium bundle keygen --secret-key release.secret.json --public-key release.pub.json
velarium bundle pack --src dist --out notes-1.0.0 --app-id org.example.notes --version 1.0.0 \
  --origin https://notes.velarium.localhost --expires 2027-06-01T00:00:00Z \
  --capability app.notes.read
velarium bundle sign --bundle notes-1.0.0 --secret-key release.secret.json
velarium bundle verify --bundle notes-1.0.0 --app-id org.example.notes \
  --public-key release.pub.json [--installed notes-0.9.0]
```

Keep secret key files out of the repository. The keys in `contracts/bundle/v1` are published test keys and must never be trusted outside tests.

The TypeScript SDK in [sdk/typescript](sdk/typescript) needs Node 24 or later: `npm ci && npm run typecheck && npm test`.

See [architecture](docs/architecture.md), [roadmap](docs/roadmap.md), [contributing](CONTRIBUTING.md) and [security](SECURITY.md).

## License

Original Velarium code is available under either [MIT](LICENSE) or [Apache-2.0](LICENSE-APACHE), at your option. Third-party components retain their own licenses, including Servo's MPL-2.0-covered code.
