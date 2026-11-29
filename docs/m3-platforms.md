# M3 — Platform and ARM64 matrix

Tracking: #5. The native host (`host/`, servo 0.8.0 from crates.io) now builds and passes its acceptance smoke tests on **Linux x86-64 and Linux ARM64** in CI. All other targets are still unverified. CI uses Xvfb with Mesa software rendering, so one interactive run on real hardware with a GPU driver is still required per platform before claiming support.

## Host results (Linux, CI)

From [run 46246326906](https://github.com/copencia/velarium/actions/runs/46246326906) on 2026-11-29, on GitHub-hosted runners with 4 vCPU and 15 GiB RAM. Both jobs used rustc 1.99.1, clang 20.1.8 and a cold sccache, with a dev build without debug info.

| | Linux x86-64 (`ubuntu-24.04`) | Linux ARM64 (`ubuntu-24.04-arm`) |
| --- | --- | --- |
| Host build (wall time) | 4 min 09 s | 5 min 30 s |
| Peak RSS during build | 2.2 GB | 3.0 GB |
| `host/target` size | 4.1 GB | 4.0 GB |
| fmt, clippy `-D warnings`, unit tests | pass | pass |
| M1 smoke (click, typing, resize, clean exit) | pass | pass |
| IPC smoke (session, grants, forged token, hostile frame) | pass | pass |
| M2 smoke (React SPA: routing, history, form, storage, fetch, grid) | pass | pass |

ARM64 needed no changes beyond allowing `aarch64` in `scripts/servo-baseline.sh`:

- The pinned LLVM action ships `Linux-ARM64` builds of LLVM 20.1.
- sccache maps `arm64` to its aarch64 binary.
- `mozjs_sys` 153.6.0-1 has a prebuilt `libmozjs-aarch64-unknown-linux-gnu` archive.
- Upstream Servo's own `linux-arm64.yml` uses the same bootstrap.

## Platform matrix

"Upstream binary" means Servo v0.8.0 publishes a prebuilt servoshell for that target, based on the [release assets](https://github.com/servo/servo/releases/tag/v0.8.0) as listed by the GitHub API on 2026-11-29. It shows that upstream builds the target. It is not an embedding guarantee.

| Target | Rust triple | Upstream binary (v0.8.0) | Upstream build guide | Velarium workspace CI | Velarium host |
| --- | --- | --- | --- | --- | --- |
| Linux x86-64 | `x86_64-unknown-linux-gnu` | yes | [linux](https://book.servo.org/building/linux.html) | `ubuntu-latest` | **builds; M1, IPC and M2 smokes pass** |
| Linux ARM64 | `aarch64-unknown-linux-gnu` | yes (`servo-aarch64-linux-gnu.tar.gz`) | not mentioned | `ubuntu-24.04-arm` | **builds; M1, IPC and M2 smokes pass** |
| macOS Apple silicon | `aarch64-apple-darwin` | yes | [macos](https://book.servo.org/building/macos.html), no architecture stated | `macos-latest` | not built |
| macOS Intel | `x86_64-apple-darwin` | yes | same page | `macos-15-intel` | not built |
| Windows x86-64 | `x86_64-pc-windows-msvc` | yes | [windows](https://book.servo.org/building/windows.html) | `windows-latest` | not built |
| Windows ARM64 | `aarch64-pc-windows-msvc` | **no** | not mentioned; guide lists x64 tools only | `windows-11-arm` | not built; upstream support unknown |

The workspace CI column shows that Velarium's own crates (core, CLI and IPC) build and pass tests natively on that runner. Those crates have no native dependencies.

## Native build requirements (from the Servo book)

All platforms build with `mach` (Python), using `uv` and `rustup`. `./mach bootstrap` installs the remaining dependencies. The pages give no disk or RAM guidance and no cross-compilation instructions.

- **Linux.** Install `curl`, `uv` and `rustup`, then run `./mach bootstrap`. On unsupported distributions, install the per-distribution package lists from the guide by hand. The Debian-like list includes `clang`, `cmake`, `llvm-dev` and `libharfbuzz-dev`, and Ubuntu also needs `libgstreamer-plugins-good1.0-dev`. No versions are given.
- **macOS.** Install Xcode, Homebrew, `uv` and `rustup`, then run `./mach bootstrap`. No Xcode version is given.
- **Windows.** Install `uv`, `rustup` (via the Visual Studio Community installer) and `winget`, plus these Visual Studio components:
  - Windows 10/11 SDK ≥ 10.0.19041.0
  - MSVC v143 x64/x86 build tools (Latest)
  - C++ ATL for v143
  Then run `.\mach bootstrap`. The guide recommends having a single Visual Studio version installed. Troubleshooting covers a 64-bit rustup default host, `LIBCLANG_PATH`, 8.3 filenames enabled (`fsutil behavior set disable8dot3 0`) and case sensitivity disabled on the checkout.

Upstream pins its own toolchain: Rust 1.99.1 at v0.8.0, per its `rust-toolchain.toml`. Velarium's main workspace uses stable; `host/` is a separate workspace with its own `rust-toolchain.toml` pinned to 1.99.1.

## Next steps (in order, each gated on the previous)

1. Done in CI: Linux x86-64 and Linux ARM64 build and pass the M1, IPC and M2 smoke tests. Still to do: one interactive run on real hardware for each architecture.
2. macOS (both architectures) and Windows x86-64: build the host and record build time, peak memory and native dependency versions.
3. Windows ARM64: first check whether upstream builds `aarch64-pc-windows-msvc` at all. Treat it as unsupported until there is evidence.

Add a platform abstraction layer only when a second platform's host code actually diverges. Per the architecture document, no empty crates are created ahead of need.
