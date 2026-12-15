//! A single bounded upload per Studio server. Only publish complete bundles.
use crate::config::{sha256, Workspace};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

const MAX: usize = 256 << 20;
const MAX_CHUNKS: usize = 512;
const FILES: [&str; 5] = [
    "recording.webm",
    "timeline.json",
    "markers.json",
    "overrides.json",
    "summary.md",
];

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    schema_version: String,
    revision: u32,
    baseline: BTreeMap<String, serde_json::Number>,
    active: BTreeMap<String, serde_json::Number>,
}
impl Patch {
    fn valid(&self) -> bool {
        self.schema_version == "cub3d.patch.v1"
            && self.revision <= i32::MAX as u32
            && self.active.len() <= 32
            && self.active.keys().eq(self.baseline.keys())
            && self.active.keys().all(|k| {
                k.len() <= 64
                    && k.starts_with(|c: char| c.is_ascii_alphabetic())
                    && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            })
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    ms: u32,
    kind: String,
    data: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Finish {
    mode: String,
    target: String,
    mic: bool,
    tab_audio: bool,
    duration_ms: u32,
    chunks: usize,
    bytes: usize,
    samples: Vec<Entry>,
    events: Vec<Entry>,
    overrides: Patch,
}
impl Finish {
    fn valid(&self, upload: &Upload) -> bool {
        matches!(self.mode.as_str(), "asset" | "stage")
            && !self.target.is_empty()
            && self.target.chars().count() <= 256
            && self.duration_ms <= 300000
            && self.chunks == upload.chunks.len()
            && self.bytes == upload.bytes
            && self.bytes > 0
            && self.overrides.valid()
            && !self.samples.is_empty()
            && self.samples.len() <= 1501
            && self.events.len() <= 4096
            && [&self.samples, &self.events].iter().all(|entries| {
                entries.is_sorted_by_key(|e| e.ms)
                    && entries.iter().all(|e| e.ms <= self.duration_ms)
            })
            && self
                .samples
                .iter()
                .all(|e| e.kind == "sample" && e.data.is_object())
            && self.events.iter().all(|e| match e.kind.as_str() {
                "marker" | "error" | "notice" => e
                    .data
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.chars().count() <= 256),
                "state" | "patch" | "input" => e.data.is_object(),
                _ => false,
            })
    }
}

struct Upload {
    id: String,
    started: Instant,
    file: File,
    bytes: usize,
    chunks: Vec<(usize, String)>,
}
impl Upload {
    fn publish(mut self, root: PathBuf, relative: PathBuf, meta: Finish) -> Result<Value> {
        let mut base = root.clone();
        for part in relative.components() {
            base.push(part);
            if let Err(e) = fs::create_dir(&base) {
                ensure!(
                    e.kind() == std::io::ErrorKind::AlreadyExists,
                    "cannot create reviews"
                );
            }
            let m = base.symlink_metadata()?;
            ensure!(
                m.is_dir() && !m.is_symlink() && base.canonicalize()?.starts_with(&root),
                "unsafe output"
            );
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(m.file_attributes() & 0x400 == 0, "linked output");
            }
        }
        let dest = base.join(&self.id);
        ensure!(!dest.try_exists()?, "existing review");
        let dir = tempfile::tempdir_in(&base)?;
        let path = dir.path();
        self.file.rewind()?;
        let mut media = File::create_new(path.join(FILES[0]))?;
        let mut digest = Sha256::new();
        for (size, hash) in self.chunks {
            let mut data = vec![0; size];
            self.file.read_exact(&mut data)?;
            ensure!(sha256(&data) == hash, "chunk mismatch");
            digest.update(&data);
            media.write_all(&data)?;
        }
        media.sync_all()?;
        ensure!(
            media.metadata()?.len() == self.bytes as u64,
            "short recording"
        );
        drop(media);
        let manifest = json!({"schema_version":"cub3d.review.v1","id":self.id,"target":meta.target,"mode":meta.mode,
            "mic":meta.mic,"tabAudio":meta.tab_audio,"durationMs":meta.duration_ms,"bytes":meta.bytes,"chunks":meta.chunks,
            "sha256":format!("{:x}",digest.finalize()),"files":FILES});
        let markers: Vec<_> = meta.events.iter().filter(|e| e.kind == "marker").collect();
        let summary = format!(
            "# Review {}\n\n{} playtest, {} ms, {} bytes, {} markers.\n\n\
             Microphone {}, tab audio {}.\n\n\
             Play recording.webm and match markers.json to timeline.json in milliseconds. \
             See overrides.json for final values and review.json for provenance.\n",
            self.id,
            meta.mode,
            meta.duration_ms,
            meta.bytes,
            markers.len(),
            meta.mic,
            meta.tab_audio
        );
        let write = |name: &str, data: &[u8]| File::create_new(path.join(name))?.write_all(data);
        write(
            FILES[1],
            &serde_json::to_vec(
                &json!({"schema_version":"cub3d.timeline.v1","sampleHz":5,"samples":meta.samples,"events":meta.events}),
            )?,
        )?;
        write(
            FILES[2],
            &serde_json::to_vec(&json!({"schema_version":"cub3d.markers.v1","markers":markers}))?,
        )?;
        write(FILES[3], &serde_json::to_vec_pretty(&meta.overrides)?)?;
        write(FILES[4], summary.as_bytes())?;
        write("review.json", &serde_json::to_vec_pretty(&manifest)?)?;
        fs::rename(path, dest)?;
        let _ = dir.keep();
        Ok(
            json!({"review":manifest,"path":relative.join(self.id).to_string_lossy().replace('\\',"/")}),
        )
    }
}

