import { connect, type Camera } from "./protocol/index.ts";
import { loadAsset } from "./asset.ts";
import { mount } from "./stage.ts";

type Config = ({ mode: "asset" | "empty"; url: null } | { mode: "stage"; url: string }) & {
  background: "transparent" | "dark" | "light";
  seed: number;
  warmup_frames: number;
  view: Camera;
  time: number;
  headless: boolean;
};

async function start() {
  const config: Config = await (await fetch("/api/config")).json();
  if (config.mode === "empty") {
    document.body.className = "empty";
    return;
  }
  document.body.style.background = { dark: "#141820", light: "#f5f7fa", transparent: "transparent" }[config.background];
  const rpc = connect(config.mode === "stage" ? await mount(config.url) : await loadAsset());
  async function capture() {
    const description = await rpc("describe", null);
    await rpc("reset", { seed: config.seed });
    await rpc("setCamera", config.view);
    await rpc("setTime", config.time);
    for (let i = 0; i <= config.warmup_frames; i++) await rpc("waitFrameReady", null);
    return description;
  }
  if (!config.headless) await capture();
  return { rpc, capture };
}

const studio = start();
Object.assign(window, { studio });
studio.catch(error => {
  document.body.className = "empty";
  document.body.textContent = String(error);
});
