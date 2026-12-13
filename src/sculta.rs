use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use tempfile::{tempdir_in, NamedTempFile};

use crate::manifest::{self, BuildManifest, Lockfile, Outputs, ProjectManifest};

fn check_result(success: bool, stdout: &[u8], stderr: &[u8]) -> Result<()> {
    let json = serde_json::from_slice::<Value>(stdout).unwrap_or(Value::Null);
    if !success || json["ok"] != true {
        if let Some(error) = json["error"].as_str().filter(|s| !s.is_empty()) {
            bail!("Sculta failed: {error}");
        }
        bail!(
            "Sculta failed or returned no valid ok=true response. stderr: {} stdout: {}",
            String::from_utf8_lossy(stderr).trim(),
            String::from_utf8_lossy(stdout).trim()
        );
    }
    let parts = json["parts"]
        .as_object()
        .context("missing or invalid Sculta parts map")?;
    ensure!(
        !parts.is_empty(),
        "Sculta reported 0 parts, expected exactly one."
    );
    if parts.len() > 1 {
        let mut names: Vec<_> = parts.keys().map(String::as_str).collect();
        names.sort_unstable();
        bail!("Sculta reported {} parts ({}), expected exactly one. Prefix temporary helper or cutter variables with `_` (e.g. `_slot = ...`) so Sculta treats them as local.", parts.len(), names.join(", "));
    }
    Ok(())
}

fn publish(staged: &Path, destination: &Path) -> Result<()> {
    // Rust's rename replaces an existing file on Windows without deleting it first.
    match fs::rename(staged, destination) {
        Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
            // A custom output can be on another volume. Finish copying before replacement.
            let mut local =
                NamedTempFile::new_in(destination.parent().context("output has no parent")?)?;
            io::copy(&mut fs::File::open(staged)?, &mut local)?;
            local.persist(destination)?;
            Ok(())
        }
        result => Ok(result?),
    }
}

