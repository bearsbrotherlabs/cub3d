# Cub3D: Reproducible 3D Asset Build & Verification Harness (Plan v2)

**Repository:** `github.com/bearsbrotherlabs/cub3d` | **Date:** December 12, 2026 | **Supersedes:** `Cub3D — Modular Headless 3D Monorepo Plan.md`

---

## 1. Executive Summary & Positioning

**Cub3D** is "Cargo for AI-generated 3D assets": a lightweight, headless Rust build system, independent verification harness, and visual-feedback loop for AI agents.

Instead of forking or repackaging upstream 3D engines (such as Wrong Nebula's Sculta, Hullyeah, BoneDry, and Jolteon) into a monolithic repo, Cub3D treats 3D engines as **pinned, pluggable external CLI backends**. Cub3D owns what agents actually fail at in 3D:

1. **Declarative asset manifests (`cub3d.toml`)** specifying source recipes, target outputs, tolerances, and validation profiles.
2. **Reproducible builds (`cub3d.lock`)** with pinned backend versions/checksums, deterministic caching, and explicit DAG invalidation.
3. **Independent verification** checking real dimensions, tolerances, topology, and profile-specific constraints without letting an engine grade its own homework.
4. **Actionable agent feedback**: structured JSON diagnostics pointing to failing constraints/source lines, plus standardized multi-angle visual contact sheets so vision-capable agents can self-correct.
5. **Backend independence**: start with Sculta (and later Hullyeah/BoneDry/Jolteon), with clean adapters for OpenCascade/CadQuery and Blender when a job genuinely needs NURBS CAD or Cycles rendering.

---

## 2. Ownership Boundary: What Cub3D Owns vs. Leaves Upstream

Wrong Nebula already ships four pure-Rust engines and even a goal planner (`sculta/examples/goal-planner`). Forking those engines into a monorepo creates permanent rebase/maintenance drag without differentiating Cub3D.

| Layer | Owner | Rationale |
| :--- | :--- | :--- |
| **Geometry, conditioning, rigging, rendering kernels** | Upstream external binaries | Fast-moving upstream repos; invoked as isolated CLI subprocesses. Zero fork drift and clean GPL-3.0 isolation. |
| **Manifest, lockfile, DAG cache, artifact graph** | **Cub3D** | Guarantees reproducible builds across sessions and prevents destructive stage ordering. |
| **Independent geometry & spec verifier** | **Cub3D** | Answers "does this asset actually meet the user's spec?" using independent checks. |
| **Visual inspection sheet generator** | **Cub3D** | Gives vision-capable agents consistent ortho + wireframe + bounding-box callout sheets to catch visual bugs. |
| **Agent interface (1 CLI + 1 `SKILL.md`)** | **Cub3D** | Zero MCP server sprawl. Progressive disclosure happens via CLI subcommands and a single skill file. |

---

## 3. Core Architecture

### 3.1 Multi-Representation Artifact Graph (Not "GLB Everywhere")

glTF 2.0 (`.glb`) is a **delivery format**, not a lossless CAD or rigging interchange format:
* glTF 2.0 mandates **meters and Y-up**. Attaching custom `mm` metadata risks silent 1000x double-conversion bugs.
* Converting B-rep/CAD to `.glb` destroys parametric history, analytic cylinders/holes, and exact tolerances.
* Mesh conditioning (remeshing/decimation) can destroy vertex correspondence, UVs, skin weights, and part IDs if run naively in a linear pipe.

Cub3D preserves the **source recipe as the single source of truth** and tracks derived representations in a versioned build manifest (`.cub3d/manifest.json`) with stable part IDs, coordinate transforms, and dependency hashes:

```text
cub3d.toml + source recipe (e.g., bracket.pipe)
       │
       ├── [CAD / B-rep]       -> out/bracket.step        (exact analytic geometry, mm)
       ├── [Printable Mesh]    -> out/bracket.3mf / .stl  (watertight, mm)
       ├── [Visual Mesh]       -> out/bracket.glb         (strict glTF 2.0: meters, Y-up)
       ├── [Collision Hulls]   -> out/bracket_col.glb     (UCX_* / convex decomposition)
       ├── [Rig / Animation]   -> out/bracket_anim.glb    (bound after topology freezes)
       └── [Inspection Sheet]  -> out/bracket_sheet.png   (4-view ortho + wireframe + bbox)
```

### 3.2 Profile-Driven Validation (Not Blanket Watertightness)

Forcing `watertight` and `0 non-manifold edges` on every asset breaks valid game/VFX geometry (foliage, cloth, hair cards, open architectural shells). Cub3D validates against explicit target profiles:

| Profile | Required Checks |
| :--- | :--- |
| `print` | Watertight manifold, 0 non-manifold edges, outward-consistent normals, min wall thickness, bounding box within build volume, dimensional assertions (`mm`). |
| `cad` | Exact B-rep/STEP export validity, dimensional/bore tolerances (`mm`), datum alignment, part ID preservation. |
| `game` | Triangle/vertex budget, valid glTF 2.0 meters/Y-up, UV bounds/overlap checks, collision hull count & volume ratio, optional open-edge allowance. |
| `render` | Material/texture reference integrity, valid normals/tangents, camera framing coverage, non-empty alpha/luminance sanity check. |

### 3.3 Actionable Agent Feedback Loop

When verification fails, `cub3d verify --json` returns structured, machine-actionable diagnostics instead of a generic exit code:

```json
{
  "status": "failed",
  "profile": "print",
  "artifact": "out/bracket.3mf",
  "failures": [
    {
      "part": "mounting_bracket",
      "check": "hole_diameter",
      "expected_mm": 6.0,
      "actual_mm": 5.72,
      "tolerance_mm": 0.05,
      "source_hint": "bracket.pipe:14",
      "suggestion": "Check bore radius before bevel or verify unit conversion."
    }
  ],
  "inspection_sheet": "out/bracket_sheet.png"
}
```

Paired with `cub3d sheet`, vision-capable agents get a standardized 2x2 contact sheet (front, right, top, isometric + axis triad + overall `X x Y x Z` bounding-box callouts) on every build or failure.

---

## 4. Declarative Manifest (`cub3d.toml`) & CLI Surface

### Example `cub3d.toml`

```toml
[project]
name = "mounting-bracket"
profile = "print"
units = "mm"

[source]
backend = "sculta"
entry = "src/bracket.pipe"

[outputs]
step = "out/bracket.step"
mesh_print = "out/bracket.3mf"
mesh_visual = "out/bracket.glb"   # auto-verified as glTF 2.0 meters + Y-up
sheet = "out/bracket_sheet.png"

[verify.geometry]
watertight = true
max_triangles = 50000
bbox_mm = { x = [40.0, 0.2], y = [25.0, 0.2], z = [15.0, 0.2] }

[[verify.features]]
name = "center_bore"
kind = "cylindrical_hole"
diameter_mm = 6.0
tolerance_mm = 0.05
```

### Primary CLI Commands

```bash
cub3d init                    # Scaffold cub3d.toml, src/, and .gitignore
cub3d doctor                  # Verify installed backend binaries, versions, and checksums
cub3d build [cub3d.toml]      # Resolve DAG, run cached/dirty stages, emit artifacts + manifest
cub3d verify [cub3d.toml]     # Run independent profile & spec checks (--json for agents)
cub3d inspect <file> --json   # Dump bbox, manifold stats, units, tri count, glTF/STEP metadata
cub3d sheet <file> --out img  # Render standardized 4-view ortho + dimension inspection sheet
```

---

## 5. Proposed Repository Layout

One lean Rust workspace with one primary CLI binary and one agent skill:

```text
cub3d/
├── Cargo.toml                  # Rust workspace manifest
├── README.md                   # Quickstart, backend setup, and workflow guide
├── LICENSE                     # MIT OR Apache-2.0 (Cub3D itself stays permissive)
├── crates/
│   ├── cub3d-core/             # Manifest parser, cub3d.lock, DAG cache, artifact graph
│   ├── cub3d-backends/         # Backend trait + subprocess adapters (Sculta v1; others v2+)
│   ├── cub3d-verify/           # Independent mesh/topology/dimension/glTF 2.0 verifier
│   ├── cub3d-inspect/          # Metadata inspector + 4-view ortho contact-sheet renderer
│   └── cub3d-cli/              # Single `cub3d` binary (`init`, `doctor`, `build`, `verify`, ...)
├── skills/
│   └── cub3d/SKILL.md          # Single concise agent skill (~400 tokens) teaching CLI + feedback loop
├── fixtures/                   # 20 representative regression parts/assets + expected specs
├── bench/                      # Independent Python (trimesh + scipy) benchmark & cross-check suite
└── tests/
    └── e2e/                    # End-to-end build, cache invalidation, and verification tests
```

---

## 6. Licensing & Subprocess Isolation

Verified upstream licenses for the Wrong Nebula ecosystem:

| Engine | Upstream License | Integration Boundary |
| :--- | :--- | :--- |
| [Sculta](https://github.com/wrong-nebula/sculta) | `GPL-3.0-or-later` | External CLI subprocess exchanging files on disk (no static/dynamic Rust crate linkage). |
| [Hullyeah](https://github.com/wrong-nebula/hullyeah) | `MIT` or `Apache-2.0` | External CLI subprocess (or optional crate dependency in v2+). |
| [BoneDry](https://github.com/wrong-nebula/bonedry) | `MIT` or `Apache-2.0` | External CLI subprocess. |
| [Jolteon](https://github.com/wrong-nebula/jolteon) | `MIT` | External CLI subprocess. |

**Policy:** Cub3D itself is licensed `MIT OR Apache-2.0`. By invoking Sculta strictly as a separate executable over standard CLI/file boundaries (and letting users install it via `cub3d doctor` rather than linking GPL code into Cub3D), Cub3D avoids GPL copyleft contagion. If Cub3D ever ships convenience bundles containing a Sculta binary, those release artifacts must include GPL-3.0 license text and corresponding source/offer per GPLv3 Sections 5 and 6.

---

## 7. Benchmarking & Explicit Non-Goals

### Honest Benchmarking (`bench/`)
* **Compare against the right baselines:** Benchmark Cub3D against **upstream Sculta (+ its built-in goal planner)** AND **headless Blender**, not just Blender alone.
* **Measure what matters:** End-to-end spec pass rate (`Pass@1`, `Pass@3`), average agent retries to pass verification, dimensional accuracy error, total wall-clock time, and peak memory. Do not rely on binary size or cold-start milliseconds as proxy metrics.
* **Independent grading:** Keep `bench/` in Python (`trimesh` + `scipy` / OpenCascade checks) so Cub3D's own verifier is also cross-checked independently.

### Explicit Cuts from v1 (Non-Goals)
* **No engine forks or custom geometry/CAD kernel.**
* **No 4 separate MCP servers.** CLI + 1 `SKILL.md` is the primary interface. (A single thin MCP gateway can be added later only if non-shell clients require it.)
* **No "WASM everywhere" requirement.** Zero-import WASM cannot access Vulkan/Metal; keep native CLI binaries primary.
* **No Python `sandbox/` shim in v1.**
* **No rigging, animation, or studio PBR rendering in v1.** Nail one workflow end-to-end first.

---

## 8. Phased Implementation Roadmap

### Phase 1 (v1 MVP): Verified Mechanical Parts from Declarative Source
* Initialize `bearsbrotherlabs/cub3d` Rust workspace (`cub3d-core`, `cub3d-backends`, `cub3d-verify`, `cub3d-inspect`, `cub3d-cli`).
* Implement `cub3d.toml` manifest parsing, `cub3d.lock` version/checksum pinning, and content-addressed build caching.
* Ship the **Sculta** external subprocess backend (`cub3d doctor` + `cub3d build`) producing STEP, 3MF/STL, and glTF 2.0 (meters/Y-up) outputs.
* Build the independent Rust verifier (`print` and `cad` profiles: watertightness, non-manifold checks, unit/scale validation, bounding box, and basic feature/dimensional checks) with structured `--json` failure output.
* Build `cub3d sheet` (lightweight 4-view ortho + wireframe + bbox callout PNG) for vision-agent self-correction.
* Ship 20 representative mechanical-part regression fixtures and 1 concise `skills/cub3d/SKILL.md`.

### Phase 2: Multi-Stage DAG & Game-Asset Pipeline
* Add external backend adapters for **Hullyeah** (conditioning/UVs/collision hulls), **BoneDry** (rigging/animation), and **Jolteon** (headless PBR renders).
* Implement explicit DAG invalidation rules so mesh conditioning runs *before* rigging/skinning and never silently breaks vertex correspondence or part IDs.
* Add `game` and `render` verification profiles (tri budgets, UV bounds/overlaps, collision hull ratios, glTF skin/animation integrity).

### Phase 3: Multi-Backend Support & Independent Benchmarks
* Add backend adapters for **CadQuery / OpenCascade** (when strict analytic B-rep/STEP features are required) and **headless Blender** (fallback for sculpting, complex shaders, or VFX).
* Run and publish the `bench/` multi-model benchmark suite comparing Cub3D (with structured feedback + inspection sheets) against stock Sculta and headless Blender.

### Phase 4: Optional Distribution Polish
* Evaluate adding **one** thin MCP adapter wrapping the `cub3d` CLI for non-shell agent runtimes.
* Publish prebuilt static release binaries (Windows/Linux/macOS) and optional pure-CPU WASM builds for `cub3d-verify` / `cub3d-inspect` only.
