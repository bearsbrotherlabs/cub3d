# Cub3D: Phase 1 Implementation Plan (v0.1 Experimental MVP - Final)

**Repository:** `github.com/bearsbrotherlabs/cub3d` | **Date:** December 13, 2026 | **Parent Plan:** `Cub3D Plan v2.md`

---

## 1. Phase 1 Goal & Definition of Done

Ship one lean, rock-solid workflow: **verified mechanical parts from declarative source**, built as a **single Rust crate** (`cub3d`) driving a pinned external `sculta-cli` binary.

**Core Commands (4 total):**
```powershell
cub3d init            # Scaffold cub3d.toml + starter src/part.pipe
cub3d doctor          # Verify sculta-cli binary, pinned revision/toolchain, and record provenance
cub3d build           # Run sculta-cli into temp dir -> atomically publish out/part.3mf + preview.png + build-manifest.json
cub3d verify --json   # Independently parse out/part.3mf and emit verification.json with actionable errors
```

**Phase 1 is DONE when all 5 exit criteria pass on Windows and Linux CI:**
1. `sculta-cli` compiles cleanly from a pinned commit SHA on Windows (MSVC) and Linux, and `cub3d doctor` verifies it.
2. `cub3d build` invokes `sculta` with `--strict --unit mm --no-fs --json --render preview.png --view quad --size 1200`, writes into a temp directory, and atomically publishes `out/part.3mf`, `out/preview.png`, and `out/build-manifest.json` only on exit code 0.
3. `cub3d verify --json` independently parses `out/part.3mf` (narrow single-part 3MF subset with explicit units) in pure Rust, runs the `mesh_basic` verification profile, and writes structured diagnostics to `out/verification.json` (referencing `out/preview.png` for vision-capable agents).
4. All 8 focused regression fixtures (3 positive Sculta parts + 5 programmatic negative meshes) pass under `cargo test`.
5. Free GitHub Actions CI runs fast verifier tests on push/PR and a weekly pinned-Sculta smoke test, and `skills/cub3d/SKILL.md` (<500 tokens) documents the agent loop.

---

## 2. Architecture & File Layout (Single Crate, Zero Bloat)

Skip the 5-crate workspace, premature `Backend` trait, custom software rasterizer, and content-addressed cache until a second backend or real build-time bottleneck justifies them.

```text
cub3d/
├── Cargo.toml                  # Single Rust crate (`cub3d`), committed Cargo.lock
├── rust-toolchain.toml         # Pinned stable Rust toolchain
├── README.md                   # Marked `v0.1 Experimental`
├── LICENSE-MIT                 # Dual permissive license for Cub3D
├── LICENSE-APACHE
├── src/
│   ├── main.rs                 # `clap` CLI: init, doctor, build, verify
│   ├── manifest.rs             # cub3d.toml (schema_version = "0.1"), cub3d.lock, build-manifest.json
│   ├── sculta.rs               # Isolated subprocess runner, temp-dir staging, atomic publish
│   ├── mesh.rs                 # Independent 3MF (ZIP + XML) indexed-mesh reader
│   ├── verify.rs               # `mesh_basic` geometric & dimensional verifier
│   └── diagnostics.rs          # Structured JSON failure formatting & actionable suggestions
├── skills/cub3d/SKILL.md       # Single concise agent skill (<500 tokens)
├── fixtures/                   # 3 positive .pipe fixtures + expected cub3d.toml specs
├── docs/backends/sculta.md     # Verified upstream commit SHA, CLI flags, Windows build notes
└── .github/workflows/ci.yml    # Push/PR verifier CI + weekly pinned-Sculta smoke test
```

---

## 3. Step-by-Step Execution Plan

### Step 0: Windows Toolchain & Pinned `sculta-cli` Proof (Gate Before Coding)
*Current machine state: `git` 2.54.0, `gh` 2.97.0, `python` 3.12.10 are installed. `rustc`, `cargo`, Visual Studio C++ Build Tools (`vswhere`), and `sculta` are not installed yet.*

