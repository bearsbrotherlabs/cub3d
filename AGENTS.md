# Cub3D Studio contributor map

Checkpoint A. The locked Studio plan governs checkpoints and the 15 project rules. Keep historical notes separate from this guide. CAD work lives on `legacy/v0.2-cad`.

| Owner | Responsibility | Check from repository root |
| --- | --- | --- |
| CLI and workspace · `src/main.rs`, `src/lib.rs`, `src/config.rs` | Dispatch, stdout, browser discovery, schema and containment | `cargo test --locked workspace_and_doctor` |
| Geometry · `src/assets/` | Bounded GLB parsing, per-primitive topology and CPU sheets | `cargo test --locked assets::` |
| Diagnostics · `src/diagnostics/`, `contracts/` | Typed reports, text, versioned examples and errors | `cargo test --locked inspect_fixture_matrix` |
| HTTP · `src/server/` | Embedded files, workspace resources, in-memory inspection, loopback policy and shutdown | `cargo test --locked server::` and `cargo test --locked --test studio_http` |
| Capture · `src/capture/` | Isolated CDP session, frame validation and safe publication | `cargo test --locked capture` |
| Contracts · `contracts/`, `studio/src/protocol/` | Stage and capture v1 schemas, examples, strict RPC and event checks | `cargo test --locked --test contracts` and frontend gate |
| Reviews · `src/reviews/` | Reserved for B, keep writes disabled | `cargo test --locked embedded_only_and_shutdown` |
| Studio · `studio/src/`, `studio/index.html` | Strict TS source and generated `src/studio_dist/` | Run the frontend gate below |
| QA · `fixtures/`, `tests/` | Original GLBs and portable CLI coverage | `cargo test --locked` |
| Examples · `examples/hologram-stage/` | Standalone Three.js WebGPU and WebGL2 stage, add an uninstall test with each example | `cargo test --locked uninstall_independence` |
| Skills · `skills/` | Reserve until C, require tested version, example and proof command | `git ls-files skills/` (placeholder only) |

## Portable gate

Use Rust 1.100.1 and Node 24.14.1. On this Windows GNU LLVM setup, set `$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"` and put `$env:USERPROFILE\.cargo\bin` on PATH.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cd studio
npm ci
npm run typecheck
npm run build
cd ..
git diff --exit-code -- src/studio_dist/
```

Keep locks, toolchain pins and generated assets together. Cargo alone must build. Keep hardware/browser tests and manual checks separate. Use only plan-approved permissive dependencies, record provenance and preserve notices.

## Tier 2 browser gate

Run `cargo test --locked --test capture_smoke -- --ignored` with Chrome or Edge, optionally setting `CUB3D_BROWSER_BIN` to a local executable. The smoke harness serves an isolated copy of the stage and checks both targets in one browser, PNG alpha, CLI parity, broken stages and profile removal. Use `--nocapture` to see backend and pixel counts.

Run `cargo test --locked --lib interactive_studio -- --ignored` to exercise Studio controls, reference framing, A/B, target switches, failed reloads and on-demand inspection with the same browser setup.

For trusted fixtures only, Windows debug builds support `CUB3D_TEST_SINGLE_PROCESS=1` with `headless_shell.exe` when the environment blocks Chromium child IPC. This runs renderer and browser in the same process. Keep this setting off for external projects. WebGPU on Windows requires an available adapter and DirectX shader compiler.

Version every contract and test failure paths. Keep CLI output intentional and logs on stderr. Never execute project commands, install tools on open, overwrite sources or upload evidence. Bound resource use and contain manifest paths. Require explicit recording permission, isolated browser profiles and authorized loopback writes before adding those features. Keep examples independent of Cub3D, AI providers and Blender.
