# M1 — Servo integration spike

Tracking: #3. This is preparation, not completion of M1.

## Pinned upstream baseline

Servo v0.8.0, commit `4e136d8ef31b7c4748fbfac606ca463f3efd7537`. Its upstream toolchain is Rust 1.99.1. See [upstream embedding example](https://github.com/servo/servo/blob/v0.8.0/components/servo/examples/winit_minimal.rs) and [build instructions](https://book.servo.org/building/building.html).

On a disposable Linux x86-64 development machine with git, curl, uv and rustup installed:

```sh
bash scripts/servo-baseline.sh --bootstrap
```

Bootstrap may install system packages; inspect upstream instructions before running it. Later builds omit --bootstrap. The upstream lockfile is used; this does not yet pin the operating system or native dependencies. The upstream example is a build baseline, not our host or a local rendering test.

## Host implementation

Create a separate experimental native host after the baseline builds. Use ServoBuilder, an event-loop waker, WindowRenderingContext, WebViewBuilder and WebViewDelegate. Use winit for window events; forward input and resize, paint on redraw, and explicitly release webviews before shutdown. Keep the experimental dependency graph isolated until a generated Cargo.lock and build evidence are available. Preserve MPL notices if adapting upstream source.

## Acceptance

Load fixtures/m1/index.html locally with no external assets. Verify visible styling, button increments, keyboard input, resize dimensions, and clean process exit. Record commit, toolchain, native dependencies, build duration, peak memory, and screenshot or video evidence. Test with no native IPC exposed. Do not declare M1 complete until the actual Velarium host passes.

No production deployment, package release or payment handling is authorized by this spike.
