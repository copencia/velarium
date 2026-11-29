# ADR 0003 — App origin and host bridge

Status: proposed

Builds on [ADR 0002](0002-ipc-capabilities.md). Tracks #4 (M2) and #6 (M4).

## Context

`file:` pages have opaque origins. That breaks module scripts, `fetch` and storage, which M2's SPA fixture needs. Under ADR 0002, opaque origins also can never hold capabilities. Velarium therefore needs two things:

- an eligible origin for the application's own files;
- a page-to-host channel on which Servo, not the page, identifies the caller.

These are the APIs available in the pinned Servo v0.8.0 (`4e136d8e`), as read from source:

- **`WebViewDelegate::load_web_resource`.** The embedder can answer any request a webview makes. This runs inside Servo's main fetch, after the CSP, mixed-content and HSTS steps and before the scheme fetch, so DNS and TLS are never reached. The request it exposes carries the URL, method, headers and referrer, but no body and no initiator origin.
- **`ProtocolRegistry` / `ProtocolHandler`.** These handle a custom scheme. The handler receives Servo's internal `Request`, including `origin` (the initiating document's origin, set by Servo's script and fetch code), `target_webview_id` and the body. With `is_fetchable` and `is_secure`, an `https` page can read the responses without CORS or mixed-content blocking. The body is streamed in chunks over IPC.
- **`UserContentManager` scripts** are per manager and apply only on reload, so they cannot deliver a per-document token.
- **`servo` 0.8.0 is published on crates.io**, matching the pinned tag, with its resources baked in by default.

## Decision

1. **Host crate.** `host/` is a normal crate that depends on `servo = "=0.8.0"`. It is its own Cargo workspace, with Servo's toolchain (1.99.1) and a lockfile seeded from upstream's. This replaces staging an example inside a Servo checkout, and lets the host depend on `velarium-ipc` directly.
2. **App origins.** `--serve https://<name>.velarium.localhost=DIR` serves a directory through `load_web_resource`. No socket is opened, so nothing else on the machine can reach the app's files.
   - Paths are percent-decoded segment by segment. `..`, separators, dot-files and anything outside the canonical root are refused.
   - Only `GET` and `HEAD` are allowed. Responses are `nosniff` and `no-store`.
   - Any `*.velarium.localhost` host that is not mounted gets a 404 and never reaches the network.
   - `https` makes the pages secure contexts and eligible origins under ADR 0002.
3. **Bridge.** The `velarium:` scheme has two `GET` endpoints:
   - `velarium://host/session` returns a session token only if Servo's attested request origin equals the origin of the webview's current top-level URL. Cross-origin frames are refused. Each handshake opens a new session and revokes the previous one, and a cross-origin navigation closes the session.
   - `velarium://host/call/<base64url envelope>` passes the attested webview and origin, plus the envelope, to the ADR 0002 `Dispatcher` and returns its response envelope.

   The envelope travels in the URL, bounded by the dispatcher's 64 KiB limit. The handler therefore never pulls a streamed body inside Servo's async network runtime.
4. **Policy** comes from the host command line (`--grant ORIGIN=CAPABILITY`) for now. It is empty by default.

## Evidence

The `Servo host experimental` workflow runs `scripts/servo-host-ipc-smoke.sh`, which uses the real TypeScript SDK. It checks that:

- the top-level document gets a session;
- `velarium.runtime.info` succeeds when granted;
- an unknown command returns `not_permitted`;
- a forged token returns `invalid_session`;
- a cross-origin frame is refused a session;
- a token handed to that frame returns `invalid_session`, even though the frame's origin is deliberately granted the same capability.

## Consequences and limits

- **Attestation holds against script, not against a compromised renderer.** This was verified from source in [security review 0001](../security/0001-bridge-attestation-review.md). A page script cannot set `Request::origin` or `target_webview_id`. A memory-corruption exploit can, in both process modes:
  - in single-process mode, the default, content shares the host's address space;
  - in multiprocess mode, the content process builds the request, and the network side does not check its origin or webview against the sender (`components/net/resource_thread.rs:844` in Servo 0.8.0).

  ADR 0002's renderer-compromise goal is therefore not met on Servo 0.8.0. Treat granted capabilities as reachable by any content-process code in the webview.
- **App serving covers every load.** Loads without a webview, such as a service worker's, reach `ServoDelegate::load_web_resource`. The host answers those from the same mounts. Dot-files are refused on the resolved path as well as the URL, which also covers symlinks and Windows 8.3 short names.
- **No CSP is applied to served apps yet.** One should be added per app at packaging time (M5).
- **The SDK owns the transport and handshake.** `connectToHost()` in `sdk/typescript` performs the handshake and sends calls over the bridge. The IPC fixture uses it, and its hostile frame still uses raw `fetch`. This is a convenience for app code. The host does not rely on it: anything a page can do with the SDK, it can do with raw `fetch`, and the host checks every request as if it came from raw `fetch`.
- **Query strings are ignored when serving files**, and there is no range or streaming support. That is acceptable for application bundles. Revisit it for media.
- **Only one webview is supported.** Multiple webviews need a per-webview `velarium-ipc` id mapping, which the host already keeps, plus window management.
