# Cub3D Studio contributor map

Pre-A0 on main. This file owns the current repository map. The locked Studio plan governs checkpoints and the 15 project rules. Keep historical notes separate from this guide. CAD work lives on `legacy/v0.2-cad`.

| Owner | Responsibility | Check from repository root |
| --- | --- | --- |
| CLI and workspace · `src/main.rs`, `src/config.rs` | Dispatch, stdout, schema, containment and safe publication | `cargo test --locked workspace_and_doctor` |
| Geometry · `src/assets/` | Bounded GLB parsing, per-primitive topology and CPU sheets | `cargo test --locked assets::` |
| Diagnostics · `src/diagnostics/`, `contracts/` | Typed reports, text, versioned examples and errors | `cargo test --locked inspect_fixture_matrix` |
| HTTP · `src/server/` | Loopback, exact embedded paths, headers and shutdown | `cargo test --locked server::` |
| Capture · `src/capture/` | Typed failure until A0/C | `cargo test --locked capture_stub_and_stage_rejection` |
| Reviews · `src/reviews/` | Reserved for B, keep writes disabled | `cargo test --locked embedded_only_and_shutdown` |
| Studio · `studio/src/`, `studio/index.html` | Strict TS source and generated `src/studio_dist/` | Run the frontend gate below |
| QA · `fixtures/`, `tests/` | Original GLBs and portable CLI coverage | `cargo test --locked` |
| Examples · `examples/` | Standalone projects, add an uninstall test with each | `git ls-files examples/` (README only) |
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

Version every contract and test failure paths. Keep CLI output intentional and logs on stderr. Never execute project commands, install tools on open, overwrite sources or upload evidence. Bound resource use and contain manifest paths. Require explicit recording permission, isolated browser profiles and authorized loopback writes before adding those features. Keep examples independent of Cub3D, AI providers and Blender.
