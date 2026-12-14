use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs, io,
    net::{Ipv4Addr, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tungstenite::{client::client_with_config, protocol::WebSocketConfig, Message, WebSocket};

type Socket = WebSocket<TcpStream>;
const TIMEOUT: Duration = Duration::from_secs(30);

struct Browser {
    child: Child,
    profile: TempDir,
}

impl Browser {
    fn launch(exe: &Path) -> Result<Self> {
        let profile = tempfile::Builder::new().prefix("cub3d-cdp-").tempdir()?;
        let mut dir = std::ffi::OsString::from("--user-data-dir=");
        dir.push(profile.path());
        let mut command = Command::new(exe);
        // Opt-in for trusted test fixtures in Windows environments that prohibit
        // Chromium's child-process IPC. Never enable this for production capture.
        #[cfg(all(windows, debug_assertions))]
        if std::env::var("CUB3D_TEST_SINGLE_PROCESS").as_deref() == Ok("1")
            && exe
                .file_name()
                .is_some_and(|name| name == "headless_shell.exe")
        {
            command.args(["--single-process", "--enable-gpu", "--use-angle=d3d11"]);
        }
        let child = command
            .arg(dir)
            .args([
                "--headless=new",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-sync",
                "--disable-extensions",
                "--disable-component-update",
                "--remote-debugging-address=127.0.0.1",
                "--remote-debugging-port=0",
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(if std::env::var_os("CUB3D_BROWSER_LOG").is_some() {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .with_context(|| format!("cannot start {}", exe.display()))?;
        Ok(Self { child, profile })
    }

    fn connect(&mut self) -> Result<Socket> {
        // Read the browser's own ephemeral endpoint. Never follow redirects or accept a remote host.
        let file = self.profile.path().join("DevToolsActivePort");
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(status) = self.child.try_wait()? {
                bail!("browser exited during startup: {status}");
            }
            if let Ok(s) = fs::read_to_string(&file) {
                if let Some((port, path)) = endpoint(&s) {
                    let tcp = TcpStream::connect_timeout(
                        &(Ipv4Addr::LOCALHOST, port).into(),
                        Duration::from_secs(3),
                    )?;
                    tcp.set_read_timeout(Some(TIMEOUT))?;
                    tcp.set_write_timeout(Some(Duration::from_secs(3)))?;
                    let config = WebSocketConfig::default()
                        .max_frame_size(Some(100 * 1024 * 1024))
                        .max_message_size(Some(100 * 1024 * 1024));
                    let (socket, _) = client_with_config(
                        format!("ws://127.0.0.1:{port}{path}"),
                        tcp,
                        Some(config),
                    )
                    .map_err(|e| anyhow::anyhow!("CDP handshake: {e}"))?;
                    return Ok(socket);
                }
            }
            ensure!(
                Instant::now() < deadline,
                "timed out waiting for DevToolsActivePort"
            );
            thread::sleep(Duration::from_millis(40));
        }
    }
}
fn endpoint(text: &str) -> Option<(u16, &str)> {
    let mut lines = text.lines();
    let port = lines.next()?.parse::<u16>().ok()?;
    let path = lines.next()?;
    let id = path.strip_prefix("/devtools/browser/")?;
    (port > 0 && id.len() == 36 && id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'))
        .then_some((port, path))
}

impl Drop for Browser {
    fn drop(&mut self) {
        for _ in 0..40 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Chromium helpers can retain file handles briefly after the parent exits on Windows.
        for _ in 0..40 {
            match fs::remove_dir_all(self.profile.path()) {
                Ok(()) => return,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return,
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
        eprintln!(
            "Cannot remove browser profile {}",
            self.profile.path().display()
        );
    }
}

pub struct Cdp {
    socket: Socket,
    browser: Browser,
    serial: u64,
    session: Option<String>,
}
impl Drop for Cdp {
    fn drop(&mut self) {
        let _ = self.socket.send(Message::text(
            json!({"id":self.serial+1,"method":"Browser.close"}).to_string(),
        ));
    }
}

fn response(value: Value, id: u64, session: Option<&str>) -> Result<Option<Value>> {
    if value["sessionId"].as_str() != session {
        return Ok(None);
    }
    if value["method"] == "Runtime.exceptionThrown" {
        bail!(
            "stage exception: {}",
            value["params"]["exceptionDetails"]["exception"]["description"]
        );
    }
    if value["method"] == "Runtime.consoleAPICalled" && value["params"]["type"] == "error" {
        bail!("renderer error: {}", value["params"]["args"][0]["value"]);
    }
    if value["id"] != id {
        return Ok(None);
    }
    if let Some(error) = value.get("error") {
        bail!("CDP error: {error}")
    }
    let mut result = value;
    ensure!(result["result"].is_object(), "invalid CDP response");
    Ok(Some(result["result"].take()))
}

impl Cdp {
    pub fn start(path: &Path) -> Result<Self> {
        let mut browser = Browser::launch(path)?;
        let socket = browser.connect()?;
        Ok(Self {
            browser,
            socket,
            serial: 0,
            session: None,
        })
    }
    pub fn profile(&self) -> &Path {
        self.browser.profile.path()
    }
    pub fn pid(&self) -> u32 {
        self.browser.child.id()
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.serial += 1;
        let mut msg = json!({"id":self.serial,"method":method,"params":params});
        if let Some(session) = &self.session {
            msg["sessionId"] = session.clone().into()
        }
        self.socket.send(Message::text(msg.to_string()))?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .context("CDP deadline exceeded")?;
            self.socket.get_mut().set_read_timeout(Some(left))?;
            match self
                .socket
                .read()
                .with_context(|| format!("waiting for {method}"))?
            {
                Message::Text(text) => {
                    let v = serde_json::from_str(&text)?;
                    if let Some(result) = response(v, self.serial, self.session.as_deref())? {
                        return Ok(result);
                    }
                }
                Message::Ping(_) | Message::Pong(_) => continue,
                _ => bail!("unexpected CDP frame"),
            }
        }
    }

    pub fn capture(&mut self, url: &str, s: &super::Settings) -> Result<(Value, String, String)> {
        let version = self.call("Browser.getVersion", json!({}))?;
        let product = version["product"]
            .as_str()
            .context("missing browser version")?
            .to_owned();
        let created = self.call("Target.createTarget", json!({"url":"about:blank"}))?;
        let id = created["targetId"].as_str().context("missing CDP target")?;
        let result = (|| {
            let attached = self.call(
                "Target.attachToTarget",
                json!({"targetId":id,"flatten":true}),
            )?;
            self.session = Some(
                attached["sessionId"]
                    .as_str()
                    .context("missing CDP session")?
                    .into(),
            );
            self.render(url, s)
        })();
        self.session = None;
        let closed = self.call("Target.closeTarget", json!({"targetId":id}));
        let (description, png) = result?;
        closed?;
        Ok((description, png, product))
    }

    fn evaluate(&mut self, expression: &str) -> Result<Value> {
        let mut reply = self.call(
            "Runtime.evaluate",
            json!({"expression":expression,"returnByValue":true,
            "awaitPromise":true,"timeout":25000}),
        )?;
        if let Some(details) = reply.get("exceptionDetails") {
            bail!("bridge failed: {}", details["exception"]["description"]);
        }
        Ok(reply["result"]["value"].take())
    }

    fn render(&mut self, url: &str, s: &super::Settings) -> Result<(Value, String)> {
        self.call("Runtime.enable", json!({}))?;
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":s.width,"height":s.height,"deviceScaleFactor":1,"mobile":false}),
        )?;
        if s.background == super::Background::Transparent {
            self.call(
                "Emulation.setDefaultBackgroundColorOverride",
                json!({"color":{"r":0,"g":0,"b":0,"a":0}}),
            )?;
        }
        let nav = self.call("Page.navigate", json!({"url":url}))?;
        ensure!(
            nav.get("errorText").is_none(),
            "navigation failed: {}",
            nav["errorText"]
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        let check = format!(
            "location.origin === {} && typeof window.studio?.then === 'function'",
            json!(url)
        );
        while self.evaluate(&check)? != true {
            ensure!(Instant::now() < deadline, "Studio failed to load");
            thread::sleep(Duration::from_millis(30));
        }
        let description = self.evaluate("window.studio.then(host => host.capture())")?;
        ensure!(
            description["renderer"].is_string()
                && matches!(description["backend"].as_str(), Some("WebGPU" | "WebGL2")),
            "missing stage description"
        );
        let shot = self.call(
            "Page.captureScreenshot",
            json!({"format":"png","fromSurface":true,"captureBeyondViewport":false}),
        )?;
        Ok((
            description,
            shot["data"].as_str().context("missing PNG")?.to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_local_endpoint_and_correlated_replies() -> Result<()> {
        assert!(endpoint("123\nws://evil:123/devtools/browser/x").is_none());
        assert!(endpoint("123\n/devtools/browser/01234567-1234-1234-1234-123456789abc").is_some());
        let ok = json!({"id":3,"sessionId":"s","result":{"ok":true}});
        assert!(response(ok.clone(), 4, Some("s"))?.is_none());
        assert!(response(ok.clone(), 3, None)?.is_none());
        assert_eq!(response(ok, 3, Some("s"))?.unwrap()["ok"], true);
        assert!(response(json!({"id":3,"error":"bad"}), 3, None).is_err());
        assert!(response(json!({"method":"Runtime.exceptionThrown"}), 3, None).is_err());
        Ok(())
    }
}

#[cfg(test)]
#[path = "studio_smoke.rs"]
mod studio_smoke;
