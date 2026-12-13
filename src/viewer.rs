use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::{
    manifest::{Project, ProjectManifest},
    mesh,
};

const HTML: &str = include_str!("viewer.html");
const DEFAULT_PORT: u16 = 7331;

pub fn run(path: &Path, port: Option<u16>, no_open: bool) -> Result<()> {
    let mut server = start_server(path, port.unwrap_or(DEFAULT_PORT)).or_else(|err| {
        if port.is_none()
            && err
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::AddrInUse)
        {
            start_server(path, 0)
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

pub fn start_server(manifest_path: &Path, port: u16) -> Result<ViewerServer> {
    let manifest = ProjectManifest::load(manifest_path)?;
    let root = manifest_path.parent().context("manifest has no parent")?;
    let files = Arc::new(Files {
        project: manifest.project,
        mesh: root.join(manifest.outputs.mesh),
        report: root.join("out/verification.json"),
        build: root.join("out/build-manifest.json"),
    });
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .with_context(|| format!("cannot bind viewer to 127.0.0.1:{port}"))?;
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
                let files = files.clone();
                clients.push(thread::spawn(move || {
                    let _ = serve(stream, &files);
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
    project: Project,
    mesh: PathBuf,
    report: PathBuf,
    build: PathBuf,
}

#[derive(Serialize)]
struct State<'a> {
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
    // Only stat the artifacts on the polling path, even for very large meshes.
    fn version(&self) -> String {
        let mut hash = DefaultHasher::new();
        for path in [&self.mesh, &self.report, &self.build] {
            fs::metadata(path)
                .ok()
                .map(|m| (m.len(), m.modified().ok()))
                .hash(&mut hash);
        }
        format!("{:016x}", hash.finish())
    }

    fn state(&self) -> State<'_> {
        // Sample first so a concurrent publication always triggers another refresh.
        let version_token = self.version();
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
}

impl Geometry {
    fn load(path: &Path) -> Result<Self> {
        let mesh = mesh::read_3mf(path)?;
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
        Ok(Self {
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

fn serve(mut stream: TcpStream, files: &Files) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut lines = BufReader::new((&stream).take(16384)).lines();
    let request = lines.next().context("empty request")??;
    let mut parts = request.split_whitespace();
    let method = parts.next();
    let path = parts.next().unwrap_or_default().split('?').next();
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("host") {
                let host = value.trim().split(':').next().unwrap_or_default();
                ensure!(
                    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"),
                    "invalid host"
                );
            }
        }
    }
    let json = "application/json";
    let body;
    let (status, mime, bytes) = match (method, path) {
        (Some("GET"), Some("/")) => ("200 OK", "text/html; charset=utf-8", HTML.as_bytes()),
        (Some("GET"), Some("/api/state")) => {
            body = serde_json::to_vec(&files.state())?;
            ("200 OK", json, body.as_slice())
        }
        (Some("GET"), Some("/api/version")) => {
            body = serde_json::to_vec(&serde_json::json!({"version_token": files.version()}))?;
            ("200 OK", json, body.as_slice())
        }
        _ => ("404 Not Found", "text/plain", b"Not Found".as_slice()),
    };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", bytes.len())?;
    stream.write_all(bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn get(server: &ViewerServer, path: &str) -> Result<(String, String)> {
        let mut client = TcpStream::connect(server.addr)?;
        client.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            client,
            "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
            server.addr
        )?;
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
        let server = start_server(&dir.path().join("cub3d.toml"), 0)?;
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
        let server = start_server(&path, 0)?;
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
}
