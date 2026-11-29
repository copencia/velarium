#!/usr/bin/env bash
# Build the experimental Velarium host inside the pinned Servo workspace.
# Arguments are passed to servo-baseline.sh (e.g. --bootstrap).
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bash "$root/scripts/servo-baseline.sh" --skip-example "$@"
checkout="$root/.servo-baseline"
examples="$checkout/components/servo/examples"
# Stage the host as a multi-file example of the servo package, so it uses the
# upstream workspace and lockfile unchanged.
rm -rf "$examples/velarium_host" "$examples/velarium_host.rs"
cp -r "$root/experiments/m1/velarium_host" "$examples/velarium_host"
cd "$checkout"
cargo build --locked -p servo --example velarium_host
echo "Run: $checkout/target/debug/examples/velarium_host $root/fixtures/m1/index.html"
