import * as T from "three";
import { GLTFLoader, type GLTF } from "three/addons/loaders/GLTFLoader.js";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { operations, type Adapter, type Camera, type Description } from "./protocol/index.ts";

export const channels = ["Lit", "Albedo", "Normals", "Roughness", "Metalness", "Emissive", "UV Grid", "Wireframe"];
export const views: Record<string, number[]> = {
  Perspective: [24, 15], Front: [0, 0], Back: [180, 0], Left: [-90, 0], Right: [90, 0],
  Top: [0, 90], Bottom: [0, -90], Iso: [45, 35.264]
};
const rad = Math.PI / 180;

// Sample the actual glTF shader inputs after maps, vertex colors and normal mapping.
function instrument(m: T.MeshStandardMaterial, channel: { value: number; }) {
  m.onBeforeCompile = shader => {
    shader.uniforms.channel = channel;
    shader.vertexShader = "#define USE_UV\n" + shader.vertexShader;
    shader.fragmentShader = "#define USE_UV\nuniform int channel;\n" + shader.fragmentShader.replace(
      "#include <tonemapping_fragment>", `
      if (channel == 1) gl_FragColor.rgb = diffuseColor.rgb;
      else if (channel == 2) gl_FragColor.rgb = normal * .5 + .5;
      else if (channel == 3) gl_FragColor.rgb = vec3(roughnessFactor);
      else if (channel == 4) gl_FragColor.rgb = vec3(metalnessFactor);
      else if (channel == 5) gl_FragColor.rgb = totalEmissiveRadiance;
      else if (channel == 6) {
        vec2 cell = floor(vUv * 12.);
        gl_FragColor.rgb = mix(vec3(.04,.12,.16),vec3(.38,.95,.78),mod(cell.x+cell.y,2.));
      } else {
        #include <tonemapping_fragment>
      }`);
  };
}

export async function parseAsset(bytes: ArrayBuffer) {
  const header = new DataView(bytes);
  if (bytes.byteLength < 20 || header.getUint32(0, true) !== 0x46546c67 || header.getUint32(4, true) !== 2 ||
    header.getUint32(8, true) !== bytes.byteLength || header.getUint32(16, true) !== 0x4e4f534a)
    throw Error("Invalid GLB header");
  // Accessors with no buffer view can allocate far more than the container size.
  const json = new TextDecoder().decode(new Uint8Array(bytes, 20, header.getUint32(12, true)));
  const doc = JSON.parse(json);
  let elements = 0;
  for (const attr of doc.accessors ?? []) {
    if (!Number.isSafeInteger(attr.count) || attr.count < 0 || (elements += attr.count) > 32000000)
      throw Error("GLB exceeds the accessor budget");
  }
  if (doc.nodes?.length > 100000) throw Error("GLB exceeds the node budget");
  const manager = new T.LoadingManager();
  manager.setURLModifier(url => {
    if (!url.startsWith("blob:" + location.origin + "/") && !url.startsWith("data:"))
      throw Error("External GLB resource blocked");
    return url;
  });
  let failed = false;
  manager.onError = () => { failed = true; };
  const gltf = await new GLTFLoader(manager).parseAsync(bytes, "");
  const model = new Model(gltf);
  if (failed || !(model.bounds.radius > 0 && Number.isFinite(model.bounds.radius))) {
    model.dispose();
    throw Error(failed ? "Embedded resource failed" : "Invalid asset bounds");
  }
  return model;
}

