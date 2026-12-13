mod diagnostics;
mod manifest;
mod mesh;
mod sculta;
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
        #[arg(long, value_name = "path", default_value = ".")]
        dir: PathBuf,
        /// Replace existing starter files.
        #[arg(long)]
        force: bool,
    },
    /// Check the Sculta installation and project pins.
    Doctor {
        /// Validate this project (defaults to cub3d.toml when present).
        #[arg(long, value_name = "path")]
        manifest: Option<PathBuf>,
        /// Write the supported source and toolchain pins to cub3d.lock.
        #[arg(long)]
        update_lock: bool,
    },
    /// Build the project artifacts with Sculta.
    Build {
        #[arg(long, value_name = "path")]
        manifest: Option<PathBuf>,
    },
    /// Verify the built mesh and write out/verification.json.
    Verify {
        #[arg(long, value_name = "path", default_value = "cub3d.toml")]
        manifest: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Inspect the exported mesh in a live, offline browser viewer.
    View {
        #[arg(long, value_name = "path")]
        manifest: Option<PathBuf>,
        /// Skip building missing meshes on startup and part selection.
        #[arg(long)]
        no_autobuild: bool,
        /// Loopback port (defaults to 7331 if available, 0 picks a free port).
        #[arg(long)]
        port: Option<u16>,
        /// Print the URL without opening the browser.
        #[arg(long)]
        no_open: bool,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Init { dir, force } => manifest::init(&dir, force),
        Command::Doctor {
            manifest,
            update_lock,
        } => manifest::doctor(manifest.as_deref(), update_lock),
        Command::Build { manifest } => {
            let outputs = sculta::build(manifest.as_deref())?;
            println!(
                "Built {} and {}",
                outputs.mesh.display(),
                outputs.preview.display()
            );
            for path in outputs.passthrough {
                println!("Exported {} (unverified)", path.display());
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
