// All artwork is local. Asset names and diagnostics only enter the DOM as text.
const paths: Record<string, string> = {
  timeline: "M3 5h18M6 10v8m4-6v4m4-7v10m4-7v4",
  record: "M19 12a7 7 0 1 1-14 0 7 7 0 1 1 14 0",
  stop: "M5 5h14v14H5z",
  marker: "M5 21V4l14 5-14 5",
  undo: "M9 5 3 11l6 6M3 11h11a6 6 0 0 1 6 6v2",
  changes: "M3 7h5m4 0h9M3 17h10m4 0h4M8 4h4v6H8zM13 14h4v6h-4z",
  reload: "M20 10a8 8 0 1 0-2 7M20 4v6h-6",
  open: "M3 18V5h7l2 3h9v3M3 19l3-8h16l-3 8z",
  theme: "M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5",
  moon: "M21 14A9 9 0 0 1 10 3a9 9 0 1 0 11 11Z",
  copy: "M9 9h11v12H9zM5 15H3V3h11v2",
  export: "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
  leftToggle: "M3 4h18v16H3zM9 4v16",
  rightToggle: "M3 4h18v16H3zM15 4v16",
  cut: "M5 9V6l7-4 7 4v3M5 15v3l7 4 7-4v-3M2 12h20M12 16v6",
  spin: "M8 14V5h8v9M5 11c-7 3-2 8 7 8s14-5 7-8m-9 5 3 3-3 3",
  pin: "M14 3l7 7-2 1-5 3-1 5-8-8 5-1 3-5zM9 15l-6 6",
  addRef: "M20 12v8H3V4h9M3 17l6-6 5 5 2-2 4 4M18 2v7m-3-3.5h6",
  bind: "M3 9V4h5m8 0h5v5M3 15v5h5m8 0h5v-5M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0",
  Object: "M12 2 21 7v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10",
  Material: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M6.5 12a6 6 0 0 1 5-5.5M6 18Q16 18 18 6",
  Rig: "M5 15 15 5a2.5 2.5 0 1 1 5 1 2.5 2.5 0 1 1-1 5L9 21a2.5 2.5 0 0 1-5-2 2.5 2.5 0 0 1 1-4Z",
  Lighting: "M9 17c0-4-4-4-4-9a7 7 0 0 1 14 0c0 5-4 5-4 9zM10 21h4",
  Diagnostics: "M2 12h5l3-8 4 16 3-8h5",
  group: "M3 5h7l2 3h9v11H3zM3 11h18",
  morph: "M2 12h20M7 7l-5 5 5 5M17 7l5 5-5 5",
  play: "M6 4v16l13-8z",
  pause: "M6 4h3v16H6zM15 4h3v16h-3z",
  warning: "M12 3 2 20h20zM12 9v4m0 3v.5",
  tree: "M4 3v15h6M4 7h6m3-3h7v6h-7zm0 11h7v6h-7z",
  layers: "M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5",
  check: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M8 12l3 3 5-6"
};

export function icon(name: string) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("icon");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", paths[name]);
  svg.append(path);
  return svg;
}

export function decorate() {
  for (const button of Array.from(document.querySelectorAll<HTMLElement>("[data-icon], #tabs button"))) {
    button.prepend(icon(button.dataset.icon || button.textContent!));
  }
  ranges(document);
}

export function ranges(host: ParentNode) {
  for (const field of Array.from(host.querySelectorAll<HTMLInputElement>('input[type="range"]'))) {
    const value = document.createElement("output");
    if (field.id) value.htmlFor.add(field.id);
    field.after(value);
    field.addEventListener("input", () => syncRange(field));
    syncRange(field);
  }
}

export function syncRange(field: HTMLInputElement) {
  const min = Number(field.min), max = Number(field.max || 100), n = field.valueAsNumber;
  const percent = 100 * (n - min) / (max - min || 1);
  field.style.setProperty("--fill", percent + "%");
  const unit = field.dataset.unit ?? (field.id === "timeline" ? "s" : "");
  field.nextElementSibling!.textContent = (unit === "%" ? n : n.toFixed(2)) + unit;
}

export function metrics(host: HTMLElement, rows: Record<string, unknown>) {
  host.replaceChildren();
  for (const [key, value] of Object.entries(rows)) {
    const row = document.createElement("div"), label = document.createElement("span"), data = document.createElement("span");
    label.textContent = key.replaceAll("_", " ");
    data.textContent = String(value);
    if (/^#[0-9a-f]{6}$/i.test(data.textContent)) data.style.setProperty("--color", data.textContent);
    row.append(label, " ", data);
    host.append(row, "\n");
  }
}

export function diagnostics(host: HTMLElement, errors: string[], report?: Record<string, unknown>) {
  host.replaceChildren();
  for (const error of errors) {
    const p = document.createElement("p");
    p.append(icon("warning"), error);
    host.append(p);
  }
  if (!report) return;
  function scalar(value: unknown) {
    return !value || typeof value !== "object" || (Array.isArray(value) && typeof value[0] === "number");
  }
  // Expand nested details on demand so large primitive lists stay cheap.
  function group(parent: HTMLElement, source: object) {
    const entries = Object.entries(source);
    const values = document.createElement("div");
    values.className = "metrics";
    metrics(values, Object.fromEntries(entries.filter(([, v]) => scalar(v))));
    parent.append(values);
    for (const [key, v] of entries) {
      if (scalar(v)) continue;
      const details = document.createElement("details"), title = document.createElement("summary");
      title.textContent = key.replaceAll("_", " ") + (Array.isArray(v) ? " (" + v.length + ")" : "");
      details.append(title);
      details.open = key === "stats";
      if (details.open) group(details, v);
      else details.addEventListener("toggle", () => group(details, v), { once: true });
      parent.append(details);
    }
  }
  const { stats, schema_version, artifact, sha256, welding, ...sections } = report;
  group(host, { schema_version, stats, ...sections, metadata: { artifact, sha256, welding } });
}
