# Cub3D

**v0.1 Experimental**

Cub3D turns a declarative Sculta recipe into a 3MF mechanical part and checks the exported mesh against dimensions and tolerances in `cub3d.toml`. The Rust CLI runs a pinned Sculta executable as a subprocess. That keeps geometry generation upstream, avoids maintaining a fork, and lets Cub3D verify the exported file independently.

## Quickstart for Windows and Linux

Start in the repository root with Git, rustup and Cargo's bin directory on your PATH. On Windows use PowerShell with the MSVC C++ build tools or the [tested LLVM-MinGW setup](docs/backends/sculta.md). On Linux install a C compiler and linker, for example via `build-essential` on Ubuntu.

Run these commands in PowerShell or Bash. The repository selects Rust 1.100.1 through `rust-toolchain.toml`.

```sh
rustup toolchain install 1.100.1
cargo install --locked --path .
cargo install --git https://github.com/wrong-nebula/sculta --rev e6abfe4393e367d77213e9663e30d0542ac92b38 --locked sculta-cli
cub3d doctor
cub3d init --dir my-part
cd my-part
cub3d build
cub3d verify --json
```

Open `out/preview.png` to inspect the starter block. Edit `src/part.pipe` and the targets in `cub3d.toml`, then repeat the build and verification commands. See [fixtures](fixtures/) for a bracket with a through-hole and a hollow tube.

## Commands

| Command | What it does |
| --- | --- |
| `cub3d init` | Creates a recipe, manifest and `cub3d.lock`. Use `--force` only to overwrite starter files. |
| `cub3d doctor` | Checks the Sculta version, reports its binary hash and checks project pins when present. Set `CUB3D_SCULTA_BIN` to select an executable. A version string alone cannot prove the Git revision. |
| `cub3d build` | Runs Sculta with `--strict --unit mm --no-fs` and writes `out/part.3mf`, `out/preview.png` and `out/build-manifest.json`. |
| `cub3d verify` | Checks the existing 3MF, saves `out/verification.json` and exits nonzero on failure. Add `--json` for machine-readable stdout. |

The `mesh_basic` profile checks millimeter units, triangle validity, edge closure and winding, component count, positive signed volume per shell, XYZ spans and optional volume and triangle limits. It does not certify self-intersections or CAD B-reps. The preview renders the source scene. Only the single-part 3MF mesh is verified.

## GitHub Actions

[CI](.github/workflows/ci.yml) runs `cargo fmt --check` and `cargo test --bins` on Ubuntu and Windows for every push, pull request, weekly run and manual dispatch. Pushes and pull requests require no Sculta installation.

Every Monday at 06:17 UTC (`17 6 * * 1`), the full suite runs off the hour to reduce scheduling delays. Manual runs can override `sculta_commit` with a full SHA to test an upgrade without changing the project pin. Both paths install Sculta, run `cargo test` and upload the test log on failure.

- Keep the repository public for [free standard hosted runners](https://docs.github.com/en/actions/concepts/billing-and-usage). Private repositories draw on monthly allowances.
- GitHub [disables scheduled workflows](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule) after 60 days of public repository inactivity. Re-enable CI in Actions if needed.
- Unused caches [expire after seven days by default](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#usage-limits-and-eviction-policy), so weekly builds may start cold.
- CI makes no AI calls. Recurring AI spend is $0. Use GitHub failure notifications for follow-up.

## Licensing

Copyright 2026 Bears Brother Labs. Cub3D is available under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE). [Sculta](https://github.com/wrong-nebula/sculta) is a separately installed external program licensed under GPL-3.0-or-later. Cub3D neither links nor bundles Sculta.
