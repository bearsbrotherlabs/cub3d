mod support;
use anyhow::Result;
use cub3d::{
    capture::{Background, CaptureArgs, Job, Session},
    config,
};
use serde_json::Value;
use std::{fs, path::Path, process::Command};
use support::Site;

fn verify(dir: &Path, text: &str, mode: &str) -> Result<Value> {
    assert_eq!(fs::read_to_string(dir.join("capture.json"))?, text);
    let report: Value = serde_json::from_str(text)?;
    assert_eq!(report["schema_version"], "cub3d.capture.v1");
    assert_eq!(report["provenance"]["protocol"], "cub3d.stage.v1");
    assert_eq!(report["target"]["mode"], mode);
    assert_eq!(report["background"], "transparent");
    assert_eq!(report["width"], 640);
    assert_eq!(report["height"], 400);
    assert_eq!(report["seed"], 91);
    assert_eq!(report["warmup_frames"], 2);
    assert_eq!(report["outputs"][0]["path"], "frame.png");
    let data = fs::read(dir.join("frame.png"))?;
    assert_eq!(report["outputs"][0]["sha256"], config::sha256(&data));
    let mut reader = png::Decoder::new(&data[..]).read_info()?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels)?;
    assert_eq!(
        (info.width, info.height, info.color_type),
        (640, 400, png::ColorType::Rgba)
    );
    let (rgba, _) = pixels.as_chunks::<4>();
    let visible = rgba.iter().filter(|p| p[3] > 0).count();
    assert!((500..210000).contains(&visible), "{visible} visible pixels");
    assert!(rgba.iter().any(|p| p[3] == 0));
    let lit = rgba
        .iter()
        .filter(|p| p[3] > 0 && p[..3].iter().any(|&v| v > 16))
        .count();
    assert!(lit > visible / 2, "mostly unlit foreground");
    eprintln!("{mode} {} | {visible} visible pixels", report["backend"]);
    Ok(report)
}

#[test]
#[ignore = "requires local Chromium and a graphics backend"]
fn both_targets_one_session() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let stage = Site::serve()?;
    let url = format!("http://{}", stage.addr);
    let mut session = Session::launch()?;
    let profile = session.profile().to_owned();
    let pid = session.pid();
    let asset = "fixtures/asymmetric-object.glb";
    for mode in ["asset", "stage"] {
        let out = dir.path().join(mode);
        let job = Job::prepare(CaptureArgs {
            asset: (mode == "asset").then(|| asset.into()),
            stage: (mode == "stage").then(|| url.clone()),
            out: out.clone(),
            width: 640,
            height: 400,
            bg: Background::Transparent,
            seed: 91,
            warmup: 2,
        })?;
        let report = verify(&out, &session.capture(job)?, mode)?;
        if mode == "asset" {
            assert_eq!(
                report["target"]["sha256"],
                config::sha256(&fs::read(asset)?)
            );
            assert_eq!(report["backend"], "WebGL2");
        } else {
            assert_eq!(report["target"]["url"], url);
            assert!(matches!(
                report["backend"].as_str(),
                Some("WebGPU" | "WebGL2")
            ));
        }
        assert_eq!(session.pid(), pid);
        assert!(profile.join("DevToolsActivePort").is_file());
    }
    for (bg, name) in [(Background::Dark, "dark"), (Background::Light, "light")] {
        let out = dir.path().join(name);
        let job = Job::prepare(CaptureArgs {
            asset: Some("fixtures/textured-pbr.glb".into()),
            stage: None,
            out: out.clone(),
            width: 320,
            height: 240,
            bg,
            seed: 0,
            warmup: 0,
        })?;
        let report: Value = serde_json::from_str(&session.capture(job)?)?;
        assert_eq!(report["background"], name);
        let data = fs::read(out.join("frame.png"))?;
        let mut reader = png::Decoder::new(&data[..]).read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut pixels)?;
        assert_eq!(
            &pixels[..3],
            if name == "dark" {
                &[20, 24, 32]
            } else {
                &[245, 247, 250]
            }
        );
    }
    drop(session);
    assert!(!profile.exists(), "leaked browser profile");
    Ok(())
}

#[test]
#[ignore = "requires local Chromium and a graphics backend"]
fn cli_parity_and_broken_stages() -> Result<()> {
    let site = Site::serve()?;
    let url = format!("http://{}", site.addr);
    let tmp = tempfile::tempdir()?;
    let run = |target: &[&str], name: &str| {
        Command::new(env!("CARGO_BIN_EXE_cub3d"))
            .arg("capture")
            .args(target)
            .args([
                "--width",
                "640",
                "--height",
                "400",
                "--seed",
                "91",
                "--warmup",
                "2",
                "--bg",
                "transparent",
                "--json",
                "--out",
            ])
            .arg(tmp.path().join(name))
            .env("TEMP", tmp.path())
            .env("TMP", tmp.path())
            .env("TMPDIR", tmp.path())
            .output()
    };
    for (mode, target) in [
        ("asset", &["fixtures/asymmetric-object.glb"][..]),
        ("stage", &["--stage", &url][..]),
    ] {
        let out = run(target, mode)?;
        assert!(out.status.success(), "{out:?}");
        verify(
            &tmp.path().join(mode),
            std::str::from_utf8(&out.stdout)?,
            mode,
        )?;
    }
    for (name, html) in [
        ("shader", include_str!("support/bad-shader.html")),
        ("silent", "<!doctype html><title>No bridge</title>"),
    ] {
        fs::write(site.root.path().join("index.html"), html)?;
        let out = run(&["--stage", &url], name)?;
        assert!(!out.status.success());
        let err: Value = serde_json::from_slice(&out.stdout)?;
        assert_eq!(err["error"]["code"], "bridge_failed", "{err}");
        let msg = err["error"]["message"].as_str().unwrap();
        assert!(
            msg.contains(if name == "shader" {
                "shader"
            } else {
                "timed out"
            }),
            "{msg}"
        );
        assert!(!tmp.path().join(name).exists());
    }
    assert!(fs::read_dir(tmp.path())?
        .flatten()
        .all(|p| !p.file_name().to_string_lossy().starts_with("cub3d-cdp-")));
    Ok(())
}
