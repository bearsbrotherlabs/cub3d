import { active, el, input, show } from "./panels.ts";
import { Recorder, type Bundle } from "./recorder/index.ts";
import type { Passive, Patch } from "./protocol/index.ts";
import { metrics } from "./ui.ts";

type Source = { target: string; canvas?: HTMLCanvasElement; sample: () => object; overrides: () => Patch };

export function reviewUI(token: string, source: () => Source, issue: (message: string) => void) {
  const tabs = Array.from(document.querySelectorAll<HTMLButtonElement>("[data-pane]"));
  let recording: Recorder | undefined, last: Bundle | undefined;
  let signals: object = {}, state: object = {}, stats: object = {};
  function pane(name: string) {
    show("drawer", !!name);
    for (const b of tabs) {
      const selected = b.dataset.pane === name;
      show(b.dataset.pane!, selected);
      b.classList.toggle("active", selected);
      b.setAttribute("aria-expanded", String(selected));
    }
  }
  for (const b of tabs) b.onclick = () => pane(b.classList.contains("active") ? "" : b.dataset.pane!);
  function event(kind: string, data: unknown) {
    if (!recording || input("mark").disabled) return;
    recording.event(kind, data);
    if (kind === "marker" || kind === "patch") {
      const row = document.createElement("div");
      row.textContent = el("clock").textContent + "   " + kind + "   " + JSON.stringify(data);
      el("history").prepend(row);
      if (el("history").childElementCount > 200) el("history").lastElementChild?.remove();
    }
  }
  function passive(message: Passive) {
    switch (message.op) {
      case "signals":
        signals = message.data;
        metrics(el("signals"), signals as Record<string, unknown>);
        break;
      case "metrics": stats = message.data; break;
      case "state":
        state = Object.fromEntries(Object.entries({ ...state, ...message.data }).slice(-128));
        if ("hover" in message.data) el("hover").textContent = String(message.data.hover ?? "");
        event("state", message.data);
        break;
      case "marker": event("marker", message.data); break;
      case "error": issue(message.data); break;
    }
  }
  function handoff() {
    if (!last) return "";
    const files = ["review.json", ...last.review.files];
    return ["Review " + last.review.target + " (" + last.review.durationMs + " ms)",
      "Local workspace paths", ...files.map(f => last!.path + "/" + f),
      "", "Cloud chat — attach these files manually", files.join(", "),
      "No files were uploaded. Match marker times in milliseconds to the video."].join("\n");
  }
  el("mark").onclick = () => event("marker", "M");
  addEventListener("keydown", e => {
    if (e.code === "KeyM" && !e.repeat && !e.altKey && !e.metaKey && !e.ctrlKey) event("marker", "M");
  });
  el("stop").onclick = () => recording?.stop();
  el("tweak").onclick = () => active("tweak", document.body.classList.toggle("tweaking"));
  el("record").onclick = async () => {
    if (recording) return;
    const src = source();
    show("recording");
    show("tweak", !el("edits").hidden);
    input("tweak").disabled = true;
    active("tweak", false);
    document.body.classList.add("recording");
    el("history").replaceChildren();
    el("clock").textContent = "Preparing…";
    el("notice").textContent = src.canvas ? "" : "Share this Studio tab";
    input("mark").disabled = input("stop").disabled = true;
    recording = new Recorder({
      ...src, token, mic: input("mic").checked, tabAudio: input("tabAudio").checked,
      sample: () => ({ ...src.sample(), signals, state, metrics: stats, revision: src.overrides().revision }),
      progress(ms, marks, notice) {
        const seconds = Math.floor(ms / 1000);
        el("clock").textContent = "REC  " + Math.floor(seconds / 60) + ":" +
          String(seconds % 60).padStart(2, "0") + "  ·  " + marks + (marks === 1 ? " mark" : " marks");
        el("notice").textContent = notice;
        input("mark").disabled = input("stop").disabled = notice === "Saving…";
        input("tweak").disabled = notice === "Saving…";
      }
    });
    try {
      last = await recording.run();
      el("bundle").textContent = handoff();
      el("history").append("Saved " + last.review.durationMs + " ms · " + last.path);
      pane("captures");
    } catch (e) {
      issue(String(e));
      pane("problems");
    } finally {
      recording = undefined;
      show("recording", false);
      document.body.classList.remove("recording", "tweaking");
    }
  };
  return {
    passive, event, handoff, frame: () => recording?.frame(),
    get busy() { return !!recording; },
    reset() {
      state = {}; signals = {}; stats = {};
      el("signals").textContent = "Waiting for stage signals";
      el("hover").textContent = "";
    }
  };
}
