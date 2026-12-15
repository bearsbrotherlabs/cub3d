import { decorate, diagnostics, icon, metrics, syncRange } from "./ui.ts";
import { connect, type Camera, type Adapter } from "./protocol/index.ts";
import { parseAsset, Viewport, type Model } from "./asset.ts";
import type { Description } from "./protocol/index.ts";
import { controls, emptyPatch } from "./patches.ts";
import { reviewUI } from "./review-ui.ts";
import { mount } from "./stage.ts";
import { el, input, select, show, active, number, button, tab, tools, outliner } from "./panels.ts";
import { references, type Reference } from "./references.ts";

type Target = { id: string; label: string; } & ({ type: "stage"; url: string; } | { type: "asset"; file?: File; });
type Config = {
  reviewToken: string;
  targets: Target[]; active_target: Target | null; references: Reference[];
  capabilities: { max_bytes: number; };
  background: "transparent" | "dark" | "light";
  seed: number; warmup_frames: number; view: Camera; time: number; headless: boolean;
};
type Report = { schema_version: string; sha256: string; stats: Record<string, number>; };
type Revision = { target: Target; model: Model; hash: string; bytes: ArrayBuffer; report?: Report; };

async function checked(url: string, options?: RequestInit) {
  const r = await fetch(url, options);
  if (!r.ok) throw Error((await r.json()).error.message);
  return r;
}
function bridge(adapter: Adapter, config: Config) {
  const rpc = connect(adapter);
  async function capture() {
    const description = await rpc("describe", null);
    await rpc("reset", { seed: config.seed });
    await rpc("setCamera", config.view);
    await rpc("setTime", config.time);
    for (let i = 0; i <= config.warmup_frames; i++) await rpc("waitFrameReady", null);
    return description;
  }
  return { rpc, capture };
}

async function start() {
  const config: Config = await (await checked("/api/config")).json();
  const target = config.active_target;
  if (config.headless && target) {
    document.body.style.background = { dark: "#141820", light: "#f5f7fa", transparent: "transparent" }[config.background];
    const adapter = target.type === "stage" ? await mount(target.url) :
      new Viewport(document.body).adapter(await parseAsset(await (await checked("/api/asset")).arrayBuffer()));
    return bridge(adapter, config);
  }
  return interactive(config);
}

