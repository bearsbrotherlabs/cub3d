# Pre-A0 contracts

## Optional workspace

`cub3d init` creates `cub3d.toml` with integer `schema_version = 1`. Commands discover the file in the current directory or accept `--manifest <file>`. The [valid example](workspace.v1.toml) shows optional sections. Target, reference and output paths stay inside the workspace. Stage origins are limited to HTTP on `localhost` or `127.0.0.1` with an explicit nonzero port. Pre-A0 validates declarations without launching a stage or applying capture settings.

The [legacy example](workspace.legacy.toml) produces `legacy_manifest` and directs users to `v0.2.2` or `legacy/v0.2-cad`. Missing or incompatible versions produce `unsupported_schema`.

## Static GLB diagnostics

`cub3d inspect fixtures/triangle.glb --json` produces [cub3d.diagnostics.v1](diagnostics.v1.schema.json). Reject unknown schema versions before reading the report.

- `coordinates` and `bounds` use right-handed, Y-up meters. Bounds cover base positions after active scene node transforms. Files without a scene use local mesh coordinates.
- `stats` sums expanded instances. `meshes` groups them by source mesh index. `primitives` lists each occurrence in traversal order. Exact position welding affects connectivity alone and resets for every primitive instance. Counts retain attribute splits.
- Geometry covers dense embedded triangle primitives. Skins, animations and morphs make geometry partial. Materials are counted only. Animation playback, skin deformation and morph weights are unevaluated. Unsupported layouts and invalid binary references fail explicitly.
- Inputs are capped at 64 MiB per GLB, one million expanded vertices and triangles each, and 65,536 primitive instances. CPU sheets use the same base geometry, support 256–4096 px and cap raster work at 256 million candidate pixels.

## CLI results

With `--json`, a failure exits nonzero and writes one `cub3d.error.v1` object to stdout. For example, `cub3d inspect fixtures/malformed.glb --json` returns `ok: false` and an `error` object with string `code` and `message`. Match codes rather than diagnostic prose.

Successful JSON for `init`, `doctor` and `sheet` uses `cub3d.init.v1` (manifest path), `cub3d.doctor.v1` (build compiler, OS, architecture, capabilities and browser discovery) and `cub3d.sheet.v1` (output path and size). Server startup goes to stderr. Run `cargo test --locked --test cli` for valid and failure cases.
