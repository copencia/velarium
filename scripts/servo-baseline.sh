#!/usr/bin/env bash
set -euo pipefail
revision=4e136d8ef31b7c4748fbfac606ca463f3efd7537
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
checkout="$root/.servo-baseline"
if [[ "$(uname -s)" != Linux || "$(uname -m)" != x86_64 ]]; then
  echo "M1 baseline targets Linux x86-64" >&2
  exit 2
fi
if [[ ! -d "$checkout" ]]; then
  git clone --no-checkout https://github.com/servo/servo.git "$checkout"
fi
cd "$checkout"
git fetch origin "$revision"
git checkout --detach "$revision"
test "$(git rev-parse HEAD)" = "$revision"
if [[ "${1:-}" == --bootstrap ]]; then
  ./mach bootstrap
fi
cargo build --locked -p servo --example winit_minimal
echo "Upstream direct-embedding example built; Velarium host is not yet implemented."
