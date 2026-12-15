import { syncRange } from "./ui.ts";
import type { Viewport } from "./asset.ts";
import { el, input, select, show, number } from "./panels.ts";

export type Reference = { id: string; label: string; index: number; };
type Bookmark = {
  view: ReturnType<Viewport["bookmark"]>;
  preset: string;
  aspect: number;
  settings: string[];
};

export function references(items: Reference[], view: () => Viewport, issue: (msg: string) => void) {
  const bookmarks = new Map<string, Bookmark>(), sources = new Map<string, string>();
  const picker = select("reference"), image = el("overlay") as HTMLImageElement;
  const frame = el("frame"), center = el("center");
  const fields = ["opacity", "blend", "dx", "dy", "scale"];
  let comparison = 0, enabled = false;
  picker.add(new Option("Off", ""));
  for (const item of items) {
    const key = "workspace/" + item.id;
    sources.set(key, "/api/refs/" + item.index);
    picker.add(new Option(item.label, key));
  }
  function fit() {
    const bookmark = bookmarks.get(picker.value);
    const ratio = enabled ? bookmark?.aspect || comparison : comparison;
    const w = center.clientWidth, h = center.clientHeight;
    frame.style.width = ratio ? Math.min(w, h * ratio) + "px" : "100%";
    frame.style.height = ratio ? Math.min(h, w / ratio) + "px" : "100%";
    image.hidden = !enabled || !bookmark;
    show("alignment", !!bookmark);
    input("bind").disabled = !bookmark;
  }
  new ResizeObserver(fit).observe(center);
  function bind() {
    if (!picker.value) return;
    bookmarks.set(picker.value, {
      view: view().bookmark(), preset: select("view").value, aspect: frame.clientWidth / frame.clientHeight,
      settings: fields.map(k => input(k).value)
    });
    fit();
  }
  function align() {
    image.style.opacity = String(number("opacity") / 100);
    image.style.mixBlendMode = select("blend").value;
    image.style.transform = `translate(${number("dx")}%,${number("dy")}%) scale(${number("scale") / 100})`;
    const b = bookmarks.get(picker.value);
    if (b) b.settings = fields.map(k => input(k).value);
  }
  function choose() {
    const src = sources.get(picker.value);
    if (src) {
      image.src = src;
      const b = bookmarks.get(picker.value);
      if (b) {
        select("view").value = b.preset;
        view().restore(b.view);
        fields.forEach((k, i) => {
          input(k).value = b.settings[i];
          if (input(k).type === "range") syncRange(input(k));
        });
      } else bind();
      align();
    }
    fit();
  }
  picker.onchange = choose;
  image.onerror = () => issue("Cannot load reference image");
  el("bind").onclick = bind;
  for (const k of fields) input(k).oninput = align;
  addEventListener("keydown", e => {
    if (e.code === "Space" && !image.hidden) {
      e.preventDefault();
      frame.classList.add("peek");
    }
  });
  addEventListener("keyup", e => { if (e.code === "Space") frame.classList.remove("peek"); });
  addEventListener("blur", () => frame.classList.remove("peek"));
  return {
    add(file: File) {
      if (!["image/png", "image/jpeg", "image/webp"].includes(file.type) || file.size > 64 * 1024 * 1024)
        return issue("Choose a PNG, JPEG or WebP up to 64 MiB");
      const key = crypto.randomUUID();
      sources.set(key, URL.createObjectURL(file));
      picker.add(new Option(file.name, key));
      picker.value = key;
      choose();
    },
    update(asset: boolean, compare: boolean, aspect = 0) {
      enabled = asset;
      comparison = compare ? (aspect || comparison || frame.clientWidth / frame.clientHeight) : 0;
      fit();
    }
  };
}
