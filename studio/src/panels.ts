import { icon, metrics, ranges, syncRange } from "./ui.ts";
import * as T from "three";
import { channels, views, type Model, type Viewport } from "./asset.ts";

export const el = (id: string) => document.getElementById(id)!;
export const select = (id: string) => el(id) as HTMLSelectElement;
export const input = (id: string) => el(id) as HTMLInputElement;
export const number = (id: string) => input(id).valueAsNumber;
export function show(id: string, visible = true) { el(id).hidden = !visible; }
export function active(id: string, on: boolean) { el(id).classList.toggle("active", on); }
export function tab(name: string) {
  el("right").scrollTop = 0;
  for (const b of Array.from(el("tabs").children)) {
    const selected = b.textContent === name;
    b.classList.toggle("active", selected);
    b.setAttribute("aria-pressed", String(selected));
    show(b.textContent!, selected);
  }
}
export function button(label: string, click: () => void) {
  const b = document.createElement("button");
  b.textContent = b.title = label;
  b.onclick = click;
  return b;
}

export function tools(getView: () => Viewport, debug: () => void) {
  for (const b of Array.from(el("tabs").children)) (b as HTMLElement).onclick = () => tab(b.textContent!);
  for (const name of channels) select("channel").add(new Option(name));
  for (const name in views) select("view").add(new Option(name));
  select("channel").onchange = debug;
  select("view").onchange = () => getView().orient(select("view").value);
  select("backdrop").onchange = () => el("frame").dataset.bg = select("backdrop").value;
  el("cut").onclick = () => {
    const enabled = input("slice").hidden;
    show("slice", enabled);
    active("cut", enabled);
    const v = getView();
    v.renderer.clippingPlanes = enabled ? [v.plane] : [];
  };
  input("slice").oninput = () => getView().plane.constant = number("slice") / 100;
  el("spin").onclick = () => {
    const c = getView().controls;
    active("spin", c.autoRotate = !c.autoRotate);
  };
  input("exposure").oninput = () => getView().renderer.toneMappingExposure = number("exposure") / 100;
  input("ibl").oninput = () => getView().scene.environmentIntensity = number("ibl") / 100;
  input("shadows").onchange = () => getView().renderer.shadowMap.enabled = input("shadows").checked;
  select("tone").onchange = () => getView().renderer.toneMapping =
    [T.ACESFilmicToneMapping, T.AgXToneMapping, T.NeutralToneMapping][select("tone").selectedIndex];

  const dome = el("dome");
  let az = -35, elv = 40;
  function update() {
    const k = 45 / Math.max(1, Math.hypot(az / 180, elv / 90));
    dome.style.setProperty("--x", 50 + k * az / 180 + "%");
    dome.style.setProperty("--y", 50 - k * elv / 90 + "%");
    el("angles").textContent = `Az ${az}°   ·   El ${elv}°`;
    getView().light(az, elv);
  }
  function move(e: PointerEvent) {
    const rect = dome.getBoundingClientRect();
    const x = (e.clientX - rect.left) / rect.width - .5, y = .5 - (e.clientY - rect.top) / rect.height;
    const k = .45 / Math.max(.45, Math.hypot(x, y));
    az = Math.round(400 * x * k);
    elv = Math.round(200 * y * k);
    update();
  }
  dome.onpointerdown = e => { dome.setPointerCapture(e.pointerId); move(e); };
  dome.onpointermove = e => { if (dome.hasPointerCapture(e.pointerId)) move(e); };
  dome.onkeydown = e => {
    if (!e.key.startsWith("Arrow")) return;
    e.preventDefault();
    az = T.MathUtils.clamp(az + (e.key === "ArrowRight" ? 5 : e.key === "ArrowLeft" ? -5 : 0), -180, 180);
    elv = T.MathUtils.clamp(elv + (e.key === "ArrowUp" ? 5 : e.key === "ArrowDown" ? -5 : 0), -90, 90);
    update();
  };
  el("angles").textContent = "Az −35°   ·   El 40°";
}

