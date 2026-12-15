use anyhow::{ensure, Context, Result};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const HTML: &[u8] = include_bytes!("../studio_dist/index.html");
const JS: &[u8] = include_bytes!("../studio_dist/main.js");

mod content;
use crate::{
    config, diagnostics,
    reviews::{Action, Store},
};
pub use content::Content;
use std::path::Path;
pub fn run(port: Option<u16>, no_open: bool, content: Content) -> Result<()> {
    let content = Arc::new(content);
    let mut server = start_server(port.unwrap_or(7331), content.clone()).or_else(|err| {
        if port.is_none()
            && err
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::AddrInUse)
        {
            start_server(0, content)
        } else {
            Err(err)
        }
    })?;
    let url = server.url();
    eprintln!("Cub3D Studio: {url}");
    if !no_open {
        #[cfg(windows)]
        let mut open = {
            let system = std::env::var_os("SystemRoot").context("missing SystemRoot")?;
            let mut cmd =
                Command::new(std::path::PathBuf::from(system).join("System32/rundll32.exe"));
            cmd.arg("url.dll,FileProtocolHandler");
            cmd
        };
        #[cfg(target_os = "macos")]
        let mut open = Command::new("/usr/bin/open");
        #[cfg(not(any(windows, target_os = "macos")))]
        let mut open = Command::new("/usr/bin/xdg-open");
        if !open
            .arg(&url)
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            eprintln!("Could not launch browser. Open {url} manually.");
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

pub fn start_server(port: u16, content: Arc<Content>) -> Result<ViewerServer> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .with_context(|| format!("cannot bind viewer to 127.0.0.1:{port}"))?;
    let addr = listener.local_addr()?;

    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let reviews = Arc::new(content.review_store()?);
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
                let content = content.clone();
                let reviews = reviews.clone();
                clients.push(thread::spawn(move || {
                    let _ = serve(stream, &content, reviews.as_ref().as_ref());
                }));
            } else {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                let _ = respond(
                    stream,
                    "503 Service Unavailable",
                    "text/plain",
                    b"Studio busy",
                    "Retry-After: 1\r\n",
                );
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

struct Headers {
    request: String,
    host: String,
    origin: Option<String>,
    length: Option<u64>,
    authorization: Option<String>,
}

fn read_headers(input: &mut impl BufRead) -> Result<Headers> {
    let mut lines = input.take(16384).lines();
    let request = lines.next().context("empty request")??;
    let mut host = None;
    let mut origin = None;
    let mut authorization = None;
    let mut length = None;
    loop {
        let line = lines.next().context("incomplete headers")??;
        if line.is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').context("invalid header")?;
        let value = value.trim();
        ensure!(
            !key.is_empty() && !key.contains(char::is_whitespace),
            "invalid header name"
        );
        match key.to_ascii_lowercase().as_str() {
            "authorization" => ensure!(
                authorization.replace(value.to_string()).is_none(),
                "duplicate authorization"
            ),
            "host" => ensure!(
                host.replace(value.to_ascii_lowercase()).is_none(),
                "duplicate host"
            ),
            "origin" => ensure!(
                origin.replace(value.to_ascii_lowercase()).is_none(),
                "duplicate origin"
            ),
            "content-length" => ensure!(
                value.bytes().all(|b| b.is_ascii_digit())
                    && length.replace(value.parse::<u64>()?).is_none(),
                "unexpected body"
            ),
            "transfer-encoding" => anyhow::bail!("unexpected transfer encoding"),
            _ => (),
        }
    }
    Ok(Headers {
        request,
        host: host.context("missing Host")?,
        origin,
        authorization,
        length,
    })
}

fn serve(stream: TcpStream, content: &Content, reviews: Option<&Store>) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut input = BufReader::new(&stream);
    let Ok(Headers {
        request,
        host,
        origin,
        authorization,
        length,
    }) = read_headers(&mut input)
    else {
        return error(stream, "400 Bad Request", "invalid_headers");
    };
    let port = stream.local_addr()?.port();
    if !(host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}"))
        || origin
            .as_ref()
            .is_some_and(|o| o != &format!("http://{host}"))
    {
        return error(stream, "403 Forbidden", "invalid_origin");
    }
    let mut words = request.split_ascii_whitespace();
    let (Some(method), Some(target), Some("HTTP/1.1" | "HTTP/1.0"), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return respond(
            stream,
            "400 Bad Request",
            "text/plain",
            b"Invalid request",
            "",
        );
    };
    let review = target.strip_prefix("/api/reviews/");
    if method == "POST" && (target == "/api/inspect-upload" || review.is_some()) {
        let upload = if let Some(route) = review {
            let Some(store) = reviews else {
                return error(stream, "403 Forbidden", "reviews_disabled");
            };
            if authorization != Some(format!("Bearer {}", store.token())) {
                return error(stream, "403 Forbidden", "unauthorized_review");
            }
            let Ok(action) = Action::parse(route) else {
                return error(stream, "400 Bad Request", "invalid_review_route");
            };
            Some((store, action))
        } else {
            None
        };
        if origin.is_none() {
            return error(stream, "403 Forbidden", "missing_origin");
        }
        let Some(size) = length else {
            return error(stream, "411 Length Required", "missing_length");
        };
        if size
            > upload
                .as_ref()
                .map_or(content::LIMIT, |(_, action)| action.limit())
        {
            return error(stream, "413 Payload Too Large", "upload_too_large");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut bytes = Vec::new();
        let mut buf = [0; 16384];
        while bytes.len() < size as usize {
            let n = (size as usize - bytes.len()).min(buf.len());
            match input.read(&mut buf[..n]) {
                Ok(0) | Err(_) => return error(stream, "400 Bad Request", "incomplete_upload"),
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
            }
            if Instant::now() > deadline {
                return error(stream, "408 Request Timeout", "upload_timeout");
            }
        }
        if let Some((store, action)) = upload {
            return match store.handle(action, &bytes) {
                Ok(body) => respond(
                    stream,
                    "200 OK",
                    "application/json",
                    &serde_json::to_vec(&body)?,
                    "",
                ),
                Err((status, code)) => error(
                    stream,
                    match status {
                        400 => "400 Bad Request",
                        404 => "404 Not Found",
                        409 => "409 Conflict",
                        413 => "413 Payload Too Large",
                        _ => "500 Internal Server Error",
                    },
                    code,
                ),
            };
        }
        return inspect(stream, Path::new("upload.glb"), &bytes);
    }
    if method != "GET" {
        return respond(
            stream,
            "405 Method Not Allowed",
            "text/plain",
            b"Use GET",
            "Allow: GET\r\n",
        );
    }
    if length.unwrap_or_default() != 0 {
        return error(stream, "400 Bad Request", "unexpected_body");
    }
    let (route, query) = target
        .split_once('?')
        .map_or((target, None), |(p, q)| (p, Some(q)));
    match route {
        "/" | "/index.html" => {
            let frame = content.frames();
            let policy = format!("Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self' blob: data:; img-src 'self' blob: data:; frame-src {frame}; frame-ancestors 'none'; base-uri 'none'\r\nReferrer-Policy: origin\r\n");
            respond(stream, "200 OK", "text/html; charset=utf-8", HTML, &policy)
        }
        "/api/config" => respond(
            stream,
            "200 OK",
            "application/json",
            &serde_json::to_vec(&{
                let mut data = content.config();
                if let Some(store) = reviews {
                    data["reviewToken"] = store.token().into();
                }
                data
            })?,
            "",
        ),
        "/api/asset" | "/api/diagnostics" => {
            let name = match query {
                None => None,
                Some(q) => match q
                    .strip_prefix("target=")
                    .filter(|s| !s.contains('&'))
                    .and_then(content::decode)
                {
                    Some(name) => Some(name),
                    None => return error(stream, "400 Bad Request", "invalid_target"),
                },
            };
            let Some((path, bytes)) = content.asset(name.as_deref()) else {
                return error(stream, "404 Not Found", "missing_asset");
            };
            if route == "/api/diagnostics" {
                return inspect(stream, path, &bytes);
            }
            let hash = config::sha256(&bytes);
            respond(
                stream,
                "200 OK",
                "model/gltf-binary",
                &bytes,
                &format!("ETag: \"{hash}\"\r\nX-Content-SHA256: {hash}\r\n"),
            )
        }
        "/main.js" => respond(stream, "200 OK", "text/javascript; charset=utf-8", JS, ""),
        _ => match content.resource(route) {
            Some((mime, bytes)) => respond(stream, "200 OK", mime, &bytes, ""),
            None => error(stream, "404 Not Found", "not_found"),
        },
    }
}

fn error(stream: TcpStream, status: &str, code: &str) -> Result<()> {
    let body = serde_json::json!({"ok":false,"schema_version":"cub3d.error.v1","error":{"code":code,"message":code.replace('_'," ")}});
    respond(
        stream,
        status,
        "application/json",
        &serde_json::to_vec(&body)?,
        "",
    )
}

fn inspect(stream: TcpStream, path: &Path, bytes: &[u8]) -> Result<()> {
    match diagnostics::analyze_bytes(path, bytes) {
        Ok(report) => respond(
            stream,
            "200 OK",
            "application/json",
            &serde_json::to_vec(&report)?,
            "",
        ),
        Err(_) => error(
            stream,
            "422 Unprocessable Entity",
            "invalid_or_unsupported_glb",
        ),
    }
}

fn respond(
    mut stream: TcpStream,
    status: &str,
    mime: &str,
    bytes: &[u8],
    headers: &str,
) -> Result<()> {
    let csp = if mime.starts_with("text/html") {
        ""
    } else {
        "Content-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\n"
    };
    write!(stream, "HTTP/1.1 {status}\r\n{headers}Content-Type: {mime}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\n{csp}Cross-Origin-Resource-Policy: same-origin\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", bytes.len())?;
    stream.write_all(bytes)?;
    stream.flush()?;
    if !status.starts_with('2') {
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
    fn get(server: &ViewerServer, request: &str) -> Vec<u8> {
        let mut stream = TcpStream::connect(server.addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(stream, "{request}\r\n\r\n").unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn exact_target_routes_and_policy() -> Result<()> {
        let path = Path::new("fixtures/textured-pbr.glb");
        for stage in [false, true] {
            let content = Content::new(
                (!stage).then_some(path),
                stage.then_some("http://localhost:5173"),
                None,
            )?;
            let server = start_server(0, Arc::new(content))?;
            let request = |p: &str| {
                get(
                    &server,
                    &format!("GET {p} HTTP/1.1\r\nHost: {}", server.addr),
                )
            };
            let config = String::from_utf8(request("/api/config"))?;
            let data: serde_json::Value =
                serde_json::from_str(config.split_once("\r\n\r\n").unwrap().1)?;
            assert_eq!(data["mode"], if stage { "stage" } else { "asset" });
            assert_eq!(data["background"], "transparent");
            let asset = request("/api/asset");
            let html = String::from_utf8(request("/"))?;
            if stage {
                assert!(asset.starts_with(b"HTTP/1.1 404"));
                assert!(html.contains("frame-src http://localhost:5173;"));
                assert_eq!(data["url"], "http://localhost:5173");
            } else {
                assert!(html.contains("frame-src 'none';"));
                assert!(
                    asset.starts_with(b"HTTP/1.1 200") && asset.ends_with(&std::fs::read(path)?)
                );
            }
            for bad in [
                "/api/asset/",
                "/api/asset/../config",
                "/api/diagnostics/",
                "/api/reviews",
            ] {
                assert!(request(bad).starts_with(b"HTTP/1.1 404"));
            }
        }
        Ok(())
    }

    #[test]
    fn embedded_only_and_shutdown() -> Result<()> {
        let server = start_server(0, Arc::new(Content::new(None, None, None)?))?;
        let addr = server.addr;
        assert!(addr.ip().is_loopback());
        for (path, expected) in [("/", HTML), ("/main.js?v=1", JS)] {
            let response = get(&server, &format!("GET {path} HTTP/1.1\r\nHost: {addr}"));
            assert!(response.starts_with(b"HTTP/1.1 200"));
            assert!(response.ends_with(expected));
            assert!(String::from_utf8_lossy(&response).contains("Content-Security-Policy"));
        }
        for (request, status) in [
            ("GET / HTTP/1.1\r\nHost: evil", 403),
            ("GET / HTTP/1.1\r\nHost: ADDR\r\nOrigin: http://evil", 403),
            ("GET / HTTP/1.1\r\nHost: ADDR\r\nHost: ADDR", 400),
            (
                "GET / HTTP/1.1\r\nHost: ADDR\r\nTransfer-Encoding: chunked",
                400,
            ),
            ("POST / HTTP/1.1\r\nHost: ADDR", 405),
            ("GET /../Cargo.toml HTTP/1.1\r\nHost: ADDR", 404),
            ("GET /%2e%2e/secret HTTP/1.1\r\nHost: ADDR", 404),
        ] {
            let bytes = get(&server, &request.replace("ADDR", &addr.to_string()));
            assert!(
                bytes.starts_with(format!("HTTP/1.1 {status}").as_bytes()),
                "{request}"
            );
        }
        drop(server);
        Ok(())
    }
}
