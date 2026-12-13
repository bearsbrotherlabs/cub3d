use std::{
    env, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::Command,
};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const REPO: &str = "https://github.com/wrong-nebula/sculta";
const REV: &str = "e6abfe4393e367d77213e9663e30d0542ac92b38";
const TOOLCHAIN: &str = "1.100.1";
const VERSION: &str = "sculta 0.4.6";
const PART: &str = "part = box(40, 25, 15)\n";

const STARTER: &str = r#"schema_version = "0.1"

[project]
name = "part"
profile = "mesh_basic"
units = "mm"

[source]
entry = "src/part.pipe"

[outputs]
mesh = "out/part.3mf"
preview = "out/preview.png"
# Optional unverified exports
# passthrough = ["out/part.stl", "out/part.glb", "out/part.step"]

[verify]
bbox_mm = { target = [40.0, 25.0, 15.0], tolerance = [0.1, 0.1, 0.1] }
# Optional checks. Genus counts through-holes. Centroid uses XYZ coordinates in mm.
# expected_genus = 0
# centroid_mm = { target = [0.0, 0.0, 0.0], tolerance = [0.1, 0.1, 0.1] }
# Volume tolerance is absolute in mm³. For 2% of 15000, set tolerance = 300.0.
volume_mm3 = { target = 15000.0, tolerance = 1.0 }
max_triangles = 50000
expected_components = 1
"#;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectManifest {
    pub schema_version: String,
    pub project: Project,
    pub source: Source,
    pub outputs: Outputs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<Condition>,
    pub verify: Verify,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    #[serde(default = "default_hullyeah")]
    pub backend: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<String>,
}

