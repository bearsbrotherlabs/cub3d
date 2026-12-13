use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    manifest::{Project, ProjectManifest},
    mesh,
};

const HTML: &str = include_str!("viewer.html");
const DEFAULT_PORT: u16 = 7331;

pub fn run(path: Option<&Path>, port: Option<u16>, no_open: bool, autobuild: bool) -> Result<()> {
    let mut server = start_server(
        Path::new("."),
        path,
        port.unwrap_or(DEFAULT_PORT),
        autobuild,
    )
    .or_else(|err| {
        if port.is_none()
            && err
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::AddrInUse)
        {
            start_server(Path::new("."), path, 0, autobuild)
        } else {
            Err(err)
        }
    })?;
    let url = server.url();
    println!("Cub3D Viewer: {url}");
    io::stdout().flush()?;
    if !no_open {
        #[cfg(windows)]
        let result = Command::new("cmd").args(["/C", "start", "", &url]).status();
        #[cfg(target_os = "macos")]
        let result = Command::new("open").arg(&url).status();
        #[cfg(not(any(windows, target_os = "macos")))]
        let result = Command::new("xdg-open").arg(&url).status();
        if !result.is_ok_and(|s| s.success()) {
            eprintln!("Could not launch your browser. Open {url} manually.");
        }
    }
    server.join()
}

pub struct ViewerServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<io::Result<()>>>,
}

impl ViewerServer {
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn join(&mut self) -> Result<()> {
        if let Some(worker) = self.worker.take() {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("viewer thread panicked"))??;
        }
        Ok(())
    }
}

impl Drop for ViewerServer {
    fn drop(&mut self) {
        if self.worker.is_some() {
            self.stop.store(true, Ordering::Release);
            // Wake the blocking accept without polling an idle listener.
            let _ = TcpStream::connect(self.addr);
            let _ = self.join();
        }
    }
}

#[derive(Serialize)]
struct Part {
    id: String,
    name: String,
    manifest: String,
    #[serde(skip)]
    path: PathBuf,
}

fn discover(base: &Path, explicit: Option<&Path>) -> Result<(Vec<Part>, usize)> {
    let mut base = base.canonicalize()?;
    let requested = explicit
        .map(|p| {
            base.join(p)
                .canonicalize()
                .with_context(|| format!("cannot locate {}", p.display()))
        })
        .transpose()?;
    if let Some(path) = &requested {
        // A manifest inside a checkout can also be launched from another directory.
        if let Some(repo) = path
            .ancestors()
            .skip(1)
            .find(|p| p.join(".git").exists() && p.join("fixtures").is_dir())
        {
            base = repo.to_owned();
        }
    }
    let local = base.join("cub3d.toml");
    let default = base.join("fixtures/bracket-hole/cub3d.toml");
    let mut paths = Vec::new();
    if requested.as_ref().is_none_or(|p| p.starts_with(&base)) {
        if local.is_file() {
            paths.push(local.clone());
        }
        for dir in [&base, &base.join("fixtures")] {
            if !dir.is_dir() {
                continue;
            }
            for entry in fs::read_dir(dir)?.flatten() {
                let path = entry.path().join("cub3d.toml");
                if path.is_file() {
                    paths.push(path);
                }
            }
        }
    }
    if let Some(path) = &requested {
        paths.push(path.clone());
    }
    paths.sort();
    paths.dedup();
    ensure!(
        !paths.is_empty(),
        "No cub3d.toml found in this directory, its projects or fixtures."
    );
    let preferred = requested
        .as_ref()
        .unwrap_or(if local.is_file() { &local } else { &default });
    let mut parts: Vec<Part> = Vec::new();
    for path in paths {
        let project = match ProjectManifest::load(&path) {
            Ok(m) => m.project,
            Err(e) if path != *preferred => {
                eprintln!("Skipping {}: {e:#}", path.display());
                continue;
            }
            Err(e) => return Err(e),
        };
        let folder = path
            .parent()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy();
        let mut id = folder.to_string();
        let mut n = 2;
        while parts.iter().any(|part| part.id == id) {
            id = format!("{folder}-{n}");
            n += 1;
        }
        let manifest = path
            .strip_prefix(&base)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        parts.push(Part {
            id,
            name: project.name,
            manifest,
            path,
        });
    }
    ensure!(
        !parts.is_empty(),
        "Found cub3d.toml files, but none were valid."
    );
    parts.sort_by(|a, b| a.id.cmp(&b.id));
    let index = parts.iter().position(|p| p.path == *preferred).unwrap_or(0);
    Ok((parts, index))
}

