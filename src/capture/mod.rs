//! A0 captures a single controlled frame per target.
mod cdp;
mod output;

use crate::{config, server, ErrorCode};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use clap::{Args, ValueEnum};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    env,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Args)]
pub struct CaptureArgs {
    /// Local GLB file.
    #[arg(conflicts_with = "stage", required_unless_present = "stage")]
    pub asset: Option<PathBuf>,
    /// Trusted local HTTP stage origin.
    #[arg(long,value_parser=config::stage_url)]
    pub stage: Option<String>,
    /// Destination directory. Existing captures are never replaced.
    #[arg(long)]
    pub out: PathBuf,
    #[arg(long,default_value_t=1280,value_parser=clap::value_parser!(u32).range(16..=4096))]
    pub width: u32,
    #[arg(long,default_value_t=720,value_parser=clap::value_parser!(u32).range(16..=4096))]
    pub height: u32,
    #[arg(long, value_enum, default_value = "transparent")]
    pub bg: Background,
    #[arg(long, default_value_t = 42)]
    pub seed: u32,
    #[arg(long,default_value_t=4,value_parser=clap::value_parser!(u32).range(0..=120))]
    pub warmup: u32,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    Transparent,
    Dark,
    Light,
}

#[derive(Serialize)]
struct Camera {
    azimuth: i16,
    elevation: i16,
    zoom: u8,
}

#[derive(Serialize)]
pub struct Settings {
    width: u32,
    height: u32,
    background: Background,
    seed: u32,
    warmup_frames: u32,
    view: Camera,
    time: u32,
}
impl Settings {
    pub(crate) fn for_target(asset: bool) -> Self {
        let (azimuth, elevation) = if asset { (-30, -9) } else { (24, 15) };
        Self {
            width: 1280,
            height: 720,
            background: Background::Transparent,
            seed: 42,
            warmup_frames: 4,
            view: Camera {
                azimuth,
                elevation,
                zoom: 1,
            },
            time: 0,
        }
    }
}

pub fn browser_path() -> Result<PathBuf> {
    let exe = match env::var_os("CUB3D_BROWSER_BIN") {
        Some(path) => PathBuf::from(path),
        None => crate::chrome()
            .or_else(crate::edge)
            .context("install Chrome or Edge, or set CUB3D_BROWSER_BIN")?,
    };
    ensure!(exe.is_file(), "browser not found: {}", exe.display());
    Ok(exe.canonicalize()?)
}

pub struct Job {
    settings: Settings,
    target: Value,
    out: PathBuf,
    content: server::Content,
}
impl Job {
    pub fn prepare(args: CaptureArgs) -> Result<Self> {
        ensure!(
            (16..=4096).contains(&args.width)
                && (16..=4096).contains(&args.height)
                && args.warmup <= 120,
            "invalid dimensions or warmup"
        );
        let settings = Settings {
            width: args.width,
            height: args.height,
            background: args.bg,
            seed: args.seed,
            warmup_frames: args.warmup,
            ..Settings::for_target(args.asset.is_some())
        };
        let content = server::Content::new(
            args.asset.as_deref(),
            args.stage.as_deref(),
            Some(&settings),
        )?;
        let target = if let Some(asset) = args.asset {
            json!({"mode":"asset","path":asset.to_string_lossy(),"sha256":content.asset_hash()})
        } else {
            json!({"mode":"stage","url":args.stage.context("missing target")?})
        };
        output::check(&args.out).context(ErrorCode("unsafe_output"))?;
        Ok(Self {
            settings,
            target,
            out: args.out,
            content,
        })
    }
}

pub struct Session(cdp::Cdp);
impl Session {
    pub fn launch() -> Result<Self> {
        let exe = browser_path().context(ErrorCode("browser_not_found"))?;
        Ok(Self(
            cdp::Cdp::start(&exe).context(ErrorCode("browser_start_failed"))?,
        ))
    }
    pub fn profile(&self) -> &Path {
        self.0.profile()
    }
    pub fn pid(&self) -> u32 {
        self.0.pid()
    }

    /// Return the identical JSON written to disk and used by --json.
    pub fn capture(&mut self, job: Job) -> Result<String> {
        let Job {
            settings: s,
            target,
            out,
            content,
        } = job;
        let server = server::start_server(0, Arc::new(content))?;
        let (info, encoded, browser) = self
            .0
            .capture(&server.url(), &s)
            .context(ErrorCode("bridge_failed"))?;
        let png = STANDARD.decode(encoded).context(ErrorCode("invalid_png"))?;
        output::verify(&png, &s).context(ErrorCode("invalid_png"))?;
        let manifest = json!({
            "schema_version":"cub3d.capture.v1",
            "provenance":{"cub3d":env!("CARGO_PKG_VERSION"),"browser":browser,"protocol":"cub3d.stage.v1"},
            "target":target,"width":s.width,"height":s.height,"background":s.background,
            "seed":s.seed,"warmup_frames":s.warmup_frames,
            "renderer":info["renderer"],"backend":info["backend"],"coordinates":info["coordinates"],
            "outputs":[{"view":s.view,"time":s.time,"path":"frame.png","sha256":config::sha256(&png)}]
        });
        let text = serde_json::to_string_pretty(&manifest)? + "\n";
        output::publish(&out, &png, text.as_bytes()).context(ErrorCode("output_failed"))?;
        Ok(text)
    }
}

pub fn run(args: CaptureArgs, json: bool) -> Result<()> {
    let out = args.out.clone();
    let job = Job::prepare(args)?;
    let text = Session::launch()?.capture(job)?;
    if json {
        print!("{text}")
    } else {
        println!("Wrote {}", out.join("capture.json").display())
    }
    Ok(())
}
