import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  createClient,
  encodeRequest,
  isValidCommandName,
  parseResponse,
  PROTOCOL_VERSION,
  VelariumError,
  type Transport,
} from "../src/index.ts";

interface Vectors {
  protocol: number;
  requests: { name: string; request: string; expect: { id: number | null; ok?: unknown; error?: string } }[];
  responses: { name: string; response: string; expect: "ok" | "error" | "malformed" }[];
}

const vectors: Vectors = JSON.parse(
  readFileSync(new URL("../../../contracts/ipc/v1/vectors.json", import.meta.url), "utf8"),
);

type AppCommands = {
  "example.echo": { request: { text: string }; response: { text: string } };
};

/** In-memory transport; `reply` delivers a host message to the client. */
function fakeTransport() {
  const sent: string[] = [];
  let listener: ((message: string) => void) | null = null;
  const transport: Transport = {
    send: (message) => void sent.push(message),
    subscribe(l) {
      listener = l;
      return () => {
        listener = null;
      };
    },
  };
  return {
    transport,
    sent,
    reply: (message: string) => listener?.(message),
    get subscribed() {
      return listener !== null;
    },
  };
}

const lastId = (sent: string[]) => JSON.parse(sent.at(-1)!).id as number;

test("protocol version matches the shared vectors", () => {
  assert.equal(PROTOCOL_VERSION, vectors.protocol);
});

for (const vector of vectors.responses) {
  test(`response vector: ${vector.name}`, () => {
    const parsed = parseResponse(vector.response);
    assert.equal(parsed === null ? "malformed" : parsed.kind, vector.expect);
  });
}

test("encoded requests match the host's accepted vector byte for byte", () => {
  const vector = vectors.requests.find((v) => v.name === "echo succeeds")!;
  assert.equal(
    encodeRequest(1, "${SESSION}", "example.echo", { text: "hello" }),
    vector.request,
  );
});

test("command names follow the host grammar", () => {
  assert.ok(isValidCommandName("example.echo"));
  assert.ok(isValidCommandName("velarium.runtime.info"));
  for (const bad of ["", "echo", "Example.echo", "example.", "../../etc", "a.b.c.d.e.f.g.h.i", "a." + "b".repeat(128)]) {
    assert.ok(!isValidCommandName(bad), bad);
  }
});

test("invoke resolves with the typed ok value", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const call = client.invoke("example.echo", { text: "hi" });
  const sent = JSON.parse(t.sent[0]!);
  assert.deepEqual(sent, { v: 1, id: 1, session: "tok", cmd: "example.echo", payload: { text: "hi" } });
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "hi" } }));
  assert.deepEqual(await call, { text: "hi" });
});

test("host errors reject with the host code and are not local", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const call = client.invoke("example.echo", { text: "x" });
  t.reply(JSON.stringify({ v: 1, id: 1, error: { code: "not_permitted", message: "The request is not permitted." } }));
  await assert.rejects(call, (e: VelariumError) => e.code === "not_permitted" && !e.local);
});

test("responses are matched by id, not arrival order", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const a = client.invoke("example.echo", { text: "a" });
  const b = client.invoke("example.echo", { text: "b" });
  t.reply(JSON.stringify({ v: 1, id: 2, ok: { text: "b" } }));
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "a" } }));
  assert.deepEqual(await Promise.all([a, b]), [{ text: "a" }, { text: "b" }]);
});

test("malformed, unknown-id, unattributed and duplicate responses are ignored", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok", timeoutMs: 50 });
  const call = client.invoke("example.echo", { text: "x" });
  t.reply("not json");
  t.reply(JSON.stringify({ v: 1, id: 99, ok: {} }));
  t.reply(JSON.stringify({ v: 1, id: null, error: { code: "invalid_message", message: "x" } }));
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "x" }, injected: true }));
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "first" } }));
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "second" } }));
  assert.deepEqual(await call, { text: "first" });
});

