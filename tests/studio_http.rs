use anyhow::Result;
use cub3d::{
    config,
    server::{start_server, Content, ViewerServer},
};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::{Shutdown, TcpStream},
    sync::Arc,
};

fn request(
    server: &ViewerServer,
    line: &str,
    body: &[u8],
    status: u16,
) -> Result<(String, Vec<u8>)> {
    let url = server.url();
    let addr = url.strip_prefix("http://").unwrap();
    let mut socket = TcpStream::connect(addr)?;
    write!(socket, "{}\r\n\r\n", line.replace("ADDR", addr))?;
    socket.write_all(body)?;
    socket.shutdown(Shutdown::Write)?;
    let mut bytes = vec![];
    socket.read_to_end(&mut bytes)?;
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let headers = String::from_utf8(bytes[..end].to_vec())?;
    assert!(
        headers.starts_with(&format!("HTTP/1.1 {status} ")),
        "{line} {headers}"
    );
    Ok((headers, bytes[end + 4..].to_vec()))
}

#[test]
fn workspace_routes_and_revisions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = root.join("cub3d.toml");
    fs::write(
        &file,
        r#"schema_version=1
[project]
default_target="main"
[targets.main]
type="asset"
path="assets/a.glb"
[targets."second asset"]
type="asset"
path="b.glb"
[targets.live]
type="stage"
url="http://localhost:5100"
[references]
front="a.png"
side="b.jpeg"
top="c.webp"
wrong="b.glb"
"#,
    )?;
    fs::create_dir(root.join("assets"))?;
    let a = fs::read("fixtures/animated-character.glb")?;
    let b = fs::read("fixtures/open-edges.glb")?;
    fs::write(root.join("assets/a.glb"), &a)?;
    fs::write(root.join("b.glb"), &b)?;
    let images = [
        ("a.png", "png", &b"\x89PNG\r\n\x1a\n\0\xff"[..]),
        ("b.jpeg", "jpeg", b"\xff\xd8\xff\0"),
        ("c.webp", "webp", b"RIFF\0\0\0\0WEBP\xff"),
    ];
    for (name, _, data) in images {
        fs::write(root.join(name), data)?;
    }
    let server = start_server(0, Arc::new(Content::view(None, None, Some(&file))?))?;
    let get = |p: &str, status| {
        request(
            &server,
            &format!("GET {p} HTTP/1.1\r\nHost: ADDR"),
            &[],
            status,
        )
    };
    let json = |p: &str| -> Result<Value> { Ok(serde_json::from_slice(&get(p, 200)?.1)?) };
    let cfg = json("/api/config")?;
    assert_eq!(cfg["workspace_mode"], "project");
    assert_eq!(cfg["active_target"]["id"], "main");
    assert_eq!(cfg["active_target"]["sha256"], config::sha256(&a));
    assert_eq!(cfg["references"][1]["id"], "side");
    assert_eq!(cfg["references"][1]["index"], 1);
    assert_eq!(cfg["targets"].as_array().unwrap().len(), 3);
    assert!(get("/", 200)?
        .0
        .contains("frame-src http://localhost:5100;"));
    for (i, (_, mime, data)) in images.into_iter().enumerate() {
        let (headers, body) = get(&format!("/api/refs/{i}"), 200)?;
        assert!(headers.contains(&format!("image/{mime}")));
        assert_eq!(body, data);
    }
    for (query, expected) in [("", &a), ("?target=second%20asset", &b)] {
        let (headers, body) = get(&format!("/api/asset{query}"), 200)?;
        assert_eq!(&body, expected);
        let hash = config::sha256(expected);
        assert!(headers.contains(&format!("ETag: \"{hash}\"")));
        assert_eq!(json(&format!("/api/diagnostics{query}"))?["sha256"], hash);
    }
    assert_eq!(get("/assets/a.glb", 200)?.1, a);
    for p in [
        "/assets/../b.glb",
        "/assets/%2e%2e%2fb.glb",
        "/assets/..%5Cb.glb",
        "/assets//b.glb",
        "/assets/a.glb:stream",
        "/api/refs/-1",
        "/api/refs/3",
        "/api/refs/4",
        "/api/refs/0/../1",
        "/api/asset?target=live",
        "/api/diagnostics?target=missing",
    ] {
        get(p, 404)?;
    }
    fs::write(root.join("assets/a.glb"), &b)?;
    assert_eq!(
        json("/api/config")?["active_target"]["sha256"],
        config::sha256(&b)
    );
    fs::write(root.join("assets/a.glb"), b"unsupported")?;
    assert_eq!(get("/api/asset", 200)?.1, b"unsupported");
    get("/api/diagnostics", 422)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::{symlink_dir, symlink_file};
        // Windows requires Developer Mode or a symlink privilege.
        if symlink_dir(root, root.join("assets/link")).is_ok() {
            get("/assets/link/b.glb", 404)?;
            fs::remove_file(root.join("a.png"))?;
            fs::write(root.join("other.png"), images[0].2)?;
            symlink_file(root.join("other.png"), root.join("a.png"))?;
            get("/api/refs/0", 404)?;
        }
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root, root.join("assets/link"))?;
        get("/assets/link/b.glb", 404)?;
        fs::remove_file(root.join("a.png"))?;
        fs::write(root.join("other.png"), images[0].2)?;
        std::os::unix::fs::symlink(root.join("other.png"), root.join("a.png"))?;
        get("/api/refs/0", 404)?;
    }
    Ok(())
}

