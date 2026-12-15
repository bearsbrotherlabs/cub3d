import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import Ajv from "ajv/dist/2020.js";
import { matches, valid, operations, connect } from "./src/protocol/index.ts";

const ajv = new Ajv({ strict: true, allowUnionTypes: true });
function read(name) {
  return JSON.parse(readFileSync("../contracts/" + name + ".json", "utf8"));
}
for (const name of ["stage.v1", "capture.v1", "patch.v1", "review.v1"]) {
  const validate = ajv.compile(read(name + ".schema"));
  assert(validate(read(name + ".valid")), ajv.errorsText(validate.errors));
  assert(!validate(read(name + ".invalid")));
}
const stage = ajv.compile(read("stage.v1.schema"));
const request = read("stage.v1.valid");
assert(valid(request));
assert(!valid(read("stage.v1.invalid")));
const frame = { ...request, op: "waitFrameReady", data: { requestId: 1 } };
const reply = { ...frame, kind: "result", data: { ready: 1 } };
const peer = {}, origin = "http://localhost:5173";
const event = { source: peer, origin, data: reply };
const accepts = e => matches(e, peer, origin, frame);
assert(accepts(event));
assert(!accepts({ ...event, source: {} }));
assert(!accepts({ ...event, origin: "null" }));
for (const fields of [{ requestId: 2, data: { ready: 2 } }, { sessionId: "old" }, { protocol: "other" },
                      { op: "reset", data: null }, { data: { ready: 2 } }, { extra: 1 }]) {
  assert(!accepts({ ...event, data: { ...reply, ...fields } }));
}
for (const op of ["state", "signals", "metrics", "error", "marker"]) {
  const msg = { ...reply, kind: "event", op, data: ["error","marker"].includes(op) ? "test" : { count: 3 } };
  assert(stage(msg) && accepts({ ...event, data: msg }));
}
const sample = read("capture.v1.valid");
const { coordinates, renderer, backend } = sample;
const inputs = [null, null, sample.outputs[0].view, { seed: 1 }, 0, { visible: true }, null];
const rpc = connect(async r => {
  assert(stage(r), ajv.errorsText(stage.errors));
  const data = r.op === "describe" ? { coordinates, renderer, backend, operations } :
    r.op === "listObjects" ? ["mesh"] : r.op === "waitFrameReady" ? { ready: r.requestId } : null;
  const response = { ...r, kind: "result", data };
  assert(stage(response), ajv.errorsText(stage.errors));
  return response;
});
for (const [index, op] of operations.entries()) await rpc(op, inputs[index]);
for (const [op, data] of [["reset", { seed: -1 }], ["setCamera", {}], ["setTime", Infinity],
                          ["applyPatch", { signals: {} }], ["pick", null]]) {
  await assert.rejects(rpc(op, data), /Invalid stage request/);
}
const patch = read("patch.v1.valid");
await rpc("applyPatch", patch);
for (const data of [read("patch.v1.invalid"), {...patch, active:{signals:1}}, {...patch, revision:-1}])
  await assert.rejects(rpc("applyPatch", data));
const desc = {...request, kind:"result", op:"describe", data:{coordinates,renderer,backend,operations,patch,
  parameters:{particleCount:{min:1,max:5775,step:1}}}};
assert(stage(desc) && valid(desc));
desc.data.parameters.particleCount.step = 0;
assert(!stage(desc) && !valid(desc));
console.log("Validated four v1 schemas, 7 operations, 5 events and message rejection cases");
