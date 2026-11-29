#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "$root/artifacts"
log="$root/artifacts/host.log"
export LIBGL_ALWAYS_SOFTWARE=1
"$root/.servo-baseline/target/debug/examples/velarium_host" "$root/fixtures/m1/index.html" >"$log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT
for ((i=0;i<90;i++)); do
  if grep -q VELARIUM_FIRST_PAINT "$log"; then break; fi
  kill -0 "$pid"
  sleep 1
done
grep -q VELARIUM_FIRST_PAINT "$log"
window="$(xdotool search --onlyvisible --pid "$pid" | head -n1)"
xdotool windowsize "$window" 1000 700
xdotool windowclose "$window"
for ((i=0;i<30;i++)); do
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 1
done
if kill -0 "$pid" 2>/dev/null; then echo "Host failed to exit"; exit 1; fi
wait "$pid"
grep -q VELARIUM_HOST_EXIT "$log"
echo "Window lifecycle smoke passed; DOM and input still require interactive verification."
