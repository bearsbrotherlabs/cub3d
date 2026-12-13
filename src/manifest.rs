use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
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
pub struct Project {
    pub name: String,
    pub profile: String,
    pub units: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub entry: PathBuf,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Outputs {
    pub mesh: PathBuf,
    pub preview: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passthrough: Vec<PathBuf>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Verify {
    #[serde(default)]
    pub bbox_mm: Option<Measurement<[f64; 3]>>,
    #[serde(default)]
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
    pub centroid_mm: Option<Measurement<[f64; 3]>>,
    pub volume_mm3: Option<Measurement<f64>>,
    pub max_triangles: Option<usize>,
    #[serde(default = "one_component")]
    pub expected_components: usize,
}

fn one_component() -> usize {
    1
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Measurement<T> {
    pub target: T,
    pub tolerance: T,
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
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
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
        let format = crate::mesh::format(&self.outputs.mesh)?;
        if let Some(cond) = &self.condition {
            ensure!(
                cond.backend == "hullyeah",
                "condition.backend must be hullyeah"
            );
            ensure!(
                cond.script
                    .as_ref()
                    .is_none_or(|p| !p.as_os_str().is_empty()),
                "condition.script cannot be empty"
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
        if !self.is_game() {
            ensure!(format == "3mf", "mesh_basic outputs.mesh must end in .3mf");
            ensure!(
                self.verify.bbox_mm.is_some(),
                "mesh_basic requires verify.bbox_mm"
            );
            ensure!(self.verify.bbox_m.is_none(), "bbox_m requires game profile");
        }
        for path in &self.outputs.passthrough {
            ensure!(
                matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("stl" | "glb" | "step")
                ),
                "unsupported passthrough export {}",
                path.display()
            );
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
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
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).with_context(|| format!("cannot inspect {}", path.display())),
        }
    }
    fs::create_dir_all(dir.join("src"))?;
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
        // Legacy locks inherit the supported Hullyeah pin.
        pinned.hullyeah_repo = lock.hullyeah_repo.as_ref().map(|_| hullyeah::REPO.into());
        pinned.hullyeah_commit = lock.hullyeah_commit.as_ref().map(|_| hullyeah::REV.into());
        ensure!(
            lock == pinned,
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

    let path = manifest.unwrap_or_else(|| Path::new("cub3d.toml"));
    let lock = path.with_file_name("cub3d.lock");
    let has_project = manifest.is_some() || path.try_exists()?;
    let conditioned = has_project && ProjectManifest::load(path)?.condition.is_some();
    crate::hullyeah::doctor(conditioned)?;
    if has_project {
        println!("Validated {}", path.display());
    } else if !update_lock && !lock.try_exists()? {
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
        project.validate()?;
        assert_eq!(
            project.verify.bbox_mm.as_ref().unwrap().target,
            [40.0, 25.0, 15.0]
        );
        let encoded = toml::to_string_pretty(&project)?;
        assert_eq!(toml::from_str::<ProjectManifest>(&encoded)?, project);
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
        p.outputs.mesh = "part.glb".into();
        assert!(p.validate().is_err());
        let c = p.condition.as_mut().unwrap();
        assert_eq!(c.backend, "hullyeah");
        c.inline = Some("  ".into());
        assert!(p.validate().is_err());
        p.condition.as_mut().unwrap().script = Some("part.hull".into());
        p.validate()?;
        p.condition.as_mut().unwrap().backend = "other".into();
        assert!(p.validate().is_err());
        p.condition = Some(toml::from_str("inline = 'fix_normals()'")?);
        p.validate()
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
        assert!(p.validate().is_err());
        p.outputs.mesh = "out/asset.3mf".into();
        p.verify.bbox_mm = None;
        assert!(p.validate().is_err());
        let minimal = STARTER
            .split_once("[verify]")
            .unwrap()
            .0
            .replace("mesh_basic", "game");
        let game: ProjectManifest = toml::from_str(&format!("{minimal}[verify]"))?;
        game.validate()?;
        assert_eq!(game.verify.allow_open_edges, None);
        assert_eq!(game.verify.bbox_mm, None);
        Ok(())
    }
}