test("calls time out locally", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const call = client.invoke("example.echo", { text: "x" }, { timeoutMs: 10 });
  await assert.rejects(call, (e: VelariumError) => e.code === "timeout" && e.local);
  // A late reply after the timeout is ignored.
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "x" } }));
});

test("calls can be aborted", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const controller = new AbortController();
  const call = client.invoke("example.echo", { text: "x" }, { signal: controller.signal });
  controller.abort();
  await assert.rejects(call, (e: VelariumError) => e.code === "aborted");

  const pre = new AbortController();
  pre.abort();
  await assert.rejects(client.invoke("example.echo", { text: "x" }, { signal: pre.signal }), (e: VelariumError) => e.code === "aborted");
  assert.equal(t.sent.length, 1, "a pre-aborted call is never sent");
});

test("pending calls are bounded", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok", maxPending: 2 });
  const a = client.invoke("example.echo", { text: "a" });
  client.invoke("example.echo", { text: "b" }).catch(() => {});
  await assert.rejects(client.invoke("example.echo", { text: "c" }), (e: VelariumError) => e.code === "too_many_pending");
  assert.equal(t.sent.length, 2);
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "a" } }));
  await a;
  const c = client.invoke("example.echo", { text: "c" });
  t.reply(JSON.stringify({ v: 1, id: lastId(t.sent), ok: { text: "c" } }));
  assert.deepEqual(await c, { text: "c" });
  client.close();
});

test("oversized requests are refused before sending", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok", maxMessageBytes: 100 });
  await assert.rejects(client.invoke("example.echo", { text: "é".repeat(60) }), (e: VelariumError) => e.code === "message_too_large");
  assert.equal(t.sent.length, 0);
});

test("invalid command names are refused before sending", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  // @ts-expect-error: the typed API already rejects unknown names; check the runtime guard too.
  await assert.rejects(client.invoke("Shell", { text: "x" }), (e: VelariumError) => e.code === "invalid_command");
  assert.equal(t.sent.length, 0);
});

test("close rejects pending calls and unsubscribes", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const call = client.invoke("example.echo", { text: "x" });
  client.close();
  assert.equal(t.subscribed, false);
  await assert.rejects(call, (e: VelariumError) => e.code === "closed");
  await assert.rejects(client.invoke("example.echo", { text: "x" }), (e: VelariumError) => e.code === "closed");
});

test("a throwing transport rejects the call", async () => {
  const client = createClient<AppCommands>({
    transport: { send: () => { throw new Error("gone"); }, subscribe: () => () => {} },
    session: "tok",
  });
  await assert.rejects(client.invoke("example.echo", { text: "x" }), (e: VelariumError) => e.code === "closed");
});

test("prototype keys in host payloads stay inert", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const call = client.invoke("example.echo", { text: "x" });
  t.reply('{"v":1,"id":1,"ok":{"__proto__":{"polluted":true},"text":"x"}}');
  await call;
  assert.equal(({} as Record<string, unknown>).polluted, undefined);
});

test("payloads that cannot be JSON reject instead of throwing", async () => {
  const t = fakeTransport();
  const client = createClient<{ "example.any": { request: unknown; response: unknown } }>({
    transport: t.transport,
    session: "tok",
  });
  const cyclic: Record<string, unknown> = {};
  cyclic.self = cyclic;
  for (const payload of [undefined, () => 1, 10n, cyclic]) {
    const call = client.invoke("example.any", payload);
    assert.ok(call instanceof Promise);
    await assert.rejects(call, (e: VelariumError) => e.code === "invalid_payload" && e.local);
  }
  assert.equal(t.sent.length, 0);
});

test("an infinite timeout waits instead of firing immediately", async () => {
  const t = fakeTransport();
  const client = createClient<AppCommands>({ transport: t.transport, session: "tok" });
  const call = client.invoke("example.echo", { text: "x" }, { timeoutMs: Infinity });
  await new Promise((r) => setTimeout(r, 20));
  t.reply(JSON.stringify({ v: 1, id: 1, ok: { text: "x" } }));
  assert.deepEqual(await call, { text: "x" });
});
