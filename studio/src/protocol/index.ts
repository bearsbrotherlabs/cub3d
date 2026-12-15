export const protocol = "cub3d.stage.v1";
export const operations = ["describe", "listObjects", "setCamera", "reset", "setTime", "applyPatch", "waitFrameReady"] as const;
type Op = typeof operations[number];
export type Camera = { azimuth: number; elevation: number; zoom: number };
export type Values = Record<string, number>;
export type Patch = { schema_version: "cub3d.patch.v1"; revision: number; baseline: Values; active: Values };
export type Parameters = Record<string, { min: number; max: number; step: number }>;
export type Review = {
  schema_version: "cub3d.review.v1"; id: string; target: string; mode: "asset" | "stage";
  durationMs: number; bytes: number; chunks: number; mic: boolean; tabAudio: boolean; sha256: string; files: string[];
};
export type Description = {
  parameters?: Parameters;
  patch?: Patch;
  coordinates: { up: "Y" | "Z"; unit: "m" | "cm" | "mm"; handedness: "right"; space: "world" | "local" };
  renderer: string;
  backend: "WebGPU" | "WebGL2";
  operations: readonly Op[];
};
type Params = {
  describe: null;
  listObjects: null;
  setCamera: Camera;
  reset: { seed: number };
  setTime: number;
  applyPatch: { visible: boolean } | Patch;
  waitFrameReady: { requestId: number };
};
type Results = {
  describe: Description;
  listObjects: string[];
  setCamera: null;
  reset: null;
  setTime: null;
  applyPatch: null;
  waitFrameReady: { ready: number };
};
type Events = {
  state: Record<string, string | number | boolean | null>;
  signals: Events["state"];
  metrics: Events["state"];
  error: string;
  marker: string;
};
type Message<K, T> = {
  [P in keyof T]: { protocol: typeof protocol; sessionId: string; requestId: number; kind: K; op: P; data: T[P] }
}[keyof T];
export type Request = Message<"request", Params>;
export type Reply = Message<"result", Results>;
export type Passive = Message<"event", Events>;
export type Adapter = (request: Request) => Promise<Reply | Passive>;

function record(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && Object.getPrototypeOf(v) === Object.prototype;
}
function exact(v: unknown, ...keys: string[]): v is Record<string, unknown> {
  return record(v) && Object.keys(v).length === keys.length && keys.every(k => Object.hasOwn(v, k));
}
function range(v: unknown, low: number, high: number): v is number {
  return typeof v === "number" && v >= low && v <= high;
}
function label(v: unknown) {
  return typeof v === "string" && v.length > 0 && v.length <= 256;
}
function patch(v: unknown): v is Patch {
  if (!exact(v, "schema_version", "revision", "baseline", "active") || v.schema_version !== "cub3d.patch.v1" ||
      !Number.isInteger(v.revision) || !range(v.revision, 0, 2147483647) || !record(v.baseline)) return false;
  const keys = Object.keys(v.baseline);
  return keys.length <= 32 && keys.every(k => /^[a-zA-Z][a-zA-Z0-9_]{0,63}$/.test(k)) &&
    exact(v.active, ...keys) && [...Object.values(v.active), ...Object.values(v.baseline)].every(Number.isFinite);
}
function editable(v: Record<string, unknown>) {
  const p = v.patch;
  if (!patch(p) || !exact(v.parameters, ...Object.keys(p.active))) return false;
  return Object.entries(v.parameters).every(([k, spec]) => {
    if (!exact(spec, "min", "max", "step")) return false;
    const { min, max, step } = spec;
    return typeof min === "number" && typeof max === "number" && typeof step === "number" &&
      [min, max, step].every(Number.isFinite) && min < max && step > 0 &&
      range(p.active[k], min, max) && range(p.baseline[k], min, max);
  });
}
function description(v: unknown): v is Description {
  const keys = ["coordinates", "renderer", "backend", "operations"];
  if (!exact(v, ...keys) && !(exact(v, ...keys, "parameters", "patch") && editable(v))) return false;
  const { coordinates: c, operations: ops } = v;
  return exact(c, "up", "unit", "handedness", "space") && (c.up === "Y" || c.up === "Z") &&
    (c.unit === "m" || c.unit === "cm" || c.unit === "mm") && c.handedness === "right" &&
    (c.space === "world" || c.space === "local") && label(v.renderer) &&
    (v.backend === "WebGPU" || v.backend === "WebGL2") && Array.isArray(ops) &&
    ops.length === operations.length && operations.every(op => ops.includes(op));
}

export function valid(v: unknown): v is Request | Reply | Passive {
  if (!exact(v, "protocol", "kind", "sessionId", "requestId", "op", "data") ||
      v.protocol !== protocol || typeof v.sessionId !== "string" || !/^[a-zA-Z0-9_-]{1,64}$/.test(v.sessionId) ||
      !Number.isInteger(v.requestId) || !range(v.requestId, 1, 2147483647)) return false;
  const d = v.data;
  if (v.kind === "event") {
    switch (v.op) {
      case "error": case "marker": return label(d);
      case "state": case "signals": case "metrics":
        return record(d) && Object.keys(d).length <= 128 && Object.keys(d).every(label) && Object.values(d).every(x =>
          x === null || typeof x === "boolean" || Number.isFinite(x) || (typeof x === "string" && x.length <= 256));
      default: return false;
    }
  }
  if (v.kind === "result") {
    switch (v.op) {
      case "describe": return description(d);
      case "listObjects": return Array.isArray(d) && d.length <= 4096 && Array.from(d).every(label);
      case "waitFrameReady": return exact(d, "ready") && d.ready === v.requestId;
      case "setCamera": case "reset": case "setTime": case "applyPatch": return d === null;
      default: return false;
    }
  }
  if (v.kind !== "request") return false;
  switch (v.op) {
    case "describe": case "listObjects": return d === null;
    case "setCamera": return exact(d, "azimuth", "elevation", "zoom") && range(d.azimuth, -180, 180) &&
      range(d.elevation, -89, 89) && range(d.zoom, .25, 4);
    case "reset": return exact(d, "seed") && Number.isInteger(d.seed) && range(d.seed, 0, 4294967295);
    case "setTime": return range(d, 0, 86400);
    case "applyPatch": return patch(d) || exact(d, "visible") && typeof d.visible === "boolean";
    case "waitFrameReady": return exact(d, "requestId") && d.requestId === v.requestId;
    default: return false;
  }
}

export function matches(event: MessageEvent<unknown>, peer: Window, origin: string, r: Request): event is MessageEvent<Reply | Passive> {
  const v = event.data;
  return event.source === peer && event.origin === origin && valid(v) && v.sessionId === r.sessionId &&
    v.requestId === r.requestId && (v.kind === "event" || (v.kind === "result" && v.op === r.op));
}

export function connect(adapter: Adapter) {
  const sessionId = crypto.randomUUID();
  let serial = 0;
  return async function call<O extends Op>(op: O, data: O extends "waitFrameReady" ? null : Params[O]): Promise<Results[O]> {
    const requestId = ++serial;
    const r = { protocol, kind: "request", sessionId, requestId, op, data: op === "waitFrameReady" ? { requestId } : data };
    if (!valid(r) || r.kind !== "request") throw Error("Invalid stage request");
    const reply = await adapter(r);
    if (!valid(reply) || reply.sessionId !== sessionId || reply.requestId !== requestId) throw Error("Invalid stage response");
    if (reply.kind === "event") throw Error(String(reply.data));
    if (reply.op !== op) throw Error("Wrong stage operation");
    return reply.data as Results[O];
  };
}