fn default_hullyeah() -> String {
    "hullyeah".into()
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub name: String,
    pub profile: String,
    pub units: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub entry: PathBuf,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outputs {
    pub mesh: PathBuf,
    pub preview: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passthrough: Vec<PathBuf>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verify {
    #[serde(default, deserialize_with = "vector_measurement")]
    pub bbox_mm: Option<Measurement<[f64; 3]>>,
    #[serde(default, deserialize_with = "vector_measurement")]
    pub bbox_m: Option<Measurement<[f64; 3]>>,
    #[serde(default)]
    pub max_vertices: Option<usize>,
    #[serde(default)]
    pub allow_open_edges: Option<bool>,
    #[serde(default)]
    pub require_normals: Option<bool>,
    #[serde(default)]
    pub require_uvs: Option<bool>,
    #[serde(default)]
    pub uv_bounds_0_1: Option<bool>,

    pub expected_genus: Option<i64>,
    #[serde(default, deserialize_with = "vector_measurement")]
    pub centroid_mm: Option<Measurement<[f64; 3]>>,
    pub volume_mm3: Option<Measurement<f64>>,
    pub max_triangles: Option<usize>,
    pub expected_components: Option<usize>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measurement<T> {
    pub target: T,
    pub tolerance: T,
}

// TOML tuple deserialization can leave extra elements unread. Consume the full arrays first.
fn vector_measurement<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Measurement<[f64; 3]>>, D::Error> {
    let raw = Measurement::<Vec<f64>>::deserialize(d)?;
    let triple = |field, values: Vec<f64>| {
        values.try_into().map_err(|v: Vec<f64>| {
            <D::Error as serde::de::Error>::custom(format!(
                "{field} requires exactly 3 elements, got {}",
                v.len()
            ))
        })
    };
    Ok(Some(Measurement {
        target: triple("target", raw.target)?,
        tolerance: triple("tolerance", raw.tolerance)?,
    }))
}

fn validate_measurement(field: &str, targets: &[f64], tolerances: &[f64]) -> Result<()> {
    ensure!(
        targets.iter().all(|v| v.is_finite()),
        "verify.{field}.target must be finite"
    );
    ensure!(
        tolerances.iter().all(|&v| v.is_finite() && v >= 0.),
        "verify.{field}.tolerance must be finite and nonnegative"
    );
    Ok(())
}

fn project_path(field: &str, path: &Path) -> Result<()> {
    // Also reject Windows escapes when validating a project on Unix.
    let normalized = path.to_string_lossy().replace('\\', "/");
    ensure!(
        !normalized.is_empty()
            && !normalized.contains(':')
            && Path::new(&normalized)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
        "{field} must be a project-relative path without '..' or ':', got '{}'",
        path.display()
    );
    Ok(())
}

fn resolved_path(root: &Path, field: &str, path: &Path) -> Result<PathBuf> {
    project_path(field, path)?;
    let mut resolved = root.to_owned();
    let mut components = path.components();
    while let Some(component) = components.next() {
        if component == Component::CurDir {
            continue;
        }
        resolved.push(component);
        let context = || format!("cannot resolve {field} '{}'", path.display());
        match resolved.symlink_metadata() {
            Ok(_) => {
                // Fail closed on dangling links, even when the requested file is new.
                resolved = resolved.canonicalize().with_context(context)?;
                ensure!(
                    resolved.starts_with(root),
                    "{field} '{}' escapes the project root",
                    path.display()
                );
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                resolved.extend(components);
                break;
            }
            Err(e) => return Err(e).with_context(context),
        }
    }
    #[cfg(windows)]
    let resolved = PathBuf::from(resolved.to_string_lossy().to_lowercase());
    Ok(resolved)
}

impl ProjectManifest {
    pub fn is_game(&self) -> bool {
        self.project.profile == "game"
    }
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let manifest: Self =
            toml::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))?;
        let root = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        manifest.validate(root)?;
        Ok(manifest)
    }

    pub fn validate(&self, root: &Path) -> Result<()> {
        ensure!(
            self.schema_version == "0.1",
            "unsupported schema_version '{}', expected 0.1",
            self.schema_version
        );
        ensure!(
            self.is_game() || self.project.profile == "mesh_basic",
            "unsupported profile '{}', expected mesh_basic or game",
            self.project.profile
        );
        ensure!(
            self.project.units == "mm" || (self.is_game() && self.project.units == "m"),
            "unsupported units '{}' for {}",
            self.project.units,
            self.project.profile
        );
        let root = root
            .canonicalize()
            .with_context(|| format!("cannot resolve project root {}", root.display()))?;
        let mut paths = std::collections::HashMap::new();
        paths.insert(
            resolved_path(&root, "source.entry", &self.source.entry)?,
            "source.entry",
        );
        if let Some(script) = self.condition.as_ref().and_then(|c| c.script.as_ref()) {
            paths.insert(
                resolved_path(&root, "condition.script", script)?,
                "condition.script",
            );
        }
        let outputs = [
            ("outputs.mesh", self.outputs.mesh.as_path()),
            ("outputs.preview", self.outputs.preview.as_path()),
        ]
        .into_iter()
        .chain(
            self.outputs
                .passthrough
                .iter()
                .map(|p| ("outputs.passthrough", p.as_path())),
        )
        .chain([
            ("build record", Path::new("out/build-manifest.json")),
            ("verification report", Path::new("out/verification.json")),
        ]);
        for (field, path) in outputs {
            let key = resolved_path(&root, field, path)?;
            if let Some(previous) = paths.insert(key, field) {
                bail!(
                    "duplicate path '{}' for {field} and {previous}",
                    path.display()
                );
            }
        }
        let format = crate::mesh::format(&self.outputs.mesh)?;
        if let Some(cond) = &self.condition {
            ensure!(
                cond.backend == "hullyeah",
                "condition.backend must be hullyeah"
            );
            ensure!(
                cond.script.is_some() || cond.inline.as_ref().is_some_and(|s| !s.trim().is_empty()),
                "condition requires a script or non-empty inline code"
            );
            ensure!(
                format == "glb",
                "Hullyeah conditioning requires a .glb output"
            );
        }
        ensure!(
            self.outputs
                .preview
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
            "outputs.preview must end in .png"
        );
        let v = &self.verify;
        let incompatible: &[(&str, bool)] = if self.is_game() {
            &[
                ("bbox_mm", v.bbox_mm.is_some()),
                ("expected_components", v.expected_components.is_some()),
                ("expected_genus", v.expected_genus.is_some()),
                ("centroid_mm", v.centroid_mm.is_some()),
                ("volume_mm3", v.volume_mm3.is_some()),
            ]
        } else {
            &[
                ("bbox_m", v.bbox_m.is_some()),
                ("max_vertices", v.max_vertices.is_some()),
                ("allow_open_edges", v.allow_open_edges.is_some()),
                ("require_normals", v.require_normals.is_some()),
                ("require_uvs", v.require_uvs.is_some()),
                ("uv_bounds_0_1", v.uv_bounds_0_1.is_some()),
            ]
        };
        let rejected: Vec<_> = incompatible
            .iter()
            .filter(|(_, present)| *present)
            .map(|(field, _)| format!("verify.{field}"))
            .collect();
        if !rejected.is_empty() {
            let alternatives = if self.is_game() {
                "bbox_m, max_triangles, max_vertices, allow_open_edges, require_normals, require_uvs, uv_bounds_0_1"
            } else {
                "bbox_mm, volume_mm3, expected_components, expected_genus, centroid_mm, max_triangles"
            };
            bail!(
                "Unsupported checks for profile {}: {}. Valid fields: {alternatives}",
                self.project.profile,
                rejected.join(", ")
            );
        }
        if !self.is_game() {
            ensure!(format == "3mf", "mesh_basic outputs.mesh must end in .3mf");
            ensure!(v.bbox_mm.is_some(), "mesh_basic requires verify.bbox_mm");
        }
        for (field, measurement) in [
            ("bbox_mm", &v.bbox_mm),
            ("bbox_m", &v.bbox_m),
            ("centroid_mm", &v.centroid_mm),
        ] {
            if let Some(m) = measurement {
                validate_measurement(field, &m.target, &m.tolerance)?;
            }
        }
        if let Some(m) = &v.volume_mm3 {
            validate_measurement("volume_mm3", &[m.target], &[m.tolerance])?;
        }
        for path in &self.outputs.passthrough {
            ensure!(
                path.extension().is_some_and(|ext| ["stl", "glb", "step"]
                    .iter()
                    .any(|s| ext.eq_ignore_ascii_case(s))),
                "unsupported passthrough export {}",
                path.display()
            );
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lockfile {
    pub sculta_repo: String,
    pub sculta_commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hullyeah_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hullyeah_commit: Option<String>,
    pub rust_toolchain: String,
}

impl Lockfile {
    pub(crate) fn pinned() -> Self {
        Self {
            sculta_repo: REPO.into(),
            sculta_commit: REV.into(),
            hullyeah_repo: None,
            hullyeah_commit: None,
            rust_toolchain: TOOLCHAIN.into(),
        }
    }

    pub(crate) fn matches_supported_pins(&self) -> bool {
        use crate::hullyeah;
        let mut pinned = Self::pinned();
        // Legacy locks inherit the supported Hullyeah pin.
        pinned.hullyeah_repo = self.hullyeah_repo.as_ref().map(|_| hullyeah::REPO.into());
        pinned.hullyeah_commit = self.hullyeah_commit.as_ref().map(|_| hullyeah::REV.into());
        *self == pinned
    }

    pub(crate) fn load(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("invalid {}", path.display()))
    }
}

/// Step 2 records the local binary hash only here, since it varies by platform.
#[derive(Debug, Serialize, Deserialize)]
pub struct BuildManifest {
    pub input_sha256: String,
    pub mesh_sha256: Option<String>,
    pub preview_sha256: Option<String>,
    #[serde(default)]
    pub passthrough_sha256: std::collections::BTreeMap<String, String>,
    pub sculta_binary: PathBuf,
    pub sculta_version: String,
    pub sculta_binary_sha256: String,
    pub sculta_commit: String,
    /// Executable and arguments in invocation order.
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition_input_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hullyeah_binary: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hullyeah_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hullyeah_binary_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hullyeah_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition_command: Option<Vec<String>>,
    pub artifacts: Outputs,
    /// Identify the backend that rendered the preview.
    pub preview_provenance: String,
}

pub fn init(dir: &Path, force: bool) -> Result<()> {
    let lock = toml::to_string_pretty(&Lockfile::pinned())?;
    let files = [
        (dir.join("cub3d.toml"), STARTER),
        (dir.join("cub3d.lock"), lock.as_str()),
        (dir.join("src/part.pipe"), PART),
    ];

    // Check every destination before writing even the first file.
    for (path, _) in &files {
        match path.symlink_metadata() {
            Ok(meta) => {
                ensure!(meta.is_file(), "{} is not a regular file", path.display());
                ensure!(
                    force,
                    "{} already exists, use --force to overwrite",
                    path.display()
                );
                ensure!(
                    !meta.permissions().readonly(),
                    "{} is read-only",
                    path.display()
                );
                fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .with_context(|| format!("cannot write {}", path.display()))?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).with_context(|| format!("cannot inspect {}", path.display())),
        }
    }
    let src = dir.join("src");
    fs::create_dir_all(&src).with_context(|| format!("cannot create {}", src.display()))?;
    for (path, contents) in files {
        fs::OpenOptions::new()
            .write(true)
            .create_new(!force)
            .create(force)
            .truncate(force)
            .open(&path)
            .and_then(|mut file| file.write_all(contents.as_bytes()))
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    println!("Initialized Cub3D project in {}", dir.display());
    if dir == Path::new(".") {
        println!("Next: cub3d build");
    } else {
        println!(r#"Next: cd "{}" && cub3d build"#, dir.display());
    }
    Ok(())
}

pub(crate) fn find_sculta() -> Result<PathBuf> {
    find_backend("sculta", "CUB3D_SCULTA_BIN")
}

pub(crate) fn find_hullyeah() -> Result<PathBuf> {
    find_backend("hullyeah", "CUB3D_HULLYEAH_BIN")
}

fn find_backend(name: &str, variable: &str) -> Result<PathBuf> {
    if let Some(value) = env::var_os(variable) {
        let path = PathBuf::from(value);
        ensure!(
            path.is_file(),
            "{variable} is not a file: {}",
            path.display()
        );
        return Ok(path);
    }

    let exe = format!("{name}{}", env::consts::EXE_SUFFIX);
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let path = dir.join(&exe);
            if path.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if path.metadata()?.permissions().mode() & 0o111 == 0 {
                        continue;
                    }
                }
                return Ok(path);
            }
        }
    }
    #[cfg(windows)]
    if let Some(home) = env::var_os("USERPROFILE") {
        let path = PathBuf::from(home).join(".cargo/bin").join(exe);
        if path.is_file() {
            return Ok(path);
        }
    }
    bail!("{name} missing from PATH and no {variable} set")
}

