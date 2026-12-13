---
name: cub3d
description: Build, view and verify single mechanical parts from Sculta recipes in Cub3D projects.
---

1. Run `cub3d doctor`. Resolve any Sculta version or lock mismatch before building.
2. For a new project, run `cub3d init` in its directory. Preserve existing project files.
3. Edit `src/part.pipe` in millimeters. Use `sculta spec` for syntax. Prefix temporary helpers and cutters with `_` (e.g. `_cut = ...`) so only one part is exported. Set XYZ spans, volume and tolerances in `cub3d.toml` from the design requirements. For holes, slots or symmetric walls, set `expected_genus` (through-hole count) and `centroid_mm`.
4. Run `cub3d build`. Stop on build errors because earlier outputs may remain.
5. Run `cub3d verify --json`. Read `status`, `stats` and `failures` in stdout or `out/verification.json`, including on nonzero exit.
6. Compare Sculta's `out/preview.png` with the exported mesh in `cub3d view`. The offline viewer reloads on rebuild. Click the pill for failures. Use Cut to inspect walls.
7. Fix, rebuild and re-verify until status is `pass` and geometry matches the design.

For captures, run `cub3d view --no-open --port 0`. Append `/?view=iso&hud=none` to the printed URL. Views include iso, front, right, top, back, left and bottom. Add `&axis=z&section=0.5` for a midplane cut. Wait for `html[data-cub3d-ready="true"]`, then use `window.cub3dViewer.setView(name)` and `window.cub3dViewer.capturePng()`.

`mesh_basic` checks units, bounding box, edge closure and winding, components and per-shell signed volume. It does not perform full self-intersection testing or CAD B-rep verification.