struct Viewer {
    parts: Vec<Part>,
    autobuild: bool,
    // Serialize writers without blocking lightweight version requests during Sculta runs.
    changes: Mutex<()>,
    active: Mutex<Arc<Files>>,
}

impl Viewer {
    fn current(&self) -> Arc<Files> {
        self.active.lock().unwrap().clone()
    }

    fn change(&self, selection: Option<&str>) -> Result<Vec<u8>> {
        let _guard = self.changes.lock().unwrap();
        let current = self.current();
        let id = selection.unwrap_or(&current.id);
        let part = self
            .parts
            .iter()
            .find(|p| p.id == id)
            .context("Unknown project")?;
        let files = match Files::open(part, self.autobuild, selection.is_none()) {
            Ok(files) => Arc::new(files),
            Err(err) if selection.is_none() => {
                let mut state = current.state(&self.parts);
                let error = format!("{err:#}");
                state.build_error = Some(&error);
                return rebuild_response(&state);
            }
            Err(err) => return Err(err),
        };
        *self.active.lock().unwrap() = files.clone();
        let state = files.state(&self.parts);
        if selection.is_some() {
            return Ok(serde_json::to_vec(&state)?);
        }
        rebuild_response(&state)
    }
}

fn rebuild_response(state: &State<'_>) -> Result<Vec<u8>> {
    #[derive(Serialize)]
    struct Rebuild<'a> {
        ok: bool,
        error: Option<&'a str>,
        state: &'a State<'a>,
    }
    let error = state.build_error.or(state.mesh_error.as_deref());
    Ok(serde_json::to_vec(&Rebuild {
        ok: error.is_none(),
        error,
        state,
    })?)
}

fn start_server(
    base: &Path,
    path: Option<&Path>,
    port: u16,
    autobuild: bool,
) -> Result<ViewerServer> {
    let (parts, index) = discover(base, path)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .with_context(|| format!("cannot bind viewer to 127.0.0.1:{port}"))?;
    let active = Files::open(&parts[index], autobuild, false)?;
    let viewer = Arc::new(Viewer {
        parts,
        autobuild,
        changes: Mutex::new(()),
        active: Mutex::new(Arc::new(active)),
    });
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let worker = thread::spawn(move || {
        // Browsers may preconnect and leave a socket idle. Keep other requests moving.
        let mut clients: Vec<JoinHandle<()>> = Vec::new();
        for stream in listener.incoming() {
            if stopping.load(Ordering::Acquire) {
                break;
            }
            let stream = stream?;
            clients.retain(|client| !client.is_finished());
            if clients.len() < 8 {
                let viewer = viewer.clone();
                clients.push(thread::spawn(move || {
                    let _ = serve(stream, &viewer);
                }));
            }
        }
        for client in clients {
            let _ = client.join();
        }
        Ok(())
    });
    Ok(ViewerServer {
        addr,
        stop,
        worker: Some(worker),
    })
}

struct Files {
    id: String,
    failure: Option<(String, String)>,
    project: Project,
    mesh: PathBuf,
    report: PathBuf,
    build: PathBuf,
}

#[derive(Serialize)]
struct State<'a> {
    projects: &'a [Part],
    active_project: &'a str,
    build_error: Option<&'a str>,
    version_token: String,
    project_name: &'a str,
    profile: &'a str,
    units: &'a str,
    mesh: Option<Geometry>,
    mesh_error: Option<String>,
    verification: Option<Value>,
    verification_stale: bool,
    build_manifest: Option<Value>,
}