fn check_lock(path: &Path, update: bool, conditioned: bool) -> Result<()> {
    use crate::hullyeah;
    let mut pinned = Lockfile::pinned();
    if update && conditioned {
        pinned.hullyeah_repo = Some(hullyeah::REPO.into());
        pinned.hullyeah_commit = Some(hullyeah::REV.into());
    }
    if update {
        fs::write(path, toml::to_string_pretty(&pinned)?)
            .with_context(|| format!("cannot write {}", path.display()))?;
        println!("Updated {}", path.display());
    } else if path.try_exists()? {
        let lock = Lockfile::load(path)?;
        ensure!(
            lock.matches_supported_pins(),
            "{} differs from the supported pins ({REPO} @ {REV}, Rust {TOOLCHAIN}, Hullyeah {}). Use --update-lock to replace it.",
            path.display(), hullyeah::REV
        );
        println!(
            "{} matches Sculta {REV} and Rust {TOOLCHAIN}",
            path.display()
        );
    } else {
        println!(
            "{} missing. Use --update-lock to create it.",
            path.display()
        );
    }
    Ok(())
}

pub(crate) fn sculta_version(bin: &Path) -> Result<String> {
    backend_version(bin, "sculta")
}

pub(crate) fn hullyeah_version(bin: &Path) -> Result<String> {
    backend_version(bin, "hullyeah")
}

