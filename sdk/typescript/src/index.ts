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
] as const;

export type HostErrorCode = (typeof HOST_ERROR_CODES)[number];
export type ClientErrorCode = (typeof CLIENT_ERROR_CODES)[number];

export class VelariumError extends Error {
  readonly code: HostErrorCode | ClientErrorCode;
  /** True when the error was raised locally and the host never answered. */
  readonly local: boolean;

  constructor(code: HostErrorCode | ClientErrorCode, message: string, local: boolean) {
    super(message);
    this.name = "VelariumError";
    this.code = code;
    this.local = local;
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
  send(message: string): void;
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
      try {
        options.transport.send(message);
      } catch {
        settle(() => reject(new VelariumError("closed", "The host connection is unavailable.", true)));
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