impl Files {
    fn open(part: &Part, autobuild: bool, force: bool) -> Result<Self> {
        let root = part.path.parent().context("manifest has no parent")?;
        let manifest = ProjectManifest::load(&part.path)?;
        let mut files = Self {
            id: part.id.clone(),
            project: manifest.project,
            mesh: root.join(manifest.outputs.mesh),
            report: root.join("out/verification.json"),
            build: root.join("out/build-manifest.json"),
            failure: None,
        };
        if force || (autobuild && !files.mesh.is_file()) {
            if let Err(err) = crate::sculta::build(Some(&part.path), force)
                .and_then(|_| crate::verify::verify_project(&part.path, false))
            {
                files.failure = Some((files.artifacts(), format!("{err:#}")));
            }
        }
        Ok(files)
    }
    fn version(&self) -> (String, Option<&str>) {
        let mut token = self.artifacts();
        let error = self
            .failure
            .as_ref()
            .filter(|(v, _)| v == &token)
            .map(|(_, e)| e.as_str());
        if let Some(e) = error {
            let mut hash = DefaultHasher::new();
            e.hash(&mut hash);
            token.push_str(&format!("-{:x}", hash.finish()));
        }
        (token, error)
    }

    // Only stat the artifacts on the polling path, even for very large meshes.
    fn artifacts(&self) -> String {
        let mut hash = DefaultHasher::new();
        self.id.hash(&mut hash);
        for path in [&self.mesh, &self.report, &self.build] {
            fs::metadata(path)
                .ok()
                .map(|m| (m.len(), m.modified().ok()))
                .hash(&mut hash);
        }
        format!("{:016x}", hash.finish())
    }

    fn state<'a>(&'a self, projects: &'a [Part]) -> State<'a> {
        // Sample first so a concurrent publication always triggers another refresh.
        let (version_token, build_error) = self.version();
        let (mesh, mesh_error) = match Geometry::load(&self.mesh) {
            Ok(data) => (Some(data), None),
            Err(err) => (None, Some(format!("{err:#}"))),
        };
        let read_json = |path: &Path| serde_json::from_slice(&fs::read(path).ok()?).ok();
        let modified = |path: &Path| path.metadata().ok()?.modified().ok();
        let verification_stale = modified(&self.report).is_some_and(|time| {
            [&self.mesh, &self.build]
                .iter()
                .any(|p| modified(p).is_some_and(|t| t > time))
        });
        State {
            version_token,
            projects,
            active_project: &self.id,
            build_error,
            project_name: &self.project.name,
            profile: &self.project.profile,
            units: &self.project.units,
            mesh,
            mesh_error,
            verification: read_json(&self.report),
            verification_stale,
            build_manifest: read_json(&self.build),
        }
    }
}

#[derive(Serialize)]
struct Geometry {
    unit: String,
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
    bbox_min: [f64; 3],
    bbox_max: [f64; 3],
    center: [f64; 3],
    radius: f64,
    defects: crate::stats::Defects,
}

impl Geometry {
    fn load(path: &Path) -> Result<Self> {
        let (mut mesh, glb) = mesh::load(path)?;
        if glb.is_some() {
            mesh.rotate_y_up_to_z_up();
        }
        Self::from_mesh(mesh)
    }
    fn from_mesh(mesh: mesh::Mesh) -> Result<Self> {
        ensure!(!mesh.triangles.is_empty(), "mesh has no triangles");
        let mut min = mesh.vertices[0];
        let mut max = min;
        for point in &mesh.vertices {
            for i in 0..3 {
                ensure!(point[i].is_finite(), "non-finite vertex coordinate");
                min[i] = min[i].min(point[i]);
                max[i] = max[i].max(point[i]);
            }
        }
        let center = std::array::from_fn(|i| min[i].midpoint(max[i]));
        let [x, y, z] = std::array::from_fn(|i| max[i] - center[i]);
        let radius = x.hypot(y).hypot(z);
        ensure!(radius.is_finite() && radius > 0., "invalid mesh extent");
        let extent = (0..3).map(|i| max[i] - min[i]).fold(0., f64::max);
        Ok(Self {
            defects: crate::stats::mesh_defects(&mesh, extent),
            unit: mesh.unit,
            vertices: mesh.vertices,
            triangles: mesh.triangles,
            bbox_min: min,
            bbox_max: max,
            center,
            radius,
        })
    }
}

