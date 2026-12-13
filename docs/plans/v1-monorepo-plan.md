# **Cub3D — Modular Headless 3D Monorepo Plan**

**Repository:** `github.com/bearsbrotherlabs/cub3d` (by `bearsbrotherlabs`) \| **Date:** December 12, 2026

# **1\. Executive Summary & Vision**

**Cub3D** is a unified Rust monorepo that brings together a modular, headless 3D asset pipeline designed specifically for AI agents. Rather than wrapping a monolithic \~953 MB headless Blender (bpy) stack—or scattering related tools across disconnected Git branches—Cub3D organizes specialized, lightweight Rust engines into one Cargo workspace on main.

Each stage compiles into its own tiny, independent binary (and optional WebAssembly module) and exposes its own minimal MCP server and skill definition. AI agents only load the context, tokens, and binaries required for the specific stage they need, while developers get atomic cross-engine testing, shared file-format utilities, and a single repository to clone and maintain.

# **2\. Why a Monorepo (Not Separate Branches or a Blender Fork)**

## **Why Not Fork and Strip Blender?**

* **Tightly coupled C++ internals:** Blender's `BMesh`, `Depsgraph`, `DNA`/`RNA`, and embedded CPython runtime are deeply intertwined. Even headless `bpy` builds carry hundreds of megabytes of dependencies and high cold-start latency (\~1.3 s vs. \~15 ms for pure Rust).  
* **State-model mismatch for AI agents:** Blender's `bpy` API mirrors human GUI clicks (hidden global mode state, active object context, fragile integer vertex/edge indices). Agents perform more reliably with declarative syntax, semantic selectors (`top_rim`, `vertical`), and strict manifold validation.  
* **Deployment limits:** A C++/CPython fork cannot compile cleanly to sub-megabyte WebAssembly for Cloudflare Workers, browsers, or air-gapped agent VMs.

## **Why a Monorepo on `main` Instead of Separate Git Branches?**

* **Simultaneous pipeline execution:** Chaining modeling \-\> conditioning \-\> rigging \-\> rendering requires multiple engines to be built and run in the same working tree. Storing separate tools on separate Git branches breaks multi-stage runs unless you manage complex Git worktrees.  
* **Zero context-window penalty:** AI agent token usage is determined by which MCP server, CLI `--help`, or `SKILL.md` is loaded—not by how many directories exist in a repository. A monorepo still ships tiny, isolated binaries and scoped MCP tool schemas.  
* **Unified integration testing:** One `main` branch allows end-to-end CI tests that verify `.glb` handoffs across every stage in a single commit.

# **3\. Core Engine Suite (Upstream Inspiration & Roles)**

