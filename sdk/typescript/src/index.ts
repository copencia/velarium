/**
 * TypeScript client for the Velarium IPC protocol, version 1.
 *
 * The native host is the authority: it attests the caller's origin, checks
 * the session and capability, and validates payloads. This client only
 * shapes requests, bounds what it sends and waits for, and strictly parses
 * responses. See docs/adr/0002-ipc-capabilities.md.
 */

export const PROTOCOL_VERSION = 1;

/** Error codes the host can return. */
export const HOST_ERROR_CODES = [
  "message_too_large",
  "invalid_message",
  "unsupported_version",
  "invalid_session",
  "not_permitted",
  "invalid_payload",
  "command_failed",
  "internal",
] as const;

/** Error codes raised by this client without contacting the host. */
export const CLIENT_ERROR_CODES = [
  "invalid_command",
  "invalid_payload",
  "message_too_large",
  "too_many_pending",
  "timeout",
  "aborted",
  "closed",
  "ids_exhausted",
  "handshake_failed",
  "transport_failed",
] as const;

export type HostErrorCode = (typeof HOST_ERROR_CODES)[number];
export type ClientErrorCode = (typeof CLIENT_ERROR_CODES)[number];

export class VelariumError extends Error {
  readonly code: HostErrorCode | ClientErrorCode;
  /** True when the error was raised locally and the host never answered. */
  readonly local: boolean;
  /** HTTP status of the bridge response that caused the error, when there was one. */
  readonly status?: number;

  constructor(code: HostErrorCode | ClientErrorCode, message: string, local: boolean, status?: number) {
    super(message);
    this.name = "VelariumError";
    this.code = code;
    this.local = local;
    if (status !== undefined) this.status = status;
  }
}

/**
 * Maps command names to their request and response types. Applications
 * declare their own, for example:
 *
 * ```ts
 * type AppCommands = {
 *   "app.orders.get": { request: { id: string }; response: Order };
 * };
 * const client = createClient<AppCommands & BuiltinCommands>({ transport, session });
 * ```
 */
export type CommandMap = Record<string, { request: unknown; response: unknown }>;

/** Commands Velarium itself provides. Each still needs an explicit grant. */
export type BuiltinCommands = {
  "velarium.runtime.info": {
    request: Record<string, never>;
    response: { protocol: number; version: string };
  };
};

/** Carries serialized messages between the page and the native host. */
export interface Transport {
  /**
   * Sends one serialized request. A transport may return a promise: if it
   * rejects, the call fails at once with that `VelariumError` (or with
   * `transport_failed` for any other reason) instead of waiting for its
   * timeout. Throwing synchronously fails the call with `closed`.
   */
  send(message: string): void | PromiseLike<void>;
  /** Registers a listener for host messages and returns an unsubscribe function. */
  subscribe(listener: (message: string) => void): () => void;
}

export interface ClientOptions {
  transport: Transport;
  /** Session token the host injected into this document. */
  session: string;
  /** Default per-call timeout. Default 10 000 ms. */
  timeoutMs?: number;
  /** Maximum concurrent calls awaiting a response. Default 64. */
  maxPending?: number;
  /** Maximum encoded request size in bytes. Default 65 536, the host default. */
  maxMessageBytes?: number;
}

export interface InvokeOptions {
  timeoutMs?: number;
  signal?: AbortSignal;
}

export interface Client<M extends CommandMap> {
  invoke<K extends keyof M & string>(
    command: K,
    payload: M[K]["request"],
    options?: InvokeOptions,
  ): Promise<M[K]["response"]>;
  /** Stops listening and rejects every pending call with `closed`. */
  close(): void;
}

export type ParsedResponse =
  | { kind: "ok"; id: number; value: unknown }
  | { kind: "error"; id: number | null; code: HostErrorCode; message: string };

const COMMAND_NAME = /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*){1,7}$/;
const MAX_COMMAND_LENGTH = 128;

export function isValidCommandName(name: string): boolean {
  return name.length <= MAX_COMMAND_LENGTH && COMMAND_NAME.test(name);
}

