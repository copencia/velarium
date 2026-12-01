#!/usr/bin/env bash
# macOS acceptance smoke tests, run in the logged-in desktop session of a
# GitHub-hosted macOS runner. The same three suites and DOM checks as the Linux
# scripts (servo-host-smoke.sh, servo-host-ipc-smoke.sh, servo-host-m2-smoke.sh),
# with the window system driven differently:
#   - window bounds and real mouse clicks: scripts/macos-window.swift
#     (CGWindowList and CGEvent);
#   - focus, typing, Return, resize and the close button: System Events via
#     osascript (keystrokes and the window's accessibility attributes);
#   - screenshots: screencapture.
# Page coordinates are CSS px; the host sets the page scale from the window's
# backing scale, so one CSS px is one point and no scaling is applied.
#
# Usage: servo-host-smoke-macos.sh m1|ipc|m2
set -euo pipefail
suite="${1:-}"
case "$suite" in m1 | ipc | m2) ;; *) echo "usage: $0 m1|ipc|m2" >&2; exit 2 ;; esac
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
host="$root/host/target/debug/velarium-host"
out="$root/artifacts"
mkdir -p "$out"
log="$out/$suite-host.log"
helper="$out/macos-window"
pid=""

fail() {
  echo "$suite SMOKE FAILED: $*" >&2
  screencapture -x "$out/$suite-failure.png" 2>/dev/null || true
  echo "--- host log (tail) ---" >&2
  tail -n 80 "$log" >&2 || true
  exit 1
}

wait_for() { # pattern seconds
  local i
  for ((i = 0; i < $2; i++)); do
    grep -Eq "^$1" "$log" && return 0
    kill -0 "$pid" 2>/dev/null || fail "host exited before $1"
    sleep 1
  done
  fail "timed out waiting for $1"
}

system_events() { # AppleScript run against the host's process
  osascript -e "tell application \"System Events\" to tell (first process whose unix id is $pid)" \
    -e "$1" -e "end tell"
}

# Sets globals wx wy ww wh tb (window origin, size and title bar, in points).
window_bounds() {
  local i
  for ((i = 0; i < 30; i++)); do
    if read -r wx wy ww wh tb < <("$helper" bounds "$pid" 2>/dev/null); then
      return 0
    fi
    sleep 1
  done
  fail "no on-screen window for the host"
}

click_page() { # css-x css-y
  "$helper" click "$((wx + $1))" "$((wy + tb + $2))" || fail "click at $1,$2 failed"
}

focus_host() {
  system_events 'set frontmost to true' >/dev/null || fail "could not bring the host to the front"
}

close_and_wait() {
  system_events 'click (first button of window 1 whose subrole is "AXCloseButton")' >/dev/null \
    || fail "could not press the window's close button"
  local i
  for ((i = 0; i < 30; i++)); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
  done
  kill -0 "$pid" 2>/dev/null && fail "host did not exit within 30s of close"
  wait "$pid" || fail "host exited with an error status"
  grep -q '^VELARIUM_HOST_EXIT' "$log" || fail "no clean-exit marker"
}

if [[ ! -x "$helper" ]]; then
  swiftc -O "$root/scripts/macos-window.swift" -o "$helper"
fi
"$helper" access
"$helper" screens

launch() { # host arguments
  "$host" "$@" >"$log" 2>&1 &
  pid=$!
  trap 'kill "$pid" 2>/dev/null || true' EXIT
}

case "$suite" in
m1)
  text="velarium 1"
  launch --serve "https://velarium.localhost=$root/fixtures/m1"
  started=$(date +%s)
  wait_for VELARIUM_FIRST_PAINT 240
  wait_for VELARIUM_LAYOUT 120
  echo "first paint and layout after $(($(date +%s) - started))s"
  layout="$(grep -m1 '^VELARIUM_LAYOUT ' "$log" | cut -d' ' -f2-)"
  echo "layout: $layout"
  read -r bx by ix iy < <(jq -r '[.increment.x, .increment.y, .input.x, .input.y] | @tsv' <<<"$layout")
  window_bounds
  echo "window: origin $wx,$wy size ${ww}x$wh title bar $tb"
  focus_host
  sleep 1
  click_page "$bx" "$by"
  sleep 1
  click_page "$ix" "$iy"
  sleep 1
  system_events "keystroke \"$text\"" >/dev/null || fail "keystrokes failed"
  sleep 1
  # Shrink the existing window so the requested frame fits even on small CI displays.
  # The frame includes the title bar; the page gets the content area.
  target_w=$((ww - 120))
  target_h=$((wh - tb - 100))
  [[ "$target_w" -ge 400 && "$target_h" -ge 300 ]] || fail "initial window too small for resize test"
  expected_size="$target_w × $target_h"
  system_events "set size of window 1 to {$target_w, $((target_h + tb))}" >/dev/null || fail "resize failed"
  sleep 3
  window_bounds
  echo "resized frame: ${ww}x$wh; expected viewport: $expected_size"
  screencapture -x "$out/fixture.png" || echo "screenshot failed (non-fatal)"
  close_and_wait
  dom="$(grep -m1 '^VELARIUM_DOM ' "$log" | cut -d' ' -f2-)"
  [[ -n "$dom" ]] || fail "no DOM report"
  echo "dom: $dom"
  jq -e --arg text "$text" --arg size "$expected_size" '.count == "1" and .input == $text and .size == $size' <<<"$dom" >/dev/null \
    || fail "DOM did not match: expected count 1, input \"$text\", size $expected_size"
  echo "M1 smoke passed: paint, mouse click, keyboard text, resize and clean exit verified via DOM."
  ;;
