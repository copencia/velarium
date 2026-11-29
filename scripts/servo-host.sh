#!/usr/bin/env bash
# Build the experimental Velarium host (host/), which depends on servo 0.8.0
# from crates.io. With --bootstrap, first installs Servo's system build
# dependencies via the pinned upstream checkout's `mach bootstrap`.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ "${1:-}" == --bootstrap ]]; then
  bash "$root/scripts/servo-baseline.sh" --bootstrap --skip-example
fi
cd "$root/host"
cargo build --locked
echo "Built: $root/host/target/debug/velarium-host"
