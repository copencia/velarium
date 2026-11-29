# Native Servo host experiment

Tracks #3. This is direct embedding of Servo v0.8.0 (commit `4e136d8e`), not a wrapper around servoshell.

`velarium_host/main.rs` is adapted from upstream `components/servo/examples/winit_minimal.rs`. `velarium_host/keyutils.rs` is servoshell's winit-to-DOM keyboard mapping, vendored unchanged apart from removing its shortcut constants. Both files are MPL-2.0. The rest of Velarium keeps its own licensing. `scripts/servo-host.sh` stages the directory as a multi-file example of the `servo` package, so the build uses the upstream workspace and lockfile unchanged. Velarium's main Cargo workspace is not affected.

## Build and run (Linux x86-64)

```sh
bash scripts/servo-host.sh --bootstrap   # first time; installs packages via sudo
.servo-baseline/target/debug/examples/velarium_host fixtures/m1/index.html
```

## Acceptance

The `Servo host experimental` workflow runs on pull requests that touch the host. It builds the host and runs `scripts/servo-host-smoke.sh` under Xvfb with openbox. The smoke test:

1. waits for first paint and load;
2. clicks Increment at its real layout position;
3. types `velarium 1` into the input;
4. resizes the window to 1000 × 700;
5. closes it through the window manager.

The host then reads the DOM back. The test passes only if the counter is `1`, the input holds the typed text and the page reports `1000 × 700`, and the process then exits cleanly. Build time, peak memory, disk use, the environment, logs and a screenshot are uploaded as the `servo-host-evidence` artifact.

M1 also needs one interactive run on real hardware: look at the fixture, then click, type, resize and close by hand. Record a screenshot and the machine details.

## Known limits

- IME composition is not wired. Keyboard input covers keys, codes, locations and modifiers.
- No touch, accessibility, clipboard or cursor-shape support yet.
- No IPC, remote entry URL or native capability is exposed. The fixture is a `file:` URL, which has an opaque origin and therefore cannot hold IPC capabilities (ADR 0002).
- Local files must be trusted. This is not a sandbox or a production kiosk.
