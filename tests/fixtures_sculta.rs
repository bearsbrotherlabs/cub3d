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

    let run = |args: &[&str]| -> Result<Vec<u8>> {
        let output = Command::new(env!("CARGO_BIN_EXE_cub3d"))
            .current_dir(root)
            .args(args)
            .output()?;
        assert!(output.status.success(), "{name} {args:?}: {output:?}");
        Ok(output.stdout)
    };
    run(&["build"])?;
    let report: Value = serde_json::from_slice(&run(&["verify", "--json"])?)?;
    assert_eq!(report["status"], "pass", "{report}");
    let saved: Value = serde_json::from_slice(&fs::read(root.join("out/verification.json"))?)?;
    assert_eq!(saved, report);
    let preview = fs::metadata(root.join("out/preview.png"))?;
    assert!(preview.is_file() && preview.len() > 0);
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
