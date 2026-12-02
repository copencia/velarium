#!/usr/bin/env bash
# Experimental Linux x86_64 Buildroot sysroot build. No system package installation.
set -euo pipefail
if [[ $# != 2 ]]; then echo "usage: $0 BUILDROOT_OUTPUT CARGO_TARGET_DIR" >&2; exit 2; fi
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$(realpath "$1")"
mkdir -p "$2"
export CARGO_TARGET_DIR="$(realpath "$2")"
[[ "$(uname -sm)" == "Linux x86_64" ]]
cc="$out/host/bin/x86_64-buildroot-linux-gnu-gcc"
cxx="$out/host/bin/x86_64-buildroot-linux-gnu-g++"
ar="$out/host/bin/x86_64-buildroot-linux-gnu-ar"
for f in "$cc" "$cxx" "$ar" "$out/host/bin/pkg-config"; do test -x "$f"; done
sysroot="$("$cc" -print-sysroot)"
test -d "$sysroot/usr/include"
test -d "$sysroot/usr/lib"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$cc"
export HOST_CC=/usr/bin/gcc
export HOST_CXX=/usr/bin/g++
export HOST_AR=/usr/bin/ar
export HOST_PKG_CONFIG=/usr/bin/pkg-config
export CC_x86_64_unknown_linux_gnu="$cc"
export CXX_x86_64_unknown_linux_gnu="$cxx"
export AR_x86_64_unknown_linux_gnu="$ar"
export PKG_CONFIG_x86_64_unknown_linux_gnu="$out/host/bin/pkg-config"
export PKG_CONFIG_SYSROOT_DIR_x86_64_unknown_linux_gnu="$sysroot"
export PKG_CONFIG_LIBDIR_x86_64_unknown_linux_gnu="$sysroot/usr/lib/pkgconfig:$sysroot/usr/share/pkgconfig"
export PKG_CONFIG_ALLOW_CROSS_x86_64_unknown_linux_gnu=1
export PKG_CONFIG_PATH_x86_64_unknown_linux_gnu=""
export BINDGEN_EXTRA_CLANG_ARGS_x86_64_unknown_linux_gnu="--sysroot=$sysroot"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-cpu=x86-64"
cd "$root/host"
rustc -vV
"$cc" -dumpmachine
"$cc" -dumpfullversion
printf 'sysroot=%s\n' "$sysroot"
# Inspect target pkg-config modules before spending time on Servo.
for module in egl wayland-client xkbcommon fontconfig freetype2; do
  PKG_CONFIG_SYSROOT_DIR="$sysroot" PKG_CONFIG_LIBDIR="$PKG_CONFIG_LIBDIR_x86_64_unknown_linux_gnu" PKG_CONFIG_PATH= "$out/host/bin/pkg-config" --modversion "$module"
done
# Rust and C++ link probes use the same target compiler as the host build.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
printf 'int main(){return 0;}\n' > "$tmp/probe.cc"
"$cxx" "$tmp/probe.cc" -o "$tmp/cxx-probe"
printf 'fn main() { println!("target ABI probe"); }\n' > "$tmp/probe.rs"
rustc --target x86_64-unknown-linux-gnu -C "linker=$cc" -C target-cpu=x86-64 "$tmp/probe.rs" -o "$tmp/rust-probe"
readelf -l -d -V "$tmp/rust-probe"
# Explicit opt-in: preflight alone must never claim a Servo build.
if [[ "${VELARIUM_TARGET_COMPILE:-0}" != 1 ]]; then echo "Preflight complete; Servo not compiled"; exit 0; fi
# cc-rs uses HOST_CC for host dependencies, even when the triples match.
# Explicit host linker isolation also prevents Cargo build scripts and proc macros
# from picking up the target linker. A wrapper selects the linker by explicit --target.
wrapper="$tmp/rustc-wrapper"
cat > "$wrapper" <<'WRAPPER'
#!/usr/bin/env bash
set -euo pipefail
compiler="$1"; shift
target=false
for arg in "$@"; do
  if [[ "$arg" == --target || "$arg" == --target=* ]]; then target=true; break; fi
done
if ! $target; then
  exec "$compiler" "$@" -C linker=/usr/bin/gcc
fi
exec "$compiler" "$@"
WRAPPER
chmod +x "$wrapper"
export RUSTC_WRAPPER="$wrapper"
export VELARIUM_BUILD_REVISION="$(git -C "$root" rev-parse HEAD)"
cargo build --locked --target x86_64-unknown-linux-gnu --bin velarium-host
binary="$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/debug/velarium-host"
test -x "$binary"
readelf -h -l -d -V "$binary"
echo "Candidate (not yet runtime-qualified): $binary"