fn backend_version(bin: &Path, name: &str) -> Result<String> {
    let output = Command::new(bin)
        .arg("--version")
        .output()
        .with_context(|| format!("cannot run {} --version", bin.display()))?;
    ensure!(
        output.status.success(),
        "{name} --version failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

pub(crate) fn command_args(cmd: &Command) -> Result<Vec<String>> {
    std::iter::once(cmd.get_program())
        .chain(cmd.get_args())
        .map(|arg| {
            arg.to_str()
                .context("cannot record non-UTF-8 command argument")
                .map(str::to_owned)
        })
        .collect::<Result<Vec<_>>>()
}

pub(crate) fn sha256(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    let mut file =
        fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

pub fn doctor(manifest: Option<&Path>, update_lock: bool) -> Result<()> {
    let path = manifest.unwrap_or_else(|| Path::new("cub3d.toml"));
    let exists = path.try_exists()?;
    ensure!(
        !update_lock || exists,
        "Cannot update cub3d.lock without {}. Run `cub3d init` or pass `--manifest <path>`.",
        path.display()
    );
    let install = format!(
        "Install with Rust {TOOLCHAIN}:\ncargo install --git {REPO} --rev {REV} --locked sculta-cli"
    );
    let bin = find_sculta().with_context(|| {
        format!("Cannot locate sculta. Set CUB3D_SCULTA_BIN to the executable.\n{install}")
    })?;
    let bin = fs::canonicalize(&bin)?;
    let version = sculta_version(&bin)?;
    ensure!(
        version == VERSION,
        "expected {VERSION}, found '{version}'.\n{install}"
    );

    println!("{VERSION} at {}", bin.display());
    println!("Binary SHA-256: {}", sha256(&bin)?);
    println!("The version string alone cannot confirm the compiled Git revision.");

    let lock = path.with_file_name("cub3d.lock");
    let has_project = exists || manifest.is_some();
    let conditioned = has_project && ProjectManifest::load(path)?.condition.is_some();
    crate::hullyeah::doctor(conditioned)?;
    if has_project {
        println!("Validated {}", path.display());
    } else if !lock.try_exists()? {
        println!("No Cub3D project in current directory; run `cub3d init` to scaffold one.");
        return Ok(());
    }
    check_lock(&lock, update_lock, conditioned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn starter_round_trip() -> Result<()> {
        let project: ProjectManifest = toml::from_str(STARTER)?;
        project.validate(Path::new("."))?;
        assert_eq!(
            project.verify.bbox_mm.as_ref().unwrap().target,
            [40.0, 25.0, 15.0]
        );
        let encoded = toml::to_string_pretty(&project)?;
        assert_eq!(toml::from_str::<ProjectManifest>(&encoded)?, project);
        Ok(())
    }

    #[test]
    fn rejects_link_escapes_for_existing_and_new_paths() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().join("project");
        init(&root, false)?;
        let outside = dir.path().join("outside");
        fs::create_dir(&outside)?;
        fs::write(outside.join("existing.pipe"), "keep")?;
        let link = root.join("link");
        #[cfg(windows)]
        assert!(Command::new("cmd")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .status()?
            .success());
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link)?;
        let path = root.join("cub3d.toml");
        for (from, to, field) in [
            ("src/part.pipe", "link/existing.pipe", "source.entry"),
            ("out/part.3mf", "link/missing/part.3mf", "outputs.mesh"),
            ("out/preview.png", "link/preview.png", "outputs.preview"),
            ("# passthrough", "passthrough", "outputs.passthrough"),
            (
                "[verify]",
                "[condition]\nscript='link/code.hull'\n[verify]",
                "condition.script",
            ),
        ] {
            fs::write(
                &path,
                STARTER
                    .replace(from, to)
                    .replace("out/part.stl", "link/a.stl"),
            )?;
            let err = ProjectManifest::load(&path).unwrap_err().to_string();
            assert!(err.contains(field) && err.contains("escapes"), "{err}");
        }
        assert!(!outside.join("missing").exists());
        Ok(())
    }

    #[test]
    fn rejects_equivalent_destinations() -> Result<()> {
        let dir = tempdir()?;
        for (from, to, field) in [
            ("src/part.pipe", "./out/./part.3mf", "source.entry"),
            ("src/part.pipe", "out/preview.png", "source.entry"),
            ("out/preview.png", "out/part.3mf", "outputs.preview"),
            ("out/part.3mf", "./out/part.glb", "outputs.mesh"),
            ("out/preview.png", "./out/part.glb", "outputs.preview"),
            ("src/part.pipe", "./out/part.glb", "source.entry"),
            (
                "[verify]",
                "[condition]\nscript='./out/part.glb'\n[verify]",
                "condition.script",
            ),
            (
                "[verify]",
                "[condition]\nscript='./out/preview.png'\n[verify]",
                "condition.script",
            ),
            (
                "[verify]",
                "[condition]\nscript='./out/part.3mf'\n[verify]",
                "condition.script",
            ),
            #[cfg(windows)]
            ("src/part.pipe", "OUT/PART.3MF", "source.entry"),
        ] {
            let p: ProjectManifest = toml::from_str(
                &STARTER
                    .replace("# passthrough", "passthrough")
                    .replace(from, to),
            )?;
            let err = p.validate(dir.path()).unwrap_err().to_string();
            assert!(err.contains("duplicate") && err.contains(field), "{err}");
        }
        Ok(())
    }

    #[test]
    fn measurement_vectors_require_three_coordinates() {
        for field in ["bbox_m", "bbox_mm", "centroid_mm"] {
            for key in ["target", "tolerance"] {
                for invalid in ["[1,2]", "[1,2,3,4]"] {
                    let text = format!("{field} = {{target=[1,2,3], tolerance=[1,2,3]}}")
                        .replace(&format!("{key}=[1,2,3]"), &format!("{key}={invalid}"));
                    let err = toml::from_str::<Verify>(&text).unwrap_err().to_string();
                    assert!(err.contains(&format!("{key} requires exactly 3")), "{err}");
                }
            }
        }
    }

    #[test]
    fn profile_errors_list_all_incompatible_checks_and_alternatives() -> Result<()> {
        let mut p: ProjectManifest = toml::from_str(STARTER)?;
        p.project.profile = "game".into();
        let err = p.validate(Path::new(".")).unwrap_err().to_string();
        for field in [
            "verify.bbox_mm",
            "verify.expected_components",
            "verify.volume_mm3",
            "bbox_m,",
            "uv_bounds_0_1",
        ] {
            assert!(err.contains(field), "{err}");
        }
        p.project.profile = "mesh_basic".into();
        p.verify.require_uvs = Some(false);
        p.verify.max_vertices = Some(10);
        p.verify.bbox_mm = None;
        let err = p.validate(Path::new(".")).unwrap_err().to_string();
        for field in [
            "verify.require_uvs",
            "verify.max_vertices",
            "bbox_mm",
            "centroid_mm",
        ] {
            assert!(err.contains(field), "{err}");
        }
        Ok(())
    }

    #[test]
    fn rejects_paths_outside_project() -> Result<()> {
        for (from, to, field) in [
            ("out/part.3mf", ":part.3mf", "outputs.mesh"),
            ("out/part.3mf", "out/:part.3mf", "outputs.mesh"),
            ("src/part.pipe", "src/file:stream", "source.entry"),
            ("out/part.3mf", "../part.3mf", "outputs.mesh"),
            ("out/part.3mf", "C:/part.3mf", "outputs.mesh"),
            ("out/part.3mf", "C:part.3mf", "outputs.mesh"),
            ("out/preview.png", "/preview.png", "outputs.preview"),
            ("src/part.pipe", "src/../part.pipe", "source.entry"),
            ("# passthrough", "passthrough", "outputs.passthrough"),
        ] {
            let text = STARTER
                .replace(from, to)
                .replace("out/part.step", "../part.step");
            let p: ProjectManifest = toml::from_str(&text)?;
            assert!(p
                .validate(Path::new("."))
                .unwrap_err()
                .to_string()
                .contains(field));
        }
        for path in [r"\root.png", r"\\server\share\a.png", r"out\..\a.png"] {
            assert!(project_path("outputs.preview", Path::new(path)).is_err());
        }
        Ok(())
    }

    #[test]
    fn rejects_unsupported_settings_on_load() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("cub3d.toml");
        for (from, to, field) in [
            ("0.1", "0.2", "schema_version"),
            ("mesh_basic", "print", "profile"),
            ("mm", "cm", "units"),
        ] {
            fs::write(&path, STARTER.replacen(from, to, 1))?;
            let err = ProjectManifest::load(&path).unwrap_err();
            assert!(err.to_string().contains(field), "{err}");
        }
        Ok(())
    }

    #[test]
    fn init_names_blocked_source_directory() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("src");
        fs::write(&src, "keep")?;
        for force in [false, true] {
            let err = init(dir.path(), force).unwrap_err();
            assert!(err.to_string().contains(&src.display().to_string()));
            assert!(!dir.path().join("cub3d.toml").exists());
        }
        assert_eq!(fs::read_to_string(src)?, "keep");
        Ok(())
    }

    #[test]
    fn init_preserves_existing_files_unless_forced() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().join("new project");
        init(&root, false)?;
        let manifest = root.join("cub3d.toml");
        let project = ProjectManifest::load(&manifest)?;
        let part = root.join(project.source.entry);
        assert_eq!(fs::read_to_string(&part)?, PART);
        let lock = fs::read_to_string(root.join("cub3d.lock"))?;
        assert_eq!(toml::from_str::<Lockfile>(&lock)?, Lockfile::pinned());

        fs::remove_file(&manifest)?;
        fs::remove_file(root.join("cub3d.lock"))?;
        fs::write(&part, "custom")?;
        assert!(init(&root, false).is_err());
        assert!(!manifest.exists());
        assert_eq!(fs::read_to_string(&part)?, "custom");
        init(&root, true)?;
        assert_eq!(fs::read_to_string(part)?, PART);
        Ok(())
    }

    #[test]
    fn condition_validation() -> Result<()> {
        let mut p: ProjectManifest = toml::from_str(&format!("{STARTER}\n[condition]"))?;
        p.project.profile = "game".into();
        p.verify.bbox_mm = None;
        p.verify.expected_components = None;
        p.verify.volume_mm3 = None;
        p.outputs.mesh = "part.glb".into();
        assert!(p.validate(Path::new(".")).is_err());
        let c = p.condition.as_mut().unwrap();
        assert_eq!(c.backend, "hullyeah");
        c.inline = Some("  ".into());
        assert!(p.validate(Path::new(".")).is_err());
        p.condition.as_mut().unwrap().script = Some("../part.hull".into());
        assert!(p
            .validate(Path::new("."))
            .unwrap_err()
            .to_string()
            .contains("condition.script"));
        p.condition.as_mut().unwrap().script = Some("part.hull".into());
        p.validate(Path::new("."))?;
        p.condition.as_mut().unwrap().backend = "other".into();
        assert!(p.validate(Path::new(".")).is_err());
        p.condition = Some(toml::from_str("inline = 'fix_normals()'")?);
        p.validate(Path::new("."))
    }

    #[test]
    fn lock_round_trip() -> Result<()> {
        let lock = Lockfile::pinned();
        let encoded = toml::to_string_pretty(&lock)?;
        assert_eq!(toml::from_str::<Lockfile>(&encoded)?, lock);
        Ok(())
    }

    #[test]
    fn lock_update_is_explicit() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("cub3d.lock");
        check_lock(&path, false, false)?;
        assert!(!path.exists());
        let mut old = Lockfile::pinned();
        old.rust_toolchain = "1.80.0".into();
        fs::write(&path, toml::to_string(&old)?)?;
        assert!(check_lock(&path, false, false).is_err());
        check_lock(&path, true, false)?;
        check_lock(&path, false, false)
    }

    #[test]
    fn profile_constraints_and_game_defaults() -> Result<()> {
        let mut p: ProjectManifest = toml::from_str(STARTER)?;
        p.outputs.mesh = "out/asset.GLB".into();
        assert!(p.validate(Path::new(".")).is_err());
        p.outputs.mesh = "out/asset.3mf".into();
        p.verify.bbox_mm = None;
        assert!(p.validate(Path::new(".")).is_err());
        let minimal = STARTER
            .split_once("[verify]")
            .unwrap()
            .0
            .replace("mesh_basic", "game");
        let game: ProjectManifest = toml::from_str(&format!("{minimal}[verify]"))?;
        game.validate(Path::new("."))?;
        assert_eq!(game.verify.allow_open_edges, None);
        assert_eq!(game.verify.bbox_mm, None);
        Ok(())
    }

    #[test]
    fn rejects_unknown_keys() -> Result<()> {
        for text in [
            STARTER.replace("volume_mm3", "volum_mm3"),
            STARTER.replace("tolerance =", "tol ="),
            format!("unknown = 0\n{STARTER}"),
        ] {
            assert!(toml::from_str::<ProjectManifest>(&text)
                .unwrap_err()
                .to_string()
                .contains("unknown field"));
        }
        let lock = toml::to_string(&Lockfile::pinned())?;
        assert!(toml::from_str::<Lockfile>(&format!("{lock}\nunknown = 0")).is_err());
        Ok(())
    }

    #[test]
    fn rejects_inapplicable_checks_even_at_default_values() -> Result<()> {
        let mut p: ProjectManifest = toml::from_str(STARTER)?;
        p.verify.require_uvs = Some(false);
        assert!(p
            .validate(Path::new("."))
            .unwrap_err()
            .to_string()
            .contains("require_uvs"));
        p.verify.require_uvs = None;
        p.project.profile = "game".into();
        p.verify.bbox_mm = None;
        p.verify.volume_mm3 = None;
        assert!(p
            .validate(Path::new("."))
            .unwrap_err()
            .to_string()
            .contains("expected_components"));
        p.verify.expected_components = None;
        p.validate(Path::new("."))
    }

    #[test]
    fn validates_measurements() -> Result<()> {
        for value in [-1., f64::NAN, f64::INFINITY] {
            let mut p: ProjectManifest = toml::from_str(STARTER)?;
            p.verify.bbox_mm.as_mut().unwrap().tolerance[2] = value;
            assert!(p.validate(Path::new(".")).is_err());
            p.verify.bbox_mm.as_mut().unwrap().tolerance[2] = 0.;
            p.validate(Path::new("."))?;
            p.verify.volume_mm3.as_mut().unwrap().tolerance = value;
            assert!(p.validate(Path::new(".")).is_err());
            p.verify.volume_mm3.as_mut().unwrap().tolerance = 0.;
            p.verify.volume_mm3.as_mut().unwrap().target = f64::NAN;
            assert!(p.validate(Path::new(".")).is_err());
        }
        Ok(())
    }

    #[test]
    fn validates_extensions_and_distinct_exports() -> Result<()> {
        let mut p: ProjectManifest = toml::from_str(STARTER)?;
        p.outputs.mesh = "part.3MF".into();
        p.outputs.preview = "preview.PNG".into();
        p.outputs.passthrough = vec!["out/a.STL".into(), "b.GlB".into(), "c.STEP".into()];
        p.validate(Path::new("."))?;
        p.outputs.preview = "preview.jpg".into();
        assert!(p.validate(Path::new(".")).is_err());
        p.outputs.preview = "preview.png".into();
        p.outputs.passthrough.push("./out/./a.STL".into());
        assert!(p
            .validate(Path::new("."))
            .unwrap_err()
            .to_string()
            .contains("duplicate"));
        Ok(())
    }

    #[test]
    fn force_checks_readonly_lock_before_overwriting() -> Result<()> {
        let dir = tempdir()?;
        init(dir.path(), false)?;
        let manifest = dir.path().join("cub3d.toml");
        fs::write(&manifest, "custom")?;
        let lock = dir.path().join("cub3d.lock");
        let original = lock.metadata()?.permissions();
        let mut readonly = original.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&lock, readonly)?;
        let result = init(dir.path(), true);
        fs::set_permissions(lock, original)?;
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(manifest)?, "custom");
        Ok(())
    }
}
