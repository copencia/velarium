#!/usr/bin/env bash
# M1 acceptance smoke test under X11 (Xvfb + openbox). Drives real input
# through the window system and checks the fixture DOM read back by the host:
# a mouse click increments the counter, typed text (including a space) reaches
# the input, a resize reaches the page, and the window closes cleanly.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
host="$root/host/target/debug/velarium-host"
out="$root/artifacts"
mkdir -p "$out"
log="$out/host.log"
export LIBGL_ALWAYS_SOFTWARE=1
export WINIT_X11_SCALE_FACTOR=1
text="velarium 1"

fail() {
  echo "SMOKE FAILED: $*" >&2
  echo "--- host log (tail) ---" >&2
  tail -n 80 "$log" >&2 || true
  exit 1
}

wait_for() { # marker seconds
  for ((i = 0; i < $2; i++)); do
    grep -q "^$1" "$log" && return 0
    kill -0 "$pid" 2>/dev/null || fail "host exited before $1"
    sleep 1
  done
  fail "timed out waiting for $1"
}

openbox >/dev/null 2>&1 &
wm=$!
sleep 2
"$host" --serve "https://velarium.localhost=$root/fixtures/m1" >"$log" 2>&1 &
pid=$!
trap 'kill "$pid" "$wm" 2>/dev/null || true' EXIT

started=$(date +%s)
wait_for VELARIUM_FIRST_PAINT 240
wait_for VELARIUM_LAYOUT 120
echo "first paint and layout after $(( $(date +%s) - started ))s"
layout="$(grep -m1 '^VELARIUM_LAYOUT ' "$log" | cut -d' ' -f2-)"
echo "layout: $layout"
# Layout is in CSS px; xdotool needs device px.
read -r bx by ix iy < <(jq -r '.devicePixelRatio as $d
  | [.increment.x, .increment.y, .input.x, .input.y] | map(. * $d | round) | @tsv' <<<"$layout")

window="$(xdotool search --sync --onlyvisible --pid "$pid" | head -n1)"
[[ -n "$window" ]] || fail "no visible window"
xdotool windowactivate --sync "$window"
xdotool mousemove --window "$window" "$bx" "$by" click 1
sleep 1
xdotool mousemove --window "$window" "$ix" "$iy" click 1
sleep 1
xdotool type --delay 60 "$text"
sleep 1
xdotool windowsize --sync "$window" 1000 700
sleep 3
import -window root "$out/fixture.png" || echo "screenshot failed (non-fatal)"

wmctrl -ic "$window"
for ((i = 0; i < 30; i++)); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 1
done
kill -0 "$pid" 2>/dev/null && fail "host did not exit within 30s of close"
wait "$pid" || fail "host exited with status $?"
grep -q '^VELARIUM_HOST_EXIT' "$log" || fail "no clean-exit marker"

dom="$(grep -m1 '^VELARIUM_DOM ' "$log" | cut -d' ' -f2-)"
[[ -n "$dom" ]] || fail "no DOM report"
echo "dom: $dom"
jq -e --arg text "$text" '.count == "1" and .input == $text and .size == "1000 × 700"' <<<"$dom" >/dev/null \
  || fail "DOM did not match: expected count 1, input \"$text\", size 1000 × 700"
echo "M1 smoke passed: paint, mouse click, keyboard text, resize and clean exit verified via DOM."