1. **Install Rust + MSVC C++ Build Tools + Windows SDK:**
   * Install Visual Studio Build Tools (Desktop development with C++ + Windows SDK) and `rustup` (stable MSVC toolchain).
   * Verify real linking works (not just `rustc --version`).
2. **Build & verify pinned `sculta-cli`:**
   * **Important upstream trap:** The `v0.4.6` GitHub release is Linux-only and still ships `forma` binaries (`forma-cli`), while `main` uses `sculta-cli` without bumping `0.4.6`. Always pin a **full commit SHA** and build only `sculta-cli` (not the entire upstream workspace):
     ```powershell
     cargo install --git https://github.com/wrong-nebula/sculta --rev <PINNED_SHA> --locked sculta-cli
     ```
   * Time the cold release build (upstream uses thin LTO + 1 codegen unit).
   * Run `sculta eval --strict --unit mm --no-fs --json --out test.3mf --render preview.png --view quad --size 1200 test.pipe` on an asymmetric block (`40 x 25 x 15 mm`).
   * Inspect the resulting `test.3mf` XML structure and `preview.png`, and log exact flags/quirks in `docs/backends/sculta.md`.
3. **Initialize Git repo:**
   * Set up `bearsbrotherlabs/cub3d` with MIT/Apache-2.0 licenses, `rust-toolchain.toml`, `.gitignore`, and `v0.1 Experimental` README.

---

### Step 1: CLI Skeleton, Manifest & Provenance (`main.rs`, `manifest.rs`)
* **`cub3d.toml` (`schema_version = "0.1"`):**
  * Declares project name, `profile = "mesh_basic"`, `units = "mm"`, `source.entry` (`.pipe` file), optional passthrough exports (`.stl`, `.glb`, `.step` marked unverified in v1), and `[verify]` tolerances (`bbox_mm`, `volume_mm3`, `max_triangles`, `expected_components`).
* **`cub3d.lock`:**
  * Pins the upstream Sculta Git commit SHA and Rust toolchain version (source-level reproducibility). Local compiled binary SHA-256 is recorded in `out/build-manifest.json` as provenance rather than enforced across different compilers/OSes, since independently compiled binaries can differ in hash.
* **`cub3d init`:** Scaffolds starter `cub3d.toml` + `src/part.pipe` (~30 lines of code; makes onboarding and agent workflows clean).
* **`cub3d doctor`:** Finds `sculta` (`PATH` or `CUB3D_SCULTA_BIN`), checks `--version`, records binary hash, and prints exact install/compile instructions if missing.

---

### Step 2: Safe Subprocess Runner (`sculta.rs`, `cub3d build`)
* Invoke `sculta` strictly as an external subprocess (`std::process::Command`) so there is zero Rust crate linkage and clean GPL-3.0 isolation.
* **Guardrails against upstream footguns:**
  * Always pass `--unit mm --strict --no-fs --json` (Sculta defaults to meters, and `--no-fs` prevents untracked filesystem imports).
  * Always render into a fresh temporary staging directory (`out/.tmp-<run-id>/`) and atomically move `part.3mf`, `preview.png`, and any optional passthrough exports into `out/` **only if `sculta` exits with code 0**. Never let `cub3d verify` accidentally inspect stale or partially written files.
  * Reject ambiguous multi-part exports in v1 (Sculta exports only the last part by default).
  * Write `out/build-manifest.json` recording input file SHA-256, `sculta` binary SHA-256, pinned commit SHA, exact command invoked, and note that `preview.png` is Sculta's source-scene preview (visual aid, not an independent mesh certification).

---

### Step 3: Independent 3MF Parser & `mesh_basic` Verifier (`mesh.rs`, `verify.rs`, `diagnostics.rs`)
Parse `out/part.3mf` independently in pure Rust (`zip` + `quick-xml`). Support Sculta's clean single-part indexed 3MF mesh subset and fail cleanly on unsupported multi-object assemblies or nested transforms.