Cub3D mirrors and unifies the modular headless Rust pipeline pioneered by the Wrong Nebula ecosystem ([wrong.systems](https://wrong.systems)):

| Stage | Upstream Reference | Responsibility | Key I/O Formats |
| :---- | :---- | :---- | :---- |
| **1\. Geometry & CAD** | [Sculta](https://github.com/wrong-nebula/sculta) | Declarative pipe modeling (`box | bevel | shell | cut`), semantic selectors, strict watertight manifold booleans, SVG blueprints, and fast zero-GPU preview PNGs | **In:** `Sculta-Pipe`, `.glb`, `.obj`, `.stl`**Out:** `.glb`, `.step` (AP214), `.3mf`, `.stl`, `.obj`, `.svg`, `.png` |
| **2\. Mesh Conditioning** | [Hullyeah](https://github.com/wrong-nebula/hullyeah) | Mesh cleanup, repair, decimation, and convex collision hull generation (`UCX_*` hulls for game engines and robotics simulators) | **In:** `.glb`, `.obj`, `.stl`**Out:** conditioned `.glb`, collision hull meshes |
| **3\. Rigging & Animation** | [BoneDry](https://github.com/wrong-nebula/bonedry) | Procedural armature graphs, automated skinning/weight assignment, kinematics (IK/XPBD), and keyframe animation tracks | **In:** static `.glb` \+ rig/animation spec**Out:** skinned & animated `.glb` (`skins`, `animations`) |
| **4\. Lighting & Rendering** | [Jolteon](https://github.com/wrong-nebula/jolteon) | Dedicated headless physically based rendering (OpenPBR-compliant lighting and materials, Vulkan/Metal GPU with CPU fallback) | **In:** static or animated `.glb` \+ scene/light spec**Out:** high-fidelity `.png` renders and turntables |

*Optional future stage:* World/scene assembly (analogous to RootCause in the Wrong Nebula ecosystem) as an opt-in workspace crate.

# **4\. Proposed Monorepo Layout**

t  
cub3d/  
├── Cargo.toml                  \# Rust workspace manifest  
├── README.md                   \# Top-level overview & quickstart  
├── LICENSE                     \# License strategy (verify upstream GPL-3.0 compatibility)  
├── crates/  
│   ├── cub3d-core/             \# Shared math, units (mm/m), glTF (.glb) interchange & validation  
│   ├── cub3d-model/            \# Geometry & CAD engine (Sculta-based or compatible kernel)  
│   ├── cub3d-hull/             \# Mesh conditioning & collision hulls (Hullyeah-based)  
│   ├── cub3d-rig/              \# Procedural rigging, skinning & animation (BoneDry-based)  
│   ├── cub3d-render/           \# Headless OpenPBR lighting & rendering (Jolteon-based)  
│   └── cub3d-cli/              \# Optional thin umbrella CLI (`cub3d plan`, `cub3d run`)  
├── mcp/  
│   ├── model-mcp/              \# Focused MCP server (\~900 tokens) for geometry only  
│   ├── hull-mcp/               \# Focused MCP server for mesh conditioning & hulls  
│   ├── rig-mcp/                \# Focused MCP server for rigging & animation  
│   └── render-mcp/             \# Focused MCP server for headless rendering  
├── skills/  
│   ├── cub3d-router/SKILL.md   \# Lightweight router skill (\~300 tokens) that selects stages  
│   ├── cub3d-model/SKILL.md    \# Loaded only when generating geometry/CAD  
│   ├── cub3d-hull/SKILL.md     \# Loaded only when repairing meshes or building hulls  
│   ├── cub3d-rig/SKILL.md      \# Loaded only when rigging or animating  
│   └── cub3d-render/SKILL.md   \# Loaded only when producing lit PBR renders  
├── wasm/                       \# Optional zero-import WASM builds for edge/browser runtimes  
├── sandbox/                    \# Zero-dep Python shim for air-gapped VMs (e.g., Code Interpreter)  
└── tests/  
└── pipeline\_e2e/           \# End-to-end .glb handoff & manifold verification tests

````

## 5. How AI Agents Keep Context & Token Usage Low

To prevent an agent from loading documentation or schemas for all four engines at once, Cub3D uses a **two-tier progressive disclosure pattern**:

1. **Tiny Router Layer (`cub3d-router/SKILL.md`):** The agent always sees a compact (~300-token) routing guide that works backward from the user's requested output:
   * *Static CAD part, 3D-printable STL/3MF, SVG blueprint, or quick preview?* -> Load **Model** only.
   * *Game-ready prop with physics bounds?* -> Chain **Model -> Hull**.
   * *Animated character or articulated mechanical assembly?* -> Chain **Model -> Rig** (with optional **Hull**).
   * *Final lit product/scene render?* -> Chain **Model** (+ **Rig** if animated) **-> Render**.
2. **Scoped MCP Servers & Binaries:** Instead of one bloated 60-tool MCP server, each stage exposes a 3–5 tool MCP endpoint (or single-purpose CLI binary). Agents connect only to the stage(s) needed for the active task.
3. **Standardized `.glb` Interchange Contract:** Every stage reads and writes strict, validated glTF 2.0 (`.glb`) with explicit unit metadata (`mm` or `m`) and deterministic geometric lint checks (`watertight`, `0 non-manifold edges`) before passing files downstream.

## 6. Example End-to-End Pipeline

```bash
# 1. Generate watertight geometry + quick 4-view preview
cub3d-model eval --strict --unit mm --out bracket.glb --render preview.png bracket.pipe

# 2. Generate convex collision hulls for game/physics engines
cub3d-hull build --mode ucx --in bracket.glb --out bracket_col.glb

# 3. Attach procedural skeleton & animation clip (for articulated parts)
cub3d-rig apply --in bracket_col.glb --spec hinge_rig.toml --out bracket_anim.glb

# 4. Render final OpenPBR studio image
cub3d-render shot --in bracket_anim.glb --studio softbox --out final.png
````

# **7\. Known Gaps, Licensing & Practical Caveats**

* **Licensing (Critical):** [Sculta](https://github.com/wrong-nebula/sculta) is licensed under **GPL-3.0-or-later**. If Cub3D vendors or forks GPL-3.0 code directly into the monorepo, derivative works distributed publicly must comply with GPL-3.0. Verify the license of each upstream repo (Hullyeah, BoneDry, Jolteon) before deciding whether to vendor code directly, track them as Git submodules, or invoke their binaries over CLI/MCP boundaries.  
* **Independent Benchmarking:** Early performance numbers reported for Sculta (such as 3.49x fewer completion tokens and 95.5% Pass@3 vs. 79.1% for headless Blender) are author-reported on a small benchmark suite, as noted by [explainx.ai](https://explainx.ai/blog/forma-rust-headless-blender-replacement-mcp-3d-agents-github-december-2026). Keep independent Python verification (`trimesh` \+ `scipy`) in a separate `bench/` directory so Cub3D never grades its own geometry with its own kernel.  
* **Explicit Non-Goals:** Cub3D does not attempt to replace Blender for interactive viewport editing, digital clay sculpting, complex shader node graphs, or VFX/compositing. When a task requires those, fall back to a standard Blender MCP wrapper.

# **8\. Phased Implementation Roadmap**

1. **Phase 1 — Workspace Skeleton & Submodule/CLI Orchestrator:** Initialize `bearsbrotherlabs/cub3d`, wire up the four upstream engines (either as pinned Git submodules or workspace crates depending on license choice), and ship `cub3d-router/SKILL.md` \+ `cub3d-core` `.glb` validation.  
2. **Phase 2 — Unified Interchange & E2E Tests:** Standardize unit handling (`mm` vs. `m`), strict manifold checks, and automated `tests/pipeline_e2e/` integration tests verifying `Model -> Hull -> Rig -> Render` handoffs.  
3. **Phase 3 — Scoped MCP Servers & Zero-Install Distribution:** Publish slim per-stage MCP servers, static Linux/macOS/Windows release binaries, optional WASM bundles, and an offline `sandbox/` kit for air-gapped agent VMs.  
4. **Phase 4 — Goal Planner & Benchmarks:** Add a declarative `cub3d plan` command that resolves backward from target file outputs and run an independent multi-model benchmark suite comparing Cub3D pipelines against stock headless Blender.

