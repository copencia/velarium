import assert from "node:assert/strict";
import { test } from "node:test";

import {
  connectToHost,
  createClient,
  createHostTransport,
  encodeBase64Url,
  HOST_BRIDGE_URL,
  parseHandshake,
  VelariumError,
  type BuiltinCommands,
  type FetchLike,
} from "../src/index.ts";

const TOKEN = "0123456789abcdef".repeat(4);
const CALL_PREFIX = HOST_BRIDGE_URL + "/call/";

type Reply = { status: number; body: string } | Error;

function reply(status: number, body: string): Reply {
  return { status, body };
}

/** A fake `fetch` that records URLs and answers through `handler`. */
function fakeFetch(handler: (url: string) => Reply | Promise<Reply>) {
  const urls: string[] = [];
  const fetch: FetchLike = async (url) => {
    urls.push(url);
    const r = await handler(url);
    if (r instanceof Error) throw r;
    return { ok: r.status >= 200 && r.status < 300, status: r.status, text: async () => r.body };
  };
  return { fetch, urls };
}

/** Decodes a bridge call URL the way the host does (strict base64url, no padding). */
function decodeCall(url: string): string {
  assert.ok(url.startsWith(CALL_PREFIX), url);
  const encoded = url.slice(CALL_PREFIX.length);
  assert.match(encoded, /^[A-Za-z0-9_-]*$/);
  assert.notEqual(encoded.length % 4, 1, "not a valid unpadded base64 length");
  const bytes = Buffer.from(encoded, "base64url");
  assert.equal(bytes.toString("base64url"), encoded, "canonical encoding");
  return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
}

/** Answers like the host: session handshake, then echo of runtime info by id. */
function fakeHost(session = TOKEN) {
  return fakeFetch((url) => {
    if (url === HOST_BRIDGE_URL + "/session") return reply(200, JSON.stringify({ v: 1, session }));
    const request = JSON.parse(decodeCall(url));
    if (request.session !== session) {
      return reply(200, JSON.stringify({ v: 1, id: request.id, error: { code: "invalid_session", message: "The request session is not valid." } }));
    }
    if (request.cmd !== "velarium.runtime.info") {
      return reply(200, JSON.stringify({ v: 1, id: request.id, error: { code: "not_permitted", message: "The request is not permitted." } }));
    }
    return reply(200, JSON.stringify({ v: 1, id: request.id, ok: { protocol: 1, version: "test" } }));
  });
}

const isError = (code: string, local: boolean, status?: number) => (e: unknown) =>
  e instanceof VelariumError && e.code === code && e.local === local && e.status === status;

test("base64url vectors: empty, ASCII, padding lengths and multi-byte UTF-8", () => {
  const cases: [string, string][] = [
    ["", ""],
    ["f", "Zg"],
    ["fo", "Zm8"],
    ["foo", "Zm9v"],
    ["foob", "Zm9vYg"],
    ['{"v":1}', "eyJ2IjoxfQ"],
    ["é", "w6k"],
    ["€", "4oKs"],
    ["😀", "8J-YgA"],
    ["??>", "Pz8-"],
    ["???", "Pz8_"],
  ];
  for (const [text, expected] of cases) assert.equal(encodeBase64Url(text), expected, text);
});

test("base64url matches Node's encoder for varied UTF-8 input", () => {
  const samples = ["héllo wörld", "日本語テキスト", "a\u0000b", "\u{10FFFF}", "x".repeat(1000), "🌍".repeat(333)];
  for (let n = 0; n < 256; n++) samples.push(String.fromCharCode(n).repeat(n % 7));
  for (const text of samples) {
    assert.equal(encodeBase64Url(text), Buffer.from(text, "utf8").toString("base64url"));
  }
});

test("lone surrogates are encoded as U+FFFD, never thrown", () => {
  assert.equal(encodeBase64Url("\uD800"), Buffer.from("�", "utf8").toString("base64url"));
});

test("handshake bodies are parsed strictly", () => {
  assert.equal(parseHandshake(JSON.stringify({ v: 1, session: TOKEN })), TOKEN);
  const bad = [
    "",
    "null",
    "[]",
    "not json",
    JSON.stringify({ v: 2, session: TOKEN }),
    JSON.stringify({ v: "1", session: TOKEN }),
    JSON.stringify({ session: TOKEN }),
    JSON.stringify({ v: 1 }),
    JSON.stringify({ v: 1, session: TOKEN, extra: true }),
    JSON.stringify({ v: 1, session: TOKEN.toUpperCase() }),
    JSON.stringify({ v: 1, session: TOKEN.slice(1) }),
    JSON.stringify({ v: 1, session: TOKEN + "0" }),
    JSON.stringify({ v: 1, session: TOKEN.slice(1) + "g" }),
    JSON.stringify({ v: 1, session: TOKEN + "\n" }),
    JSON.stringify({ v: 1, session: 1 }),
  ];
  for (const body of bad) assert.equal(parseHandshake(body), null, body);
});