const MAX_UPLOAD: u64 = 32 * 1024 * 1024;

fn post(viewer: &Viewer, path: &str, mut input: impl Read, length: u64) -> Result<Vec<u8>> {
    match path {
        "/api/select" => {
            ensure!(length <= 16384, "Selection too large");
            #[derive(Deserialize)]
            struct Selection {
                id: String,
            }
            let mut data = vec![0; length as usize];
            input.read_exact(&mut data)?;
            let selection: Selection = serde_json::from_slice(&data)?;
            viewer.change(Some(&selection.id))
        }
        "/api/rebuild" => viewer.change(None),
        "/api/upload" | "/api/upload-3mf" => {
            ensure!(
                length > 0 && length <= MAX_UPLOAD,
                "Choose a nonempty .3mf or .glb file up to 32 MB"
            );
            let mut data = vec![0; length as usize];
            input.read_exact(&mut data).context("Incomplete upload")?;
            #[derive(Serialize)]
            struct Upload {
                ok: bool,
                mesh: Geometry,
            }
            let mesh = if data.starts_with(b"glTF") {
                let mut glb = crate::glb::parse(&data).context("Cannot read GLB")?;
                glb.mesh.rotate_y_up_to_z_up();
                glb.mesh
            } else {
                mesh::read_3mf(io::Cursor::new(data)).context("Cannot read 3MF")?
            };
            let mesh = Geometry::from_mesh(mesh)?;
            Ok(serde_json::to_vec(&Upload { ok: true, mesh })?)
        }
        _ => anyhow::bail!("Unknown endpoint"),
    }
}

fn serve(stream: TcpStream, viewer: &Viewer) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    // Keep buffered body bytes when the headers and upload arrive together.
    let mut input = BufReader::new(&stream);
    let Headers {
        request,
        length,
        host,
        origin,
    } = match read_headers(&mut input) {
        Ok(headers) => headers,
        Err(err) => {
            return respond(
                stream,
                "400 Bad Request",
                "text/plain",
                err.to_string().as_bytes(),
            )
        }
    };
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts
        .next()
        .unwrap_or_default()
        .split('?')
        .next()
        .unwrap_or_default();
    let json = "application/json";
    let body;
    let (status, mime, bytes) = match (method, path) {
        _ if !matches!(host.split(':').next(), Some("127.0.0.1" | "localhost"))
            || (method == "POST" && origin.is_some_and(|o| o != format!("http://{host}"))) =>
        {
            ("403 Forbidden", "text/plain", b"Forbidden".as_slice())
        }
        ("GET", "/") => ("200 OK", "text/html; charset=utf-8", HTML.as_bytes()),
        ("GET", "/api/state") => {
            body = serde_json::to_vec(&viewer.current().state(&viewer.parts))?;
            ("200 OK", json, body.as_slice())
        }
        ("GET", "/api/version") => {
            body = serde_json::to_vec(
                &serde_json::json!({"version_token":viewer.current().version().0}),
            )?;
            ("200 OK", json, body.as_slice())
        }
        ("POST", "/api/select" | "/api/rebuild" | "/api/upload" | "/api/upload-3mf") => {
            let status = match post(viewer, path, input, length.unwrap_or(0)) {
                Ok(data) => {
                    body = data;
                    "200 OK"
                }
                Err(e) => {
                    body = serde_json::to_vec(
                        &serde_json::json!({"ok":false,"error":format!("{e:#}")}),
                    )?;
                    "400 Bad Request"
                }
            };
            (status, json, body.as_slice())
        }
        _ => ("404 Not Found", "text/plain", b"Not Found".as_slice()),
    };
    respond(stream, status, mime, bytes)
}

