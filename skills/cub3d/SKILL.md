---
name: cub3d
description: Build and verify Sculta recipes as mechanical 3MF parts or GLB game assets, then inspect the exported geometry.
---

1. For a new project run `cub3d init --dir my-part` and enter it. Preserve existing projects. Run `cub3d doctor` and resolve backend or pin mismatches.
2. Edit `src/part.pipe` in millimeters. Sculta uses Z-up and centers `box(sx, sy, sz)` at the origin. For a through-hole try `part = box(40, 24, 4) | cut(cyl(4, 8, segs=64), at=(6, 0, 0))`. Prefix helpers with `_` to export one part. Check `sculta spec` for syntax.
3. Choose the profile and compatible fields below. Run `cub3d build` (`--force` bypasses cache). Stop on failure because old outputs can remain.
4. Run `cub3d inspect out/part.3mf --json` or substitute the configured GLB path. Check units, spans and attributes, then author `[verify]` targets and absolute tolerances from the design.
5. Run `cub3d verify --json`. Read `status`, `stats` and `failures` even on nonzero exit. The report is saved to `out/verification.json`.
6. Review `cub3d sheet out/part.3mf --out out/sheet.png --wireframe` and use **Cut** in `cub3d view`. Rebuild and verify edits until checks pass and geometry matches the design.

## Profiles in cub3d.toml

Both profiles accept `max_triangles`. Set `profile` in `[project]` and `mesh` in `[outputs]`.

- `mesh_basic` (3MF) adds `bbox_mm`, `volume_mm3`, `expected_components`, `expected_genus` (through-holes) and `centroid_mm` (symmetry).
- `game` adds `bbox_m`, `max_vertices`, `allow_open_edges`, `require_normals`, `require_uvs` and `uv_bounds_0_1`. Replace the starter checks. For `mesh = "out/part.glb"` with `units = "mm"`, Sculta XYZ spans become XZY in Y-up meters. Example for a UV-mapped `box(40, 25, 15)` with `profile = "game"` follows.

```toml
[verify]
bbox_m = { target = [0.040, 0.015, 0.025], tolerance = [0.0001, 0.0001, 0.0001] }
max_triangles = 500
max_vertices = 500
allow_open_edges = false
require_normals = true
require_uvs = true
uv_bounds_0_1 = true
```

Optional GLB conditioning requires Hullyeah. In `[condition]` set `backend = "hullyeah"` and use `script = "src/condition.hull"`, `inline = "fix_normals() | uv_pack(angle=45, margin=0.01)"`, or both. The script runs before inline commands.

Check `docs/stack.md` for asset tools, CC0 textures and HDRIs, and WebGL/WebGPU/Three.js references.
