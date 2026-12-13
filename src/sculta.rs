use std::{fs, io, path::Path, process::Command};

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

pub fn build(manifest: Option<&Path>) -> Result<Outputs> {
    let path = std::path::absolute(manifest.unwrap_or(Path::new("cub3d.toml")))?;
    let project = ProjectManifest::load(&path)?;
    let root = path.parent().context("manifest has no parent")?;
    let source = root.join(project.source.entry);
    let outputs = project.outputs;
    let mesh = root.join(&outputs.mesh);
    let preview = root.join(&outputs.preview);
    ensure!(
        mesh.extension().is_some_and(|ext| ext == "3mf"),
        "outputs.mesh must end in .3mf"
    );
    ensure!(
        preview.extension().is_some_and(|ext| ext == "png"),
        "outputs.preview must end in .png"
    );

    let lock = root.join("cub3d.lock");
    let pin = if lock.try_exists()? {
        Lockfile::load(&lock)?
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
    let version = manifest::sculta_version(&bin)?;
    let input_sha256 = manifest::sha256(&source)?;
    let sculta_binary_sha256 = manifest::sha256(&bin)?;

    let parent = mesh.parent().context("mesh has no parent")?;
    fs::create_dir_all(parent)?;
    let stage = tempdir_in(parent)?;
    let staged_mesh = stage.path().join("part.3mf");
    let staged_preview = stage.path().join("preview.png");
    let mut cmd = Command::new(&bin);
    cmd.args([
        "eval", "--strict", "--unit", "mm", "--no-fs", "--json", "--out",
    ])
    .arg(&staged_mesh)
    .arg("--render")
    .arg(&staged_preview)
    .args(["--view", "quad", "--size", "1200"]);

    let mut files = vec![
        (staged_mesh.clone(), mesh),
        (staged_preview.clone(), preview),
    ];
    for (index, export) in outputs.passthrough.iter().enumerate() {
        let staged = stage
            .path()
            .join(format!("export-{index}"))
            .with_extension(export.extension().context("export has no extension")?);
        cmd.arg("--out").arg(&staged);
        files.push((staged, root.join(export)));
    }
    cmd.arg(&source);
    let command = std::iter::once(cmd.get_program())
        .chain(cmd.get_args())
        .map(|arg| {
            arg.to_str()
                .context("cannot record non-UTF-8 command argument")
                .map(str::to_owned)
        })
        .collect::<Result<Vec<_>>>()?;
    let result = cmd
        .output()
        .with_context(|| format!("cannot run {}", bin.display()))?;
    check_result(result.status.success(), &result.stdout, &result.stderr)
        .map_err(|err| anyhow::anyhow!("sculta eval ({}): {err}", result.status))?;

    let record = BuildManifest {
        input_sha256,
        mesh_sha256: Some(manifest::sha256(&staged_mesh)?),
        preview_sha256: Some(manifest::sha256(&staged_preview)?),
        sculta_binary: bin,
        sculta_version: version,
        sculta_binary_sha256,
        sculta_commit: pin.sculta_commit,
        command,
        artifacts: outputs,
        preview_provenance:
            "Sculta's source-scene preview is a visual aid, not an independent mesh certification."
                .into(),
    };
    let staged_record = stage.path().join("build-manifest.json");
    fs::write(&staged_record, serde_json::to_vec_pretty(&record)?)?;
    files.push((staged_record, root.join("out/build-manifest.json")));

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
        fs::create_dir_all(destination.parent().context("output has no parent")?)?;
    }
    for (staged, destination) in files {
        publish(&staged, &destination)
            .with_context(|| format!("cannot publish {}", destination.display()))?;
    }
    Ok(record.artifacts)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        build(Some(&path))?;
        let old_mesh = fs::read(&mesh)?;
        let old_preview = fs::read(&preview)?;
        fs::write(root.join(&project.source.entry), "part = box(10, 10, 10)\n")?;
        build(Some(&path))?;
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
        build(Some(&path))?;
        assert!(mesh.metadata()?.len() > 0);
        assert!(preview.metadata()?.len() > 0);
        let provenance: BuildManifest = serde_json::from_slice(&fs::read(&record)?)?;
        assert_eq!(provenance.input_sha256, manifest::sha256(&source)?);
        assert_eq!(provenance.sculta_commit, pin.sculta_commit);

        fs::remove_file(&lock)?;
        let mut project = ProjectManifest::load(&path)?;
        project.outputs.passthrough.push("extra/part.stl".into());
        fs::write(&path, toml::to_string(&project)?)?;
        build(Some(&path))?;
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
        fs::write(&source, "part = box(")?;
        assert!(build(Some(&path)).is_err());
        assert_eq!(snapshot()?, previous);
        fs::write(&source, "a = box(1, 2, 3)\nb = box(4, 5, 6)\n")?;
        let err = build(Some(&path)).unwrap_err();
        assert!(err.to_string().contains("2 parts"), "{err}");
        assert_eq!(snapshot()?, previous);
        assert_eq!(fs::read_dir(root.join("out"))?.count(), 3);
        Ok(())
    }
}