#[test]
fn upload_authorization_limits_and_parity() -> Result<()> {
    let server = start_server(0, Arc::new(Content::new(None, None, None)?))?;
    let bytes = fs::read("fixtures/morph-targets.glb")?;
    let post = |headers: &str, body: &[u8], status| -> Result<Value> {
        let (_, data) = request(
            &server,
            &format!("POST /api/inspect-upload HTTP/1.1\r\n{headers}"),
            body,
            status,
        )?;
        let result: Value = serde_json::from_slice(&data)?;
        if status != 200 {
            assert!(result["error"]["code"].is_string())
        }
        Ok(result)
    };
    let valid = "Host: ADDR\r\nOrigin: http://ADDR";
    for (headers, status) in [
        ("Host: ADDR", 403),
        ("Host: evil\r\nOrigin: http://evil", 403),
        ("Host: ADDR\r\nOrigin: null", 403),
        ("Host: ADDR\r\nOrigin: http://localhost:5173", 403),
        (valid, 411),
    ] {
        post(headers, &[], status)?;
    }
    for (fields, status) in [
        ("Content-Length: 67108865", 413),
        ("Content-Length: 4", 400),
        ("Content-Length: 0\r\nContent-Length: 0", 400),
        ("Transfer-Encoding: chunked", 400),
        ("Origin: http://ADDR", 400),
    ] {
        post(&format!("{valid}\r\n{fields}"), &[], status)?;
    }
    post(&format!("{valid}\r\nContent-Length: 3"), b"bad", 422)?;
    let report = post(
        &format!("{valid}\r\nContent-Length: {}", bytes.len()),
        &bytes,
        200,
    )?;
    assert_eq!(report["schema_version"], "cub3d.diagnostics.v1");
    assert_eq!(report["sha256"], config::sha256(&bytes));
    request(
        &server,
        &format!("POST /api/reviews/start HTTP/1.1\r\n{valid}"),
        &[],
        403,
    )?;
    Ok(())
}

