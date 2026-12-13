use serde_json::{json, Value};
use std::{fs, process::Command};

#[test]
fn doctor_requires_a_project_to_update_lock() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for args in [
        vec!["--update-lock"],
        vec!["--update-lock", "--manifest", "missing.toml"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cub3d"))
            .current_dir(dir.path())
            .arg("doctor")
            .args(args)
            .output()?;
        assert!(!output.status.success());
        let message = String::from_utf8(output.stderr)?;
        assert!(
            message.contains("cub3d init") && message.contains("--manifest"),
            "{message}"
        );
        assert!(!dir.path().join("cub3d.lock").exists());
    }
    Ok(())
}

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
    let missing = run(&["build"]);
    assert!(!missing.status.success());
    let message = String::from_utf8(missing.stderr)?;
    assert!(message.contains("cd") && message.contains("--manifest <path>"));
    for args in [["init"], ["build"]] {
        let output = run(&args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if args == ["init"] {
            assert!(String::from_utf8_lossy(&output.stdout).contains("Next: cub3d build"));
        }
        if args == ["build"]
            && stderr.contains("sculta missing from PATH and no CUB3D_SCULTA_BIN set")
        {
            eprintln!("Skipping Sculta integration test because sculta is unavailable");
            return Ok(());
        }
        assert!(output.status.success(), "{stderr}");
    }
    let cached = run(&["build"]);
    assert!(cached.status.success(), "{cached:?}");
    assert_eq!(
        String::from_utf8(cached.stdout)?.trim(),
        "Up to date (cached): out/part.3mf and out/preview.png"
    );
    let lock = root.join("cub3d.lock");
    let original = fs::read_to_string(&lock)?;
    fs::write(
        &lock,
        original.replace("rust_toolchain = \"", "rust_toolchain = \"old-"),
    )?;
    let mismatch = run(&["build"]);
    assert!(mismatch.status.success());
    assert_eq!(String::from_utf8(mismatch.stderr)?.trim(), "Warning: cub3d.lock pins differ from supported toolchain pins; run 'cub3d doctor' for details.");
    fs::write(lock, original)?;
    let forced = run(&["build", "--force"]);
    assert!(forced.status.success(), "{forced:?}");
    assert!(String::from_utf8(forced.stdout)?.starts_with("Built "));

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

    let inspection = Command::new(env!("CARGO_BIN_EXE_cub3d"))
        .current_dir(root.join("out"))
        .args(["inspect", "part.3mf", "--json"])
        .output()?;
    assert!(inspection.status.success(), "{inspection:?}");
    let inspected: Value = serde_json::from_slice(&inspection.stdout)?;
    assert_eq!(inspected["stats"], pass["stats"]);

    let sheet = run(&[
        "sheet",
        "out/part.3mf",
        "--out",
        "renders/sheet.png",
        "--size",
        "512",
    ]);
    assert!(sheet.status.success(), "{sheet:?}");
    assert_eq!(
        String::from_utf8(sheet.stdout)?.trim(),
        "Wrote renders/sheet.png"
    );
    let mesh = root.join("out/part.3mf");
    let before = fs::read(&mesh)?;
    let overwrite = run(&[
        "sheet",
        "out/part.3mf",
        "--out",
        "./out/./part.3mf",
        "--size",
        "256",
    ]);
    assert!(!overwrite.status.success());
    assert!(String::from_utf8(overwrite.stderr)?.contains("overwrite the input mesh"));
    assert_eq!(fs::read(mesh)?, before);
    assert!(fs::read(root.join("renders/sheet.png"))?.starts_with(b"\x89PNG\r\n\x1a\n"));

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
    let inspection = run(&["inspect", "out/part.3mf"]);
    assert!(!inspection.status.success());
    assert!(String::from_utf8(inspection.stderr)?.contains("part.3mf"));
    let invalid = verify(false)?;
    assert_eq!(invalid["failures"][0]["check"], "3mf");
    assert_eq!(invalid["failures"][1]["check"], "provenance_mesh_hash");

    fs::remove_file(root.join("out/part.3mf"))?;
    fs::remove_file(root.join("out/preview.png"))?;
    let preview = "previews/nested/custom.png";
    fs::write(
        &manifest,
        fs::read_to_string(&manifest)?.replace("out/preview.png", preview),
    )?;
    let missing = verify(false)?;
    for check in ["provenance_mesh_hash", "provenance_preview_hash"] {
        assert!(missing["failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["check"] == check
                && f["actual"] == "missing"
                && f["suggestion"].as_str().unwrap().contains(preview)));
    }
    Ok(())
}

#[test]
fn json_errors_survive_missing_inputs_and_blocked_report_path() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cub3d"))
            .current_dir(dir.path())
            .args(args)
            .output()
    };
    let failure = |args: &[&str]| -> anyhow::Result<Value> {
        let output = run(args)?;
        assert!(!output.status.success());
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let error = failure(&["inspect", "--json", "missing.glb"])?;
    assert_eq!(error["ok"], false);
    assert!(error["error"].as_str().unwrap().contains("missing.glb"));
    let report = failure(&["verify", "--json"])?;
    assert_eq!(report["status"], "fail");
    assert_eq!(report["failures"][0]["check"], "manifest");
    assert!(run(&["init"])?.status.success());
    fs::write(dir.path().join("out"), "blocked")?;
    let report = failure(&["verify", "--json"])?;
    assert_eq!(report["status"], "fail");
    assert_eq!(report["failures"][0]["check"], "3mf");
    Ok(())
}

#[test]
fn doctor_rejects_invalid_optional_hullyeah_overrides() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let exe = env!("CARGO_BIN_EXE_cub3d");
    for (path, message) in [
        (dir.path().join("missing"), "not a file"),
        (dir.path().to_owned(), "not a file"),
        (exe.into(), "expected hullyeah 0.4.0"),
    ] {
        let output = Command::new(exe)
            .current_dir(dir.path())
            .arg("doctor")
            .env("CUB3D_HULLYEAH_BIN", path)
            .output()?;
        let stderr = String::from_utf8(output.stderr)?;
        if stderr.contains("sculta missing from PATH and no CUB3D_SCULTA_BIN set") {
            return Ok(());
        }
        assert!(
            !output.status.success() && stderr.contains(message),
            "{stderr}"
        );
    }
    Ok(())
}

#[test]
fn viewer_announces_url_before_autobuild() -> anyhow::Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;
    let dir = tempfile::tempdir()?;
    let mut cli = Command::new(env!("CARGO_BIN_EXE_cub3d"));
    cli.current_dir(dir.path());
    let init = cli.args(["init", "--dir", "new project"]).output()?;
    assert!(String::from_utf8(init.stdout)?.contains(r#"Next: cd "new project" && cub3d build"#));
    let mut child = Command::new(env!("CARGO_BIN_EXE_cub3d"))
        .current_dir(dir.path().join("new project"))
        .args(["view", "--no-open", "--port", "0"])
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> anyhow::Result<()> {
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        output.read_line(&mut line)?;
        let addr = line
            .trim()
            .strip_prefix("Cub3D Viewer: http://")
            .ok_or_else(|| anyhow::anyhow!("unexpected first line {line:?}"))?;
        let mut client = std::net::TcpStream::connect(addr)?;
        client.set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
        write!(client, "GET /api/state HTTP/1.1\r\nHost: {addr}\r\n\r\n")?;
        let mut response = String::new();
        client.read_to_string(&mut response)?;
        anyhow::ensure!(response.starts_with("HTTP/1.1 200"));
        Ok(())
    })();
    let _ = child.kill();
    child.wait()?;
    result
}