test("connectToHost handshakes and round-trips calls through the bridge", async () => {
  const host = fakeHost();
  type App = BuiltinCommands & { "app.orders.read": { request: Record<string, never>; response: unknown } };
  const client = await connectToHost<App>({ fetch: host.fetch });
  assert.equal(client.session, TOKEN);
  assert.equal(host.urls[0], "velarium://host/session");
  assert.deepEqual(await client.invoke("velarium.runtime.info", {}), { protocol: 1, version: "test" });
  const sent = JSON.parse(decodeCall(host.urls[1]!));
  assert.deepEqual(sent, { v: 1, id: 1, session: TOKEN, cmd: "velarium.runtime.info", payload: {} });
  await assert.rejects(client.invoke("app.orders.read", {}), isError("not_permitted", false));
  assert.equal(host.urls.length, 3, "one fetch per message");
  client.close();
});

test("multi-byte payloads survive the bridge", async () => {
  type Echo = { "app.echo": { request: { text: string }; response: { text: string } } };
  const host = fakeFetch((url) => {
    if (!url.startsWith(CALL_PREFIX)) return reply(200, JSON.stringify({ v: 1, session: TOKEN }));
    const request = JSON.parse(decodeCall(url));
    return reply(200, JSON.stringify({ v: 1, id: request.id, ok: request.payload }));
  });
  const client = await connectToHost<Echo>({ fetch: host.fetch });
  const text = "héllo 日本 😀 \u0000";
  assert.deepEqual(await client.invoke("app.echo", { text }), { text });
});

test("handshake refusals reject with handshake_failed and the HTTP status", async () => {
  for (const status of [403, 503, 404]) {
    const host = fakeFetch(() => reply(status, ""));
    await assert.rejects(connectToHost({ fetch: host.fetch }), isError("handshake_failed", true, status));
  }
});

test("malformed handshake bodies reject with handshake_failed", async () => {
  const bodies = [
    "",
    "{",
    JSON.stringify({ v: 1, session: TOKEN, admin: true }),
    JSON.stringify({ v: 1, session: "0".repeat(63) }),
    JSON.stringify({ v: 1, session: "A".repeat(64) }),
    JSON.stringify({ v: 2, session: TOKEN }),
  ];
  for (const body of bodies) {
    const host = fakeFetch(() => reply(200, body));
    await assert.rejects(connectToHost({ fetch: host.fetch }), isError("handshake_failed", true, 200), body);
  }
});

test("handshake network errors, a throwing fetch and a missing fetch reject without throwing", async () => {
  const network = fakeFetch(() => new TypeError("NetworkError"));
  await assert.rejects(connectToHost({ fetch: network.fetch }), isError("handshake_failed", true));

  const syncThrow: FetchLike = () => {
    throw new Error("boom");
  };
  const p = connectToHost({ fetch: syncThrow });
  assert.ok(p instanceof Promise);
  await assert.rejects(p, isError("handshake_failed", true));

  const original = globalThis.fetch;
  // @ts-expect-error: simulate an environment without fetch.
  delete globalThis.fetch;
  try {
    const missing = connectToHost();
    assert.ok(missing instanceof Promise);
    await assert.rejects(missing, isError("handshake_failed", true));
  } finally {
    globalThis.fetch = original;
  }
});

test("the default fetch is globalThis.fetch, looked up at call time", async () => {
  const host = fakeHost();
  const original = globalThis.fetch;
  globalThis.fetch = host.fetch as typeof globalThis.fetch;
  try {
    const client = await connectToHost();
    assert.deepEqual(await client.invoke("velarium.runtime.info", {}), { protocol: 1, version: "test" });
  } finally {
    globalThis.fetch = original;
  }
  assert.equal(host.urls.length, 2);
});

test("a hanging handshake times out, and abort works before and during it", async () => {
  const hang = fakeFetch(() => new Promise<Reply>(() => {}));
  await assert.rejects(connectToHost({ fetch: hang.fetch, timeoutMs: 10 }), isError("timeout", true));

  const pre = new AbortController();
  pre.abort();
  await assert.rejects(connectToHost({ fetch: hang.fetch, signal: pre.signal }), isError("aborted", true));

  const during = new AbortController();
  const p = connectToHost({ fetch: hang.fetch, signal: during.signal });
  during.abort();
  await assert.rejects(p, isError("aborted", true));
});

test("the handshake fetch receives an abort signal that fires on timeout", async () => {
  let seen: AbortSignal | undefined;
  const fetch: FetchLike = (_url, init) => {
    seen = init?.signal;
    return new Promise(() => {});
  };
  await assert.rejects(connectToHost({ fetch, timeoutMs: 5 }), isError("timeout", true));
  assert.equal(seen?.aborted, true);
});

