# @velarium/sdk

TypeScript client for the Velarium IPC protocol, version 1. It has no runtime dependencies. Pre-alpha and not yet published.

```ts
import { createClient, type BuiltinCommands } from "@velarium/sdk";

type AppCommands = {
  "app.orders.get": { request: { id: string }; response: { id: string; total: number } };
};

const client = createClient<AppCommands & BuiltinCommands>({ transport, session });
const order = await client.invoke("app.orders.get", { id: "42" }, { timeoutMs: 5000 });
```

`transport` and `session` come from the native host. Injecting them into the page is part of the M1 host work and is not defined yet.

The host is the security boundary: it attests origin, checks the session and capability, and validates payloads. See [ADR 0002](../../docs/adr/0002-ipc-capabilities.md). Failures reject with a `VelariumError`. Its `code` is a host error code, or a client code such as `timeout`. `local` is true when the host never answered.

```sh
npm ci
npm run typecheck
npm test
npm run build
```

Tests run against the shared vectors in [contracts/ipc/v1](../../contracts/ipc/v1/vectors.json). Requires Node 24 or later, which runs TypeScript tests directly.