export function outliner(model: Model) {
  const tree = el("tree"), materials = [...model.materials];
  tree.replaceChildren();
  const names = select("materials");
  names.replaceChildren();
  materials.forEach((m, i) => names.add(new Option(m.name || "Material " + (i + 1))));
  function material(index: number) {
    names.selectedIndex = index;
    const m = materials[index];
    if (!m) { el("properties").textContent = "No material"; return; }
    metrics(el("properties"), {
      Type: m.type, Opacity: m.opacity, Alpha: m.transparent ? "Blend" : "Opaque",
      ...(m instanceof T.MeshStandardMaterial ? {
        Base: "#" + m.color.getHexString(), Metalness: m.metalness, Roughness: m.roughness,
        Emission: "#" + m.emissive.getHexString(),
        ...Object.fromEntries(Object.keys(m).filter(k => Reflect.get(m, k) instanceof T.Texture).map(k => [k, "Texture"]))
      } : {})
    });
  }
  material(0);
  names.onchange = () => material(names.selectedIndex);
  function row(kind: string, name: string, depth: number, action: () => void) {
    const b = button(name, () => {
      tree.querySelector(".active")?.classList.remove("active");
      b.classList.add("active");
      action();
    });
    const label = document.createElement("span");
    label.textContent = name;
    b.replaceChildren(icon(kind), label);
    b.style.paddingLeft = 9 + Math.min(depth, 6) * 13 + "px";
    b.dataset.kind = kind;
    tree.append(b);
  }
  function node(o: T.Object3D, depth: number) {
    const mesh = o instanceof T.Mesh;
    row(mesh ? "Object" : o instanceof T.Bone ? "Rig" : "group", o.name || o.type, depth, () => {
      tab("Object");
      metrics(el("selection"), {
        Name: o.name || "Unnamed", Type: o.type,
        Position: o.position.toArray().map(v => v.toFixed(3)).join("  "),
        ...(mesh ? { Vertices: o.geometry.attributes.position.count } : {})
      });
    });
    if (mesh) {
      for (const m of [o.material].flat()) {
        const index = materials.indexOf(m);
        row("Material", names.options[index].text, depth + 1, () => { tab("Material"); material(index); });
      }
      if (o instanceof T.SkinnedMesh) row("Rig", "Skeleton · " + o.skeleton.bones.length, depth + 1, () => tab("Rig"));
      o.morphTargetInfluences?.forEach((_: number, i: number) => {
        const id = o.uuid + "-" + i;
        row("morph", morphName(o, i), depth + 1, () => { tab("Rig"); el(id).focus(); });
      });
    }
    for (const child of o.children) node(child, depth + 1);
  }
  node(model.gltf.scene, 0);
  tree.querySelector("button")?.click();
  const triangles = model.meshes.reduce((n, m) => n + (m.geometry.index?.count ?? m.geometry.attributes.position.count) / 3, 0);
  metrics(el("geometry"), {
    Meshes: model.meshes.length, Triangles: Math.floor(triangles).toLocaleString(),
    Materials: materials.length, Clips: model.gltf.animations.length,
    Radius: model.bounds.radius.toPrecision(4) + " m"
  });
  rig(model);
}

function morphName(m: T.Mesh, i: number) {
  return Object.keys(m.morphTargetDictionary ?? {}).find(k => m.morphTargetDictionary![k] === i) ?? "Morph " + i;
}

function rig(m: Model) {
  const host = el("rig");
  host.replaceChildren();
  function heading(text: string) {
    const h = document.createElement("h3");
    h.textContent = text;
    host.append(h);
  }
  function control(text: string, type: string, fn: (field: HTMLInputElement) => void) {
    const label = document.createElement("label"), field = document.createElement("input");
    field.type = type;
    field.oninput = () => fn(field);
    label.append(text, field);
    host.append(label);
    return field;
  }
  if (m.skeleton.bones.length) control("Skeleton", "checkbox", f => m.skeleton.visible = f.checked);
  if (m.action) {
    heading("Animation");
    const clips = document.createElement("select");
    clips.ariaLabel = "Animation clip";
    m.gltf.animations.forEach((clip, i) => clips.add(new Option(clip.name || "Clip " + (i + 1))));
    const play = button("Play", () => {
      m.playing = !m.playing;
      play.replaceChildren(icon(m.playing ? "pause" : "play"), m.playing ? "Pause" : "Play");
    });
    play.prepend(icon("play"));
    host.append(clips, play);
    const time = control("Time", "range", f => {
      m.playing = false;
      play.replaceChildren(icon("play"), "Play");
      m.mixer.setTime(Math.min(f.valueAsNumber, Number(f.max) * .999999));
    });
    time.id = "timeline";
    time.step = ".001";
    function reset() {
      m.clip(clips.selectedIndex);
      time.max = String(m.action!.getClip().duration);
      time.value = "0";
    }
    clips.onchange = () => { reset(); syncRange(time); };
    reset();
    const speed = control("Speed", "range", f => m.speed = f.valueAsNumber);
    speed.dataset.unit = "x";
    Object.assign(speed, { min: ".1", max: "3", step: ".1", value: "1" });
  }
  for (const mesh of m.meshes) {
    const weights = mesh.morphTargetInfluences;
    if (!weights?.length) continue;
    heading(mesh.name || "Morph targets");
    weights.forEach((value, i) => {
      const f = control(morphName(mesh, i), "range", field => weights[i] = field.valueAsNumber);
      Object.assign(f, { id: mesh.uuid + "-" + i, max: "1", step: ".01", value: String(value) });
    });
  }
  ranges(host);
  if (!host.children.length) host.textContent = "No skeleton, animations or morph targets.";
}
