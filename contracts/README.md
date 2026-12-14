# Studio contracts

## Optional workspace

`cub3d init` creates `cub3d.toml` with integer `schema_version = 1`. Commands discover the file in the current directory or accept `--manifest <file>`. The [valid example](workspace.v1.toml) shows optional sections. Target, reference and output paths stay inside the workspace. Stage origins are limited to HTTP on `localhost` or `127.0.0.1` with an explicit nonzero port. A0 takes capture settings and the target from the CLI.

The [legacy example](workspace.legacy.toml) produces `legacy_manifest` and directs users to `v0.2.2` or `legacy/v0.2-cad`. Missing or incompatible versions produce `unsupported_schema`.

## Static GLB diagnostics

`cub3d inspect fixtures/triangle.glb --json` produces [cub3d.diagnostics.v1](diagnostics.v1.schema.json). Reject unknown schema versions before reading the report.

- `coordinates` and `bounds` use right-handed, Y-up meters. Bounds cover base positions after active scene node transforms. Files without a scene use local mesh coordinates.
- `stats` sums expanded instances. `meshes` groups them by source mesh index. `primitives` lists each occurrence in traversal order. Exact position welding affects connectivity alone and resets for every primitive instance. Counts retain attribute splits.
- Geometry covers dense embedded triangle primitives. Skins, animations and morphs make geometry partial. Materials are counted only. Animation playback, skin deformation and morph weights are unevaluated. Unsupported layouts and invalid binary references fail explicitly.
- Inputs are capped at 64 MiB per GLB, one million expanded vertices and triangles each, and 65,536 primitive instances. CPU sheets use the same base geometry, support 256–4096 px and cap raster work at 256 million candidate pixels.

## Stage bridge

The [cub3d.stage.v1 schema](stage.v1.schema.json) covers requests, results and passive events. Compare the [valid reset](stage.v1.valid.json) with an [incompatible version](stage.v1.invalid.json). Studio binds each iframe to its window and exact origin. A fresh session starts with `describe`. The stage binds to the referring parent origin, window and session. IDs increase from 1. Echo the protocol, session, request ID and operation in each result. Ignore unrelated messages. Send fatal failures as an `error` event with the current request ID. Unknown versions cannot complete the handshake and produce a structured bridge failure.

| Operation | Request data | Result data |
| --- | --- | --- |
| describe | null | Renderer, backend, supported operations and native coordinates |
| listObjects | null | Array of names |
| setCamera | Azimuth and elevation in degrees, positive zoom multiplier | null |
| reset | Object with unsigned 32-bit seed | null |
| setTime | Seconds from reset | null |
| applyPatch | Object with boolean visible | null |
| waitFrameReady | Object with requestId equal to the envelope ID | Object with ready equal to that ID after render and a frame boundary |

Both adapters use right-handed Y-up world coordinates in meters. Zero azimuth looks from positive Z toward the center. Positive azimuth moves toward positive X. The adapters frame their own bounds. Passive `state`, `signals` and `metrics` carry read-only scalar maps. `marker` and `error` carry strings. The visibility change is transient. No patch files or review writes are supported.

## Frame capture

Run `cub3d capture fixtures/asymmetric-object.glb --out out/asset --json` or serve [Tidal Field](../examples/hologram-stage/README.md) and run `cub3d capture --stage http://127.0.0.1:5173 --out out/stage --json`. Use only trusted local stages. Set `CUB3D_BROWSER_BIN` to override discovery.

Each command writes `frame.png` and [cub3d.capture.v1](capture.v1.schema.json) in `capture.json`. Compare the [illustrative manifest](capture.v1.valid.json) with an [invalid path and hash](capture.v1.invalid.json). Output paths are relative to the manifest. SHA-256 covers the exact encoded file bytes. New directories publish by rename. An existing directory accepts new files only, with the manifest published last. Use a fresh subdirectory for each capture.

The A0 frame uses time zero and 1× zoom. Assets use −30° azimuth and −9° elevation. Stages use 24° azimuth and 15° elevation. Defaults are `--width 1280 --height 720 --bg transparent --seed 42 --warmup 4`. Each dimension accepts 16–4096 pixels. Warmup accepts 0–120 additional frame acknowledgements. Transparent captures require RGBA with clear and visible pixels. Dark and light captures require a nonuniform opaque result.

## CLI results

With `--json`, a failure exits nonzero and writes one `cub3d.error.v1` object to stdout. For example, `cub3d inspect fixtures/malformed.glb --json` returns `ok: false` and an `error` object with string `code` and `message`. Match codes rather than diagnostic prose.

Successful JSON for `init`, `doctor` and `sheet` uses `cub3d.init.v1` (manifest path), `cub3d.doctor.v1` (build compiler, OS, architecture, capabilities and browser discovery) and `cub3d.sheet.v1` (output path and size). Server startup goes to stderr. Run `cargo test --locked --test cli` for valid and failure cases.