async function interactive(config: Config) {
  document.body.className = "interactive empty";
  decorate();
  const targets = select("targets"), list = config.targets;
  let retry: Target | undefined, current: Target | undefined, a: Revision | undefined, b: Revision | undefined;
  let viewport: Viewport | undefined, mode = "Inspect", host: ReturnType<typeof bridge> | undefined;
  let runtime = "", errors: string[] = [], failed = false;
  let lifetime = new AbortController(), overrides = emptyPatch;
  let still: { url: string; label: string; aspect: number } | undefined;
  const review = reviewUI(config.reviewToken, () => ({
    target: current!.label.slice(0, 256), canvas: a ? viewport?.renderer.domElement : undefined, overrides,
    sample: () => a && viewport ? { sha256: a.hash, camera: viewport.camera.position.toArray(),
      lookAt: viewport.controls.target.toArray(), time: a.model.mixer.time } : { runtime }
  }), issue);
  function view() {
    if (!viewport) {
      viewport = new Viewport(el("render"));
      viewport.controls.addEventListener("change", () => invalidate());
      viewport.renderer.domElement.addEventListener("webglcontextlost", () => issue("WebGL context lost"));
    }
    return viewport;
  }
  const recent = new Map<Target["type"], Target>();
  const serial = { A: 0, B: 0 };
  function status(message: string, bad = false) {
    el("status").textContent = message;
    el("status").classList.toggle("bad", bad);
  }
  function issue(message: string) {
    review.event("error", message.slice(0, 256));
    if (errors.length >= 100 || errors.includes(message)) return;
    errors.push(message);
    const row = button(message, () => { show("right"); tab("Diagnostics"); el("report").scrollIntoView(); });
    row.prepend(icon("warning"));
    el("issues").append(row);
    report();
  }
  function report() {
    el("count").textContent = String(errors.length);
    diagnostics(el("report"), errors, a?.report);
    diagnostics(el("problems"), errors, a?.report);
    if (!errors.length && !a?.report) el("problems").textContent = "No issues reported";
    metrics(el("runtime"), current ? (a ? { Renderer: "WebGL2", Asset: current.label, "SHA-256": a.hash } :
      { Stage: current.label, Renderer: runtime }) : {});
  }
  function debug() {
    for (const rev of [a, b]) rev?.model.debug(select("channel").selectedIndex);
  }
  tools(view, debug);
  const refs = references(config.references, view, issue);
  function refresh() {
    const scene = current?.type === "stage";
    const compare = mode === "Compare" && !!current;
    show("live", scene || (!current && retry?.type === "stage"));
    show("tabOption", scene);
    show("loadStill", scene);
    input("record").disabled = !current || !config.reviewToken || el("status").textContent === "Loading";
    el("record").title = scene ? "Share this Studio tab · up to 5 minutes" : "Record canvas · up to 5 minutes";
    document.body.classList.toggle("play", mode === "Play");
    document.body.classList.toggle("empty", !current);
    document.body.classList.toggle("scene", current?.type === "stage");
    active("scene", current?.type === "stage");
    active("asset", !!a);
    input("scene").disabled = !list.some(t => t.type === "stage");
    input("reload").disabled = !current && !retry;
    for (const child of Array.from(el("modes").children)) {
      child.classList.toggle("active", child.textContent === mode);
      child.setAttribute("aria-pressed", String(child.textContent === mode));
      (child as HTMLButtonElement).disabled = child.textContent === "Compare" && !current;
    }
    targets.replaceChildren();
    if (!current) targets.add(new Option("No target", ""));
    for (const t of list) targets.add(new Option(t.label, t.id, false, t.id === current?.id));
    show("compare", compare);
    show("divider", compare && (scene ? !!still : !!b));
    show("still", compare && scene && !!still);
    el("still").style.clipPath = "inset(0 " + (100 - number("wipe")) + "% 0 0)";
    el("divider").style.left = number("wipe") + "%";
    el("baseline").textContent = b ? "B · " + b.target.label + " " + b.hash.slice(0, 8) : "Pin or open B";
    if (scene) el("baseline").textContent = still ? "B · " + still.label : "Choose a capture";
    refs.update(!!a, compare, scene ? still?.aspect : 0);
    show("rust", current?.type === "asset" && !!current.file && !a?.report);
  }

  async function inspect(rev: Revision, upload = false) {
    const query = "?target=" + encodeURIComponent(rev.target.id);
    input("rust").disabled = true;
    try {
      const response = upload ? await checked("/api/inspect-upload", { method: "POST", body: rev.bytes }) :
        await checked("/api/diagnostics" + query);
      const data: Report = await response.json();
      if (a !== rev) return;
      if (data.schema_version !== "cub3d.diagnostics.v1" || data.sha256 !== rev.hash)
        throw Error("Revision changed during inspection. Reload to sync.");
      rev.report = data;
      for (const key of ["open_edges", "non_manifold_edges", "inconsistent_winding_edges", "degenerate_triangles"])
        if (data.stats[key]) issue(data.stats[key] + " " + key.replaceAll("_", " "));
      report();
      show("rust", false);
    } catch (e) { if (a === rev) issue(String(e)); }
    finally { if (a === rev) input("rust").disabled = false; }
  }

  // A and B have independent generations. Only publish a fully prepared result.
  async function reload(target: Target, slot: "A" | "B" = "A", snapshot?: Revision) {
    if (review.busy) return;
    input("record").disabled = true;
    const controller = new AbortController();
    let description: Description | undefined, objects: string[] = [];
    if (slot === "A") retry = target;
    const token = ++serial[slot];
    const stale = () => token !== serial[slot];
    let pending: Model | undefined, stage: HTMLElement | undefined;
    status("Loading");
    try {
      let next: Revision | undefined, connection: ReturnType<typeof bridge>, info: string;
      if (target.type === "stage") {
        stage = document.createElement("div");
        stage.style.cssText = "position:absolute;inset:0;visibility:hidden";
        el("stage").append(stage);
        connection = bridge(await mount(target.url, stage, {
          signal: controller.signal,
          event: msg => { if (lifetime === controller) review.passive(msg); }
        }), config);
        if (stale()) return;
        try {
          description = await connection.rpc("describe", null);
          objects = await connection.rpc("listObjects", null);
          await connection.rpc("waitFrameReady", null);
          info = description.renderer + " · " + description.backend;
        } catch (error) {
          if (current?.id === target.id) throw error;
          description = undefined;
          info = "Unlinked";
          controller.abort();
        }
      } else {
        if (target.file && target.file.size > config.capabilities.max_bytes) throw Error("GLB exceeds 64 MiB");
        const bytes = snapshot?.bytes ?? (target.file ? await target.file.arrayBuffer() :
          await (await checked("/api/asset?target=" + encodeURIComponent(target.id))).arrayBuffer());
        if (stale()) return;
        const digest = await crypto.subtle.digest("SHA-256", bytes);
        const hash = Array.from(new Uint8Array(digest), n => n.toString(16).padStart(2, "0")).join("");
        pending = await parseAsset(bytes);
        if (stale()) return;
        next = { target, model: pending, bytes, hash };
        connection = bridge(view().adapter(pending), config);
        info = "WebGL2 · " + target.label + "\nSHA-256 " + hash;
      }
      if (stale()) return;
      if (slot === "B") {
        b?.model.dispose();
        b = next;
        if (a) mode = "Compare";
      } else {
        const reset = !a || (a.target.id !== target.id && !b && !select("reference").value);
        a?.model.dispose();
        a = next;
        current = target;
        recent.set(target.type, target);
        host = stage && !description ? undefined : connection;
        lifetime.abort();
        lifetime = controller;
        review.reset();
        overrides = controls(description, connection.rpc, lifetime.signal, patch => review.event("patch", patch), issue);
        el("live").textContent = description ? "Linked (" + description.backend + ")" : "Unlinked";
        el("live").classList.toggle("bad", !description);
        errors = [];
        failed = false;
        el("issues").replaceChildren();
        for (const old of Array.from(el("stage").children)) if (old !== stage) old.remove();
        runtime = info;
        if (stage) {
          el("rig").replaceChildren();
          select("materials").onchange = null;
          stage.style.visibility = "visible";
          stage = undefined;
          el("tree").textContent = objects.join(" · ") || target.label;
          tab("Diagnostics");
          if (mode === "Compare") mode = "Inspect";
        }
        if (a) {
          if (!list.some(t => t.id === target.id)) list.push(target);
          refresh();
          if (reset) {
            select("view").value = "Perspective";
            view().orient();
          }
          outliner(a.model);
          input("rust").disabled = false;
          if (target.type === "asset" && target.file) { tab("Diagnostics"); show("right"); }
          else void inspect(a);
        }
        report();
      }
      pending = undefined;
      debug();
      invalidate();
      status("Ready");
      refresh();
    } catch (e) {
      if (!stale()) {
        status("Load failed", true);
        issue(String(e));
        refresh();
      }
    } finally {
      pending?.dispose();
      if (lifetime !== controller) controller.abort();
      stage?.remove();
    }
  }

  for (const item of Array.from(el("modes").children)) (item as HTMLElement).onclick = () => {
    mode = item.textContent!;
    refresh();
  };
  for (const id of ["left", "right"]) el(id + "Toggle").onclick = () => {
    if (innerWidth <= 550 && el(id).hidden) show(id === "left" ? "right" : "left", false);
    show(id, el(id).hidden);
  };
  for (const type of ["asset", "stage"] as const) el(type === "stage" ? "scene" : "asset").onclick = () => {
    if (current?.type === type) return;
    const t = recent.get(type) ?? list.find(t => t.type === type);
    if (t) void reload(t);
    else input("file").click();
  };
  targets.onchange = () => {
    const t = list.find(t => t.id === targets.value);
    if (t) void reload(t);
  };
  el("reload").onclick = () => { const t = current ?? retry; if (t) void reload(t); };
  el("pin").onclick = () => { if (a) void reload(a.target, "B", a); };
  const divider = el("divider");
  function dragWipe(event: PointerEvent) {
    if (!divider.hasPointerCapture(event.pointerId)) return;
    const rect = el("frame").getBoundingClientRect();
    input("wipe").valueAsNumber = 100 * (event.clientX - rect.left) / rect.width;
    input("wipe").dispatchEvent(new Event("input", { bubbles: true }));
  }
  divider.onpointerdown = event => {
    divider.setPointerCapture(event.pointerId);
    dragWipe(event);
  };
  divider.onpointermove = dragWipe;
  input("wipe").oninput = () => {
    el("divider").style.left = number("wipe") + "%";
    el("still").style.clipPath = "inset(0 " + (100 - number("wipe")) + "% 0 0)";
  };
  el("rust").onclick = () => { if (a) void inspect(a, true); };
  el("theme").onclick = () => {
    const light = document.body.classList.toggle("light");
    const theme = el("theme");
    theme.replaceChildren(icon(light ? "moon" : "theme"));
    theme.title = theme.ariaLabel = light ? "Studio Dark" : "Studio Light";
    const bg = select("backdrop");
    if (bg.value === (light ? "Dark" : "Studio")) {
      bg.value = light ? "Studio" : "Dark";
      bg.dispatchEvent(new Event("change"));
    }
  };
  function open(file: File, secondary = false) {
    if (review.busy) return;
    if (!/\.glb$/i.test(file.name)) {
      if (current?.type === "stage") { void snapshot(file); return; }
      if (a) refs.add(file);
      else issue("Open a GLB before adding references");
      return;
    }
    void reload({ type: "asset", id: crypto.randomUUID(), label: file.name, file }, secondary ? "B" : "A");
  }
  for (const [id, key] of [["open", "file"], ["browse", "file"], ["openB", "secondary"], ["addRef", "image"]]) {
    el(id).onclick = () => input(key === "secondary" && !a ? "snapshot" : key).click();
    input(key).onchange = () => {
      const file = input(key).files?.[0];
      if (file) open(file, key === "secondary");
      input(key).value = "";
    };
  }
  let imageSerial = 0;
  async function snapshot(file: File) {
    if (review.busy || current?.type !== "stage") return;
    if (!["image/png", "image/jpeg", "image/webp"].includes(file.type) || file.size > 64 * 1024 * 1024)
      return issue("Choose a PNG, JPEG or WebP up to 64 MiB");
    const serial = ++imageSerial;
    const image = new Image();
    image.src = URL.createObjectURL(file);
    try {
      await image.decode();
      if (serial !== imageSerial || current?.type !== "stage" || review.busy) return;
      if (still) URL.revokeObjectURL(still.url);
      still = { url: image.src, label: file.name, aspect: image.naturalWidth / image.naturalHeight };
      (el("still") as HTMLImageElement).src = image.src;
      el("stillName").textContent = file.name;
      mode = "Compare";
      refresh();
    } catch { issue("Invalid snapshot"); }
    finally { if (still?.url !== image.src) URL.revokeObjectURL(image.src); }
  }
  el("loadStill").onclick = () => input("snapshot").click();
  input("snapshot").onchange = () => {
    const file = input("snapshot").files?.[0];
    if (file) void snapshot(file);
    input("snapshot").value = "";
  };
  addEventListener("dragover", e => e.preventDefault());
  addEventListener("drop", e => {
    e.preventDefault();
    const file = e.dataTransfer?.files[0];
    if (file) open(file, !!a && mode === "Compare" && !b);
  });
  const summary = () => JSON.stringify({
    schema_version: "cub3d.summary.v1", target: current?.id, runtime,
    sha256: a?.hash, baseline: a ? b?.hash : still?.label, overrides: overrides(), diagnostics: a?.report, issues: errors
  }, null, 2);
  el("copy").onclick = async () => {
    try { await navigator.clipboard.writeText([review.handoff(), summary()].filter(Boolean).join("\n\nCurrent view\n")); status("Copied"); }
    catch (e) { issue(String(e)); }
  };
  el("export").onclick = () => {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([summary()], { type: "application/json" }));
    link.download = "cub3d-summary.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  };
  // Static inspections render on interaction or resize. Only motion needs a continuous draw.
  let dirty = true;
  const invalidate = () => { dirty = true; };
  for (const event of ["input", "change", "click", "keydown", "pointerdown"]) {
    document.addEventListener(event, invalidate, { capture: true, passive: true });
  }
  el("dome").addEventListener("pointermove", invalidate);
  new ResizeObserver(invalidate).observe(el("render"));
  let then = performance.now(), last = then, frames = 0;
  function tick(now: number) {
    requestAnimationFrame(tick);
    const dt = Math.min(.1, (now - then) / 1000);
    then = now;
    if (!a || !viewport || failed) return;
    try {
      const model = a.model;
      if (!dirty && !review.busy && !model.playing && !viewport.controls.autoRotate) return;
      dirty = false;
      viewport.controls.update(dt);
      if (model.playing) {
        model.mixer.update(dt * model.speed);
        if (model.action) {
          input("timeline").value = String(model.action.time);
          syncRange(input("timeline"));
        }
      }
      viewport.draw(model, !review.busy && mode === "Compare" ? b?.model : undefined, number("wipe") / 100);
      review.frame();
      const axes = el("axes").children;
      const matrix = viewport.camera.matrixWorldInverse.elements;
      for (let i = 0; i < 3; i++) {
        const style = (axes[i] as HTMLElement).style;
        const x = matrix[4 * i], y = -matrix[4 * i + 1];
        style.setProperty("--angle", Math.atan2(y, x) + "rad");
        style.width = 27 * Math.hypot(x, y) + "px";
        style.zIndex = String(Math.round(10 + matrix[4 * i + 2] * 10));
      }
      frames++;
      const moving = model.playing || viewport.controls.autoRotate;
      if (!moving || now - last >= 500) {
        const stats = viewport.renderer.info;
        el("metrics").textContent = `${moving ? Math.round(frames * 1000 / (now - last)) + " fps  ·  " : ""}${stats.render.calls} draws  ·  ${stats.memory.textures} textures  ·  ${a.hash.slice(0, 8)}`;
        last = now;
        frames = 0;
      }
    } catch (e) { failed = true; status("Render failed", true); issue(String(e)); }
  }
  tab("Diagnostics");
  if (innerWidth <= 960) { show("left", false); show("right", false); }
  refresh();
  requestAnimationFrame(tick);
  if (config.active_target) await reload(config.active_target);
  return { get rpc() { return host?.rpc; }, capture: () => host?.capture() };
}

const studio = start();
Object.assign(window, { studio });
studio.catch(error => { document.body.textContent = String(error); });
