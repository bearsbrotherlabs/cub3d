mod assets;
mod capture;
mod config;
mod diagnostics;
mod reviews;
mod server;

use anyhow::{ensure, Context, Result};
use clap::{Parser, Subcommand};
use serde_json::json;
use std::{env, fmt, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(version, about = "Cub3D Studio | static GLB tools and Studio preview")]
struct Cli {
    /// Print command results or errors as JSON.
    #[arg(long, global = true)]
    json: bool,
    /// Validate an explicit workspace instead of looking for cub3d.toml.
    #[arg(long, global = true)]
    manifest: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create an optional Studio workspace.
    Init {
        /// Workspace directory.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    /// Report platform, browser discovery and workspace status.
    Doctor,
    /// Serve the embedded Studio placeholder on loopback.
    View {
        /// Validate a standalone GLB (viewport pending).
        #[arg(conflicts_with = "stage")]
        path: Option<PathBuf>,
        /// Validate a local stage origin (bridge pending).
        #[arg(long,value_parser=config::stage_url)]
        stage: Option<String>,
        /// Loopback port (default 7331, use 0 for automatic selection).
        #[arg(long)]
        port: Option<u16>,
        /// Print the URL to stderr without opening a browser.
        #[arg(long)]
        no_open: bool,
    },
    /// Analyze static triangle geometry in a GLB.
    Inspect { path: PathBuf },
    /// Render four geometry views without a browser.
    Sheet {
        path: PathBuf,
        /// New PNG file to create.
        #[arg(long)]
        out: PathBuf,
        /// Square image size in pixels.
        #[arg(long,default_value_t=1024,value_parser=clap::value_parser!(u32).range(256..=4096))]
        size: u32,
        /// Overlay visible edges.
        #[arg(long)]
        wireframe: bool,
    },
    /// Reserved for browser capture in Checkpoints A0/C.
    Capture(capture::CaptureArgs),
}

#[derive(Debug)]
struct ErrorCode(&'static str);
impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

fn browser(names: &[&str], windows: &str, mac: &str) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .any(|dir| names.iter().any(|name| dir.join(name).is_file()))
        || (cfg!(windows)
            && ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
                .iter()
                .filter_map(env::var_os)
                .any(|dir| PathBuf::from(dir).join(windows).is_file()))
        || (cfg!(target_os = "macos") && std::path::Path::new(mac).is_file())
}

fn doctor(manifest: Option<PathBuf>, json: bool) {
    let chrome = browser(
        &[
            "google-chrome",
            "google-chrome-stable",
            "chrome.exe",
            "chrome",
        ],
        "Google/Chrome/Application/chrome.exe",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    );
    let edge = browser(
        &[
            "microsoft-edge",
            "microsoft-edge-stable",
            "msedge.exe",
            "msedge",
        ],
        "Microsoft/Edge/Application/msedge.exe",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    );
    let (os, arch, rust) = (env::consts::OS, env::consts::ARCH, env!("CUB3D_RUSTC"));
    if json {
        println!(
            "{}",
            json!({"schema_version":"cub3d.doctor.v1","version":env!("CARGO_PKG_VERSION"),
            "os":os,"arch":arch,"rust":rust,"manifest":manifest,
            "capabilities":{"inspect":true,"sheet":true,"capture":false,"studio":"placeholder"},
            "browsers":{"chrome":chrome,"edge":edge}})
        );
    } else {
        println!(
            "Cub3D {} | {os} {arch} | built with {rust}",
            env!("CARGO_PKG_VERSION")
        );
        println!(
            "Static GLB inspection and CPU sheets available | Studio placeholder | capture pending"
        );
        println!("Browser installations found | Chrome {chrome} | Edge {edge}");
        println!(
            "Workspace {}",
            manifest.map_or_else(|| "none".into(), |p| p.display().to_string())
        );
    }
}

fn run(cli: Cli) -> Result<()> {
    let json = cli.json;
    let manifest = if matches!(cli.command, Command::Init { .. }) {
        ensure!(
            cli.manifest.is_none(),
            "use init --dir to choose a workspace"
        );
        None
    } else {
        config::load(cli.manifest.as_deref())?
    };
    match cli.command {
        Command::Init { dir } => {
            let path = config::init(&dir)?;
            if json {
                println!(
                    "{}",
                    json!({"schema_version":"cub3d.init.v1","manifest":path})
                );
            } else {
                println!("Created {}", path.display());
            }
        }
        Command::Doctor => doctor(manifest, json),
        Command::Inspect { path } => {
            let report = diagnostics::analyze(&path).context(ErrorCode("invalid_asset"))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{report}");
            }
        }
        Command::Sheet {
            path,
            out,
            size,
            wireframe,
        } => {
            assets::sheet::write(&path, &out, size, wireframe)
                .context(ErrorCode("sheet_failed"))?;
            if json {
                println!(
                    "{}",
                    json!({"schema_version":"cub3d.sheet.v1","output":out,"size":size})
                );
            } else {
                println!("Wrote {}", out.display());
            }
        }
        Command::View {
            path,
            stage,
            port,
            no_open,
        } => {
            if let Some(path) = path {
                assets::load(&path).context(ErrorCode("invalid_asset"))?;
                eprintln!("GLB validated. Studio rendering is pending.");
            } else if stage.is_some() {
                eprintln!("Stage origin validated. Stage loading is pending.");
            }
            server::run(port, no_open)?;
        }
        Command::Capture(args) => capture::run(args)?,
    }
    Ok(())
}

fn failure(json: bool, code: &str, message: String) -> ExitCode {
    if json {
        println!(
            "{}",
            json!({"schema_version":"cub3d.error.v1","ok":false,"error":{"code":code,"message":message}})
        );
    } else {
        eprintln!("Error: {message}");
    }
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) if err.use_stderr() && env::args_os().any(|arg| arg == "--json") => {
            return failure(true, "invalid_arguments", err.to_string())
        }
        Err(err) => err.exit(),
    };
    let json = cli.json;
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let code = err
                .downcast_ref::<ErrorCode>()
                .map_or("command_failed", |c| c.0);
            failure(json, code, format!("{err:#}"))
        }
    }
}
