mod diagnostics;
mod glb;
mod hullyeah;
mod inspect;
mod manifest;
mod mesh;
mod sculta;
mod sheet;
mod stats;
mod verify;
mod viewer;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Build and verify declarative mechanical parts")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a starter project.
    Init {
        /// Directory for the new project.
        #[arg(long, value_name = "path", default_value = ".")]
        dir: PathBuf,
        /// Replace existing starter files.
        #[arg(long)]
        force: bool,
    },
    /// Check backend installations and project pins.
    Doctor {
        /// Validate this project (defaults to cub3d.toml when present).
        #[arg(long, value_name = "path")]
        manifest: Option<PathBuf>,
        /// Write the supported source and toolchain pins to cub3d.lock.
        #[arg(long)]
        update_lock: bool,
    },
    /// Build the project artifacts with Sculta and optional Hullyeah conditioning.
    Build {
        /// Project manifest to build (defaults to cub3d.toml).
        #[arg(long, value_name = "path")]
        manifest: Option<PathBuf>,
        /// Run all stages even if all artifacts are up to date.
        #[arg(long)]
        force: bool,
    },
    /// Show statistics for a 3MF or GLB mesh without a project.
    Inspect {
        /// 3MF or GLB file to inspect.
        #[arg(value_name = "path")]
        path: PathBuf,
        /// Print mesh statistics as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Render four orthographic views of a 3MF or GLB mesh to a PNG.
    Sheet {
        /// 3MF or GLB file to render.
        #[arg(value_name = "path")]
        path: PathBuf,
        /// Write the PNG sheet to this path.
        #[arg(long, value_name = "png")]
        out: PathBuf,
        /// Width and height in pixels (256 to 4096).
        #[arg(long, value_name = "px", default_value_t = 1024, value_parser = clap::value_parser!(u32).range(256..=4096))]
        size: u32,
        /// Overlay visible triangle edges.
        #[arg(long)]
        wireframe: bool,
    },
    /// Verify the built mesh and write out/verification.json.
    Verify {
        /// Project manifest to verify.
        #[arg(long, value_name = "path", default_value = "cub3d.toml")]
        manifest: PathBuf,
        /// Print the verification report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Inspect the exported mesh in a live, offline browser viewer.
    View {
        /// Open this project manifest on startup.
        #[arg(long, value_name = "path")]
        manifest: Option<PathBuf>,
        /// Skip building missing meshes on startup and part selection.
        #[arg(long)]
        no_autobuild: bool,
        /// Loopback port (defaults to 7331 if available, 0 picks a free port).
        #[arg(long, value_name = "port")]
        port: Option<u16>,
        /// Print the URL without opening the browser.
        #[arg(long)]
        no_open: bool,
    },
}

#[test]
fn help_describes_all_arguments() {
    use clap::CommandFactory;
    let cli = Cli::command();
    for command in cli.get_subcommands() {
        for arg in command.get_arguments() {
            assert!(
                arg.get_help().is_some(),
                "{} {}",
                command.get_name(),
                arg.get_id()
            );
        }
    }
    let mut view = cli.find_subcommand("view").unwrap().clone();
    assert!(view.render_help().to_string().contains("--port <port>"));
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Init { dir, force } => manifest::init(&dir, force),
        Command::Doctor {
            manifest,
            update_lock,
        } => manifest::doctor(manifest.as_deref(), update_lock),
        Command::Inspect { path, json } => {
            let output = inspect::inspect(&path, json).inspect_err(|err| {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({"ok":false,"error":format!("{err:#}")})
                    );
                }
            })?;
            println!("{output}");
            Ok(())
        }
        Command::Sheet {
            path,
            out,
            size,
            wireframe,
        } => {
            sheet::write(&path, &out, size, wireframe)?;
            println!("Wrote {}", out.display());
            Ok(())
        }
        Command::Build { manifest, force } => {
            let sculta::BuildResult { outputs, cached } =
                sculta::build(manifest.as_deref(), force)?;
            let status = if cached {
                "Up to date (cached):"
            } else {
                "Built"
            };
            println!(
                "{status} {} and {}",
                outputs.mesh.display(),
                outputs.preview.display()
            );
            if !cached {
                for path in outputs.passthrough {
                    println!("Exported {} (unverified)", path.display());
                }
            }
            Ok(())
        }
        Command::Verify { manifest, json } => verify::verify_project(&manifest, json),
        Command::View {
            manifest,
            port,
            no_open,
            no_autobuild,
        } => viewer::run(manifest.as_deref(), port, no_open, !no_autobuild),
    }
}