export class Model {
  group = new T.Group();
  mixer: T.AnimationMixer;
  bounds: T.Sphere;
  skeleton: T.SkeletonHelper;
  meshes: T.Mesh[] = [];
  materials = new Set<T.Material>();
  channel = { value: 0 };
  action?: T.AnimationAction;
  playing = false;
  speed = 1;
  constructor(readonly gltf: GLTF) {
    const root = gltf.scene;
    this.bounds = new T.Box3().setFromObject(root, true).getBoundingSphere(new T.Sphere());
    const scale = 1 / (this.bounds.radius || 1);
    this.group.scale.setScalar(scale);
    this.group.position.copy(this.bounds.center).multiplyScalar(-scale);
    this.group.add(root);
    root.traverse(o => {
      if (!(o instanceof T.Mesh)) return;
      o.castShadow = o.receiveShadow = true;
      this.meshes.push(o);
      for (const m of [o.material].flat()) this.materials.add(m);
    });
    for (const m of this.materials) if (m instanceof T.MeshStandardMaterial) instrument(m, this.channel);
    this.skeleton = new T.SkeletonHelper(root);
    this.skeleton.visible = false;
    const lines = this.skeleton.material;
    if (!Array.isArray(lines)) lines.depthTest = false;
    this.skeleton.renderOrder = 1000;
    this.mixer = new T.AnimationMixer(root);
    this.clip(0);
  }
  clip(index: number) {
    this.mixer.stopAllAction();
    const clip = this.gltf.animations[index];
    this.action = clip ? this.mixer.clipAction(clip).reset().play() : undefined;
  }
  debug(index: number) {
    this.channel.value = index;
    for (const m of this.materials) if ("wireframe" in m) m.wireframe = index === 7;
  }
  dispose() {
    this.mixer.stopAllAction();
    this.mixer.uncacheRoot(this.gltf.scene);
    this.skeleton.dispose();
    const textures = new Set<T.Texture>();
    this.gltf.scene.traverse(o => {
      if (o instanceof T.SkinnedMesh) o.skeleton.dispose();
      if (o instanceof T.Mesh || o instanceof T.Line || o instanceof T.Points) {
        o.geometry.dispose();
        for (const m of [o.material].flat()) {
          for (const value of Object.values(m)) if (value instanceof T.Texture) textures.add(value);
          m.dispose();
        }
      }
    });
    for (const t of textures) {
      if (t.image instanceof ImageBitmap) t.image.close();
      t.dispose();
    }
  }
}