#[test]
fn review_upload_lifecycle() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("cub3d.toml");
    fs::write(&file, "schema_version=1\n[outputs]\ndirectory='evidence'")?;
    let server = start_server(0, Arc::new(Content::view(None, None, Some(&file))?))?;
    let cfg: Value = serde_json::from_slice(
        &request(&server, "GET /api/config HTTP/1.1\r\nHost: ADDR", &[], 200)?.1,
    )?;
    let auth = format!(
        "Authorization: Bearer {}",
        cfg["reviewToken"].as_str().unwrap()
    );
    let headers = format!("Host: ADDR\r\nOrigin: http://ADDR\r\n{auth}");
    for h in [
        "Host: ADDR\r\nOrigin: http://ADDR".to_owned(),
        format!("Host: ADDR\r\n{auth}"),
        format!("Host: evil\r\nOrigin: http://evil\r\n{auth}"),
        format!("Host: ADDR\r\nOrigin: http://localhost:5173\r\n{auth}"),
        headers.replace("Bearer ", "Bearer bad"),
    ] {
        request(
            &server,
            &format!("POST /api/reviews/start HTTP/1.1\r\n{h}\r\nContent-Length: 0"),
            &[],
            403,
        )?;
    }
    let post = |route: &str, data: &[u8], status| -> Result<Value> {
        let (_, body) = request(
            &server,
            &format!(
                "POST /api/reviews/{route} HTTP/1.1\r\n{headers}\r\nContent-Length: {}",
                data.len()
            ),
            data,
            status,
        )?;
        Ok(serde_json::from_slice(&body)?)
    };
    let start = || -> Result<String> {
        Ok(post("start", b"{}", 200)?["id"]
            .as_str()
            .unwrap()
            .to_string())
    };
    let id = start()?;
    post("start", &[], 409)?;
    for route in [
        "../finish",
        "%2e%2e/cancel",
        "bad\\id/chunks/0",
        &format!("{id}/chunks/00"),
        &format!("{id}/../cancel"),
        &format!("{id}/chunks/-1"),
    ] {
        post(route, &[], 400)?;
    }
    for (op, size) in [("chunks/0", 268435457), ("finish", 8388609)] {
        request(
            &server,
            &format!("POST /api/reviews/{id}/{op} HTTP/1.1\r\n{headers}\r\nContent-Length: {size}"),
            &[],
            413,
        )?;
    }
    let chunk = |n, data: &[u8], status| post(&format!("{id}/chunks/{n}"), data, status);
    let first = b"\x1a\x45\xdf\xa3\x87\x42\x82\x84webmV_VP9";
    chunk(1, b"b", 409)?;
    chunk(0, first, 200)?;
    chunk(0, b"different", 409)?;
    chunk(1, b"\0\xff", 200)?;
    assert_eq!(chunk(0, first, 200)?["next"], 2);
    let root = dir.path().join("evidence/reviews");
    let path = root.join(&id);
    assert!(!path.exists());
    let marker = serde_json::json!({"ms":42,"kind":"marker","data":"M"});
    let meta = serde_json::json!({"durationMs":90,"mode":"stage","target":"live","bytes":first.len()+2,"chunks":2,
        "mic":true,"tabAudio":false,"samples":[{"ms":0,"kind":"sample","data":{}}],"events":[marker],
        "overrides":serde_json::from_str::<Value>(include_str!("../contracts/patch.v1.valid.json"))?});
    let done = post(&format!("{id}/finish"), &serde_json::to_vec(&meta)?, 200)?;
    assert_eq!(done["path"], format!("evidence/reviews/{id}"));
    let read =
        |name: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(path.join(name))?)?) };
    let media = fs::read(path.join("recording.webm"))?;
    assert_eq!(media, [first.as_slice(), b"\0\xff"].concat());
    assert_eq!(read("review.json")?["sha256"], config::sha256(&media));
    assert_eq!(done["review"], read("review.json")?);
    assert_eq!(read("timeline.json")?["events"][0], marker);
    assert_eq!(read("markers.json")?["markers"][0], marker);
    assert_eq!(read("overrides.json")?, meta["overrides"]);
    assert!(path.join("summary.md").is_file());
    post(&format!("{id}/cancel"), &[], 404)?;
    for field in [
        "durationMs",
        "bytes",
        "chunks",
        "overrides",
        "events",
        "media",
    ] {
        let next = start()?;
        let mut invalid = meta.clone();
        let mut raw = first.to_vec();
        match field {
            "durationMs" => invalid[field] = 300001.into(),
            "bytes" | "chunks" => invalid[field] = 1.into(),
            "overrides" => invalid[field]["schema_version"] = "cub3d.patch.v2".into(),
            "events" => invalid[field][0]["ms"] = 91.into(),
            _ => raw[0] = 0,
        }
        post(&format!("{next}/chunks/0"), &raw, 200)?;
        post(&format!("{next}/chunks/1"), b"ab", 200)?;
        post(
            &format!("{next}/finish"),
            &serde_json::to_vec(&invalid)?,
            400,
        )?;
        assert_eq!(fs::read_dir(&root)?.count(), 1);
    }
    for (route, status) in [("cancel", 200), ("finish", 400)] {
        let next = start()?;
        post(&format!("{next}/chunks/0"), first, 200)?;
        post(&format!("{next}/{route}"), b"{}", status)?;
        post(&format!("{next}/chunks/1"), first, 404)?;
        assert_eq!(fs::read_dir(&root)?.count(), 1);
    }
    Ok(())
}

#[test]
fn review_cumulative_cap() -> Result<()> {
    let server = start_server(0, Arc::new(Content::new(None, None, None)?))?;
    let cfg: Value = serde_json::from_slice(
        &request(&server, "GET /api/config HTTP/1.1\r\nHost: ADDR", &[], 200)?.1,
    )?;
    let post = |path: &str, body: &[u8], status| {
        let token = cfg["reviewToken"].as_str().unwrap();
        let headers = format!("Host: ADDR\r\nOrigin: http://ADDR\r\nAuthorization: Bearer {token}");
        let line = format!(
            "POST /api/reviews/{path} HTTP/1.1\r\n{headers}\r\nContent-Length: {}",
            body.len()
        );
        request(&server, &line, body, status)
    };
    let data: Value = serde_json::from_slice(&post("start", &[], 200)?.1)?;
    let id = data["id"].as_str().unwrap();
    let block = vec![0; 16 << 20];
    for i in 0..16 {
        post(&format!("{id}/chunks/{i}"), &block, 200)?;
    }
    post(&format!("{id}/chunks/16"), b"x", 413)?;
    post(&format!("{id}/cancel"), &[], 404)?;
    Ok(())
}
