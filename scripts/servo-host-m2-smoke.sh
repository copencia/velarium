#!/usr/bin/env bash
# M2 acceptance smoke test under X11 (Xvfb + openbox). Builds the React SPA
# fixture (fixtures/m2) with Vite, serves the build at https://velarium.localhost
# and drives it with real mouse and keyboard input:
#   - initial Home view;
#   - a mouse click on the Details link shows the Details view;
#   - history.back() and history.forward() (called by the fixture's hooks, as
#     the host has no back/forward input) show Home and then Details again;
#   - a click focuses the input, typed text reaches it, Enter submits the form
#     and the value is stored;
#   - after a reload (triggered by the hooks once the submit is stored) the
#     value is read back from localStorage;
#   - the same-origin fetch of fixture.json succeeds;
#   - main is laid out as a CSS grid and the body uses the system-ui stack.
# Results are read back from the page's DOM report (fixtures/m2/velarium-hooks.js).
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
host="$root/host/target/debug/velarium-host"
fixture="$root/fixtures/m2"
out="$root/artifacts"
mkdir -p "$out"
log="$out/m2-host.log"
export LIBGL_ALWAYS_SOFTWARE=1
export WINIT_X11_SCALE_FACTOR=1
text="velarium m2"

fail() {
  echo "M2 SMOKE FAILED: $*" >&2
  echo "--- host log (tail) ---" >&2
  tail -n 80 "$log" >&2 || true
  exit 1
}

wait_for() { # pattern seconds
  for ((i = 0; i < $2; i++)); do
    grep -Eq "^$1" "$log" && return 0
    kill -0 "$pid" 2>/dev/null || fail "host exited before $1"
    sleep 1
  done
  fail "timed out waiting for $1"
}

(cd "$fixture" && rm -rf dist && npm ci --ignore-scripts --no-audit --no-fund && npm run build) \
  >"$out/m2-build.log" 2>&1 || { cat "$out/m2-build.log"; exit 1; }
cp "$fixture/dist/index.html" "$out/m2-index.html"

openbox >/dev/null 2>&1 &
wm=$!
sleep 2
"$host" --serve "https://velarium.localhost=$fixture/dist" >"$log" 2>&1 &
pid=$!
trap 'kill "$pid" "$wm" 2>/dev/null || true' EXIT

wait_for VELARIUM_FIRST_PAINT 240
wait_for VELARIUM_LAYOUT 120
layout="$(grep -m1 '^VELARIUM_LAYOUT ' "$log" | cut -d' ' -f2-)"
echo "layout: $layout"
jq -e '.phase == "home" and .details != null and .input != null' <<<"$layout" >/dev/null \
  || fail "fixture was not rendered at first load"
# Layout is in CSS px; xdotool needs device px.
read -r dx dy ix iy < <(jq -r '.devicePixelRatio as $d
  | [.details.x, .details.y, .input.x, .input.y] | map(. * $d | round) | @tsv' <<<"$layout")

window="$(xdotool search --sync --onlyvisible --pid "$pid" | head -n1)"
[[ -n "$window" ]] || fail "no visible window"
xdotool windowactivate --sync "$window"
sleep 1
xdotool mousemove --window "$window" "$dx" "$dy" click 1
wait_for 'VELARIUM_TITLE velarium-m2-(history|done)' 30
grep -q '^VELARIUM_TITLE velarium-m2-history' "$log" || fail "history steps did not complete"
sleep 1
xdotool mousemove --window "$window" "$ix" "$iy" click 1
sleep 1
xdotool type --delay 60 "$text"
sleep 1
xdotool key Return
wait_for 'VELARIUM_TITLE velarium-m2-done' 60
sleep 2
import -window root "$out/m2-fixture.png" || echo "screenshot failed (non-fatal)"

wmctrl -ic "$window"
for ((i = 0; i < 30; i++)); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 1
done
kill -0 "$pid" 2>/dev/null && fail "host did not exit within 30s of close"
wait "$pid" || fail "host exited with an error status"
grep -q '^VELARIUM_HOST_EXIT' "$log" || fail "no clean-exit marker"

report="$(grep -m1 '^VELARIUM_DOM ' "$log" | cut -d' ' -f2-)"
[[ -n "$report" ]] || fail "no DOM report"
echo "report: $report"
jq . <<<"$report" >"$out/m2-report.json" || true
jq -e --arg text "$text" '
  .phase == "done" and (has("error") | not)
  and .loads == 2
  and .initial.view == "Home" and .initial.hash == ""
  and .details.view == "Details" and .details.hash == "#/details"
  and .back.view == "Home" and .back.hash == ""
  and .forward.view == "Details" and .forward.hash == "#/details"
  and .submit.focusedInput and .submit.defaultPrevented
  and .submit.input == $text and .submit.stored == $text and .submit.localStorage == $text
  and .reload.stored == $text and .reload.view == "Details"
  and .reload.fetch == "ok"
  and .styles.mainDisplay == "grid" and .styles.mainRowGap == "16px"
  and (.styles.bodyFontFamily | test("system-ui"))
  and .styles.bodyFontSize == "18px"
  and .styles.headingSize.width > 0 and .styles.headingSize.height > 0
' <<<"$report" >/dev/null || fail "report did not match expectations"
echo "M2 smoke passed: Home, Details click, back/forward, focus + typing + Enter submit, localStorage across reload, same-origin fetch, CSS grid and system font verified via DOM."
