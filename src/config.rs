use crate::ErrorCode;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

const MANIFEST: &str = "cub3d.toml";

fn project_path(field: &str, path: &Path) -> Result<()> {
    // Also reject Windows escapes when validating a project on Unix.
    let normalized = path.to_string_lossy().replace('\\', "/");
    ensure!(
        !normalized.is_empty()
            && !normalized.contains(':')
            && Path::new(&normalized)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
        "{field} must be a project-relative path without '..' or ':', got '{}'",
        path.display()
    );
    Ok(())
}

fn resolved_path(root: &Path, field: &str, path: &Path) -> Result<PathBuf> {
    project_path(field, path)?;
    let mut resolved = root.to_owned();
    let mut components = path.components();
    while let Some(component) = components.next() {
        if component == Component::CurDir {
            continue;
        }
        resolved.push(component);
        let context = || format!("cannot resolve {field} '{}'", path.display());
        match resolved.symlink_metadata() {
            Ok(_) => {
                // Fail closed on dangling links, even when the requested file is new.
                resolved = resolved.canonicalize().with_context(context)?;
                ensure!(
                    resolved.starts_with(root),
                    "{field} '{}' escapes the project root",
                    path.display()
                );
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                resolved.extend(components);
                break;
            }
            Err(e) => return Err(e).with_context(context),
        }
    }
    Ok(resolved)
}

pub fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        path.metadata()
            .with_context(|| format!("cannot inspect {}", path.display()))?
            .is_file(),
        "expected a regular file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "{} exceeds {limit} bytes",
        path.display()
    );
    Ok(bytes)
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Stage beside the destination. No existing source or symlink is replaced.
pub fn publish_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)
        .with_context(|| format!("cannot create output directory {}", parent.display()))?;
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.persist_noclobber(path).with_context(|| {
        format!(
            "cannot create {} without overwriting existing files",
            path.display()
        )
    })?;
    Ok(())
}

pub fn stage_url(url: &str) -> std::result::Result<String, String> {
    let port = url
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| url.strip_prefix("http://localhost:"));
    if let Some(n) = port
        .filter(|p| p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|n| *n != 0)
    {
        Ok(format!("{}:{n}", url.rsplit_once(':').unwrap().0))
    } else {
        Err("expected http://127.0.0.1:<port> or http://localhost:<port>".into())
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Workspace {
    project: Project,
    targets: BTreeMap<String, Target>,
    references: BTreeMap<String, PathBuf>,
    outputs: Outputs,
    // A0 uses explicit CLI settings only.
    #[serde(rename = "capture")]
    _capture: toml::Table,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Project {
    #[serde(rename = "name")]
    _name: Option<String>,
    default_target: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Outputs {
    directory: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Target {
    Asset { path: PathBuf },
    Stage { url: String },
}

fn validate(path: &Path) -> Result<()> {
    let bytes = read_limited(path, 1024 * 1024)?;
    let mut doc: toml::Table = toml::from_str(std::str::from_utf8(&bytes)?)?;
    match doc.remove("schema_version") {
        Some(toml::Value::Integer(1)) => (),
        Some(toml::Value::String(v)) if v == "0.1" => {
            return Err(anyhow::anyhow!(
                "legacy CAD manifest (schema_version = \"0.1\"). Use v0.2.2 or legacy/v0.2-cad."
            ))
            .context(ErrorCode("legacy_manifest"))
        }
        _ => {
            return Err(anyhow::anyhow!(
                "expected integer schema_version = 1 in cub3d.toml"
            ))
            .context(ErrorCode("unsupported_schema"))
        }
    }
    let workspace: Workspace = doc.try_into()?;
    let root = path.parent().context("missing workspace root")?;
    if let Some(name) = workspace.project.default_target {
        ensure!(
            workspace.targets.contains_key(&name),
            "unknown default target {name}"
        );
    }
    for target in workspace.targets.values() {
        match target {
            Target::Asset { path } => {
                resolved_path(root, "asset", path)?;
            }
            Target::Stage { url } => {
                stage_url(url).map_err(anyhow::Error::msg)?;
            }
        }
    }
    for path in workspace.references.values() {
        resolved_path(root, "reference", path)?;
    }
    if let Some(path) = workspace.outputs.directory {
        resolved_path(root, "outputs", &path)?;
    }
    Ok(())
}

/// Only discover a manifest in the working directory, never in ancestor folders.
pub fn load(explicit: Option<&Path>) -> Result<Option<PathBuf>> {
    let file = explicit.unwrap_or(Path::new(MANIFEST));
    let parent = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let path = resolved_path(
        &parent,
        "manifest",
        Path::new(file.file_name().context("expected manifest filename")?),
    )?;
    if explicit.is_none() && !path.try_exists()? {
        return Ok(None);
    }
    validate(&path)
        .map_err(|err| {
            if err.is::<ErrorCode>() {
                err
            } else {
                err.context(ErrorCode("invalid_manifest"))
            }
        })
        .with_context(|| format!("invalid manifest {}", file.display()))?;
    Ok(Some(file.to_owned()))
}

pub fn init(dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(MANIFEST);
    if path.try_exists()? {
        load(Some(&path))?;
        bail!("{} already exists", path.display());
    }
    publish_new(&path, b"schema_version = 1\n")?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containment_and_stage_origins() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        for value in [
            "../asset",
            "..\\evil",
            "C:\\evil",
            "//host/share",
            "/tmp/file",
            "a:stream",
            "",
        ] {
            assert!(resolved_path(&root, "asset", Path::new(value)).is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.parent().unwrap(), root.join("outside"))?;
            assert!(resolved_path(&root, "asset", Path::new("outside/file")).is_err());
        }
        for url in [
            "https://localhost:2",
            "http://localhost:0",
            "http://127.0.0.1:80@evil",
            "http://localhost:123/path",
            "http://localhost:65536",
            "http://example.com:30",
        ] {
            assert!(stage_url(url).is_err());
        }
        assert!(stage_url("http://localhost:5173").is_ok());
        assert!(stage_url("http://127.0.0.1:5173").is_ok());
        Ok(())
    }
}
