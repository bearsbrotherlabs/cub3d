# Cub3D

**Quick Launch (Windows): double-click [`Launch-Cub3D.bat`](Launch-Cub3D.bat)**

Keep the launcher window open while you explore. It uses the installed Cub3D first, then a local release or debug build, then Cargo. You need a current Cub3D executable or a working Rust setup. Sculta is needed to build parts. You can inspect existing meshes and drop files without it.

**v0.1 Experimental**

Cub3D turns a declarative Sculta recipe into a 3MF mechanical part and checks the exported mesh against dimensions and tolerances in `cub3d.toml`. The Rust CLI runs a pinned Sculta executable as a subprocess. That keeps geometry generation upstream, avoids maintaining a fork, and lets Cub3D verify the exported file independently.

## Quickstart for Windows and Linux

Start in the repository root with Git, rustup and Cargo's bin directory on your PATH. On Windows use PowerShell with the MSVC C++ build tools or the [tested LLVM-MinGW setup](docs/backends/sculta.md). On Linux install a C compiler and linker, for example via `build-essential` on Ubuntu.

Run these commands in PowerShell or Bash. The repository selects Rust 1.100.1 through `rust-toolchain.toml`.

```sh
rustup toolchain install 1.100.1
cargo install --locked --path .
cargo install --git https://github.com/wrong-nebula/sculta --rev e6abfe4393e367d77213e9663e30d0542ac92b38 --locked sculta-cli
cub3d doctor
cub3d init --dir my-part
cd my-part
cub3d build
cub3d verify --json
cub3d view
```

Leave the viewer running. Edit `src/part.pipe` and the targets in `cub3d.toml`, then click **Rebuild**. See [fixtures](fixtures/) for a bracket with a through-hole and a hollow tube.

## Commands

| Command | What it does |
| --- | --- |
| `cub3d init` | Creates a recipe, manifest and `cub3d.lock`. Use `--force` only to overwrite starter files. |
| `cub3d doctor` | Checks the Sculta version, reports its binary hash and checks project pins when present. Set `CUB3D_SCULTA_BIN` to select an executable. A version string alone cannot prove the Git revision. |
| `cub3d build` | Runs Sculta with `--strict --unit mm --no-fs` and writes `out/part.3mf`, `out/preview.png` and `out/build-manifest.json`. |
| `cub3d verify` | Checks the existing 3MF, saves `out/verification.json` and exits nonzero on failure. Add `--json` for machine-readable stdout. |
| `cub3d view` | Opens the exported 3MF in an offline WebGL 2 viewer and watches for new outputs. |

The `mesh_basic` profile checks millimeter units, triangle validity, edge closure and winding, component count, positive signed volume per shell, XYZ spans and optional volume and triangle limits. It does not certify self-intersections or CAD B-reps. The preview renders the source scene. Only the single-part 3MF mesh is verified.

## Live viewer

`cub3d view [--manifest <path>] [--port <port>] [--no-open] [--no-autobuild]` serves only on `127.0.0.1`. It prints the URL and opens your browser unless you pass `--no-open`. The default port is 7331 with automatic fallback if occupied. Use `--port 0` for a free port or specify a fixed port to require it. Stop the server with Ctrl+C.

The viewer opens `./cub3d.toml` when present. Otherwise it prefers `fixtures/bracket-hole/cub3d.toml`, then the first project alphabetically. The **Part Picker** lists projects in immediate subdirectories and under `fixtures/*/`. Use `--manifest` to choose the starting project. Opening or selecting a project builds and verifies its configured mesh if missing. Use `--no-autobuild` to skip this step.

- **Rebuild** runs Sculta and verification while preserving the camera. Click the status badge to inspect failures.
- Drop a single-mesh `.3mf` file up to 32 MB onto the viewport to inspect it locally. Cub3D parses a temporary copy and leaves project outputs untouched. Click **Back to project** to resume live updates.

Every 750 ms the page checks `/api/version` for changes to the configured mesh, verification report and build record. It fetches `/api/state` on startup and after changes, keeping the current camera. A missing report or one older than the mesh or build record shows **PENDING**. Click **Rebuild** to refresh it.

- Drag to orbit, right-drag or Shift-drag to pan, and scroll to zoom. Double-click or choose **Fit** to recenter. Front looks along +Y with +Z up.
- Click the project pill for verification measurements, failures and build provenance. Toggle **Wire**, **BBox** and **Grid** for reference geometry.
- **Cut** clips along X, Y or Z from the lower to the upper bound. Amber backfaces reveal the interior. **Snap** saves the canvas as a PNG without controls.

### Camera URLs and agent captures

Append a query to the printed URL, for example `/?view=front&hud=none` or `/?view=iso&section=0.5&axis=x&grid=1`.

| Parameter | Values |
| --- | --- |
| `view` | `iso` (default), `front`, `right`, `top`, `back`, `left`, `bottom` |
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

## GitHub Actions

[CI](.github/workflows/ci.yml) runs `cargo fmt --check` and `cargo test --bins` on Ubuntu and Windows for every push, pull request, weekly run and manual dispatch. Pushes and pull requests require no Sculta installation.

Every Monday at 06:17 UTC (`17 6 * * 1`), the full suite runs off the hour to reduce scheduling delays. Manual runs can override `sculta_commit` with a full SHA to test an upgrade without changing the project pin. Both paths install Sculta, run `cargo test` and upload the test log on failure.

- Keep the repository public for [free standard hosted runners](https://docs.github.com/en/actions/concepts/billing-and-usage). Private repositories draw on monthly allowances.
- GitHub [disables scheduled workflows](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule) after 60 days of public repository inactivity. Re-enable CI in Actions if needed.
- Unused caches [expire after seven days by default](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#usage-limits-and-eviction-policy), so weekly builds may start cold.
- CI makes no AI calls. Recurring AI spend is $0. Use GitHub failure notifications for follow-up.

## Licensing

Copyright 2026 Bears Brother Labs. Cub3D is available under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE). [Sculta](https://github.com/wrong-nebula/sculta) is a separately installed external program licensed under GPL-3.0-or-later. Cub3D neither links nor bundles Sculta.
