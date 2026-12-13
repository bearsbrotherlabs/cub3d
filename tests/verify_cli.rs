use serde_json::{json, Value};
use std::{fs, process::Command};

#[test]
fn starter_with_real_sculta() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cub3d"))
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    };
    for args in [["init"], ["build"]] {
        let output = run(&args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if args == ["build"]
            && stderr.contains("sculta missing from PATH and no CUB3D_SCULTA_BIN set")
        {
            eprintln!("Skipping Sculta integration test because sculta is unavailable");
            return Ok(());
        }
        assert!(output.status.success(), "{stderr}");
    }
    let report_path = root.join("out/verification.json");
    let verify = |success: bool| -> anyhow::Result<Value> {
        let output = run(&["verify", "--json"]);
        assert_eq!(output.status.success(), success, "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(
            report,
            serde_json::from_slice::<Value>(&fs::read(&report_path)?)?
        );
        assert_eq!(report["status"], if success { "pass" } else { "fail" });
        Ok(report)
    };
    let pass = verify(true)?;
    assert_eq!(pass["profile"], "mesh_basic");
    assert_eq!(pass["artifact"], "out/part.3mf");
    assert_eq!(pass["preview"], "out/preview.png");
    assert_eq!(pass["stats"]["bbox_size_mm"], json!([40., 25., 15.]));
    assert_eq!(pass["stats"]["shell_volumes_mm3"], json!([15000.]));
    assert_eq!(pass["failures"], json!([]));

    let manifest = root.join("cub3d.toml");
    fs::write(
        &manifest,
        fs::read_to_string(&manifest)?.replace("40.0", "41.0"),
    )?;
    let fail = verify(false)?;
    assert_eq!(fail["failures"][0]["check"], "bbox_mm");
    let human = run(&["verify"]);
    assert!(!human.status.success());
    assert!(String::from_utf8(human.stdout)?.contains("bbox_mm"));

    fs::write(root.join("out/part.3mf"), b"invalid archive")?;
    let invalid = verify(false)?;
    assert_eq!(invalid["failures"][0]["check"], "3mf");
    assert_eq!(invalid["failures"][1]["check"], "provenance_mesh_hash");
    Ok(())
}