ipc)
  (cd "$root/sdk/typescript" && npm ci --ignore-scripts --no-audit --no-fund && npm run build) >"$out/sdk-build.log" 2>&1 \
    || { cat "$out/sdk-build.log"; exit 1; }
  rm -rf "$root/fixtures/ipc/sdk"
  cp -r "$root/sdk/typescript/dist" "$root/fixtures/ipc/sdk"
  launch \
    --serve "https://velarium.localhost=$root/fixtures/ipc" \
    --serve "https://untrusted.velarium.localhost=$root/fixtures/ipc/untrusted" \
    --grant "https://velarium.localhost=velarium.runtime.info" \
    --grant "https://untrusted.velarium.localhost=velarium.runtime.info"
  wait_for 'VELARIUM_TITLE done' 240
  sleep 1
  screencapture -x "$out/ipc-fixture.png" || echo "screenshot failed (non-fatal)"
  close_and_wait
  report="$(grep -m1 '^VELARIUM_DOM ' "$log" | cut -d' ' -f2-)"
  [[ -n "$report" ]] || fail "no report"
  echo "report: $report"
  # As on Linux, the untrusted origin is granted the same capability on purpose.
  jq -e '
    .handshake == "ok"
    and .info.protocol == 1 and (.info.version | type) == "string"
    and .unknown == "not_permitted"
    and .forged == "invalid_session"
    and .frame.handshake == "denied 403"
    and .frame.stolenToken == "invalid_session"
    and (has("error") | not)
  ' <<<"$report" >/dev/null || fail "report did not match expectations"
  echo "IPC smoke passed: session, granted call, deny-by-default, forged token and cross-origin frame verified."
  ;;
m2)
  text="velarium m2"
  fixture="$root/fixtures/m2"
  (cd "$fixture" && rm -rf dist && npm ci --ignore-scripts --no-audit --no-fund && npm run build) \
    >"$out/m2-build.log" 2>&1 || { cat "$out/m2-build.log"; exit 1; }
  launch --serve "https://velarium.localhost=$fixture/dist"
  wait_for VELARIUM_FIRST_PAINT 240
  wait_for VELARIUM_LAYOUT 120
  layout="$(grep -m1 '^VELARIUM_LAYOUT ' "$log" | cut -d' ' -f2-)"
  echo "layout: $layout"
  jq -e '.phase == "home" and .details != null and .input != null' <<<"$layout" >/dev/null \
    || fail "fixture was not rendered at first load"
  read -r dx dy ix iy < <(jq -r '[.details.x, .details.y, .input.x, .input.y] | @tsv' <<<"$layout")
  window_bounds
  echo "window: origin $wx,$wy size ${ww}x$wh title bar $tb"
  focus_host
  sleep 1
  click_page "$dx" "$dy"
  wait_for 'VELARIUM_TITLE velarium-m2-(history|done)' 30
  grep -q '^VELARIUM_TITLE velarium-m2-history' "$log" || fail "history steps did not complete"
  sleep 1
  click_page "$ix" "$iy"
  sleep 1
  system_events "keystroke \"$text\"" >/dev/null || fail "keystrokes failed"
  sleep 1
  system_events 'key code 36' >/dev/null || fail "Return failed" # Return
  wait_for 'VELARIUM_TITLE velarium-m2-done' 60
  sleep 2
  screencapture -x "$out/m2-fixture.png" || echo "screenshot failed (non-fatal)"
  close_and_wait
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
  ;;
esac