pub(crate) struct Store {
    token: String,
    root: PathBuf,
    relative: PathBuf,
    active: Mutex<Option<Upload>>,
}
fn random() -> String {
    sha256(tungstenite::handshake::client::generate_key().as_bytes())[..32].to_owned()
}
pub(crate) enum Action<'a> {
    Start,
    Chunk(&'a str, usize),
    Finish(&'a str),
    Cancel(&'a str),
}
type Failure = (u16, &'static str);
const INVALID: Failure = (400, "invalid_review");
const IO: Failure = (500, "review_storage_failed");
impl<'a> Action<'a> {
    pub fn parse(route: &'a str) -> Result<Self, Failure> {
        if route == "start" {
            return Ok(Self::Start);
        }
        let (id, op) = route.split_once('/').ok_or(INVALID)?;
        if id.len() != 32
            || !id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(INVALID);
        }
        match op {
            "finish" => Ok(Self::Finish(id)),
            "cancel" => Ok(Self::Cancel(id)),
            _ => {
                let seq = op.strip_prefix("chunks/").ok_or(INVALID)?;
                let n = seq.parse::<usize>().map_err(|_| INVALID)?;
                if n.to_string() != seq || n >= MAX_CHUNKS {
                    return Err(INVALID);
                }
                Ok(Self::Chunk(id, n))
            }
        }
    }
    pub fn limit(&self) -> u64 {
        match self {
            Self::Chunk(..) => 16 << 20,
            Self::Finish(_) => 8 << 20,
            _ => 1024,
        }
    }
}

impl Store {
    pub fn new(project: &Workspace) -> Result<Self> {
        let root = if project.root.as_os_str().is_empty() {
            std::env::current_dir()?.canonicalize()?
        } else {
            project.root.clone()
        };
        Ok(Self {
            token: random(),
            root,
            relative: project.reviews_path(),
            active: Mutex::new(None),
        })
    }
    pub fn token(&self) -> &str {
        &self.token
    }
    pub fn handle(&self, action: Action<'_>, data: &[u8]) -> Result<Value, Failure> {
        let mut slot = self.active.lock().map_err(|_| IO)?;
        if slot
            .as_ref()
            .is_some_and(|u| u.started.elapsed() > Duration::from_secs(330))
        {
            *slot = None
        }
        let id = match action {
            Action::Start => {
                if !data.is_empty() && data != b"{}" {
                    return Err(INVALID);
                }
                if slot.is_some() {
                    return Err((409, "review_busy"));
                }
                let id = random();
                *slot = Some(Upload {
                    id: id.clone(),
                    started: Instant::now(),
                    file: tempfile::tempfile().map_err(|_| IO)?,
                    bytes: 0,
                    chunks: vec![],
                });
                return Ok(json!({"id":id}));
            }
            Action::Chunk(id, _) | Action::Finish(id) | Action::Cancel(id) => id,
        };
        let u = slot
            .as_mut()
            .filter(|u| u.id == id)
            .ok_or((404, "unknown_review"))?;
        if let Action::Chunk(_, seq) = action {
            if data.is_empty() {
                return Err(INVALID);
            }
            let entry = (data.len(), sha256(data));
            if seq != u.chunks.len() {
                if u.chunks.get(seq) != Some(&entry) {
                    return Err((409, "chunk_conflict"));
                }
            } else {
                if u.bytes + data.len() > MAX {
                    *slot = None;
                    return Err((413, "review_too_large"));
                }
                if u.file.write_all(data).is_err() {
                    *slot = None;
                    return Err(IO);
                }
                u.bytes += data.len();
                u.chunks.push(entry);
            }
            return Ok(json!({"next":u.chunks.len()}));
        }
        let mut upload = slot.take().ok_or(IO)?;
        if matches!(action, Action::Cancel(_)) {
            return Ok(json!({"cancelled":true}));
        }
        let meta: Finish = serde_json::from_slice(data).map_err(|_| INVALID)?;
        if !meta.valid(&upload) {
            return Err(INVALID);
        }
        // Check the EBML signature, WebM document type and video codec across chunk boundaries.
        let mut header = vec![0; upload.bytes.min(65536)];
        upload
            .file
            .rewind()
            .and_then(|_| upload.file.read_exact(&mut header))
            .map_err(|_| IO)?;
        if !header.starts_with(b"\x1a\x45\xdf\xa3")
            || !header.windows(4).any(|w| w == b"webm")
            || !header.windows(5).any(|w| matches!(w, b"V_VP8" | b"V_VP9"))
        {
            return Err((400, "invalid_webm"));
        }
        upload
            .publish(self.root.clone(), self.relative.clone(), meta)
            .map_err(|_| IO)
    }
}
