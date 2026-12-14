# Portable GLB fixtures

All geometry, joint data, morph deltas and the 2×2 PNG are original Cub3D test data (MIT OR Apache-2.0). The seven valid GLBs embed all their resources. `malformed.glb` deliberately declares a longer container than the bytes supplied.

`cargo test --locked --test fixtures` rebuilds each fixture in memory and checks exact bytes. The generator lives in [tests/fixtures.rs](../tests/fixtures.rs) and uses the project's existing Rust dependencies.

To deliberately regenerate the eight files in PowerShell, run this from the repository root.

```powershell
$env:CUB3D_REGENERATE_FIXTURES = "1"
try { cargo test --locked --test fixtures } finally { Remove-Item Env:CUB3D_REGENERATE_FIXTURES }
cargo test --locked --test cli
```
