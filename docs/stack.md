# Recommended 3D Stack & References

> **Historical v0.2 CAD guide.** These recommendations apply to [legacy/v0.2-cad](https://github.com/bearsbrotherlabs/cub3d/tree/legacy/v0.2-cad). See the [Studio README](../README.md) for current commands.

Curated, high-craft options for AI agents and developers building 3D assets or 3D web scenes. Prefer these vetted picks over ad-hoc web searches or hand-rolled shaders.

> **Rule of thumb:** Keep the `cub3d` CLI focused on building, conditioning, verifying, and inspecting `.3mf` and `.glb` assets. Use Section A to produce or source asset files, and Section B when assembling live WebGL/WebGPU/Three.js scenes.

---

## A. Offline Asset Creation (Produces `.3mf`, `.glb`, Textures, HDRIs)

| Need | Recommended Pick | Output / Format | License | Use When / Notes |
| --- | --- | --- | --- | --- |
| Parametric / mechanical CAD parts | **Cub3D + [Sculta](https://github.com/wrong-nebula/sculta)** | `.3mf`, `.glb`, `.stl`, `.step` | MIT/Apache-2.0 (`cub3d`), GPL-3.0 (`sculta`) | Default for brackets, enclosures, props, and dimension-checked parts. Repeatable and verifiable. |
| Mesh repair, normals & UV packing | **Cub3D + [Hullyeah](https://github.com/wrong-nebula/hullyeah)** | `.glb` | MIT/Apache-2.0 | Use via `[condition]` in `cub3d.toml` before shipping game `.glb` assets. |
| Procedural trees & vegetation | **[SamG-Coder/ProcThreeTree](https://github.com/SamG-Coder/ProcThreeTree)** | `.glb`, PBR textures | Open source (WebGL 2 / Three.js) | Procedural multi-species trees and plants with procedural PBR textures, depth-aware impostors, and direct `.glb` export (can be inspected/verified with `cub3d`). |
| Web GLB optimization & compression | **[glTF-Transform](https://github.com/donmccurdy/glTF-Transform)** | `.glb`, `.gltf` | MIT | Draco/Meshopt geometry compression, KTX2/WebP texture compression, dedupe, and pruning before web deploy. |
| Free PBR textures & HDRI lighting | **[Poly Haven](https://polyhaven.com/)** / **[AmbientCG](https://ambientcg.com/)** | HDRIs, PBR maps, models | CC0 | Instant lighting and material quality upgrade. Always prefer a real HDRI + PBR maps over flat untextured shaders. |
| Free low-poly / stylized game kits | **[Kenney](https://kenney.nl/assets?q=3d)** / **[Quaternius](https://quaternius.com/)** | `.glb`, `.fbx`, `.obj` | CC0 | Fast, cohesive starter packs for prototypes and games. |
| Organic sculpting, characters & baking | **[Blender](https://www.blender.org/)** + **[EL4CTEO/rust-blender-mcp](https://github.com/EL4CTEO/rust-blender-mcp)** | `.blend` -> `.glb`/`.3mf` | GPL-3.0 (`Blender`), Apache-2.0 (`rust-blender-mcp`) | Reach for Blender for organic sculpting, rigged characters, cloth/hair, complex keyframe animation, or high-to-low-poly normal baking; drive it via `rust-blender-mcp` (typed tools, transactional rollback, diagnostic renders) instead of raw `bpy` scripts, then verify exports with `cub3d`. Skip Blender for parametric parts that Cub3D + Sculta can build deterministically. |

### Future Standalone CLI Candidates (On Radar)
- **Rigging / animation:** `wrong-nebula/bonedry` (MIT)
- **Headless PBR rendering:** `wrong-nebula/jolteon` (MIT)
- **Procedural terrain / foliage:** `wrong-nebula/rootcause`
- **Fluid surface reconstruction:** `InteractiveComputerGraphics/splashsurf` (MIT)

---

## B. High-Quality Web / Runtime 3D References & Libraries

Use, install, or study these codebases when building live 3D web experiences (Three.js, WebGL 2, WebGPU) instead of writing brittle shaders from scratch.

| Need | Recommended Pick | Target Runtime | Notes |
| --- | --- | --- | --- |
| Volumetric clouds (WebGL 2) | **[lovisdotio/cloud-lab](https://github.com/lovisdotio/cloud-lab)** | WebGL 2 | Seeded procedural formations, animated airflow, and real-time volumetric lighting/scattering. Great reference or drop-in inspiration for sky/cloud systems. |
| Photorealistic atmosphere & clouds (Three.js) | **[takram-design-engineering/three-geospatial](https://github.com/takram-design-engineering/three-geospatial)** (`@takram/three-clouds`) | Three.js | Physically based atmospheric scattering and volumetric clouds for Three.js scenes. |
| 3D typography (WebGPU / TSL) | **[makio64/ultra-text](https://github.com/makio64/ultra-text)** | Three.js (`WebGPURenderer` + TSL) | Browser-native HTML/CSS layout rendered as crisp single-draw-call 3D SDF text in Three.js WebGPU. |
| 3D typography (WebGL 2) | **[troika-three-text](https://github.com/protectwise/troika/tree/main/packages/troika-three-text)** | Three.js (WebGL 2) | Battle-tested SDF text rendering when targeting standard WebGL 2 instead of WebGPU. |
| Post-processing (bloom, SSAO, tone mapping) | **[pmndrs/postprocessing](https://github.com/pmndrs/postprocessing)** | Three.js | High-performance merged-pass post-processing pipeline. |
| React Three Fiber helpers | **[pmndrs/drei](https://github.com/pmndrs/drei)** | React Three Fiber | Vetted camera rigs, environments, shadows, staging, and shaders for R3F apps. |
| Real-time 3D physics | **[Rapier](https://github.com/dimforge/rapier)** (`@dimforge/rapier3d-compat`) | Rust / WASM / JS | Fast, deterministic rigid-body physics for browser and native 3D games. |

---

## Curation Bar
Keep this list short (1 to 2 picks per job). Before adding a new entry, verify:
1. It is actively maintained or demonstrably high-craft (not a broken tutorial repo).
2. Its license is clear and compatible with real projects.
3. It solves a real problem better than an agent hand-coding it from scratch.
