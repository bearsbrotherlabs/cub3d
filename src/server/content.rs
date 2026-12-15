use crate::{
    assets,
    capture::Settings,
    config::{self, Target, Workspace},
    ErrorCode,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{borrow::Cow, path::Path};

pub(super) const LIMIT: u64 = 64 * 1024 * 1024;

pub struct Content {
    project: Workspace,
    active: Option<String>,
    direct: Option<String>,
    frozen: Option<Vec<u8>>,
    settings: Value,
}

impl Content {
    pub fn new(
        path: Option<&Path>,
        stage: Option<&str>,
        settings: Option<&Settings>,
    ) -> Result<Self> {
        Self::prepare(path, stage, settings, Workspace::default())
    }

    pub fn view(path: Option<&Path>, stage: Option<&str>, manifest: Option<&Path>) -> Result<Self> {
        let project = config::discover(manifest)?
            .map(|(_, workspace)| workspace)
            .unwrap_or_default();
        Self::prepare(path, stage, None, project)
    }

    fn prepare(
        path: Option<&Path>,
        stage: Option<&str>,
        settings: Option<&Settings>,
        mut project: Workspace,
    ) -> Result<Self> {
        ensure!(path.is_none() || stage.is_none(), "choose a single target");
        let mut frozen = None;
        let explicit = if let Some(p) = path {
            ensure!(is_glb(p), "expected a .glb file");
            if settings.is_some() {
                frozen = Some(assets::load_bytes(p).context(ErrorCode("invalid_asset"))?.1);
            } else {
                ensure!(p.is_file(), "missing asset {}", p.display());
            }
            Some(Target::Asset { path: p.to_owned() })
        } else if let Some(url) = stage {
            Some(Target::Stage {
                url: config::stage_url(url).map_err(anyhow::Error::msg)?,
            })
        } else {
            None
        };
        let direct = explicit.map(|target| {
            let mut key = "direct".to_string();
            while project.targets.contains_key(&key) {
                key.push('_');
            }
            project.targets.insert(key.clone(), target);
            key
        });
        let active = direct
            .clone()
            .or_else(|| project.project.default_target.clone())
            .or_else(|| project.targets.keys().next().cloned());
        let asset = matches!(
            active.as_ref().and_then(|id| project.targets.get(id)),
            Some(Target::Asset { .. })
        );
        let mut data = serde_json::to_value(settings.unwrap_or(&Settings::for_target(asset)))?;
        data["headless"] = settings.is_some().into();
        Ok(Self {
            project,
            active,
            direct,
            frozen,
            settings: data,
        })
    }

    pub(super) fn review_store(&self) -> Result<Option<crate::reviews::Store>> {
        if self.settings["headless"] == true {
            return Ok(None);
        }
        Ok(Some(crate::reviews::Store::new(&self.project)?))
    }

    pub fn asset_hash(&self) -> Option<String> {
        self.asset(None).map(|(_, bytes)| config::sha256(&bytes))
    }

    pub(super) fn frames(&self) -> String {
        let origins: Vec<_> = self
            .project
            .targets
            .values()
            .filter_map(|t| match t {
                Target::Stage { url } => Some(url.as_str()),
                _ => None,
            })
            .collect();
        if origins.is_empty() {
            "'none'".into()
        } else {
            origins.join(" ")
        }
    }

    pub(super) fn config(&self) -> Value {
        let mut data = self.settings.clone();
        let mut targets = Vec::new();
        data["schema_version"] = "cub3d.config.v1".into();
        data["mode"] = "empty".into();
        data["url"] = Value::Null;
        data["active_target"] = Value::Null;
        for (id, target) in &self.project.targets {
            let mut item = match target {
                Target::Asset { path } => {
                    let label = if self.direct.as_ref() == Some(id) {
                        path.file_name().and_then(|n| n.to_str()).unwrap_or(id)
                    } else {
                        id
                    };
                    json!({"id":id,"type":"asset","label":label})
                }
                Target::Stage { url } => json!({"id":id,"type":"stage","label":id,"url":url}),
            };
            if self.active.as_ref() == Some(id) {
                item["sha256"] = json!(self.asset_hash());
                data["active_target"] = item.clone();
                data["mode"] = item["type"].clone();
                data["url"] = item["url"].clone();
            }
            targets.push(item);
        }
        data["targets"] = json!(targets);
        data["workspace_mode"] = if self.project.root.as_os_str().is_empty() {
            "standalone"
        } else {
            "project"
        }
        .into();
        data["references"] = json!(self
            .project
            .references
            .keys()
            .enumerate()
            .map(|(index, id)| json!({"index":index,"id":id,"label":id}))
            .collect::<Vec<_>>());
        data["capabilities"] = json!({"diagnostics":true,"inspect_upload":true,"reviews":self.settings["headless"]==false,"max_bytes":LIMIT});
        data
    }

    pub(super) fn asset(&self, name: Option<&str>) -> Option<(&Path, Cow<'_, [u8]>)> {
        let id = name.or(self.active.as_deref())?;
        let Target::Asset { path } = self.project.targets.get(id)? else {
            return None;
        };
        if !is_glb(path) {
            return None;
        }
        let bytes = if self.direct.as_deref() == Some(id) {
            match &self.frozen {
                Some(bytes) => Cow::Borrowed(bytes.as_slice()),
                None => Cow::Owned(config::read_limited(path, LIMIT).ok()?),
            }
        } else {
            Cow::Owned(config::project_bytes(&self.project.root, path, LIMIT).ok()?)
        };
        Some((path.file_name()?.as_ref(), bytes))
    }

    pub(super) fn resource(&self, route: &str) -> Option<(&'static str, Vec<u8>)> {
        if self.project.root.as_os_str().is_empty() {
            return None;
        }
        let reference = route.strip_prefix("/api/refs/");
        let path = if let Some(key) = reference {
            let index = key.parse::<usize>().ok()?;
            if index.to_string() != key {
                return None;
            }
            self.project.references.values().nth(index)?.clone()
        } else {
            let name = decode(route.strip_prefix("/assets/")?)?;
            if name.contains(['\\', ':', '%'])
                || name.chars().any(char::is_control)
                || name
                    .split('/')
                    .any(|p| p.is_empty() || p.ends_with(['.', ' ']))
            {
                return None;
            }
            Path::new("assets").join(name)
        };
        let bytes = config::project_bytes(&self.project.root, &path, LIMIT).ok()?;
        let mime = match path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
            "jpg" | "jpeg" if bytes.starts_with(b"\xff\xd8\xff") => "image/jpeg",
            "webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => {
                "image/webp"
            }
            _ if reference.is_some() => return None,
            "glb" => "model/gltf-binary",
            _ => "application/octet-stream",
        };
        Some((mime, bytes))
    }
}

fn is_glb(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"))
}

pub(super) fn decode(value: &str) -> Option<String> {
    let mut input = value.bytes();
    let mut out = Vec::new();
    while let Some(b) = input.next() {
        out.push(if b == b'%' {
            let hi = (input.next()? as char).to_digit(16)?;
            let lo = (input.next()? as char).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            b
        });
    }
    String::from_utf8(out).ok()
}