**`mesh_basic` Verification Checks (honest, mathematically solid):**
1. **Explicit unit check:** Confirm the 3MF `<model unit="...">` matches `cub3d.toml` (`millimeter`).
2. **Vertex & triangle validity:** Non-empty mesh, `<= max_triangles`, zero NaN/Inf coordinates, zero degenerate (zero-area or duplicate-index) triangles.
3. **Edge incidence & shell topology:**
   * Count incident half-edges per undirected edge: report exact counts of open boundary edges (`count == 1`) and non-manifold edges (`count > 2`), plus consistent opposite winding across shared edges.
   * Note honestly in output that edge incidence checks topology closure/orientation, not full self-intersection testing.
4. **Connected components & per-shell signed volume:**
   * Partition triangles into connected shells and check against `expected_components` (default `1`, catching accidental floating scraps).
   * Compute signed volume **per connected shell** (not just total sum, which can hide an inverted shell) and verify every shell has positive volume (outward normals) and total volume matches optional `volume_mm3` bounds.
5. **Exact bounding box:** Check `X`, `Y`, `Z` spans in `mm` against `bbox_mm` targets and per-axis tolerances.
6. **Structured output (`out/verification.json` + stdout for `--json`):**
   * Returns `status` (`pass`/`fail`), `profile` (`mesh_basic`), `artifact` (`out/part.3mf`), `preview` (`out/preview.png`), measured stats (`bbox_mm`, `volume_mm3`, `triangles`, `components`, `open_edges`, `non_manifold_edges`), and `failures[]` with `check`, `expected`, `actual`, `tolerance`, and actionable `suggestion`.

*Deferred from v1 (explicitly out of scope):* STL/GLB/STEP independent verification, cylindrical-hole detection, custom CPU rasterizer, content-addressed caching, and multi-engine pipelines.

---

### Step 4: Focused Fixtures, Agent Skill & Free Weekly CI
1. **8 Focused Fixtures (`fixtures/` + unit tests):**
   * **3 positive Sculta `.pipe` fixtures:**
     1. Asymmetric rectangular block (`40 x 25 x 15 mm`, catches axis/scale swaps).
     2. Mounting bracket with through-hole (exercises boolean subtraction).
     3. Hollow tube (exercises internal walls and closed topology).
   * **5 negative fixtures (generated programmatically in Rust tests, since Sculta's `--strict` blocks malformed exports):**
     1. Open shell (missing one face).
     2. Inverted winding (negative signed volume).
     3. Detached floating component (2 components when 1 expected).
     4. Out-of-tolerance bounding box.
     5. Degenerate zero-area triangle.
2. **Single Agent Skill (`skills/cub3d/SKILL.md`):**
   * Under 500 tokens. Teaches the loop: edit `src/part.pipe` -> `cub3d build` -> `cub3d verify --json` -> inspect `out/preview.png` -> fix failures -> re-verify.
3. **Free GitHub Actions CI (`.github/workflows/ci.yml`):**
   * **Push / PR:** Fast standalone `cargo test` (unit + negative verifier fixtures, no Sculta build needed).
   * **Weekly smoke test:** Runs on `17 6 * * 1` (off the top of the hour so GitHub doesn't delay/drop it) on Linux and Windows against the pinned `sculta-cli` commit SHA + the 3 positive fixtures.
   * **Manual dispatch (`workflow_dispatch`):** Full suite + testing intentional Sculta SHA upgrades.
   * **Operational caveats documented in README:**
     * Keep repo **public** for free standard hosted runners (private repos use monthly minute allowances).
     * GitHub auto-disables scheduled workflows after **60 days of repo inactivity**; re-enable or push a commit if dormant.
     * GitHub Actions caches expire after 7 days, so weekly builds may occasionally run cold.
     * Zero recurring AI spend: rely on GitHub failure notifications and only invoke your AI plan manually if CI turns red.

---

## 4. Target Budget & Effort

* **Estimated build effort:** 3 to 5 focused sessions once Step 0 confirms `sculta-cli` builds cleanly on Windows.
* **Ongoing AI cost:** \$0/month (free GitHub Actions CI; manual AI intervention only on failures or planned upstream bumps).
