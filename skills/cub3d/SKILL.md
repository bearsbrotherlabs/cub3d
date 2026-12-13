---
name: cub3d
description: Build and verify Sculta recipes as mechanical 3MF parts or GLB game assets, then inspect the exported geometry.
---

1. Run `cub3d init --dir my-part` for a new project and enter it. Preserve existing projects. Run `cub3d doctor` there and resolve backend or pin mismatches.
2. Edit `src/part.pipe` in millimeters. Check `sculta spec` for syntax. Prefix cutters and helpers with `_` so only one part is exported. Derive targets and tolerances in `cub3d.toml` from the design.
   - For 3MF keep `profile = "mesh_basic"`. Set `bbox_mm`, `volume_mm3`, and, when relevant, `expected_genus` for through-holes and `centroid_mm` for symmetry.
   - For games set `profile = "game"` in `[project]` and `mesh = "out/part.glb"` in `[outputs]`. Replace mechanical checks with `bbox_m`, `max_triangles` and required attributes. With `units = "mm"`, Sculta recipes use Z-up spans `[X, Y, Z]` in millimeters. The exported Y-up GLB uses `bbox_m` spans `[X, Z, Y]` in meters. For example, `box(40, 25, 15)` gives `[0.040, 0.015, 0.025]`.
   - Optional GLB conditioning requires separately installed Hullyeah. Add `[condition]` with `backend = "hullyeah"` and `inline = "fix_normals() | uv_pack(angle=45, margin=0.01)"`. Check `require_normals`, `require_uvs` and `uv_bounds_0_1` under `[verify]`.
     For a script, replace `inline` with `script = "src/condition.hull"` and put this line in the file: `fix_normals() | uv_pack(angle=45, margin=0.01)`.
3. Run `cub3d build`. Use `--force` to bypass the content-addressed cache. On failure stop and fix the cause. Older outputs may remain.
4. Run `cub3d verify --json`. Read `status`, `stats` and `failures` even on nonzero exit. The report is saved to `out/verification.json`.
5. Review the actual export with `cub3d inspect out/part.3mf --json` and `cub3d sheet out/part.3mf --out out/sheet.png --wireframe`. Substitute the configured GLB path for games. Use `cub3d view` and **Cut** to inspect walls and holes. Rebuild and verify after edits until status is `pass` and the geometry matches the design.
6. For curated external 3D asset tools, CC0 texture/HDRI sources, and high-quality WebGL/WebGPU/Three.js references (clouds, 3D text, physics, post-processing), check `docs/stack.md` before searching from scratch.
