//! Reserved CLI boundary. No browser process or output is created yet.
use crate::{config, ErrorCode};
use anyhow::{Context, Result};
use clap::Args;
use std::path::PathBuf;

#[derive(Args)]
pub struct CaptureArgs {
    /// Local GLB file.
    #[arg(conflicts_with = "stage")]
    pub asset: Option<PathBuf>,
    /// Local stage origin.
    #[arg(long,value_parser=config::stage_url)]
    pub stage: Option<String>,
    /// Destination for future evidence bundles.
    #[arg(long)]
    pub out: Option<PathBuf>,
}

pub fn run(_args: CaptureArgs) -> Result<()> {
    Err(anyhow::anyhow!(
        "capture is not yet implemented (Checkpoint A0/C)"
    ))
    .context(ErrorCode("not_implemented"))
}
