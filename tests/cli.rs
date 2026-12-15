use anyhow::Result;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Command, Output, Stdio},
    time::Duration,
};

const BIN: &str = env!("CARGO_BIN_EXE_cub3d");

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn report(dir: &Path, args: &[&str], success: bool) -> Value {
    let out = Command::new(BIN)
        .args(args)
        .arg("--json")
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(out.status.success(), success, "{args:?} {out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    if !success {
        assert_eq!(value["schema_version"], "cub3d.error.v1");
        assert_eq!(value["ok"], false);
        assert!(value["error"]["code"].is_string());
        assert!(value["error"]["message"].is_string());
    }
    value
}

#[test]
fn inspect_fixture_matrix() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, triangles, open) in [
        ("triangle", 1, 3),
        ("asymmetric-object", 4, 0),
        ("open-edges", 2, 4),
        ("textured-pbr", 2, 4),
        ("transparent-material", 2, 4),
        ("animated-character", 2, 4),
        ("morph-targets", 2, 4),
    ] {
        let path = format!("{}/fixtures/{name}.glb", env!("CARGO_MANIFEST_DIR"));
        let data = fs::read(&path)?;
        let r = report(dir.path(), &["inspect", &path], true);
        assert_eq!(r["schema_version"], "cub3d.diagnostics.v1");
        assert_eq!(r["sha256"], format!("{:x}", Sha256::digest(&data)));
        assert_eq!(
            r["coordinates"],
            json!({"unit":"m","up":"Y","space":"world","handedness":"right"})
        );
        assert_eq!(r["bounds"]["unit"], "m");
        assert_eq!(r["bounds"]["up"], "Y");
        assert_eq!(r["stats"]["triangles"], triangles);
        assert_eq!(r["stats"]["open_edges"], open);
        assert_eq!(r["stats"], r["primitives"][0]["stats"]);
        assert_eq!(r["stats"], r["meshes"][0]["stats"]);
        assert_eq!(r["welding"], "per-primitive");
        assert_eq!(r["analysis"]["animation"], "unsupported");
        let partial = matches!(name, "animated-character" | "morph-targets");
        assert_eq!(
            r["analysis"]["geometry"],
            if partial { "partial" } else { "complete" }
        );
        let material = matches!(name, "textured-pbr" | "transparent-material");
        assert_eq!(
            r["analysis"]["materials"],
            if material { "partial" } else { "unsupported" }
        );
        let len = u32::from_le_bytes(data[12..16].try_into()?) as usize;
        let doc: Value = serde_json::from_slice(&data[20..20 + len])?;
        assert!(!doc.to_string().contains("\"uri\""));
        match name {
            "asymmetric-object" => assert_eq!(r["bounds"]["max"], json!([3.0, 2.0, 1.0])),
            "textured-pbr" => {
                assert_eq!(r["glb"]["has_uvs"], true);
                assert_eq!(r["glb"]["has_normals"], true);
                assert_eq!(
                    doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["index"],
                    0
                );
                let view = doc["images"][0]["bufferView"].as_u64().unwrap() as usize;
                let offset =
                    28 + len + doc["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize;
                let mut reader = png::Decoder::new(&data[offset..]).read_info()?;
                assert_eq!(reader.next_frame(&mut [0; 12])?.width, 2);
            }
            "transparent-material" => {
                assert_eq!(doc["materials"][0]["alphaMode"], "BLEND");
                assert!(
                    doc["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"][3]
                        .as_f64()
                        .unwrap()
                        < 1.
                );
            }
            "animated-character" => {
                assert_eq!(r["glb"]["animation_count"], 1);
                assert_eq!(r["glb"]["skin_count"], 1);
                assert_eq!(doc["skins"][0]["joints"], json!([1, 2]));
                assert!(doc["skins"][0]["inverseBindMatrices"].is_number());
                assert_eq!(doc["animations"][0]["channels"][0]["sampler"], 0);
                assert!(doc["animations"][0]["samplers"][0]["output"].is_number());
            }
            "morph-targets" => {
                assert_eq!(r["glb"]["morph_target_count"], 2);
                assert_eq!(doc["meshes"][0]["weights"].as_array().unwrap().len(), 2);
            }
            _ => (),
        }
    }
    Ok(())
}

#[test]
fn malformed_and_text_channels() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::copy("fixtures/malformed.glb", dir.path().join("bad.glb"))?;
    let args = ["inspect", "bad.glb"];
    assert_eq!(
        report(dir.path(), &args, false)["error"]["code"],
        "invalid_asset"
    );
    let out = run(dir.path(), &args);
    assert!(!out.status.success() && out.stdout.is_empty() && !out.stderr.is_empty());
    fs::copy("fixtures/open-edges.glb", dir.path().join("open.glb"))?;
    let out = run(dir.path(), &["inspect", "open.glb"]);
    assert!(out.status.success() && out.stderr.is_empty());
    assert!(String::from_utf8(out.stdout)?.contains("4 open edges"));
    Ok(())
}