test("non-2xx call responses fail promptly with transport_failed and the status", async () => {
  for (const status of [400, 404, 405, 413, 500]) {
    const host = fakeFetch((url) =>
      url.startsWith(CALL_PREFIX) ? reply(status, JSON.stringify({ status })) : reply(200, JSON.stringify({ v: 1, session: TOKEN })),
    );
    const client = await connectToHost({ fetch: host.fetch, timeoutMs: 60_000 });
    await assert.rejects(client.invoke("velarium.runtime.info", {}), isError("transport_failed", true, status));
    client.close();
  }
});

test("network errors on a call fail promptly with transport_failed", async () => {
  const host = fakeFetch((url) =>
    url.startsWith(CALL_PREFIX) ? new TypeError("NetworkError") : reply(200, JSON.stringify({ v: 1, session: TOKEN })),
  );
  const client = await connectToHost({ fetch: host.fetch, timeoutMs: 60_000 });
  await assert.rejects(client.invoke("velarium.runtime.info", {}), isError("transport_failed", true));
});

test("malformed call bodies fail promptly with transport_failed", async () => {
  for (const body of ["", "not json", JSON.stringify({ v: 1, id: 1, ok: {}, extra: 1 })]) {
    const host = fakeFetch((url) => (url.startsWith(CALL_PREFIX) ? reply(200, body) : reply(200, JSON.stringify({ v: 1, session: TOKEN }))));
    const client = await connectToHost({ fetch: host.fetch, timeoutMs: 60_000 });
    await assert.rejects(client.invoke("velarium.runtime.info", {}), isError("transport_failed", true, 200), body);
  }
});

test("the host's unattributed invalid_session envelope fails the call with the host code", async () => {
  // What the host returns when the caller has no attested origin (host/src/main.rs NO_SESSION).
  const noSession = '{"v":1,"id":null,"error":{"code":"invalid_session","message":"The request session is not valid."}}';
  const host = fakeFetch(() => reply(200, noSession));
  const client = createClient({ transport: createHostTransport({ fetch: host.fetch }), session: TOKEN, timeoutMs: 60_000 });
  await assert.rejects(client.invoke("velarium.runtime.info", {}), isError("invalid_session", false, 200));
});

test("a forged token through the host transport is refused by the host", async () => {
  const host = fakeHost();
  const client = createClient({ transport: createHostTransport({ fetch: host.fetch }), session: "0".repeat(64) });
  await assert.rejects(client.invoke("velarium.runtime.info", {}), isError("invalid_session", false));
});

test("the transport bounds message size before encoding and never fetches oversized messages", async () => {
  const host = fakeFetch((url) => (decodeCall(url), reply(200, "not an envelope")));
  const transport = createHostTransport({ fetch: host.fetch, maxMessageBytes: 8 });
  transport.subscribe(() => {});
  await assert.rejects(Promise.resolve(transport.send("é".repeat(5))), isError("message_too_large", true));
  assert.equal(host.urls.length, 0);
  // Exactly at the bound is sent (and answered here with a malformed reply).
  await assert.rejects(Promise.resolve(transport.send("é".repeat(4))), isError("transport_failed", true, 200));
  assert.equal(host.urls.length, 1);
});

test("the client's own size bound applies to connectToHost", async () => {
  const host = fakeHost();
  const client = await connectToHost<{ "app.any": { request: unknown; response: unknown } }>({
    fetch: host.fetch,
    maxMessageBytes: 64,
  });
  await assert.rejects(client.invoke("app.any", { text: "x".repeat(100) }), isError("message_too_large", true));
  assert.equal(host.urls.length, 1, "only the handshake was fetched");
});

test("transport send never throws synchronously", () => {
  const throwing: FetchLike = () => {
    throw new Error("boom");
  };
  const transport = createHostTransport({ fetch: throwing });
  const result = transport.send("{}");
  assert.ok(result instanceof Promise);
  return assert.rejects(Promise.resolve(result), isError("transport_failed", true));
});

test("responses arriving after close are dropped and the call is already closed", async () => {
  let release: (r: Reply) => void = () => {};
  const host = fakeFetch((url) =>
    url.startsWith(CALL_PREFIX)
      ? new Promise<Reply>((r) => (release = r))
      : reply(200, JSON.stringify({ v: 1, session: TOKEN })),
  );
  const client = await connectToHost({ fetch: host.fetch });
  const call = client.invoke("velarium.runtime.info", {});
  await new Promise((r) => setTimeout(r, 0));
  client.close();
  release(reply(200, JSON.stringify({ v: 1, id: 1, ok: { protocol: 1, version: "late" } })));
  await assert.rejects(call, isError("closed", true));
});

test("a rejecting generic transport fails the call with transport_failed", async () => {
  const client = createClient({
    transport: { send: () => Promise.reject(new Error("gone")), subscribe: () => () => {} },
    session: "tok",
    timeoutMs: 60_000,
  });
  await assert.rejects(client.invoke("velarium.runtime.info", {}), isError("transport_failed", true));
});
