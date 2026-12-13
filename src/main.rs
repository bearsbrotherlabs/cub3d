mod diagnostics;
mod manifest;
mod mesh;
mod sculta;
mod verify;
mod viewer;

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{ensure, Context, Result};
use clap::{Parser, Subcommand};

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
        #[arg(long, value_name = "path", default_value = "cub3d.toml")]
        manifest: PathBuf,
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
        Command::Verify { manifest, json } => verify_project(&manifest, json),
        Command::View {
            manifest,
            port,
            no_open,
        } => viewer::run(&manifest, port, no_open),
    }
}

fn verify_project(path: &Path, json: bool) -> Result<()> {
    let project = manifest::ProjectManifest::load(path)?;
    let root = path.parent().context("manifest has no parent")?;
    let mut report = match mesh::read_3mf(&root.join(&project.outputs.mesh)) {
        Ok(mesh) => verify::verify_mesh(&project, &mesh),
        Err(err) => {
            let mut report = diagnostics::VerificationReport::new(&project);
            report.fail("3mf", "single indexed mesh with explicit units", format!("{err:#}"), serde_json::Value::Null,
                "Run cub3d build to export one mesh with transforms applied and valid vertex indices.");
            report
        }
    };
    if root.join(&project.outputs.preview).is_file() {
        report.preview = Some(project.outputs.preview.clone());
    }
    if let Err(err) = verify::check_provenance(root, &project, &mut report) {
        report.fail(
            "provenance",
            "readable build record and artifacts",
            format!("{err:#}"),
            serde_json::Value::Null,
            "Run cub3d build to refresh the build manifest and artifacts.",
        );
    }
    let encoded = serde_json::to_string_pretty(&report)?;
    fs::create_dir_all(root.join("out"))?;
    fs::write(root.join("out/verification.json"), &encoded)?;
    if json {
        println!("{encoded}");
    } else {
        println!("{report}");
    }
    ensure!(report.status == "pass", "mesh verification failed");
    Ok(())
}