struct Headers {
    request: String,
    length: Option<u64>,
    host: String,
    origin: Option<String>,
}

fn read_headers(input: &mut impl BufRead) -> Result<Headers> {
    let mut lines = input.take(16384).lines();
    let request = lines.next().context("empty request")??;
    let mut length = None;
    let mut host = String::new();
    let mut origin = None;
    loop {
        let line = lines.next().context("Incomplete headers")??;
        if line.is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').context("Invalid header")?;
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "host" => host = value.to_ascii_lowercase(),
            "origin" => origin = Some(value.to_ascii_lowercase()),
            "content-length" => {
                ensure!(length.is_none(), "Duplicate length");
                length = Some(value.parse::<u64>()?);
            }
            "transfer-encoding" => anyhow::bail!("Unsupported transfer encoding"),
            _ => {}
        }
    }
    Ok(Headers {
        request,
        length,
        host,
        origin,
    })
}

fn respond(mut stream: TcpStream, status: &str, mime: &str, bytes: &[u8]) -> Result<()> {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", bytes.len())?;
    stream.write_all(bytes)?;
    stream.flush()?;
    if status == "400 Bad Request" {
        // Send EOF before draining a rejected upload. Closing with unread data can reset TCP.
        stream.shutdown(Shutdown::Write)?;
        stream.set_read_timeout(Some(Duration::from_millis(50)))?;
        let deadline = Instant::now() + Duration::from_millis(250);
        let mut buf = [0; 8192];
        while Instant::now() < deadline {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn get(server: &ViewerServer, path: &str) -> Result<(String, String)> {
        request(server, "GET", path, &[])
    }
    fn request(
        server: &ViewerServer,
        method: &str,
        path: &str,
        data: &[u8],
    ) -> Result<(String, String)> {
        let mut client = TcpStream::connect(server.addr)?;
        client.set_read_timeout(Some(Duration::from_secs(30)))?;
        write!(
            client,
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\n\r\n",
            server.addr,
            data.len()
        )?;
        client.write_all(data)?;
        let mut response = String::new();
        client.read_to_string(&mut response)?;
        let (head, body) = response.split_once("\r\n\r\n").context("missing headers")?;
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        Ok((head.to_owned(), body.to_owned()))
    }

    fn json(server: &ViewerServer, path: &str) -> Result<Value> {
        let (headers, data) = get(server, path)?;
        assert!(headers.starts_with("HTTP/1.1 200 OK"));
        assert!(headers.contains("Content-Type: application/json"));
        assert!(headers.contains("Cache-Control: no-store"));
        Ok(serde_json::from_str(&data)?)
    }

    fn triangle(path: &Path, width: u32) -> Result<()> {
        let mut zip = ZipWriter::new(fs::File::create(path)?);
        zip.start_file(
            "3D/3dmodel.model",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )?;
        write!(
            zip,
            r#"<model unit="millimeter"><resources><object id="1"><mesh>
          <vertices><vertex x="0" y="0" z="2"/><vertex x="{width}" y="0" z="2"/><vertex x="0" y="4" z="2"/></vertices>
          <triangles><triangle v1="0" v2="1" v3="2"/></triangles>
          </mesh></object></resources><build><item objectid="1"/></build></model>"#
        )?;
        zip.finish()?;
        Ok(())
    }

    #[test]
    fn viewer_routes_and_shutdown() -> Result<()> {
        let dir = tempfile::tempdir()?;
        manifest::init(dir.path(), false)?;
        let out = dir.path().join("out");
        fs::create_dir(&out)?;
        triangle(&out.join("part.3mf"), 3)?;
        fs::write(
            out.join("build-manifest.json"),
            r#"{"sculta_version":"test"}"#,
        )?;
        fs::write(
            out.join("verification.json"),
            r#"{"status":"pass","stats":{"vertices":3}}"#,
        )?;
        let server = start_server(dir.path(), None, 0, false)?;
        assert_eq!(
            server.url(),
            format!("http://127.0.0.1:{}", server.addr.port())
        );
        for path in ["/", "/?view=front&hud=none"] {
            let (head, html) = get(&server, path)?;
            assert!(head.starts_with("HTTP/1.1 200 OK"));
            assert!(head.contains("Content-Type: text/html; charset=utf-8"));
            assert!(html.contains("cub3dViewer"));
        }
        assert!(get(&server, "/cub3d.toml")?
            .0
            .starts_with("HTTP/1.1 404 Not Found"));
        let state = json(&server, "/api/state")?;
        assert_eq!(state["project_name"], "part");
        assert_eq!(state["profile"], "mesh_basic");
        assert_eq!(state["units"], "mm");
        let mesh = &state["mesh"];
        assert_eq!(mesh["unit"], "millimeter");
        assert_eq!(mesh["vertices"][1], serde_json::json!([3., 0., 2.]));
        assert_eq!(mesh["triangles"], serde_json::json!([[0, 1, 2]]));
        assert_eq!(mesh["center"], serde_json::json!([1.5, 2., 2.]));
        assert_eq!(mesh["radius"], 2.5);
        assert_eq!(
            mesh["defects"],
            serde_json::json!({
                "open_edges": [[0,1],[1,2],[0,2]],
                "non_manifold_edges": [],
                "inconsistent_winding_edges": [],
                "degenerate_triangles": []
            })
        );
        assert_eq!(state["verification"]["stats"]["vertices"], 3);
        assert_eq!(state["verification_stale"], false);
        assert_eq!(state["build_manifest"]["sculta_version"], "test");
        let version = json(&server, "/api/version")?;
        assert_eq!(
            version,
            serde_json::json!({"version_token":state["version_token"]})
        );
        let mesh_path = out.join("part.3mf");
        triangle(&mesh_path, 123)?;
        // Force a later timestamp even on filesystems with coarse write times.
        let report_time = out.join("verification.json").metadata()?.modified()?;
        fs::File::options()
            .write(true)
            .open(mesh_path)?
            .set_modified(report_time + Duration::from_secs(5))?;
        assert_ne!(version, json(&server, "/api/version")?);
        let updated = json(&server, "/api/state")?;
        assert_eq!(updated["mesh"]["bbox_max"][0], 123.);
        assert_eq!(updated["verification_stale"], true);
        let addr = server.addr;
        drop(server);
        assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
        Ok(())
    }

    #[test]
    fn watches_missing_and_unreadable_artifacts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        manifest::init(dir.path(), false)?;
        let path = dir.path().join("cub3d.toml");
        fs::write(
            &path,
            fs::read_to_string(&path)?.replace("out/part.3mf", "custom.3mf"),
        )?;
        let server = start_server(dir.path(), Some(&path), 0, false)?;
        let out = dir.path().join("out");
        let mesh = dir.path().join("custom.3mf");
        let empty = json(&server, "/api/state")?;
        assert!(empty["mesh"].is_null() && empty["mesh_error"].is_string());
        assert!(empty["verification"].is_null() && empty["build_manifest"].is_null());
        fs::write(&mesh, "broken")?;
        let broken = json(&server, "/api/state")?;
        assert_ne!(broken["version_token"], empty["version_token"]);
        assert!(broken["mesh"].is_null() && broken["mesh_error"].is_string());
        triangle(&mesh, 3)?;
        assert!(json(&server, "/api/state")?["mesh"].is_object());
        fs::create_dir(&out)?;
        let mut token = json(&server, "/api/version")?;
        for file in ["verification.json", "build-manifest.json"] {
            fs::write(out.join(file), "{}")?;
            let next = json(&server, "/api/version")?;
            assert_ne!(token, next);
            token = next;
        }
        fs::remove_file(mesh)?;
        assert_ne!(token, json(&server, "/api/version")?);
        Ok(())
    }

    fn send(server: &ViewerServer, path: &str, data: &[u8], code: u16) -> Result<Value> {
        let (head, body) = request(server, "POST", path, data)?;
        assert!(
            head.starts_with(&format!("HTTP/1.1 {code} ")),
            "{head} {body}"
        );
        Ok(serde_json::from_str(&body)?)
    }

    #[test]
    fn discovery_distinguishes_missing_and_invalid_manifests() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path();
        let error = || discover(base, None).err().unwrap().to_string();
        assert!(error().contains("No cub3d.toml found"));
        fs::create_dir(base.join("bad"))?;
        fs::write(base.join("bad/cub3d.toml"), "garbage [[[")?;
        assert!(error().contains("none were valid"));
        manifest::init(&base.join("good"), false)?;
        assert_eq!(discover(base, None)?.0.len(), 1);
        Ok(())
    }

    #[test]
    fn discovery_and_selection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path();
        for part in [
            "fixtures/bracket-hole",
            "alpha",
            "fixtures/zeta",
            "ignored/nested",
        ] {
            manifest::init(&base.join(part), false)?;
        }
        let server = start_server(base, None, 0, false)?;
        let state = json(&server, "/api/state")?;
        assert_eq!(state["active_project"], "bracket-hole");
        assert!(state["mesh"].is_null() && state["build_error"].is_null());
        let parts = state["projects"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0]["id"], "alpha");
        assert_eq!(parts[1]["manifest"], "fixtures/bracket-hole/cub3d.toml");
        assert_eq!(parts[2]["id"], "zeta");
        let next = send(&server, "/api/select", br#"{"id":"alpha"}"#, 200)?;
        assert_eq!(next["active_project"], "alpha");
        assert_ne!(next["version_token"], state["version_token"]);
        assert_eq!(
            next["version_token"],
            json(&server, "/api/version")?["version_token"]
        );
        assert_eq!(
            send(&server, "/api/select", br#"{"id":"../ignored"}"#, 400)?["ok"],
            false
        );
        assert_eq!(json(&server, "/api/state")?, next);
        manifest::init(base, false)?;
        let (parts, i) = discover(base, None)?;
        assert_eq!(parts[i].manifest, "cub3d.toml");
        let (parts, i) = discover(base, Some(Path::new("fixtures/zeta/cub3d.toml")))?;
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[i].id, "zeta");
        Ok(())
    }

    #[test]
    fn upload_is_temporary_and_validated() -> Result<()> {
        let dir = tempfile::tempdir()?;
        manifest::init(dir.path(), false)?;
        let server = start_server(dir.path(), None, 0, false)?;
        let mut client = TcpStream::connect(server.addr)?;
        write!(
            client,
            "POST /api/upload-3mf HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\n\r\n",
            server.addr,
            MAX_UPLOAD + 1
        )?;
        let mut response = String::new();
        client.read_to_string(&mut response)?;
        assert!(response.starts_with("HTTP/1.1 400") && response.contains("32 MB"));
        let before = json(&server, "/api/state")?;
        let path = dir.path().join("test.3mf");
        triangle(&path, 3)?;
        let uploaded = send(&server, "/api/upload-3mf", &fs::read(path)?, 200)?;
        assert_eq!(uploaded["ok"], true);
        assert_eq!(uploaded["mesh"]["center"], serde_json::json!([1.5, 2., 2.]));
        assert_eq!(uploaded["mesh"]["radius"], 2.5);
        for data in [b"invalid".as_slice(), b""] {
            let bad = send(&server, "/api/upload-3mf", data, 400)?;
            assert_eq!(bad["ok"], false);
            assert!(bad["error"].is_string());
        }
        assert_eq!(json(&server, "/api/state")?, before);
        Ok(())
    }

    #[test]
    fn autobuild_and_failed_rebuild() -> Result<()> {
        let dir = tempfile::tempdir()?;
        manifest::init(dir.path(), false)?;
        let server = start_server(dir.path(), None, 0, true)?;
        let state = json(&server, "/api/state")?;
        if manifest::find_sculta().is_ok() {
            assert_eq!(
                state["verification"]["status"], "pass",
                "{}",
                state["build_error"]
            );
            assert!(state["mesh"].is_object());
        } else {
            assert!(state["build_error"].is_string());
        }
        fs::remove_file(dir.path().join("src/part.pipe"))?;
        let failed = send(&server, "/api/rebuild", b"", 200)?;
        assert_eq!(failed["ok"], false);
        assert!(failed["error"].is_string());
        assert_eq!(failed["state"]["mesh"], state["mesh"]);
        Ok(())
    }

    #[test]
    fn viewer_defects_use_displayed_glb_indices() -> Result<()> {
        let mut mesh = crate::glb::parse(&crate::glb::tests::cube())?.mesh;
        assert!(mesh.weld_seams);
        mesh.rotate_y_up_to_z_up();
        let removed = mesh.triangles.remove(0);
        // Split a remaining face at its attribute seams.
        for index in &mut mesh.triangles[0] {
            mesh.vertices.push(mesh.vertices[*index]);
            *index = mesh.vertices.len() - 1;
        }
        let corners = removed.map(|i| mesh.vertices[i]);
        let geometry = Geometry::from_mesh(mesh)?;
        assert_eq!(geometry.defects.open_edges.len(), 3);
        for edge in geometry.defects.open_edges {
            assert!(edge
                .iter()
                .all(|&i| corners.contains(&geometry.vertices[i])));
        }
        Ok(())
    }

    #[test]
    fn glb_project_and_upload_use_z_up() -> Result<()> {
        let dir = tempfile::tempdir()?;
        manifest::init(dir.path(), false)?;
        let path = dir.path().join("cub3d.toml");
        let mut p = ProjectManifest::load(&path)?;
        p.project.profile = "game".into();
        p.verify.expected_components = None;
        p.verify.volume_mm3 = None;
        p.outputs.mesh = "cube.glb".into();
        fs::write(path, toml::to_string(&p)?)?;
        let bytes = crate::glb::tests::cube();
        fs::write(dir.path().join(p.outputs.mesh), &bytes)?;
        let server = start_server(dir.path(), None, 0, false)?;
        let state = json(&server, "/api/state")?;
        let uploaded = send(&server, "/api/upload", &bytes, 200)?;
        assert_eq!(uploaded["mesh"], state["mesh"]);
        assert_eq!(uploaded["mesh"]["unit"], "meter");
        assert_eq!(
            uploaded["mesh"]["vertices"][6],
            serde_json::json!([0., -1., 1.])
        );
        assert_eq!(send(&server, "/api/upload", b"glTF", 400)?["ok"], false);
        Ok(())
    }

    #[test]
    fn rejected_requests_receive_complete_responses() -> Result<()> {
        let dir = tempfile::tempdir()?;
        manifest::init(dir.path(), false)?;
        let server = start_server(dir.path(), None, 0, false)?;
        let (head, body) = request(&server, "POST", "/api/select", &[0; 16385])?;
        assert!(head.starts_with("HTTP/1.1 400"));
        assert!(body.contains("Selection too large"));
        for header in [
            "No colon",
            "Content-Length: -1",
            "Content-Length: invalid",
            "Content-Length: 0\r\nContent-Length: 0",
            "Transfer-Encoding: chunked",
            &format!("Long: {}", "x".repeat(16384)),
        ] {
            let mut client = TcpStream::connect(server.addr)?;
            client.set_read_timeout(Some(Duration::from_secs(5)))?;
            write!(
                client,
                "POST /api/select HTTP/1.1\r\nHost: {}\r\n{header}\r\n\r\n",
                server.addr
            )?;
            let mut response = String::new();
            client.read_to_string(&mut response)?;
            assert!(
                response.starts_with("HTTP/1.1 400 Bad Request"),
                "{response}"
            );
        }
        Ok(())
    }
}