// Each rename is atomic. Keep copies until the last rename commits the record,
// so a later I/O error can also roll back earlier replacements.
fn publish_all(stage: &Path, files: &[(PathBuf, PathBuf)]) -> Result<()> {
    let mut backups = Vec::new();
    for (index, (_, destination)) in files.iter().enumerate() {
        let previous = if destination
            .try_exists()
            .with_context(|| format!("cannot inspect {}", destination.display()))?
        {
            let backup = stage.join(format!("previous-{index}"));
            fs::copy(destination, &backup).with_context(|| {
                format!(
                    "cannot back up {} to {}",
                    destination.display(),
                    backup.display()
                )
            })?;
            Some(backup)
        } else {
            None
        };
        backups.push(previous);
    }
    for (index, (staged, destination)) in files.iter().enumerate() {
        if let Err(error) = publish(staged, destination) {
            let mut failures = Vec::new();
            for ((_, path), backup) in files[..index].iter().zip(&backups).rev() {
                let restored = match backup {
                    Some(old) => publish(old, path),
                    None => fs::remove_file(path).map_err(Into::into),
                };
                if let Err(err) = restored {
                    failures.push(format!("cannot restore {}: {err}", path.display()));
                }
            }
            bail!(
                "cannot publish {}: {error} {}",
                destination.display(),
                failures.join(", ")
            );
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct BuildResult {
    pub outputs: Outputs,
    pub cached: bool,
}

fn outputs_match(root: &Path, outputs: &Outputs, record: &BuildManifest) -> bool {
    let matches = |path: &Path, expected: Option<&String>| {
        let file = root.join(path);
        expected.is_some_and(|hash| {
            file.is_file() && manifest::sha256(&file).is_ok_and(|actual| actual == *hash)
        })
    };
    record.passthrough_sha256.len() == outputs.passthrough.len()
        && matches(&outputs.mesh, record.mesh_sha256.as_ref())
        && matches(&outputs.preview, record.preview_sha256.as_ref())
        && outputs.passthrough.iter().all(|path| {
            matches(
                path,
                record
                    .passthrough_sha256
                    .get(path.to_string_lossy().as_ref()),
            )
        })
}

pub fn build(manifest: Option<&Path>, force: bool) -> Result<BuildResult> {
    let path = std::path::absolute(manifest.unwrap_or(Path::new("cub3d.toml")))?;
    if manifest.is_none() && !path.try_exists()? {
        bail!(
            "Missing cub3d.toml. Use 'cd' to enter a project directory or pass --manifest <path>."
        );
    }
    let project = ProjectManifest::load(&path)?;
    let root = path.parent().context("manifest has no parent")?;
    let source = root.join(project.source.entry);
    let outputs = project.outputs;
    let mesh = root.join(&outputs.mesh);
    let preview = root.join(&outputs.preview);
    let format = crate::mesh::format(&mesh)?;
    let units = project.project.units.as_str();
    let lock = root.join("cub3d.lock");
    let pin = if lock.try_exists()? {
        let pin = Lockfile::load(&lock)?;
        if !pin.matches_supported_pins() {
            eprintln!("Warning: cub3d.lock pins differ from supported toolchain pins; run 'cub3d doctor' for details.");
        }
        pin
    } else {
        let default = Lockfile::pinned();
        eprintln!(
            "{} missing, using default Sculta pin {}",
            lock.display(),
            default.sculta_commit
        );
        default
    };
    let bin = std::path::absolute(manifest::find_sculta()?)?;
    let input_sha256 = manifest::sha256(&source)?;
    let sculta_binary_sha256 = manifest::sha256(&bin)?;

    let condition = project
        .condition
        .as_ref()
        .map(|cond| crate::hullyeah::Stage::prepare(root, cond, &pin))
        .transpose()?;
    let stage2 = condition.as_ref();
    let record_path = root.join("out/build-manifest.json");
    if !force {
        let previous = fs::read(&record_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<BuildManifest>(&bytes).ok());
        if previous.is_some_and(|record| {
            record.input_sha256 == input_sha256
                && record.sculta_binary_sha256 == sculta_binary_sha256
                && record.sculta_commit == pin.sculta_commit
                && record.condition_input_sha256.as_ref() == stage2.map(|c| &c.input_hash)
                && record.hullyeah_binary_sha256.as_ref() == stage2.map(|c| &c.binary_hash)
                && record.hullyeah_commit.as_deref() == stage2.map(|c| c.commit)
                && record
                    .command
                    .windows(2)
                    .any(|pair| pair == ["--unit", units])
                && record.artifacts == outputs
                && outputs_match(root, &outputs, &record)
        }) {
            return Ok(BuildResult {
                outputs,
                cached: true,
            });
        }
    }

    let version = manifest::sculta_version(&bin)?;
    let parent = mesh.parent().context("mesh has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let stage = tempdir_in(parent)
        .with_context(|| format!("cannot stage outputs in {}", parent.display()))?;
    let staged_mesh = stage.path().join(format!("part.{format}"));
    let staged_preview = stage.path().join("preview.png");
    let mut cmd = Command::new(&bin);
    cmd.args([
        "eval", "--strict", "--unit", units, "--no-fs", "--json", "--out",
    ]);
    let intermediate = stage.path().join("stage1.glb");
    if stage2.is_some() {
        cmd.arg(&intermediate);
    } else {
        cmd.arg(&staged_mesh)
            .arg("--render")
            .arg(&staged_preview)
            .args(["--view", "quad", "--size", "1200"]);
    }
    let mut exports = Vec::new();
    for (index, export) in outputs.passthrough.iter().enumerate() {
        let staged = stage.path().join(format!("export-{index}")).with_extension(
            export
                .extension()
                .context("export has no extension")?
                .to_ascii_lowercase(),
        );
        cmd.arg("--out").arg(&staged);
        exports.push((staged, root.join(export)));
    }
    cmd.arg(&source);
    let command = manifest::command_args(&cmd)?;
    let result = cmd
        .output()
        .with_context(|| format!("cannot run {}", bin.display()))?;
    check_result(result.status.success(), &result.stdout, &result.stderr).map_err(|err| {
        if result.status.success() {
            err
        } else {
            anyhow::anyhow!("sculta eval ({}): {err}", result.status)
        }
    })?;

    let condition_command = stage2
        .map(|c| c.run(&intermediate, &staged_mesh, &staged_preview))
        .transpose()?;
    let mut passthrough_sha256 = std::collections::BTreeMap::new();
    for (path, (staged, _)) in outputs.passthrough.iter().zip(&exports) {
        passthrough_sha256.insert(
            path.to_string_lossy().into_owned(),
            manifest::sha256(staged)?,
        );
    }
    let record = BuildManifest {
        passthrough_sha256,
        input_sha256,
        mesh_sha256: Some(manifest::sha256(&staged_mesh)?),
        preview_sha256: Some(manifest::sha256(&staged_preview)?),
        sculta_binary: bin,
        sculta_version: version,
        sculta_binary_sha256,
        sculta_commit: pin.sculta_commit.clone(),
        command,
        condition_input_sha256: stage2.map(|c| c.input_hash.clone()),
        hullyeah_binary: stage2.map(|c| c.bin.clone()),
        hullyeah_version: stage2.map(|c| c.version.clone()),
        hullyeah_binary_sha256: stage2.map(|c| c.binary_hash.clone()),
        hullyeah_commit: stage2.map(|c| c.commit.to_owned()),
        condition_command,
        artifacts: outputs,
        preview_provenance: if stage2.is_some() {
            "Hullyeah rendered the conditioned mesh before export.".into()
        } else {
            "Sculta's source-scene preview is a visual aid, not an independent mesh certification."
                .into()
        },
    };
    let staged_record = stage.path().join("build-manifest.json");
    fs::write(&staged_record, serde_json::to_vec_pretty(&record)?)
        .with_context(|| format!("cannot write {}", staged_record.display()))?;
    let mut files = vec![(staged_mesh, mesh), (staged_preview, preview)];
    files.extend(exports);
    files.push((staged_record, record_path));

    // Check the whole set before replacing anything. Publish the record last.
    for (staged, destination) in &files {
        ensure!(
            staged.is_file() && staged.metadata()?.len() > 0,
            "missing or empty staged output for {}",
            destination.display()
        );
        ensure!(
            !destination.is_dir(),
            "{} is a directory",
            destination.display()
        );
        let parent = destination.parent().context("output has no parent")?;
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    publish_all(stage.path(), &files)?;
    Ok(BuildResult {
        outputs: record.artifacts,
        cached: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_rolls_back_on_late_io_error() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = tempdir_in(dir.path())?;
        let files = ["mesh", "preview", "record"]
            .map(|name| (stage.path().join(name), dir.path().join(name)));
        fs::write(&files[0].1, "old mesh")?;
        fs::write(&files[0].0, "new mesh")?;
        fs::write(&files[1].0, "new preview")?;
        // Simulate a staged record disappearing after preflight.
        let error = publish_all(stage.path(), &files).unwrap_err();
        assert!(error
            .to_string()
            .contains(&files[2].1.display().to_string()));
        fs::create_dir(&files[1].1)?;
        let error = publish_all(stage.path(), &files).unwrap_err();
        assert!(error
            .to_string()
            .contains(&files[1].1.display().to_string()));
        fs::remove_dir(&files[1].1)?;
        assert_eq!(fs::read_to_string(&files[0].1)?, "old mesh");
        assert!(!files[1].1.exists());
        Ok(())
    }

    #[test]
    fn single_part() {
        let json = br#"{"ok":true,"parts":{"part":{}}}"#;
        check_result(true, json, b"").unwrap();
        assert!(check_result(false, json, b"failed").is_err());
    }

    #[test]
    fn rejects_ambiguous_or_missing_parts() {
        let json = br#"{"ok":true,"parts":{"slot":{},"body":{}}}"#;
        let error = check_result(true, json, b"").unwrap_err().to_string();
        assert!(error.contains("2 parts (body, slot)"), "{error}");
        assert!(
            error.contains("Prefix") && error.contains("`_`") && error.contains("_slot = ..."),
            "{error}"
        );
        assert!(check_result(true, br#"{"ok":true,"parts":{}}"#, b"").is_err());
        assert!(check_result(true, b"invalid", b"").is_err());
    }

    #[test]
    fn reports_sculta_errors() {
        for success in [true, false] {
            let err =
                check_result(success, br#"{"ok":false,"error":"bad script"}"#, b"").unwrap_err();
            assert!(err.to_string().contains("bad script"));
        }
        assert!(check_result(false, b"", b"bad flag")
            .unwrap_err()
            .to_string()
            .contains("bad flag"));
    }

    #[test]
    fn cache_requires_unchanged_inputs_and_all_outputs() -> Result<()> {
        if manifest::find_sculta().is_err() && std::env::var_os("CUB3D_SCULTA_BIN").is_none() {
            eprintln!("Skipping Sculta integration test because sculta is unavailable");
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        manifest::init(root, false)?;
        let path = root.join("cub3d.toml");
        let mut project = ProjectManifest::load(&path)?;
        project.outputs.passthrough.push("extra/part.stl".into());
        fs::write(&path, toml::to_string(&project)?)?;
        let mesh = root.join(&project.outputs.mesh);
        let preview = root.join(&project.outputs.preview);
        let extra = root.join("extra/part.stl");
        let record = root.join("out/build-manifest.json");
        let rebuild = |force| build(Some(&path), force);
        assert!(!rebuild(false)?.cached);
        let snapshot = || {
            [&mesh, &preview, &extra, &record]
                .into_iter()
                .map(|file| Ok((file.metadata()?.modified()?, fs::read(file)?)))
                .collect::<io::Result<Vec<_>>>()
        };
        let before = snapshot()?;
        assert!(rebuild(false)?.cached);
        assert_eq!(snapshot()?, before);
        assert!(!rebuild(true)?.cached);
        assert_ne!(fs::read(&record)?, before[3].1); // fresh staging path in command

        fs::write(root.join(project.source.entry), "part = box(12, 13, 14)\n")?;
        assert!(!rebuild(false)?.cached);
        assert_ne!(fs::read(&mesh)?, before[0].1);
        fs::remove_file(&mesh)?;
        assert!(!rebuild(false)?.cached);
        assert!(mesh.is_file());
        for output in [&preview, &extra] {
            fs::write(output, b"tampered")?;
            assert!(!rebuild(false)?.cached);
            assert_ne!(fs::read(output)?, b"tampered");
        }
        let mut legacy: Value = serde_json::from_slice(&fs::read(&record)?)?;
        assert_eq!(
            legacy["passthrough_sha256"]["extra/part.stl"],
            manifest::sha256(&extra)?
        );
        legacy.as_object_mut().unwrap().remove("passthrough_sha256");
        fs::write(&record, serde_json::to_vec(&legacy)?)?;
        assert!(!rebuild(false)?.cached);
        fs::write(&record, b"bad json")?;
        assert!(!rebuild(false)?.cached);
        assert!(rebuild(false)?.cached);
        Ok(())
    }

    #[test]
    fn detects_swapped_build_artifacts() -> Result<()> {
        if manifest::find_sculta().is_err() && std::env::var_os("CUB3D_SCULTA_BIN").is_none() {
            eprintln!("Skipping Sculta integration test because sculta is unavailable");
            return Ok(());
        }
        use crate::{diagnostics::VerificationReport, verify::check_provenance};
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        manifest::init(root, false)?;
        let path = root.join("cub3d.toml");
        let project = ProjectManifest::load(&path)?;
        let mesh = root.join(&project.outputs.mesh);
        let preview = root.join(&project.outputs.preview);
        let record = root.join("out/build-manifest.json");
        let checks = || -> Result<Vec<_>> {
            let mut report = VerificationReport::new(&project);
            check_provenance(root, &project, &mut report)?;
            Ok(report
                .failures
                .into_iter()
                .map(|failure| failure.check)
                .collect())
        };
        build(Some(&path), false)?;
        let old_mesh = fs::read(&mesh)?;
        let old_preview = fs::read(&preview)?;
        fs::write(root.join(&project.source.entry), "part = box(10, 10, 10)\n")?;
        build(Some(&path), false)?;
        assert!(checks()?.is_empty());
        fs::write(mesh, old_mesh)?;
        assert_eq!(checks()?, ["provenance_mesh_hash"]);
        fs::write(preview, old_preview)?;
        assert_eq!(
            checks()?,
            ["provenance_mesh_hash", "provenance_preview_hash"]
        );
        let mut legacy: Value = serde_json::from_slice(&fs::read(&record)?)?;
        let fields = legacy.as_object_mut().unwrap();
        fields.remove("passthrough_sha256");
        fields.remove("mesh_sha256");
        fields.remove("preview_sha256");
        fs::write(&record, serde_json::to_vec(&legacy)?)?;
        assert!(checks()?.is_empty());
        fs::remove_file(record)?;
        assert!(checks()?.is_empty());
        Ok(())
    }

    #[test]
    fn build_preserves_previous_outputs_on_failure() -> Result<()> {
        if manifest::find_sculta().is_err() && std::env::var_os("CUB3D_SCULTA_BIN").is_none() {
            eprintln!("Skipping Sculta integration test because sculta is unavailable");
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("test project");
        manifest::init(&root, false)?;
        let path = root.join("cub3d.toml");
        let source = root.join("src/part.pipe");
        let mesh = root.join("out/part.3mf");
        let preview = root.join("out/preview.png");
        let record = root.join("out/build-manifest.json");
        let lock = root.join("cub3d.lock");
        let mut pin = Lockfile::pinned();
        pin.sculta_commit = "a".repeat(40);
        fs::write(&lock, toml::to_string(&pin)?)?;
        build(Some(&path), false)?;
        assert!(mesh.metadata()?.len() > 0);
        assert!(preview.metadata()?.len() > 0);
        let provenance: BuildManifest = serde_json::from_slice(&fs::read(&record)?)?;
        assert_eq!(provenance.input_sha256, manifest::sha256(&source)?);
        assert_eq!(provenance.sculta_commit, pin.sculta_commit);

        fs::remove_file(&lock)?;
        let mut project = ProjectManifest::load(&path)?;
        project.outputs.passthrough.push("extra/part.stl".into());
        fs::write(&path, toml::to_string(&project)?)?;
        build(Some(&path), false)?;
        let provenance: BuildManifest = serde_json::from_slice(&fs::read(&record)?)?;
        assert_eq!(provenance.sculta_commit, Lockfile::pinned().sculta_commit);
        assert_eq!(provenance.artifacts, project.outputs);
        assert!(!lock.exists());
        let extra = root.join("extra/part.stl");
        assert!(extra.metadata()?.len() > 0);
        let snapshot = || {
            [&mesh, &preview, &record, &extra]
                .map(fs::read)
                .into_iter()
                .collect::<io::Result<Vec<_>>>()
        };
        let previous = snapshot()?;
        #[cfg(windows)]
        {
            fs::write(&source, "part = box(41, 25, 15)")?;
            let original = preview.metadata()?.permissions();
            let mut readonly = original.clone();
            readonly.set_readonly(true);
            fs::set_permissions(&preview, readonly)?;
            let result = build(Some(&path), false);
            fs::set_permissions(&preview, original)?;
            assert!(result.unwrap_err().to_string().contains("cannot publish"));
            assert_eq!(snapshot()?, previous);
            assert_eq!(fs::read_dir(root.join("out"))?.count(), 3);
        }
        fs::write(&source, "part = box(")?;
        assert!(build(Some(&path), false).is_err());
        assert_eq!(snapshot()?, previous);
        fs::write(&source, "a = box(1, 2, 3)\nb = box(4, 5, 6)\n")?;
        let err = build(Some(&path), false).unwrap_err();
        assert!(
            err.to_string().starts_with("Sculta reported 2 parts"),
            "{err}"
        );
        assert_eq!(snapshot()?, previous);
        assert_eq!(fs::read_dir(root.join("out"))?.count(), 3);
        Ok(())
    }

    #[test]
    fn game_glb_build_tracks_recipe_units() -> Result<()> {
        if manifest::find_sculta().is_err() && std::env::var_os("CUB3D_SCULTA_BIN").is_none() {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        manifest::init(root, false)?;
        let path = root.join("cub3d.toml");
        let mut p = ProjectManifest::load(&path)?;
        p.project.profile = "game".into();
        p.outputs.mesh = "out/part.glb".into();
        p.verify.bbox_mm = None;
        p.verify.volume_mm3 = None;
        p.verify.expected_components = None;
        p.verify.require_normals = Some(true);
        for (units, scale) in [("mm", 0.001), ("m", 1.)] {
            p.project.units = units.into();
            p.verify.bbox_m = Some(manifest::Measurement {
                target: [40., 15., 25.].map(|v| v * scale),
                tolerance: [1e-6; 3],
            });
            fs::write(&path, toml::to_string(&p)?)?;
            assert!(!build(Some(&path), false)?.cached);
            crate::verify::verify_project(&path, true)?;
            assert!(build(Some(&path), false)?.cached);
        }
        Ok(())
    }
}
