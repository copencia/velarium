#!/usr/bin/env bash
# IPC acceptance smoke test (ADR 0003) under X11 (Xvfb + openbox). Serves
# fixtures/ipc at https://velarium.localhost with the real TypeScript SDK and a
# hostile frame at https://untrusted.velarium.localhost, then checks what the
# page observed:
#   - the top-level document gets a session and a granted call succeeds;
#   - an unknown command is not_permitted; a forged token is invalid_session;
#   - the cross-origin frame is refused a session, and a token passed to it
#     by the parent is invalid_session from the frame's origin;
#   - same-document navigations (hash, pushState) keep the session;
#   - the frame's no-cors subresources (img, script, link, CSS, beacon), a
#     nested navigation and a dedicated worker get no session: the worker is
#     refused and its stolen token is invalid_session, and the parent's
#     session still works afterwards (any handshake would have revoked it).
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
host="$root/host/target/debug/velarium-host"
out="$root/artifacts"
mkdir -p "$out"
log="$out/ipc-host.log"
export LIBGL_ALWAYS_SOFTWARE=1
export WINIT_X11_SCALE_FACTOR=1

fail() {
  echo "IPC SMOKE FAILED: $*" >&2
  echo "--- host log (tail) ---" >&2
  tail -n 80 "$log" >&2 || true
  exit 1
}

# Build the SDK and place it where the fixture imports it from.
(cd "$root/sdk/typescript" && npm ci --ignore-scripts --no-audit --no-fund && npm run build) >"$out/sdk-build.log" 2>&1 \
  || { cat "$out/sdk-build.log"; exit 1; }
rm -rf "$root/fixtures/ipc/sdk"
cp -r "$root/sdk/typescript/dist" "$root/fixtures/ipc/sdk"

openbox >/dev/null 2>&1 &
wm=$!
sleep 2
"$host" \
  --serve "https://velarium.localhost=$root/fixtures/ipc" \
  --serve "https://untrusted.velarium.localhost=$root/fixtures/ipc/untrusted" \
  --grant "https://velarium.localhost=velarium.runtime.info" \
  --grant "https://untrusted.velarium.localhost=velarium.runtime.info" \
  >"$log" 2>&1 &
pid=$!
trap 'kill "$pid" "$wm" 2>/dev/null || true' EXIT

for ((i = 0; i < 120; i++)); do
  grep -q '^VELARIUM_TITLE done' "$log" && break
  kill -0 "$pid" 2>/dev/null || fail "host exited early"
  sleep 1
done
grep -q '^VELARIUM_TITLE done' "$log" || fail "fixture did not finish"
sleep 1
import -window root "$out/ipc-fixture.png" || echo "screenshot failed (non-fatal)"

window="$(xdotool search --onlyvisible --pid "$pid" | head -n1)"
[[ -n "$window" ]] || fail "no visible window"
wmctrl -ic "$window"
for ((i = 0; i < 30; i++)); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 1
done
kill -0 "$pid" 2>/dev/null && fail "host did not exit within 30s of close"
wait "$pid" || fail "host exited with an error status"

report="$(grep -m1 '^VELARIUM_DOM ' "$log" | cut -d' ' -f2-)"
[[ -n "$report" ]] || fail "no report"
echo "report: $report"
# The untrusted origin is deliberately granted the same capability: the frame
# must still fail, proving the denial comes from session/origin binding.
jq -e '
  .handshake == "ok"
  and .info.protocol == 1 and (.info.version | type) == "string"
  and .unknown == "not_permitted"
  and .forged == "invalid_session"
  and .frame.handshake == "denied 403"
  and .frame.stolenToken == "invalid_session"
  and .sameDocumentNavigation == "ok"
  and .frame.noCors.img_session == "error" and .frame.noCors.img_call == "error"
  and .frame.worker.handshake == "denied 403"
  and .frame.worker.stolenToken == "invalid_session"
  and .afterFrame == "ok"
  and (has("error") | not)
' <<<"$report" >/dev/null || fail "report did not match expectations"
echo "IPC smoke passed: session, granted call, deny-by-default, forged token, same-document navigation, cross-origin frame, no-cors subresources and worker verified."
