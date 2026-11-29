# @velarium/sdk

TypeScript client for the Velarium IPC protocol, version 1. It has no runtime dependencies. Pre-alpha and not yet published.

## Connecting to the native host

Pages served by the Velarium host (ADR 0003) connect with `connectToHost()`. It requests a session from `velarium://host/session` and returns a client that sends each call as one `GET velarium://host/call/<base64url envelope>`.

```ts
import { connectToHost, VelariumError, type BuiltinCommands } from "@velarium/sdk";

type AppCommands = {
  "app.orders.get": { request: { id: string }; response: { id: string; total: number } };
};

const client = await connectToHost<AppCommands & BuiltinCommands>({ timeoutMs: 5000 });
const order = await client.invoke("app.orders.get", { id: "42" });
```

- The host gives a session only to the webview's top-level document, on a mounted app origin. Each handshake revokes the webview's previous session, so connect once per document.
- A refused handshake rejects with `handshake_failed`. Its `status` is the HTTP status: 403 when the caller is not the top-level document, and 503 when the host could not open a session. A malformed handshake body, or a bridge that cannot be reached, also rejects with `handshake_failed`. The handshake can also fail with `timeout` (it shares `timeoutMs`) or `aborted` (`signal`).
- Each response answers exactly one request, so the bridge transport fails a call at once instead of waiting for its timeout. A network error, a non-2xx status or a malformed body gives `transport_failed`. A host error the host could not attribute to the request (`"id":null`) gives the host's code, with `local` false. After `transport_failed`, the host may or may not have run the command.
- `fetch` can be injected, for tests or other runtimes. It defaults to `globalThis.fetch`, looked up per request. `HOST_BRIDGE_URL`, `createHostTransport`, `encodeBase64Url` and `parseHandshake` are exported too.

## Generic client

`createClient` works over any `Transport`:

```ts
import { createClient, type BuiltinCommands } from "@velarium/sdk";

const client = createClient<AppCommands & BuiltinCommands>({ transport, session });
const order = await client.invoke("app.orders.get", { id: "42" }, { timeoutMs: 5000 });
```

`transport.send` may return a promise. If it rejects, the call fails at once with that `VelariumError`, or with `transport_failed` for any other reason. Transports that return nothing keep working as before and rely on the call timeout.

## Errors and trust

The host is the security boundary: it attests origin, checks the session and capability, and validates payloads. See [ADR 0002](../../docs/adr/0002-ipc-capabilities.md) and [ADR 0003](../../docs/adr/0003-app-origin-and-bridge.md). The SDK is a convenience. Its checks, including size bounds and strict parsing, protect the page from mistakes, not the host from the page.

Failures reject with a `VelariumError`. Its `code` is a host error code, or a client code such as `timeout`. `local` is true when the host never answered. `status` is set when an HTTP status from the bridge caused the error.

```sh
npm ci
npm run typecheck
npm test
npm run build
```

Tests run against the shared vectors in [contracts/ipc/v1](../../contracts/ipc/v1/vectors.json). The bridge tests use a fake `fetch` that decodes calls the way the host does. Requires Node 24 or later, which runs TypeScript tests directly.
