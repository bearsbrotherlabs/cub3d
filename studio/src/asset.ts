import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { operations, type Adapter, type Camera, type Description } from "./protocol/index.ts";

export async function loadAsset(): Promise<Adapter> {
  const response = await fetch("/api/asset");
  if (!response.ok) throw Error("Missing asset");
  const manager = new THREE.LoadingManager();
  manager.setURLModifier(url => {
    if (!url.startsWith("blob:" + location.origin + "/")) throw Error("External GLB resource");
    return url;
  });
  let failure = "";
  manager.onError = () => { failure = "Failed to load embedded resource"; };
  const model = await new GLTFLoader(manager).parseAsync(await response.arrayBuffer(), "");
  const root = model.scene;
  const scene = new THREE.Scene();
  const renderer = new THREE.WebGLRenderer({ alpha: true, antialias: true });
  renderer.setClearColor(0, 0);
  renderer.debug.onShaderError = () => { failure = "Asset shader compilation failed"; };
  renderer.domElement.addEventListener("webglcontextlost", () => { failure = "WebGL context lost"; });
  document.body.append(renderer.domElement);
  const light = new THREE.DirectionalLight(0xfff6ed, 4);
  light.position.set(-1.6, 1.6, 5.5);
  scene.add(root, light, new THREE.HemisphereLight(0xf3faff, 0x8493b8, 1.8));
  const mixer = new THREE.AnimationMixer(root);
  if (model.animations[0]) mixer.clipAction(model.animations[0]).play();
  const bounds = new THREE.Box3().setFromObject(root, true).getBoundingSphere(new THREE.Sphere());
  if (!(bounds.radius > 0 && Number.isFinite(bounds.radius))) throw Error("Invalid asset bounds");
  const camera = new THREE.PerspectiveCamera(38, 1, bounds.radius / 100, bounds.radius * 2000);
  let view: Camera = { azimuth: 24, elevation: 15, zoom: 1 };
  function draw() {
    renderer.setSize(innerWidth, innerHeight, false);
    camera.aspect = innerWidth / innerHeight;
    camera.updateProjectionMatrix();
    const radius = bounds.radius * 3.55 / (view.zoom * Math.min(1, camera.aspect));
    camera.position.setFromSphericalCoords(radius, (90 - view.elevation) * Math.PI / 180, view.azimuth * Math.PI / 180);
    camera.position.add(bounds.center);
    camera.lookAt(bounds.center);
    renderer.render(scene, camera);
    if (failure) throw Error(failure);
  }
  addEventListener("resize", draw);
  const description: Description = {
    renderer: "Three.js r" + THREE.REVISION, backend: "WebGL2", operations,
    coordinates: { up: "Y", unit: "m", handedness: "right", space: "world" },
  };
  return async r => {
    const base = { protocol: r.protocol, sessionId: r.sessionId, requestId: r.requestId, kind: "result" as const };
    switch (r.op) {
      case "describe": return { ...base, op: r.op, data: description };
      case "listObjects": {
        const names: string[] = [];
        root.traverse(o => { if (o instanceof THREE.Mesh) names.push(o.name || o.type); });
        return { ...base, op: r.op, data: names };
      }
      case "reset": root.visible = true; mixer.setTime(0); break;
      case "setCamera": view = r.data; break;
      case "setTime": mixer.setTime(r.data); break;
      case "applyPatch": root.visible = r.data.visible; break;
      case "waitFrameReady":
        await new Promise(requestAnimationFrame);
        draw();
        await new Promise(requestAnimationFrame);
        return { ...base, op: r.op, data: { ready: r.requestId } };
    }
    return { ...base, op: r.op, data: null };
  };
}