export class Viewport {
  scene = new T.Scene();
  renderer = new T.WebGLRenderer({ alpha: true, antialias: true });
  key = new T.DirectionalLight(0xfff6ed, 3);
  camera: T.PerspectiveCamera | T.OrthographicCamera = new T.PerspectiveCamera(38, 1, .01, 2000);
  controls: OrbitControls;
  plane = new T.Plane(new T.Vector3(-1, 0, 0), 0);
  failure = "";
  constructor(readonly host: HTMLElement) {
    const r = this.renderer;
    host.append(r.domElement);
    r.setClearColor(0, 0);
    // CDP owns the capture surface and its pixel dimensions.
    if (host !== document.body) {
      r.setPixelRatio(Math.min(devicePixelRatio, 2));
      r.shadowMap.enabled = true;
      r.shadowMap.type = T.PCFShadowMap;
    }
    r.toneMapping = T.ACESFilmicToneMapping;
    r.debug.onShaderError = () => { this.failure = "Asset shader compilation failed"; };
    r.domElement.addEventListener("webglcontextlost", () => { this.failure = "WebGL context lost"; });
    const room = new RoomEnvironment();
    const pmrem = new T.PMREMGenerator(r);
    this.scene.environment = pmrem.fromScene(room, .04).texture;
    pmrem.dispose();
    room.dispose();
    this.scene.environmentIntensity = .65;
    const fill = new T.DirectionalLight(0xc8deff, 1.2);
    fill.position.set(4, 1, 2);
    const rim = new T.DirectionalLight(0xffead7, 2);
    rim.position.set(1, 2, -4);
    this.key.castShadow = true;
    Object.assign(this.key.shadow.camera, { left: -1.4, right: 1.4, top: 1.4, bottom: -1.4, near: .1, far: 12 });
    this.key.shadow.normalBias = .005;
    this.key.shadow.mapSize.set(1024, 1024);
    this.light(-35, 40);
    this.scene.add(this.key, fill, rim);
    this.controls = new OrbitControls(this.camera, r.domElement);
    this.orient();
  }
  light(az: number, el: number) {
    this.key.position.setFromSphericalCoords(5, (90 - el) * rad, az * rad);
  }
  orient(name = "Perspective", view?: Camera) {
    const [az, el] = views[name];
    this.camera = name === "Perspective" ? new T.PerspectiveCamera(38, 1, .01, 2000) :
      new T.OrthographicCamera(-1, 1, 1, -1, .01, 2000);
    this.controls.object = this.camera;
    this.controls.target.set(0, 0, 0);
    const aspect = this.host.clientWidth / (this.host.clientHeight || 1);
    const distance = 3.55 / ((view?.zoom ?? 1) * Math.min(1, aspect || 1));
    this.camera.position.setFromSphericalCoords(distance, (90 - (view?.elevation ?? el)) * rad, (view?.azimuth ?? az) * rad);
    this.controls.update();
  }
  bookmark() {
    return { camera: this.camera.clone(), target: this.controls.target.clone() };
  }
  restore(b: ReturnType<Viewport["bookmark"]>) {
    this.camera = b.camera.clone();
    this.controls.object = this.camera;
    this.controls.target.copy(b.target);
    this.controls.update();
  }
  draw(a: Model, b?: Model, wipe = .5) {
    const r = this.renderer, w = this.host.clientWidth, h = this.host.clientHeight;
    if (!w || !h) return;
    const ratio = r.getPixelRatio();
    if (r.domElement.width !== Math.floor(w * ratio) || r.domElement.height !== Math.floor(h * ratio)) r.setSize(w, h, false);
    const aspect = w / h, c = this.camera;
    if (c instanceof T.PerspectiveCamera) c.aspect = aspect;
    else {
      c.top = 1.18 / Math.min(1, aspect);
      c.bottom = -c.top;
      c.right = c.top * aspect;
      c.left = -c.right;
    }
    c.updateProjectionMatrix();
    const render = (m: Model) => {
      this.scene.add(m.group, m.skeleton);
      try { r.render(this.scene, c); }
      finally { this.scene.remove(m.group, m.skeleton); }
    };
    // Reset counters once per complete comparison, including both passes.
    r.info.autoReset = false;
    r.info.reset();
    render(a);
    if (b) {
      r.setScissor(0, 0, Math.round(w * wipe), h);
      r.setScissorTest(true);
      try { render(b); } finally { r.setScissorTest(false); }
    }
    if (this.failure) { const message = this.failure; this.failure = ""; throw Error(message); }
  }
  adapter(model: Model): Adapter {
    const description: Description = {
      renderer: "Three.js r" + T.REVISION, backend: "WebGL2", operations,
      coordinates: { up: "Y", unit: "m", handedness: "right", space: "world" },
    };
    return async r => {
      const base = { protocol: r.protocol, sessionId: r.sessionId, requestId: r.requestId, kind: "result" as const };
      switch (r.op) {
        case "describe": return { ...base, op: r.op, data: description };
        case "listObjects": return { ...base, op: r.op, data: model.meshes.map(o => o.name || o.type) };
        case "reset": model.group.visible = true; model.mixer.setTime(0); break;
        case "setCamera": this.orient("Perspective", r.data); break;
        case "setTime": model.mixer.setTime(r.data); break;
        case "applyPatch":
          if (!("visible" in r.data)) throw Error("No asset parameters declared");
          model.group.visible = r.data.visible; break;
        case "waitFrameReady":
          await new Promise(requestAnimationFrame);
          this.draw(model);
          await new Promise(requestAnimationFrame);
          return { ...base, op: r.op, data: { ready: r.requestId } };
      }
      return { ...base, op: r.op, data: null };
    };
  }
}
