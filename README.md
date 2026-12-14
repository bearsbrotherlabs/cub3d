# Cub3D Studio

**v0.3 Clean Restart in Progress**

Cub3D Studio is becoming a local workspace for inspecting 3D assets, testing interactive scenes, and sharing visual evidence with people and coding agents.

For the previous CAD and Sculta workflow, use the [legacy/v0.2-cad branch](https://github.com/bearsbrotherlabs/cub3d/tree/legacy/v0.2-cad) or the [v0.2.2 release](https://github.com/bearsbrotherlabs/cub3d/releases/tag/v0.2.2).

## What works on main

Build with the pinned Rust toolchain. The binary embeds the Studio placeholder and needs no Node installation. A workspace manifest is optional.

```sh
cargo build --locked
cargo run --locked -- doctor
cargo run --locked -- inspect fixtures/asymmetric-object.glb --json
cargo run --locked -- sheet fixtures/asymmetric-object.glb --out out/sheet.png
```

`init` creates a minimal `cub3d.toml`. Both `init` and `sheet` require a new output file. See [contracts](contracts/README.md) for analysis limits and [AGENTS.md](AGENTS.md) for development checks.

At Pre-A0, `view` serves a loopback placeholder. The viewport, stage bridge, browser capture and recording are pending. `capture` returns a structured error with `--json`.

Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). See [dependency notices](THIRD_PARTY_NOTICES.txt).
