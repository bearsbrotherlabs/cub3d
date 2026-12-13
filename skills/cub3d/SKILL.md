---
name: cub3d
description: Build and verify single mechanical parts from Sculta recipes in Cub3D projects. Use when editing part geometry, setting dimensional tolerances, or diagnosing mesh failures.
---

1. Run `cub3d doctor`. Resolve any Sculta version or lock mismatch before building.
2. For a new project, run `cub3d init` in its directory. Preserve existing project files.
3. Edit `src/part.pipe` to produce one self-contained part in millimeters. Use `sculta spec` for syntax. Set XYZ spans, volume and tolerances in `cub3d.toml` from the design requirements.
4. Run `cub3d build`. Stop on build errors because earlier outputs may remain.
5. Run `cub3d verify --json`. Read `status`, `stats` and `failures` in stdout or `out/verification.json`, including on nonzero exit.
6. Inspect `out/preview.png` for orientation, holes and unintended geometry. It shows Sculta's source scene.
7. Fix failures, rebuild and re-verify until status is `pass` and the preview matches the design. Keep tolerances tied to the requirements.

`mesh_basic` checks units, bounding box, edge closure and winding, components and per-shell signed volume. It does not perform full self-intersection testing or CAD B-rep verification.
