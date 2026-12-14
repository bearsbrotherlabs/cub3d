import * as T from "./vendor/three.webgpu.min.js";

const scene = new T.Scene();
const camera = new T.PerspectiveCamera(36, 1, .1, 80);
const renderer = new T.WebGPURenderer({ alpha: true, antialias: true });
renderer.setClearColor(0, 0);
document.body.append(renderer.domElement);
const columns = 105, rows = 55;
const field = new T.InstancedMesh(new T.CircleGeometry(1, 10),
  new T.MeshBasicMaterial({ transparent: true, opacity: .95, depthWrite: false }),
  columns * rows);
field.frustumCulled = false;
scene.add(field);

const bead = new T.Object3D();
const indigo = new T.Color("#384bd2"), aqua = new T.Color("#00d9f2"), mint = new T.Color("#baffee");
const color = new T.Color();
let seed = 42, seconds = 0, view = { azimuth: 24, elevation: 15, zoom: 1 };
function draw() {
  camera.aspect = innerWidth / innerHeight;
  camera.updateProjectionMatrix();
  const distance = Math.max(5.8, 9.3 / camera.aspect) / view.zoom;
  camera.position.setFromSphericalCoords(distance, (90 - view.elevation) * Math.PI / 180, view.azimuth * Math.PI / 180);
  camera.lookAt(0, 0, 0);
  bead.quaternion.copy(camera.quaternion);
  const phase = seconds * 1.4 + (seed % 101) * .018;
  for (let i = 0; i < field.count; i++) {
    const u = (i % columns) / (columns - 1) * 2 - 1;
    const v = Math.floor(i / columns) / (rows - 1) * 2 - 1;
    const wave = Math.sin(u * 4.5 + phase + v * 1.5);
    const ripple = Math.cos(6 * Math.hypot(u - .28, v * .6) - phase);
    const crest = .5 + .5 * Math.sin(5 * u + 2 * v + phase + ripple * .5);
    bead.position.set(2.25 * u, .42 * wave + .17 * ripple + .22 * v * v, 1.18 * v);
    bead.scale.setScalar(.009 + .007 * crest + .006 * crest ** 8);
    bead.updateMatrix();
    field.setMatrixAt(i, bead.matrix);
    color.copy(indigo).lerp(aqua, .5 + .5 * wave).lerp(mint, crest ** 7);
    field.setColorAt(i, color);
  }
  field.instanceMatrix.needsUpdate = field.instanceColor.needsUpdate = true;
  renderer.render(scene, camera);
}
function resize() {
  renderer.setSize(innerWidth, innerHeight, false);
  draw();
}
let failure;
renderer.domElement.addEventListener("webglcontextlost", () => { failure = "WebGL context lost"; });
const ready = renderer.init().then(() => {
  const device = renderer.backend.device;
  device?.addEventListener("uncapturederror", e => { failure = e.error.message; });
  resize();
  addEventListener("resize", resize);
  if (window === parent) renderer.setAnimationLoop(ms => { seconds = ms / 1000; draw(); });
}).catch(error => { failure = String(error); console.error(error); });

// Optional local control. Top-level playback never needs a parent or a service.
if (window !== parent && document.referrer) {
  const origin = new URL(document.referrer).origin;
  if (/^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?$/.test(origin)) listen(origin);
}

function listen(origin) {
  const protocol = "cub3d.stage.v1";
  const operations = ["describe", "listObjects", "setCamera", "reset", "setTime", "applyPatch", "waitFrameReady"];
  const shape = (value, ...keys) => value && Object.getPrototypeOf(value) === Object.prototype &&
    Object.keys(value).length === keys.length && keys.every(k => Object.hasOwn(value, k));
  const between = (n, min, max) => Number.isFinite(n) && n >= min && n <= max;
  let session, previous = 0;
  addEventListener("message", async event => {
    const m = event.data;
    if (event.source !== parent || event.origin !== origin ||
        !shape(m, "protocol", "kind", "op", "data", "sessionId", "requestId") ||
        m.protocol !== protocol || m.kind !== "request" || !operations.includes(m.op) ||
        typeof m.sessionId !== "string" || !/^[a-zA-Z0-9_-]{1,64}$/.test(m.sessionId) ||
        (session ? m.sessionId !== session : m.op !== "describe" || m.data !== null) ||
        !Number.isInteger(m.requestId) || !between(m.requestId, previous + 1, 2147483647)) return;
    const { sessionId, requestId, op, data: d } = m;
    session = sessionId;
    previous = requestId;
    const send = (kind, op, data) => parent.postMessage({ protocol, sessionId, requestId, kind, op, data }, origin);
    try {
      await ready;
      if (failure) throw Error(failure);
      let result = null;
      switch (op) {
        case "describe":
          if (d !== null) throw Error("Invalid describe");
          result = { operations, renderer: "Three.js r" + T.REVISION,
            backend: renderer.backend.isWebGPUBackend ? "WebGPU" : "WebGL2",
            coordinates: { up: "Y", unit: "m", handedness: "right", space: "world" } };
          break;
        case "listObjects":
          if (d !== null) throw Error("Invalid listObjects");
          result = ["Tidal Field"];
          break;
        case "reset":
          if (!shape(d, "seed") || !Number.isInteger(d.seed) || !between(d.seed, 0, 4294967295)) throw Error("Invalid seed");
          seed = d.seed;
          seconds = 0;
          field.visible = true;
          break;
        case "setCamera":
          if (!shape(d, "azimuth", "elevation", "zoom") || !between(d.azimuth, -180, 180) ||
              !between(d.elevation, -89, 89) || !between(d.zoom, .25, 4)) throw Error("Invalid camera");
          view = d;
          break;
        case "setTime":
          if (!between(d, 0, 86400)) throw Error("Invalid time");
          seconds = d;
          break;
        case "applyPatch":
          if (!shape(d, "visible") || typeof d.visible !== "boolean") throw Error("Invalid visibility");
          field.visible = d.visible;
          break;
        case "waitFrameReady":
          if (!shape(d, "requestId") || d.requestId !== requestId) throw Error("Invalid frame request");
          await new Promise(requestAnimationFrame);
          draw();
          await renderer.backend.device?.queue.onSubmittedWorkDone();
          await new Promise(requestAnimationFrame);
          if (failure) throw Error(failure);
          result = { ready: requestId };
      }
      send("result", op, result);
    } catch (error) {
      send("event", "error", String(error).slice(0, 256));
    }
  });
}