#[test]
fn sheet_png_and_no_overwrite() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::copy(
        "fixtures/asymmetric-object.glb",
        dir.path().join("model.glb"),
    )?;
    let args = [
        "sheet",
        "model.glb",
        "--size",
        "256",
        "--out",
        "out/sheet.png",
    ];
    report(dir.path(), &args, true);
    let path = dir.path().join("out/sheet.png");
    let bytes = fs::read(&path)?;
    let mut reader = png::Decoder::new(&bytes[..]).read_info()?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let output = reader.next_frame(&mut pixels)?;
    assert_eq!((output.width, output.height), (256, 256));
    assert!(pixels.as_chunks::<3>().0.iter().any(|rgb| rgb[2] > 150));
    fs::write(&path, b"keep")?;
    report(dir.path(), &args, false);
    assert_eq!(fs::read(path)?, b"keep");
    Ok(())
}

#[test]
fn workspace_and_doctor() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let d = report(root, &["doctor"], true);
    assert_eq!(d["capabilities"]["studio"], "B");
    assert!(d["manifest"].is_null());
    assert_eq!(d["os"], std::env::consts::OS);
    assert!(d["rust"].as_str().unwrap().starts_with("rustc "));
    for browser in ["edge", "chrome"] {
        assert!(d["browsers"][browser].is_boolean());
    }
    report(root, &["init"], true);
    let file = root.join("cub3d.toml");
    assert_eq!(fs::read_to_string(&file)?, "schema_version = 1\n");
    report(root, &["init"], false);
    fs::write(&file, include_str!("../contracts/workspace.v1.toml"))?;
    assert_eq!(report(root, &["doctor"], true)["manifest"], "cub3d.toml");
    fs::write(
        &file,
        "schema_version = 1\n[outputs]\ndirectory = '../outside'",
    )?;
    report(root, &["doctor"], false);
    fs::write(&file, "schema_version = 2")?;
    assert_eq!(
        report(root, &["doctor"], false)["error"]["code"],
        "unsupported_schema"
    );
    fs::write(&file, include_str!("../contracts/workspace.legacy.toml"))?;
    for cmd in ["doctor", "init", "view"] {
        let e = report(root, &[cmd], false);
        assert_eq!(e["error"]["code"], "legacy_manifest");
        for text in ["v0.2.2", "legacy/v0.2-cad"] {
            assert!(e["error"]["message"].as_str().unwrap().contains(text));
        }
    }
    assert_eq!(
        fs::read_to_string(file)?,
        include_str!("../contracts/workspace.legacy.toml")
    );
    Ok(())
}

#[test]
fn capture_validation_and_stage_rejection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let e = report(
        dir.path(),
        &["capture", "model.glb", "--out", "captures"],
        false,
    );
    assert_eq!(e["error"]["code"], "invalid_asset");
    assert!(!dir.path().join("captures").exists());
    for args in [
        &["view", "--stage", "http://example.org:80"][..],
        &[
            "capture",
            "--stage",
            "http://example.org:80",
            "--out",
            "out",
        ],
        &["capture", "--out", "out"],
        &[
            "capture",
            "model.glb",
            "--stage",
            "http://localhost:1234",
            "--out",
            "out",
        ],
        &["capture", "model.glb", "--out", "out", "--width", "0"],
        &["capture", "model.glb", "--out", "out", "--height", "4097"],
        &["capture", "model.glb", "--out", "out", "--bg", "blue"],
        &["capture", "model.glb", "--out", "out", "--seed", "-1"],
        &["capture", "model.glb", "--out", "out", "--warmup", "121"],
    ] {
        let e = report(dir.path(), args, false);
        assert_eq!(e["error"]["code"], "invalid_arguments");
    }
    fs::copy("fixtures/malformed.glb", dir.path().join("bad.glb"))?;
    fs::copy("fixtures/triangle.glb", dir.path().join("model.glb"))?;
    for (asset, out, code) in [
        ("bad.glb", "out", "invalid_asset"),
        ("model.glb", "../escape", "unsafe_output"),
        ("model.glb", "model.glb", "unsafe_output"),
        ("model.glb", "out", "browser_not_found"),
    ] {
        let result = Command::new(BIN)
            .current_dir(dir.path())
            .env("CUB3D_BROWSER_BIN", dir.path().join("missing.exe"))
            .args(["capture", asset, "--out", out, "--json"])
            .output()?;
        assert!(!result.status.success() && result.stderr.is_empty());
        let error: Value = serde_json::from_slice(&result.stdout)?;
        assert_eq!(error["schema_version"], "cub3d.error.v1");
        assert_eq!(error["error"]["code"], code);
    }
    assert!(!dir.path().join("out").exists());
    Ok(())
}

#[test]
fn view_startup_is_stderr_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut child = Command::new(BIN)
        .args(["view", "--port", "0", "--no-open"])
        .current_dir(dir.path())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    let result = (|| -> Result<()> {
        stderr.read_line(&mut line)?;
        let addr = line
            .trim()
            .strip_prefix("Cub3D Studio: http://")
            .unwrap_or_default();
        let mut stream = TcpStream::connect(addr)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(stream, "GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n")?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response)?;
        anyhow::ensure!(response.ends_with(include_bytes!("../src/studio_dist/index.html")));
        Ok(())
    })();
    let _ = child.kill();
    assert!(child.wait_with_output()?.stdout.is_empty());
    result
}
