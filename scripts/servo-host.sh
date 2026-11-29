#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bash "$root/scripts/servo-baseline.sh" "${@}"
checkout="$root/.servo-baseline"
# Use the upstream workspace and lockfile unchanged. The example source is
# staged under an existing Cargo package with the required dependencies.
cp "$root/experiments/m1/velarium_host.rs" "$checkout/components/servo/examples/velarium_host.rs"
cd "$checkout"
cargo build --locked -p servo --example velarium_host
echo "Run: $checkout/target/debug/examples/velarium_host $root/fixtures/m1/index.html"
