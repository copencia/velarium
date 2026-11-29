# M3 — Platform and ARM64 matrix

Tracking: #5. This is **experimental preparation**. Velarium has no native Servo host yet (M1), so nothing here is runtime evidence. Do not claim that any platform renders until the M1 host passes its acceptance checks on that platform.

## Matrix

"Upstream binary" means Servo v0.8.0 publishes a prebuilt servoshell for that target, based on the [release assets](https://github.com/servo/servo/releases/tag/v0.8.0) as listed by the GitHub API on 2026-11-29. It shows that upstream builds the target. It is not an embedding guarantee.

| Target | Rust triple | Upstream binary (v0.8.0) | Upstream build guide | Velarium workspace CI | Velarium host |
| --- | --- | --- | --- | --- | --- |
| Linux x86-64 | `x86_64-unknown-linux-gnu` | yes | [linux](https://book.servo.org/building/linux.html) | `ubuntu-latest` | not built (M1) |
| Linux ARM64 | `aarch64-unknown-linux-gnu` | yes (`servo-aarch64-linux-gnu.tar.gz`) | not mentioned | `ubuntu-24.04-arm` | not built |
| macOS Apple silicon | `aarch64-apple-darwin` | yes | [macos](https://book.servo.org/building/macos.html), no architecture stated | `macos-latest` | not built |
| macOS Intel | `x86_64-apple-darwin` | yes | same page | `macos-15-intel` | not built |
| Windows x86-64 | `x86_64-pc-windows-msvc` | yes | [windows](https://book.servo.org/building/windows.html) | `windows-latest` | not built |
| Windows ARM64 | `aarch64-pc-windows-msvc` | **no** | not mentioned; guide lists x64 tools only | `windows-11-arm` | not built; upstream support unknown |

The workspace CI column shows that Velarium's own crates (core, CLI and, once merged, IPC) build and pass tests natively on that runner. Those crates have no native dependencies.

## Native build requirements (from the Servo book)

All platforms build with `mach` (Python), using `uv` and `rustup`. `./mach bootstrap` installs the remaining dependencies. The pages give no disk or RAM guidance and no cross-compilation instructions.

- **Linux.** Install `curl`, `uv` and `rustup`, then run `./mach bootstrap`. On unsupported distributions, install the per-distribution package lists from the guide by hand. The Debian-like list includes `clang`, `cmake`, `llvm-dev` and `libharfbuzz-dev`, and Ubuntu also needs `libgstreamer-plugins-good1.0-dev`. No versions are given.
- **macOS.** Install Xcode, Homebrew, `uv` and `rustup`, then run `./mach bootstrap`. No Xcode version is given.
- **Windows.** Install `uv`, `rustup` (via the Visual Studio Community installer) and `winget`, plus these Visual Studio components:
  - Windows 10/11 SDK ≥ 10.0.19041.0
  - MSVC v143 x64/x86 build tools (Latest)
  - C++ ATL for v143
  Then run `.\mach bootstrap`. The guide recommends having a single Visual Studio version installed. Troubleshooting covers a 64-bit rustup default host, `LIBCLANG_PATH`, 8.3 filenames enabled (`fsutil behavior set disable8dot3 0`) and case sensitivity disabled on the checkout.

Upstream pins its own toolchain: Rust 1.99.1 at v0.8.0, per `docs/m1-servo-integration.md` on the M1 branch. Velarium's workspace uses stable, so the experimental host crate must keep its own toolchain file until the two converge.

## Next steps (in order, each gated on the previous)

1. M1: the Linux x86-64 host passes acceptance.
2. Linux ARM64: build the same host natively on `ubuntu-24.04-arm` and run the M1 fixture headless if possible. Upstream ships an aarch64 Linux binary, so this is the most promising second target, and it is also the Station OS target.
3. macOS (both architectures) and Windows x86-64: build the host and record build time, peak memory and native dependency versions.
4. Windows ARM64: first check whether upstream builds `aarch64-pc-windows-msvc` at all. Treat it as unsupported until there is evidence.

Add a platform abstraction layer only when a second platform's host code actually diverges. Per the architecture document, no empty crates are created ahead of need.
