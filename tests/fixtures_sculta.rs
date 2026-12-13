use anyhow::Result;
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn check_fixture(name: &str) -> Result<()> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    for file in ["cub3d.toml", "src/part.pipe"] {
        fs::copy(fixture.join(file), root.join(file))?;
    }

    if fixture.join("cub3d.lock").exists() {
        fs::copy(fixture.join("cub3d.lock"), root.join("cub3d.lock"))?;
    }

    let run = |args: &[&str]| -> Result<Vec<u8>> {
        let output = Command::new(env!("CARGO_BIN_EXE_cub3d"))
            .current_dir(root)
            .args(args)
            .output()?;
        assert!(output.status.success(), "{name} {args:?}: {output:?}");
        Ok(output.stdout)
    };
    if name == "game-bracket" {
        run(&["doctor"])?;
    }
    run(&["build"])?;
    let report: Value = serde_json::from_slice(&run(&["verify", "--json"])?)?;
    assert_eq!(report["status"], "pass", "{report}");
    let saved: Value = serde_json::from_slice(&fs::read(root.join("out/verification.json"))?)?;
    assert_eq!(saved, report);
    let preview = fs::metadata(root.join("out/preview.png"))?;
    assert!(preview.is_file() && preview.len() > 0);
    if name == "game-bracket" {
        assert_eq!(report["profile"], "game");
        let record = root.join("out/build-manifest.json");
        let provenance: Value = serde_json::from_slice(&fs::read(&record)?)?;
        assert_eq!(provenance["hullyeah_version"], "hullyeah 0.4.0");
        assert_eq!(
            provenance["hullyeah_commit"],
            "da43dee73d5c20b9f2c15b2b71158d02223973be"
        );
        assert!(provenance["condition_command"]
            .as_array()
            .unwrap()
            .contains(&Value::from("--render")));
        assert!(String::from_utf8(run(&["build"])?)?.contains("cached"));

        // Change only inline code, then only the script contents.
        let manifest = root.join("cub3d.toml");
        let original = fs::read_to_string(&manifest)?;
        fs::write(&manifest, original.replace("angle=45", "angle=40"))?;
        assert!(!String::from_utf8(run(&["build"])?)?.contains("cached"));
        let script = root.join("src/condition.hull");
        fs::write(&script, "fix_normals()")?;
        fs::write(
            &manifest,
            original.replace("inline =", "script = 'src/condition.hull'\ninline ="),
        )?;
        run(&["build"])?;
        let snapshot = || -> std::io::Result<_> {
            [
                root.join("out/part.glb"),
                root.join("out/preview.png"),
                record.clone(),
            ]
            .iter()
            .map(fs::read)
            .collect::<std::io::Result<Vec<_>>>()
        };
        let before = snapshot()?;
        fs::write(script, "invalid_operation()")?;
        let failure = Command::new(env!("CARGO_BIN_EXE_cub3d"))
            .current_dir(root)
            .arg("build")
            .output()?;
        assert!(!failure.status.success());
        assert!(String::from_utf8_lossy(&failure.stderr).contains("invalid_operation"));
        assert_eq!(snapshot()?, before);
    }
    Ok(())
}

#[test]
fn asymmetric_block() -> Result<()> {
    check_fixture("asymmetric-block")
}

#[test]
fn bracket_hole() -> Result<()> {
    check_fixture("bracket-hole")
}

#[test]
fn hollow_tube() -> Result<()> {
    check_fixture("hollow-tube")
}

#[test]
fn game_bracket() -> Result<()> {
    let cargo_bin = std::env::var_os("USERPROFILE")
        .map(|home| Path::new(&home).join(".cargo/bin/hullyeah.exe"));
    if std::env::var_os("CUB3D_HULLYEAH_BIN").is_none()
        && !cargo_bin.is_some_and(|bin| bin.is_file())
        && Command::new("hullyeah")
            .arg("--version")
            .output()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        eprintln!("Skipping game-bracket because hullyeah is unavailable");
        return Ok(());
    }
    check_fixture("game-bracket")
}
