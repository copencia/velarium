#!/usr/bin/env bash
# Fetch the pinned Servo revision and build its direct-embedding example.
#   --bootstrap     run `./mach bootstrap` (installs system packages via sudo)
#   --skip-example  fetch (and bootstrap) only; used by servo-host.sh
set -euo pipefail
revision=4e136d8ef31b7c4748fbfac606ca463f3efd7537
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
checkout="$root/.servo-baseline"
bootstrap=false
example=true
for arg in "$@"; do
  case "$arg" in
    --bootstrap) bootstrap=true ;;
    --skip-example) example=false ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done
# Linux x86-64 (M1), Linux ARM64 and macOS on both architectures (M3). Apple
# silicon reports arm64.
case "$(uname -s)/$(uname -m)" in
  Linux/x86_64 | Linux/aarch64 | Darwin/arm64 | Darwin/x86_64) ;;
  *)
    echo "Servo baseline supports Linux x86-64/aarch64 and macOS arm64/x86-64 only (got $(uname -s) $(uname -m))" >&2
    exit 2
    ;;
esac
if [[ ! -d "$checkout/.git" ]]; then
  git init -q "$checkout"
  git -C "$checkout" remote add origin https://github.com/servo/servo.git
fi
# Shallow fetch of exactly the pinned commit; the full history is not needed.
git -C "$checkout" fetch -q --depth 1 origin "$revision"
git -C "$checkout" checkout -q --detach FETCH_HEAD
test "$(git -C "$checkout" rev-parse HEAD)" = "$revision"
cd "$checkout"
if $bootstrap; then
  # Same flags as upstream CI. On Linux --yes makes apt-get non-interactive; on
  # macOS bootstrap runs `brew bundle` and --yes lets it install GStreamer via sudo.
  ./mach bootstrap --yes --skip-lints --skip-nextest
fi
if $example; then
  cargo build --locked -p servo --example winit_minimal
  echo "Upstream direct-embedding example built."
fi
