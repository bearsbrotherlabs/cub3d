import { el, input, show } from "./panels.ts";
import { metrics, ranges, syncRange } from "./ui.ts";
import type { Description, Patch, Values, connect } from "./protocol/index.ts";

export const emptyPatch = (): Patch => ({ schema_version: "cub3d.patch.v1", revision: 0, baseline: {}, active: {} });

export function controls(description: Description | undefined, rpc: ReturnType<typeof connect>,
  signal: AbortSignal, changed: (patch: Patch) => void, issue: (message: string) => void) {
  const root = el("parameters"), specs = description?.parameters ?? {};
  root.replaceChildren();
  let patch = description?.patch ?? emptyPatch();
  let desired = { ...patch.active }, undo: Values | undefined;
  let busy = false, scheduled = false, gesture = "";
  const fields = new Map<string, HTMLInputElement>();
  show("edits", !!description?.parameters);
  function paint() {
    input("undo").disabled = !undo;
    for (const [key, field] of fields) {
      field.valueAsNumber = desired[key];
      syncRange(field);
    }
    metrics(el("changes"), Object.fromEntries(Object.keys(patch.active).map(k =>
      [k, patch.baseline[k] + " → " + patch.active[k]])));
    el("revision").textContent = fields.size ? "Revision " + patch.revision : "No parameters declared";
  }
  function schedule() {
    if (scheduled || busy || signal.aborted) return;
    scheduled = true;
    requestAnimationFrame(async () => {
      scheduled = false;
      if (signal.aborted || Object.keys(desired).every(k => desired[k] === patch.active[k])) return;
      busy = true;
      const sent = { ...patch, active: { ...desired } };
      try {
        await rpc("applyPatch", sent);
        if (signal.aborted) return;
        patch = { ...sent, revision: sent.revision + 1 };
        changed(patch);
      } catch (e) {
        if (signal.aborted) return;
        undo = undefined;
        issue(String(e));
        // Discard pending input on a conflict. Never replay stale values over a new revision.
        try {
          const fresh = await rpc("describe", null);
          if (fresh.patch && JSON.stringify(fresh.parameters) === JSON.stringify(specs)) patch = fresh.patch;
        } catch { if (!signal.aborted) issue("Reload to reconnect the stage"); }
        desired = { ...patch.active };
      } finally {
        busy = false;
        if (!signal.aborted) { paint(); schedule(); }
      }
    });
  }
  for (const [key, spec] of Object.entries(specs)) {
    const label = document.createElement("label"), field = document.createElement("input");
    field.type = "range";
    field.name = key;
    field.min = String(spec.min);
    field.max = String(spec.max);
    field.step = String(spec.step);
    field.oninput = () => {
      if (gesture !== key) undo = { ...desired };
      gesture = key;
      desired[key] = field.valueAsNumber;
      input("undo").disabled = false;
      schedule();
    };
    field.onchange = field.onpointerup = field.onblur = () => { gesture = ""; };
    fields.set(key, field);
    label.append(key.replace(/([A-Z])/g, " $1").replace(/^./, c => c.toUpperCase()), field);
    root.append(label);
  }
  ranges(root);
  el("undo").onclick = () => {
    if (!undo) return;
    desired = undo;
    undo = undefined;
    gesture = "";
    paint();
    schedule();
  };
  el("resetPatch").onclick = () => {
    undo = { ...desired };
    desired = { ...patch.baseline };
    gesture = "";
    paint();
    schedule();
  };
  paint();
  return () => patch;
}
