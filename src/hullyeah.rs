use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::manifest::{self, Condition, Lockfile};

pub const REPO: &str = "https://github.com/wrong-nebula/hullyeah";
pub const REV: &str = "da43dee73d5c20b9f2c15b2b71158d02223973be";
const VERSION: &str = "hullyeah 0.4.0";

fn installation() -> Result<(PathBuf, String)> {
    let bin = std::path::absolute(manifest::find_hullyeah()?)?;
    let version = manifest::hullyeah_version(&bin)?;
    ensure!(
        version == VERSION,
        "expected {VERSION}, found '{version}' at {}",
        bin.display()
    );
    Ok((bin, version))
}

fn required_installation() -> Result<(PathBuf, String)> {
    installation().with_context(|| format!(
        "Requires {VERSION}. Set CUB3D_HULLYEAH_BIN or install with:\ncargo install --git {REPO} --rev {REV} --locked hullyeah-cli"
    ))
}

pub fn doctor(required: bool) -> Result<()> {
    let (bin, version) = if required {
        required_installation()?
    } else if std::env::var_os("CUB3D_HULLYEAH_BIN").is_some() {
        installation()?
    } else {
        match installation() {
            Ok(found) => found,
            Err(err) => {
                println!("Optional Hullyeah unavailable: {err:#}");
                return Ok(());
            }
        }
    };
    println!("{version} at {}", bin.display());
    println!("Binary SHA-256: {}", manifest::sha256(&bin)?);
    Ok(())
}

pub struct Stage<'a> {
    pub bin: PathBuf,
    pub version: String,
    pub binary_hash: String,
    pub input_hash: String,
    pub commit: &'a str,
    script: Option<PathBuf>,
    inline: Option<&'a str>,
}

// Frame the two inputs separately so moving code across their boundary changes the key.
fn input_hash(script: Option<&Path>, inline: Option<&str>) -> Result<String> {
    let script_hash = script.map(manifest::sha256).transpose()?;
    let bytes = serde_json::to_vec(&(script_hash, inline))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

impl<'a> Stage<'a> {
    pub fn prepare(root: &Path, cond: &'a Condition, lock: &'a Lockfile) -> Result<Self> {
        let (bin, version) = required_installation()?;
        let script = cond.script.as_ref().map(|p| root.join(p));
        let inline = cond.inline.as_deref();
        Ok(Self {
            binary_hash: manifest::sha256(&bin)?,
            input_hash: input_hash(script.as_deref(), inline)?,
            commit: lock.hullyeah_commit.as_deref().unwrap_or(REV),
            bin,
            version,
            script,
            inline,
        })
    }

    pub fn run(&self, input: &Path, mesh: &Path, preview: &Path) -> Result<Vec<String>> {
        let mut cmd = Command::new(&self.bin);
        cmd.args(["eval", "--strict", "--json", "--in"])
            .arg(input)
            .arg("--out")
            .arg(mesh)
            .arg("--render")
            .arg(preview);
        if let Some(code) = self.inline {
            cmd.arg("-e").arg(code);
        }
        if let Some(script) = &self.script {
            cmd.arg(script);
        }
        let args = manifest::command_args(&cmd)?;
        let result = cmd
            .output()
            .with_context(|| format!("cannot run {}", self.bin.display()))?;
        check_result(result.status.success(), &result.stdout)
            .map_err(|err| eval_error(result.status, err, &result.stderr))?;
        Ok(args)
    }
}

fn eval_error(status: impl std::fmt::Display, err: anyhow::Error, stderr: &[u8]) -> anyhow::Error {
    let mut message = format!("hullyeah eval ({status}): {err:#}");
    let stderr = String::from_utf8_lossy(stderr);
    if !stderr.trim().is_empty() {
        message.push_str(&format!(" ({})", stderr.trim()));
    }
    if message.to_ascii_lowercase().contains("unknown operation") {
        message.push_str(" (see 'hullyeah spec')");
    }
    anyhow::anyhow!(message)
}

fn check_result(success: bool, stdout: &[u8]) -> Result<()> {
    #[derive(Deserialize)]
    struct Response {
        ok: bool,
        errors: Vec<String>,
    }
    let response: Response =
        serde_json::from_slice(stdout).context("invalid Hullyeah JSON response")?;
    let errors = response.errors.join(", ");
    ensure!(
        success && response.ok && response.errors.is_empty(),
        "Hullyeah failed (ok={}): {}",
        response.ok,
        if errors.trim().is_empty() {
            "no diagnostic returned"
        } else {
            &errors
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn eval_headline_includes_reason() {
        let err = check_result(
            false,
            br#"{"ok":false,"errors":["line 1: unknown operation 'bad'"]}"#,
        )
        .unwrap_err();
        let headline = eval_error(1, err, b"").to_string();
        assert!(headline.contains("unknown operation 'bad' (see 'hullyeah spec')"));
        let err = check_result(false, br#"{"ok":false,"errors":[]}"#).unwrap_err();
        assert!(!eval_error(1, err, b"").to_string().trim().ends_with(':'));
        let err = check_result(false, b"").unwrap_err();
        assert!(eval_error(1, err, b"bad input")
            .to_string()
            .contains("bad input"));
    }

    #[test]
    fn requires_success_and_no_errors() {
        let valid = br#"{"ok":true,"tris":284,"errors":[]}"#;
        check_result(true, valid).unwrap();
        assert!(check_result(false, valid).is_err());
        for invalid in [
            r#"{"ok":false,"errors":[]}"#,
            r#"{"ok":true}"#,
            r#"{"ok":true,"errors":null}"#,
            "invalid",
        ] {
            assert!(check_result(true, invalid.as_bytes()).is_err());
        }
        let error = check_result(true, br#"{"ok":true,"errors":["bad verb"]}"#).unwrap_err();
        assert!(error.to_string().contains("bad verb"));
    }

    #[test]
    fn cache_key_tracks_script_and_inline() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("test.hull");
        let key = |code| input_hash(Some(&script), Some(code));
        fs::write(&script, "fix_normals()")?;
        let original = key("uv_pack()")?;
        assert_eq!(original, key("uv_pack()")?);
        assert_ne!(original, key("uv_pack(angle=30)")?);
        fs::write(&script, "weld()")?;
        assert_ne!(original, key("uv_pack()")?);
        Ok(())
    }
}
