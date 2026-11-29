# ADR 0002 — Capability-scoped IPC

Status: proposed

Tracking: #6 (M4).

## Context

Web content hosted by Velarium needs a way to call native code, without the general-purpose bridges (shell, filesystem, raw sockets, devices) that make embedded web runtimes a common escalation path. Velarium has no native Servo host yet (M1), so the contract and its enforcement must be defined and tested independently of the engine, and then wired in at the host boundary.

## Threat model

- **The renderer may be compromised.** Script, or a renderer exploit, controls every byte of every message. Nothing in a message is trusted, including its claimed origin, ids and command names.
- **Trust comes from host attestation.** The native host knows which webview a message came from, and the origin of the document committed in it. That pair, not the message, identifies the caller.
- **Documents change under in-flight messages.** A navigation can commit a new document, possibly cross-origin, while messages from the old one are queued. Those messages must not be honoured for the new document.
- **Resource exhaustion.** Oversized or deeply nested input must be rejected before full decoding. Responses are bounded too.
- **Probing.** A page without a grant should not learn which commands exist.

Out of scope for this ADR: process isolation between renderer and host, delivery of the session token into the page (M1 host integration), and rate limiting (M6 security review).

## Decision

`velarium-ipc` (Rust) and `@velarium/sdk` (TypeScript) implement protocol version 1:

```text
request  {"v":1,"id":<0..2^53-1>,"session":"<token>","cmd":"<name>","payload":<json>}
response {"v":1,"id":<id>,"ok":<json>}
       | {"v":1,"id":<id|null>,"error":{"code":"<code>","message":"<text>"}}
```

The host checks each message in this order and stops at the first failure:

1. **Bounds.** At most 64 KiB and nesting depth 32 by default, checked on raw bytes before decoding.
2. **Strict envelope.** Unknown or duplicate fields are errors. A message cannot carry its own `origin`. Command names and tokens must be literal strings without escapes.
3. **Version.** Any other `v` returns `unsupported_version`.
4. **Session.** The host opens one session per webview when a navigation commits an eligible origin, which revokes the previous session. The 256-bit token must match the session for both the attested webview and the attested origin. Tokens are compared in constant time.
5. **Command and capability.** A call succeeds only when an exact origin has been granted an exact capability. There are no wildcards. An unknown command and an ungranted one both return `not_permitted`, and so do built-ins until they are granted.
6. **Typed payload.** The payload is decoded into the command's request type. Request types should deny unknown fields.
7. **Handler.** Panics are contained and return `internal`. Handler messages are capped at 256 characters. Responses over the size limit become `internal`.

**Eligible origins** are WHATWG tuple origins over `https`, plus `http` on loopback for development. Opaque origins (`file:`, `data:`, `blob:`, `about:`, sandboxed documents and custom schemes) cannot hold capabilities or sessions. Policy files must use the canonical origin serialization.

**Names** are dotted lowercase segments, `[a-z][a-z0-9_]*`, with 2–8 segments and at most 128 characters. Commands and capabilities cannot use these namespaces: `shell`, `process`, `exec`, `fs`, `filesystem`, `net`, `socket`, `http`, `usb`, `hid`, `serial`, `bluetooth`, `device` or `env`. A narrowly scoped alternative, such as a user-mediated file picker, needs its own ADR and a specific namespace. `velarium.*` is reserved for framework built-ins.

**Conformance.** Both implementations test against `contracts/ipc/v1/vectors.json`. Changing the wire format requires a new protocol version and a new vector set.

**The SDK** shapes requests and strictly parses responses. It bounds pending calls, request size and wait time. It ignores responses that are malformed or carry an unknown id. It is a convenience, not a security boundary.

## Consequences

- Applications declare commands as Rust types and TypeScript types. Generating the TypeScript side from Rust is a candidate follow-up once the command set grows.
- Custom-scheme app bundles (for example `velarium://app`) have opaque origins under the URL standard, so they cannot hold capabilities today. M5 packaging must choose an eligible origin for bundled apps, for example a loopback or `https` virtual host, and verify Servo's origin semantics for it. Velarium should not invent a non-standard origin model.
- How the host injects the session token and transport into the page, and how it attributes messages to webviews in Servo, is still unverified. That is part of M1 integration.
