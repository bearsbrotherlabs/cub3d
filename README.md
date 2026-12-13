# Cub3D

[![CI](https://github.com/bearsbrotherlabs/cub3d/actions/workflows/ci.yml/badge.svg)](https://github.com/bearsbrotherlabs/cub3d/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/bearsbrotherlabs/cub3d?display_name=tag)](https://github.com/bearsbrotherlabs/cub3d/releases)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE-MIT)

**Reproducible 3D asset build, independent mesh verification, and offline WebGL 2 viewer for AI agents and engineers.**

Cub3D builds mechanical parts and game assets from [Sculta](https://github.com/wrong-nebula/sculta) recipes (with optional [Hullyeah](https://github.com/wrong-nebula/hullyeah) mesh conditioning), independently verifies exported `.3mf` and `.glb` meshes against exact design targets in `cub3d.toml`, renders headless orthographic contact sheets, and opens a zero-dependency WebGL 2 inspector.

![Cub3D Studio Viewer with 3D pin notes and live verification status](docs/assets/viewer-studio.png)

- **Build deterministically:** Content-addressed caching, pinned backend commits (`cub3d.lock`), atomic publish/rollback, and recorded provenance in `out/build-manifest.json`.
- **Verify independently:** Pure-Rust `.3mf` and `.glb` parsers check dimensions, tolerances, closure, winding, genus, signed shell volume, vertex budgets, normals, and UV bounds without trusting the build backend.
- **Inspect & annotate offline:** Headless 2x2 orthographic PNG contact sheets (`cub3d sheet`) plus a self-contained WebGL 2 viewer (`cub3d view`) with Studio/Dark lighting, clickable defect highlighting, and 3D pin notes you can copy straight into an AI coding agent.

## Prebuilt binaries

Download the x86-64 Windows ZIP or Linux tarball and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/bearsbrotherlabs/cub3d/releases). Compare the archive's SHA-256 with its entry using PowerShell's `Get-FileHash` or Linux's `sha256sum`, then extract it. Add the extracted directory to PATH to run `cub3d` anywhere.

**Windows quick launch** requires a project. In a freshly extracted folder, run `.\cub3d.exe init --dir my-part` in PowerShell or copy an existing project into a subfolder. Double-click [Launch-Cub3D.bat](Launch-Cub3D.bat) and keep the console open. The launcher tries the adjacent executable, the Cargo-installed copy, local release and debug builds, then Cargo.

Each archive includes the Cub3D licenses and [Rust dependency notices](THIRD_PARTY_NOTICES.txt). Install Sculta separately to build recipes. Only projects with a `[condition]` stage need Hullyeah.

## Build your first part

For a source install, start in the repository root with Git, rustup and Cargo's bin directory on PATH. On Windows use PowerShell with the MSVC C++ build tools or the [tested LLVM-MinGW setup](docs/backends/sculta.md). On Linux install a compiler and linker such as Ubuntu's `build-essential`.

```sh
rustup toolchain install 1.100.1
cargo install --locked --path .
```

With either Cub3D installation, install the pinned Sculta CLI using Cargo, then create a project in a writable directory.

```sh
cargo install --git https://github.com/wrong-nebula/sculta --rev e6abfe4393e367d77213e9663e30d0542ac92b38 --locked sculta-cli
cub3d init --dir my-part
cd my-part
cub3d doctor
cub3d build
cub3d verify --json
cub3d inspect out/part.3mf
cub3d sheet out/part.3mf --out out/sheet.png
cub3d view
```

Leave the viewer running. Edit `src/part.pipe` and the targets in `cub3d.toml`, then click **Rebuild**. See [fixtures](fixtures/) for a bracket with a through-hole and a hollow tube.

## Commands

| Command | What it does |
| --- | --- |
| `cub3d init` | Creates a recipe, manifest and `cub3d.lock`. Use `--force` only to overwrite starter files. |
| `cub3d doctor` | Checks backend versions, binary hashes and project pins. Select executables with `CUB3D_SCULTA_BIN` or `CUB3D_HULLYEAH_BIN`. Use `--update-lock` to record supported pins. |
| `cub3d build` | Stages the mesh and preview, then records commands and hashes in `out/build-manifest.json`. Use `--force` to rerun all stages. |
| `cub3d verify --json` | Checks the existing mesh and artifact hashes, writes `out/verification.json` and exits nonzero on failure. Omit `--json` for a readable summary. |
| `cub3d inspect model.glb --json` | Reports mesh statistics and GLB attributes. Omit `--json` for text. Accepts 3MF or GLB without a manifest. |
| `cub3d sheet model.glb --out sheet.png` | Renders four orthographic views of a 3MF or GLB. Add `--wireframe` for visible edges or `--size 2048` for a larger square PNG (256 to 4096 px, default 1024). |
| `cub3d view` | Opens a live offline WebGL 2 viewer for 3MF and GLB. |

The content-addressed build cache reuses outputs when the recorded inputs, backend identities and output hashes still match. Editing the recipe or conditioning script invalidates the cache. After a failed build, previous outputs may remain. Fix the error before verifying.

<details>
<summary>Example headless contact sheet (<code>cub3d sheet out/part.3mf --wireframe</code>)</summary>

<p align="center">
  <img src="docs/assets/contact-sheet.png" alt="Cub3D headless 2x2 orthographic contact sheet" width="640">
</p>

</details>

## Choose a verification profile

The starter uses `profile = "mesh_basic"` and `out/part.3mf`. Set `bbox_mm` to the required XYZ spans and tolerances. Cub3D checks millimeter units, triangles, closure, winding, components and positive signed volume per shell. Add `volume_mm3`, `expected_genus` or `centroid_mm` to catch missing holes or shifted features. These checks do not certify self-intersections or CAD B-reps.

For GLB, set `profile = "game"` under `[project]` and `mesh = "out/part.glb"` under `[outputs]`. Replace the starter's mechanical checks with game targets. GLB uses Y-up meters, so the starter's 40 x 25 x 15 mm box has the following exported spans.

```toml
[verify]
bbox_m = { target = [0.040, 0.015, 0.025], tolerance = [0.0001, 0.0001, 0.0001] }
max_triangles = 500
require_normals = true
```

Sculta can export GLB directly. To fix normals and pack UVs before verification, install pinned [Hullyeah](docs/backends/hullyeah.md) and add this optional stage.

```toml
[condition]
backend = "hullyeah"
inline = "fix_normals() | uv_pack(angle=45, margin=0.01)"
```

Add `require_uvs = true` and `uv_bounds_0_1 = true` under `[verify]` to check the final UVs. See the [game bracket](fixtures/game-bracket/cub3d.toml) for a complete example. Only the configured mesh is verified. Passthrough exports come directly from Sculta.

## Live viewer

`cub3d view [--manifest <path>] [--port <port>] [--no-open] [--no-autobuild]` serves only on `127.0.0.1`. It prints the URL and opens your browser unless you pass `--no-open`. The default port is 7331 with automatic fallback if occupied. Use `--port 0` for a free port or specify a fixed port to require it. Stop the server with Ctrl+C.

The viewer opens `./cub3d.toml` when present. Otherwise it prefers `fixtures/bracket-hole/cub3d.toml`, then the first project alphabetically. The **Part Picker** lists projects in immediate subdirectories and under `fixtures/*/`. Use `--manifest` to choose the starting project. Opening or selecting a project builds and verifies its configured mesh if missing. Use `--no-autobuild` to skip this step.

- **Rebuild** runs Sculta and verification while preserving the camera. Click the status badge to inspect failures.
- Use **Open** or drop a `.3mf` or `.glb` file up to 32 MB onto the viewport. The viewer displays GLB geometry Z-up and leaves project outputs untouched. Click **Back to project** to resume live updates.

Every 750 ms the page checks `/api/version` for changes to the configured mesh, verification report and build record. It fetches `/api/state` on startup and after changes, keeping the current camera. A missing report or one older than the mesh or build record shows **PENDING**. Click **Rebuild** to refresh it.

- Drag to orbit, right-drag or Shift-drag to pan, and scroll to zoom. Double-click or choose **Fit** to recenter. Front looks along +Y with +Z up.
- Click the project pill for verification measurements, failures and build provenance. Clicking a failure card highlights the offending edges, triangles or bounding box directly on the mesh and glides the camera to focus it (click again or press `Esc` to clear).
- Toggle **Wire**, **BBox** and **Grid** for reference geometry. **Cut** clips along X, Y or Z from the lower to the upper bound (amber backfaces reveal the interior). **Snap** saves the canvas as a PNG without controls.
- Open **Scene** to switch between **Dark** and **Studio** light themes, pick **Softbox**, **Warm** or **Technical** lighting, and toggle the procedural ground contact shadow. Click **Turntable** for continuous rotation (dragging stops it).
- Toggle **Notes** and click a surface to drop a numbered pin. Edits save as you type in browser `localStorage`, scoped to the manifest, mesh path and unit. Uploads use the filename and file hash. Older folder-only pins stay in storage but are excluded because their mesh cannot be verified.
- **Copy for Agent** and **Download JSON** include displayed Z-up coordinates, face normals, bounds and absolute project paths. Check paths before sharing. Blank pins and pins with incompatible units or bounds are excluded.

### Viewer HTTP API

Use the loopback URL printed by `cub3d view`. If a POST includes an `Origin` header, it must match the server origin.

| Method | Path | Request and JSON response |
| --- | --- | --- |
| GET | `/api/state` | Returns projects, active project ID, `manifest`, `mesh_path`, geometry in `mesh`, verification, build metadata, errors and `version_token`. |
| GET | `/api/version` | Returns `{version_token}`. Fetch state when this opaque token changes. |
| POST | `/api/select` | Send `{"id":"bracket-hole"}` using an ID from `projects[]`. Returns the newly selected state. |
| POST | `/api/rebuild` or `/api/build` | Empty body. Forces a build and verification. Check `{ok, error, state}` and `state.verification.status`. |
| POST | `/api/upload` | Send raw `.3mf` or `.glb` bytes with `Content-Length` (1 byte to 32 MiB). Multipart and chunked uploads are unsupported. Returns `{ok, mesh}` without changing the active project. |

`Geometry.defects` appears as `mesh.defects`. Open, non-manifold and inconsistent-winding edges are zero-based index pairs into the returned Z-up `vertices[]`. GLB seam welding uses a representative vertex index for coincident positions. Each `degenerate_triangles` entry indexes `triangles[]`, whose three indices reference those same vertices. Each defect kind is capped at 2,000 samples. Use verification statistics for totals.

### Camera URLs and agent captures

Append a query to the printed URL, for example `/?view=front&hud=none` or `/?view=iso&theme=studio&light=warm&grid=1`.

`?theme=studio&light=warm` overrides saved preferences for this load only. Clicking theme or lighting controls saves the selection to `localStorage`. Each missing or invalid value falls back to its saved setting, then to the default. Values are case-sensitive.

| Parameter | Values |
| --- | --- |
| `view` | `iso` (default), `front`, `right`, `top`, `back`, `left`, `bottom` |
| `theme` | `dark` (default) or `studio` |
| `light` | `softbox` (default), `warm`, `technical` |
| `wireframe`, `bbox`, `grid` | `0` (default) or `1` |
| `section`, `axis` | Ratio from 0 to 1 enables clipping along `x`, `y` or `z` (default) |
| `hud` | `full` (default), `minimal` (pill only), `none` |

After building, wait for `html[data-cub3d-ready="true"]` in the browser. This marks the first rendered state, which can also be an empty project. Check `/api/state` for `mesh_error` if the mesh is missing. Camera and section calls render synchronously.

```js
const viewer = window.cub3dViewer;
viewer.setOptions({ hud: "none", wireframe: false, bbox: false, grid: false });
const images = ["iso", "front", "top"].map(name => {
  viewer.setView(name);
  return viewer.capturePng(); // PNG data URL
});
viewer.setSection("z", 0.5);
const slice = viewer.capturePng();
viewer.clearSection();
const { ready, versionToken, view, section, stats, verification } = viewer.getState();
```

## Recommended 3D stack

For curated offline asset tools (optimization, CC0 textures/HDRIs, and when to use Blender) plus high-quality WebGL/WebGPU/Three.js references and libraries (volumetric clouds, 3D text, post-processing, physics), see [docs/stack.md](docs/stack.md).

## GitHub Actions

[CI](.github/workflows/ci.yml) runs `cargo fmt --check` and `cargo test --bins` on Ubuntu and Windows for every push, pull request, weekly run and manual dispatch. Pushes and pull requests require no Sculta installation.

Every Monday at 06:17 UTC (`17 6 * * 1`), the full suite runs off the hour to reduce scheduling delays. Weekly and manual runs install and cache both Sculta and Hullyeah, run `cargo test` and upload the test log on failure. Manual runs accept full 40-character SHAs for `sculta_commit` and `hullyeah_commit` to test compatibility without editing project pins.

The [release workflow](.github/workflows/release.yml) builds both archives on a manual run or a `v*` tag push. A branch dispatch produces workflow artifacts only. A run on a `v*` tag publishes both archives and `SHA256SUMS.txt` with generated release notes.

- Keep the repository public for [free standard hosted runners](https://docs.github.com/en/actions/concepts/billing-and-usage). Private repositories draw on monthly allowances.
- GitHub [disables scheduled workflows](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule) after 60 days of public repository inactivity. Re-enable CI in Actions if needed.
- Unused caches [expire after seven days by default](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#usage-limits-and-eviction-policy), so weekly builds may start cold.
- CI makes no AI calls. Recurring AI spend is $0. Use GitHub failure notifications for follow-up.

## Licensing

Copyright 2026 Bears Brother Labs. Cub3D is available under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE). [Sculta](https://github.com/wrong-nebula/sculta) is a separately installed external program licensed under GPL-3.0-or-later. [Hullyeah](https://github.com/wrong-nebula/hullyeah) is MIT OR Apache-2.0. Cub3D invokes both as separate processes and neither links nor bundles them.
