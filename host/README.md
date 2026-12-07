# velarium-host (experimental)

The native Velarium host. It embeds Servo 0.8.0 from crates.io, serves app directories at virtual `https://*.velarium.localhost` origins without opening a socket, and exposes the capability-scoped IPC bridge. See [ADR 0002](../docs/adr/0002-ipc-capabilities.md) and [ADR 0003](../docs/adr/0003-app-origin-and-bridge.md).

`host/` is its own Cargo workspace, so Servo's dependency graph stays out of the main workspace's CI. `src/main.rs` is adapted from Servo's `winit_minimal` example, and `src/keyutils.rs` is vendored unchanged from servoshell. Both are MPL-2.0. `src/app_origin.rs` and `src/bridge.rs` are MIT OR Apache-2.0.

## Build and run (Linux x86-64 or aarch64)

```sh
bash scripts/servo-host.sh --bootstrap   # first time: installs Servo's system packages via sudo
host/target/debug/velarium-host --serve https://velarium.localhost=fixtures/m1
```

The options are:

- `--serve ORIGIN=DIR`: serve a directory at an origin. Repeatable.
- `--grant ORIGIN=CAPABILITY`: allow an origin to use a capability. Repeatable. Nothing is granted by default.
- `--open URL`: the page to open, which must be on a served origin. Defaults to the first served origin.

- `--fullscreen`: request borderless fullscreen; default remains windowed. Not kiosk lockdown.
- `--remote HTTP_OR_HTTPS_URL`: experimental remote mode without native IPC or local mounts. HTTP sends PINs and session traffic unencrypted. Navigation confinement and production credential use are not qualified.

## Acceptance

The `Servo host experimental` workflow runs three smoke tests under Xvfb with openbox. All read their results back from the page's DOM:

- `scripts/servo-host-smoke.sh` (M1) checks a click, typing, a resize and a clean exit.
- `scripts/servo-host-ipc-smoke.sh` (ADR 0003) checks the session handshake, a granted call, deny-by-default, a forged token, and a hostile cross-origin frame.
- `scripts/servo-host-m2-smoke.sh` (M2) builds the React 19 + Vite fixture in `fixtures/m2` and serves the build at `https://velarium.localhost`. It checks the initial Home view, a click to Details, history back and forward, focus and typing in the input, an Enter submit, localStorage after a reload, a same-origin JSON fetch, and CSS grid and system font styles. The host has no back/forward or reload input, so the fixture's hooks call `history.back()`, `history.forward()` and `location.reload()` themselves. See `fixtures/m2/README.md`.

Evidence is uploaded per architecture as `servo-host-evidence-x86_64` and `servo-host-evidence-aarch64`. M1 also needs one interactive run on real hardware.

## Known limits

IME composition, touch, accessibility, clipboard and cursor shapes are not wired up yet. The host supports one webview and has no back, forward or reload keys. Pages can only be opened from served origins.
