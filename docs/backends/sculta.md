# Sculta Backend Reference (Verified 2026-12-13)

## Pinned Upstream Revision
* **Repository:** `https://github.com/wrong-nebula/sculta`
* **Pinned Commit SHA:** `e6abfe4393e367d77213e9663e30d0542ac92b38`
* **Reported Version:** `sculta 0.4.6` (note: upstream `v0.4.6` tag still shipped `forma-cli` / Linux-only binaries; always pin by full commit SHA and build `sculta-cli`).
* **License:** `GPL-3.0-or-later` (invoked strictly as an external CLI subprocess; never linked as a Rust crate).

## Windows Installation (Verified)
* **Toolchain tested:** `stable-x86_64-pc-windows-gnullvm` (`rustc 1.100.1`, paired with `MartinStorsjo.LLVM-MinGW.MSVCRT`). On GitHub Actions `windows-latest`, MSVC is preinstalled.
* **Install command:**
  ```powershell
  cargo install --git https://github.com/wrong-nebula/sculta --rev e6abfe4393e367d77213e9663e30d0542ac92b38 --locked sculta-cli
  ```
* **Measured cold release compile time:** `2m 32s` (thin LTO + 1 codegen unit).
* **Installed binary:** `%USERPROFILE%\.cargo\bin\sculta.exe`
* **Verified local SHA-256:** `0EB608408E372017CF1E34605C81C3E76EA6E2149202D34F2191F0DCE9EE0B5E`

## Verified CLI Invocation
```powershell
sculta eval --strict --unit mm --no-fs --json --out <staging>/part.3mf --render <staging>/preview.png --view quad --size 1200 <input.pipe>
```

### Exit Codes
* `0`: Success
* `1`: Script, I/O, or export error
* `2`: Invalid CLI usage or flag
* `3`: Strict manifold/invariant check failed

### Important Behavioral Notes
1. **Default unit is `m` (meters):** Always pass `--unit mm` explicitly.
2. **Multi-part exports:** Without `--scene`, Sculta exports only the last-modified part. Check `parts` count in `--json` stdout and reject ambiguous multi-part recipes in Cub3D v1.
3. **Partial file writes on error:** Always stage `--out` and `--render` into a fresh temporary directory and atomically move into `out/` only on exit code `0`.
4. **Filesystem imports:** Pass `--no-fs` in v1 so recipes are self-contained.
5. **Runtime speed:** Simple block (`part = box(40, 25, 15)`) evaluated in `0.62 ms`.

## Verified 3MF Export Format
Sculta exports a standard ZIP archive containing:
* `[Content_Types].xml`
* `_rels/.rels`
* `3D/3dmodel.model`

Example `3D/3dmodel.model` for `part = box(40, 25, 15)` (`--unit mm`):
```xml
<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
          <vertex x="-20.000000" y="-12.500000" z="-7.500000"/>
          ...
        </vertices>
        <triangles>
          <triangle v1="4" v2="5" v3="6"/>
          ...
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    <item objectid="1"/>
  </build>
</model>
```