/** Serializes a request envelope with the canonical field order. */
export function encodeRequest(id: number, session: string, command: string, payload: unknown): string {
  return JSON.stringify({ v: PROTOCOL_VERSION, id, session, cmd: command, payload });
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasOnlyKeys(value: Record<string, unknown>, allowed: readonly string[]): boolean {
  return Object.keys(value).every((key) => allowed.includes(key));
}

function isId(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

/** Strictly parses a host response. Returns `null` for anything malformed. */
export function parseResponse(text: string): ParsedResponse | null {
  let message: unknown;
  try {
    message = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isRecord(message) || message.v !== PROTOCOL_VERSION) return null;
  const hasOk = Object.hasOwn(message, "ok");
  const hasError = Object.hasOwn(message, "error");
  if (hasOk === hasError) return null;

  if (hasOk) {
    if (!hasOnlyKeys(message, ["v", "id", "ok"]) || !isId(message.id)) return null;
    return { kind: "ok", id: message.id, value: message.ok };
  }

  if (!hasOnlyKeys(message, ["v", "id", "error"])) return null;
  const id = message.id;
  if (id !== null && !isId(id)) return null;
  const error = message.error;
  if (!isRecord(error) || !hasOnlyKeys(error, ["code", "message"])) return null;
  const { code, message: text_ } = error;
  if (typeof code !== "string" || typeof text_ !== "string") return null;
  if (!(HOST_ERROR_CODES as readonly string[]).includes(code)) return null;
  return { kind: "error", id, code: code as HostErrorCode, message: text_ };
}

function isThenable(value: unknown): value is PromiseLike<void> {
  return (
    (typeof value === "object" || typeof value === "function") &&
    value !== null &&
    typeof (value as { then?: unknown }).then === "function"
  );
}

interface Pending {
  resolve(value: unknown): void;
  reject(error: VelariumError): void;
}

const encoder = new TextEncoder();

/** Largest delay setTimeout honours; larger values, Infinity and NaN fire immediately. */
const MAX_TIMEOUT_MS = 2_147_483_647;

function clampTimeout(ms: number): number {
  if (Number.isNaN(ms)) return 0;
  return Math.min(Math.max(ms, 0), MAX_TIMEOUT_MS);
}

export function createClient<M extends CommandMap = BuiltinCommands>(options: ClientOptions): Client<M> {
  const timeoutDefault = options.timeoutMs ?? 10_000;
  const maxPending = options.maxPending ?? 64;
  const maxBytes = options.maxMessageBytes ?? 64 * 1024;
  const pending = new Map<number, Pending>();
  let nextId = 1;
  let closed = false;

  const unsubscribe = options.transport.subscribe((text) => {
    const response = parseResponse(text);
    // Malformed responses and errors the host could not attribute to a
    // request (id null) cannot be matched; the caller's timeout handles them.
    if (response === null || response.id === null) return;
    const call = pending.get(response.id);
    if (call === undefined) return;
    if (response.kind === "ok") call.resolve(response.value);
    else call.reject(new VelariumError(response.code, response.message, false));
  });

  function invoke(command: string, payload: unknown, invokeOptions: InvokeOptions = {}): Promise<unknown> {
    const fail = (code: ClientErrorCode, message: string) =>
      Promise.reject(new VelariumError(code, message, true));
    if (closed) return fail("closed", "The client is closed.");
    if (!isValidCommandName(command)) return fail("invalid_command", "The command name is not valid.");
    if (pending.size >= maxPending) return fail("too_many_pending", "Too many requests are awaiting a response.");
    if (nextId > Number.MAX_SAFE_INTEGER) return fail("ids_exhausted", "No request ids remain; create a new client.");
    if (invokeOptions.signal?.aborted) return fail("aborted", "The request was aborted.");

    const id = nextId;
    let message: string;
    try {
      // A payload that cannot be represented as JSON (undefined, a function,
      // a BigInt or a cycle) would otherwise throw or silently drop the field.
      if (JSON.stringify(payload) === undefined) throw new TypeError("not JSON");
      message = encodeRequest(id, options.session, command, payload);
    } catch {
      return fail("invalid_payload", "The request payload cannot be sent as JSON.");
    }
    if (encoder.encode(message).byteLength > maxBytes) {
      return fail("message_too_large", "The request exceeds the allowed size.");
    }
    nextId += 1;

    return new Promise((resolve, reject) => {
      const signal = invokeOptions.signal;
      const onAbort = () => settle(() => reject(new VelariumError("aborted", "The request was aborted.", true)));
      const timer = setTimeout(
        () => settle(() => reject(new VelariumError("timeout", "The host did not respond in time.", true))),
        clampTimeout(invokeOptions.timeoutMs ?? timeoutDefault),
      );
      function settle(action: () => void) {
        if (!pending.delete(id)) return;
        clearTimeout(timer);
        signal?.removeEventListener("abort", onAbort);
        action();
      }
      pending.set(id, {
        resolve: (value) => settle(() => resolve(value)),
        reject: (error) => settle(() => reject(error)),
      });
      signal?.addEventListener("abort", onAbort, { once: true });
      let sent: void | PromiseLike<void>;
      try {
        sent = options.transport.send(message);
      } catch {
        settle(() => reject(new VelariumError("closed", "The host connection is unavailable.", true)));
        return;
      }
      if (isThenable(sent)) {
        Promise.resolve(sent).then(undefined, (reason: unknown) => {
          const error =
            reason instanceof VelariumError
              ? reason
              : new VelariumError("transport_failed", "The request could not be delivered to the host.", true);
          settle(() => reject(error));
        });
      }
    });
  }

  return {
    invoke: invoke as Client<M>["invoke"],
    close() {
      if (closed) return;
      closed = true;
      unsubscribe();
      for (const call of [...pending.values()]) {
        call.reject(new VelariumError("closed", "The client is closed.", true));
      }
    },
  };
}

// Host bridge (ADR 0003): the `velarium:` scheme served by the native host.

/** Base URL of the host bridge. */
export const HOST_BRIDGE_URL = "velarium://host";

/** The subset of `fetch` the host bridge uses. `globalThis.fetch` satisfies it. */
export type FetchLike = (
  url: string,
  init?: { signal?: AbortSignal },
) => Promise<{ readonly ok: boolean; readonly status: number; text(): Promise<string> }>;

export interface HostTransportOptions {
  /** Defaults to `globalThis.fetch`, looked up when each request is made. */
  fetch?: FetchLike;
  /** Maximum request size in UTF-8 bytes, before encoding. Default 65 536, the host default. */
  maxMessageBytes?: number;
}

export interface ConnectOptions extends HostTransportOptions {
  /** Handshake timeout and default per-call timeout. Default 10 000 ms. */
  timeoutMs?: number;
  /** Maximum concurrent calls awaiting a response. Default 64. */
  maxPending?: number;
  /** Aborts the handshake. */
  signal?: AbortSignal;
}

/** A client bound to the session the host issued to this document. */
export type HostClient<M extends CommandMap> = Client<M> & {
  /**
   * The session token. The host binds it to this webview and origin, so it
   * does not work elsewhere, but there is no reason to hand it to other code.
   */
  readonly session: string;
};

const BASE64URL = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

function b64(n: number): string {
  return BASE64URL[n & 63]!;
}

/** Encodes the UTF-8 bytes of `text` as base64url without padding (RFC 4648, section 5). */
export function encodeBase64Url(text: string): string {
  const bytes = encoder.encode(text);
  const parts: string[] = [];
  let i = 0;
  for (; i + 2 < bytes.length; i += 3) {
    const n = (bytes[i]! << 16) | (bytes[i + 1]! << 8) | bytes[i + 2]!;
    parts.push(b64(n >> 18) + b64(n >> 12) + b64(n >> 6) + b64(n));
  }
  const rest = bytes.length - i;
  if (rest === 1) {
    const n = bytes[i]! << 16;
    parts.push(b64(n >> 18) + b64(n >> 12));
  } else if (rest === 2) {
    const n = (bytes[i]! << 16) | (bytes[i + 1]! << 8);
    parts.push(b64(n >> 18) + b64(n >> 12) + b64(n >> 6));
  }
  return parts.join("");
}

function defaultFetch(): FetchLike | undefined {
  const f = (globalThis as { fetch?: FetchLike }).fetch;
  return typeof f === "function" ? (url, init) => f(url, init) : undefined;
}

/**
 * Transport over the host bridge: one `GET velarium://host/call/<base64url>`
 * per message. Because each response answers exactly one message, failures
 * are attributed to it at once rather than left to the call's timeout:
 * a network error, a non-2xx status or a malformed body fails the call with
 * `transport_failed`, and a host error without an id (`"id":null`, which the
 * host returns when it cannot attest the caller) fails it with the host's code.
 */
export function createHostTransport(options: HostTransportOptions = {}): Transport {
  const maxBytes = options.maxMessageBytes ?? 64 * 1024;
  let listener: ((message: string) => void) | null = null;

  async function send(message: string): Promise<void> {
    if (encoder.encode(message).byteLength > maxBytes) {
      throw new VelariumError("message_too_large", "The request exceeds the allowed size.", true);
    }
    const f = options.fetch ?? defaultFetch();
    if (f === undefined) throw new VelariumError("transport_failed", "fetch is not available.", true);
    let status: number;
    let text: string;
    try {
      const response = await f(HOST_BRIDGE_URL + "/call/" + encodeBase64Url(message));
      status = response.status;
      if (!response.ok) {
        throw new VelariumError("transport_failed", `The host bridge returned HTTP ${status}.`, true, status);
      }
      text = await response.text();
    } catch (error) {
      if (error instanceof VelariumError) throw error;
      throw new VelariumError("transport_failed", "The host bridge could not be reached.", true);
    }
    const parsed = parseResponse(text);
    if (parsed === null) {
      throw new VelariumError("transport_failed", "The host bridge returned a malformed response.", true, status);
    }
    if (parsed.kind === "error" && parsed.id === null) {
      throw new VelariumError(parsed.code, parsed.message, false, status);
    }
    listener?.(text);
  }

  return {
    send,
    subscribe(l) {
      listener = l;
      return () => {
        if (listener === l) listener = null;
      };
    },
  };
}

const SESSION_TOKEN = /^[0-9a-f]{64}$/;

/** Strictly parses a handshake body. Returns the session token, or `null` if malformed. */
export function parseHandshake(text: string): string | null {
  let body: unknown;
  try {
    body = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isRecord(body) || !hasOnlyKeys(body, ["v", "session"]) || body.v !== PROTOCOL_VERSION) return null;
  const session = body.session;
  return typeof session === "string" && SESSION_TOKEN.test(session) ? session : null;
}

/**
 * Opens a session with the native host (`GET velarium://host/session`) and
 * returns a client that calls it over the bridge. Never throws; failures
 * reject with a local `VelariumError`:
 *
 * - `handshake_failed`: the host refused (`status` 403: not the webview's
 *   top-level document; 503: no session could be opened), the bridge could
 *   not be reached, or the body was malformed;
 * - `timeout` or `aborted`.
 *
 * Each handshake revokes the webview's previous session, so connect once per
 * document.
 */
export function connectToHost<M extends CommandMap = BuiltinCommands>(
  options: ConnectOptions = {},
): Promise<HostClient<M>> {
  const timeoutMs = options.timeoutMs ?? 10_000;
  const fail = (message: string, status?: number) => new VelariumError("handshake_failed", message, true, status);

  return new Promise<HostClient<M>>((resolve, reject) => {
    const signal = options.signal;
    if (signal?.aborted) {
      reject(new VelariumError("aborted", "The handshake was aborted.", true));
      return;
    }
    const f = options.fetch ?? defaultFetch();
    if (f === undefined) {
      reject(fail("fetch is not available."));
      return;
    }
    // The timer and abort listener settle the promise themselves, so they do
    // not depend on the fetch implementation honouring the abort signal.
    // AbortController is used only when the runtime provides one.
    const controller = typeof AbortController === "function" ? new AbortController() : undefined;
    let done = false;
    const finish = (action: () => void) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      signal?.removeEventListener("abort", onAbort);
      action();
    };
    const onAbort = () => {
      finish(() => reject(new VelariumError("aborted", "The handshake was aborted.", true)));
      controller?.abort();
    };
    const timer = setTimeout(() => {
      finish(() => reject(new VelariumError("timeout", "The host did not respond in time.", true)));
      controller?.abort();
    }, clampTimeout(timeoutMs));
    signal?.addEventListener("abort", onAbort, { once: true });

    const handshake = async (): Promise<string> => {
      let status: number;
      let text: string;
      try {
        const response = await f(HOST_BRIDGE_URL + "/session", controller ? { signal: controller.signal } : undefined);
        status = response.status;
        if (!response.ok) throw fail(`The host refused a session (HTTP ${status}).`, status);
        text = await response.text();
      } catch (error) {
        throw error instanceof VelariumError ? error : fail("The host bridge could not be reached.");
      }
      const session = parseHandshake(text);
      if (session === null) throw fail("The host returned a malformed handshake.", status);
      return session;
    };

    handshake().then(
      (session) =>
        finish(() => {
          const clientOptions: ClientOptions = { transport: createHostTransport(options), session, timeoutMs };
          if (options.maxPending !== undefined) clientOptions.maxPending = options.maxPending;
          if (options.maxMessageBytes !== undefined) clientOptions.maxMessageBytes = options.maxMessageBytes;
          const client = createClient<M>(clientOptions);
          resolve({ invoke: client.invoke, close: client.close, session });
        }),
      (error: unknown) => finish(() => reject(error instanceof VelariumError ? error : fail("The handshake failed."))),
    );
  });
}
