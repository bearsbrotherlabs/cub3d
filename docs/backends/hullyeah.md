# Hullyeah backend (verified 2026-12-13)

## Pinned revision

- Repository `https://github.com/wrong-nebula/hullyeah`
- Commit `da43dee73d5c20b9f2c15b2b71158d02223973be`
- Version `hullyeah 0.4.0`
- License `MIT OR Apache-2.0`
- Local Windows executable SHA-256 `509239e74fc429224b53288588b358dd7c7c71ba0c02318b3ba05d29f557a5c0`

Cub3D invokes Hullyeah as a separate process. Install the CLI with

```powershell
cargo install --git https://github.com/wrong-nebula/hullyeah --rev da43dee73d5c20b9f2c15b2b71158d02223973be --locked hullyeah-cli
```

Discovery checks `CUB3D_HULLYEAH_BIN`, then `PATH`, then
`%USERPROFILE%\.cargo\bin\hullyeah.exe` on Windows. Only projects with
`[condition]` require it. Run `cub3d doctor --update-lock` to record both
backend pins. Older locks inherit the Hullyeah revision above. The executable
hash varies by build and platform. The version alone cannot prove the revision.

## Game project workflow

Use a GLB output and the game profile. Hullyeah 0.4.0 has no 3MF exporter.
The [game bracket](../../fixtures/game-bracket/cub3d.toml) uses

```toml
[condition]
backend = "hullyeah"
inline = "fix_normals() | uv_pack(angle=45, margin=0.01)"
```

The backend defaults to `hullyeah`. Supply inline code, a manifest-relative
`script = "src/condition.hull"`, or both. Hullyeah processes the script
before inline code. Use `hullyeah spec` to inspect operations. For example,
`repair_non_manifold()` prunes fins and splits pinch vertices,
`fix_normals()` corrects winding, and `uv_pack()` builds a UV atlas in [0, 1].

From the Cub3D repository root, with Cub3D on PATH, run

```powershell
cub3d doctor --manifest fixtures/game-bracket/cub3d.toml
cub3d build --manifest fixtures/game-bracket/cub3d.toml
cub3d verify --manifest fixtures/game-bracket/cub3d.toml --json
```

## Verified subprocess calls

The following example uses temporary paths relative to the staging directory.

```powershell
sculta eval --strict --unit mm --no-fs --json --out stage1.glb <input.pipe>
hullyeah eval --strict --json --in stage1.glb --out part.glb --render preview.png -e "fix_normals() | uv_pack(angle=45, margin=0.01)"
```

Sculta converts millimeters to glTF meters. Cub3D checks the exported Y-up
bounds in meters. The bracket spans 40 x 24 x 22 mm in the recipe and
0.040 x 0.022 x 0.024 m in the GLB. Passthrough exports come from Sculta.

Hullyeah returns 0 for success, 1 for script, I/O or export errors, 2 for
usage errors and 3 for strict contract failures. Cub3D requires exit 0 and
JSON stdout containing `"ok":true` and `"errors":[]`. Failures can include
messages such as `"errors":["line 1: unknown operation 'bad'"]`.

Both commands must succeed before Cub3D replaces any outputs. The temporary
intermediate stays private. The build manifest is published last and records
both commands, binary hashes, versions, revisions and the condition input
hash. Changing script contents, inline code, executable bytes or a commit
invalidates the cache. Independent verification reads the final GLB and
checks artifact hashes, geometry budgets, bounds and requested attributes.
