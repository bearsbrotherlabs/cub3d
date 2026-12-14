mod support;
use anyhow::Result;
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
};
use support::{Site, FILES};

#[test]
fn uninstall_independence() -> Result<()> {
    let site = Site::serve()?;
    let mut public = vec![];
    for file in FILES {
        let mut stream = TcpStream::connect(site.addr)?;
        let target = if file == "index.html" { "" } else { file };
        write!(
            stream,
            "GET /{target} HTTP/1.1\r\nHost: {}\r\n\r\n",
            site.addr
        )?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert_eq!(body, fs::read_to_string(site.root.path().join(file))?);
        public.push(body.to_string());
    }
    assert!(public[0].contains("src=\"./stage.js\""));
    assert!(public[1].contains("from \"./vendor/three.webgpu.min.js\""));
    assert!(public[2].contains("from\"./three.core.min.js\""));
    assert!(public[1].contains("window === parent") && public[1].contains("setAnimationLoop"));
    for source in &public[..2] {
        let plain = source.replace("cub3d.stage.v1", "");
        for forbidden in [
            "cub3d",
            "/api/",
            "fetch(",
            "import(",
            "http://",
            "https://",
            "../",
            "WebSocket",
            "XMLHttpRequest",
        ] {
            assert!(
                !plain.contains(forbidden),
                "unexpected runtime dependency {forbidden}"
            );
        }
    }
    assert_eq!(public[1].matches("import ").count(), 1);
    assert_eq!(public[0].matches("src=").count(), 1);
    Ok(())
}

fn contract(name: &str) -> Value {
    serde_json::from_slice(&fs::read(format!("contracts/{name}.json")).unwrap()).unwrap()
}

#[test]
fn notices_cover_both_locks() -> Result<()> {
    let notices = include_str!("../THIRD_PARTY_NOTICES.txt").replace("\r\n", "\n");
    let cargo: toml::Table = toml::from_str(include_str!("../Cargo.lock"))?;
    for package in cargo["package"].as_array().unwrap() {
        if package.get("source").is_none() {
            continue;
        }
        let name = package["name"].as_str().unwrap();
        let version = package["version"].as_str().unwrap();
        assert!(
            notices.contains(&format!("\n{name} {version}\n  SPDX:")),
            "missing {name} {version}"
        );
    }
    let npm: Value = serde_json::from_str(include_str!("../studio/package-lock.json"))?;
    for (key, p) in npm["packages"].as_object().unwrap() {
        if key.is_empty() {
            continue;
        }
        let name = key.strip_prefix("node_modules/").unwrap();
        let version = p["version"].as_str().unwrap();
        let license = p["license"].as_str().unwrap();
        assert!(
            notices.contains(&format!("\n{name} {version} | {license} |")),
            "missing {name} {version}"
        );
    }
    assert!(notices.contains(include_str!("../examples/hologram-stage/vendor/LICENSE").trim()));
    Ok(())
}
#[test]
fn stage_v1_contract() {
    let schema = contract("stage.v1.schema");
    let valid = contract("stage.v1.valid");
    let invalid = contract("stage.v1.invalid");
    assert_eq!(schema["properties"]["protocol"]["const"], "cub3d.stage.v1");
    assert_eq!(valid["protocol"], schema["properties"]["protocol"]["const"]);
    assert_ne!(invalid["protocol"], valid["protocol"]);
    assert_eq!(valid["kind"], "request");
    assert_eq!(valid["data"], json!({"seed":42}));
    let ops = &schema["$defs"]["description"]["properties"]["operations"]["items"]["enum"];
    assert_eq!(
        ops,
        &json!([
            "describe",
            "listObjects",
            "setCamera",
            "reset",
            "setTime",
            "applyPatch",
            "waitFrameReady"
        ])
    );
    let cases = schema["oneOf"].as_array().unwrap();
    for op in ops.as_array().unwrap() {
        for kind in ["request", "result"] {
            assert!(
                cases.iter().any(|case| {
                    let p = &case["properties"];
                    p["kind"]["const"] == kind
                        && (p["op"]["const"] == *op
                            || p["op"]["enum"].as_array().is_some_and(|a| a.contains(op)))
                }),
                "{kind} {op}"
            );
        }
    }
    for event in ["state", "signals", "metrics", "error", "marker"] {
        assert!(cases
            .iter()
            .any(|c| c["properties"]["kind"]["const"] == "event"
                && c["properties"]["op"]["enum"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(event))));
    }
}
#[test]
fn capture_v1_contract() {
    let schema = contract("capture.v1.schema");
    let valid = contract("capture.v1.valid");
    let invalid = contract("capture.v1.invalid");
    assert_eq!(valid["schema_version"], "cub3d.capture.v1");
    assert_eq!(
        schema["properties"]["schema_version"]["const"],
        valid["schema_version"]
    );
    assert_eq!(
        schema["properties"]["coordinates"],
        contract("stage.v1.schema")["$defs"]["coordinates"]
    );
    for field in schema["required"].as_array().unwrap() {
        assert!(valid.get(field.as_str().unwrap()).is_some());
    }
    let frame = &schema["properties"]["outputs"]["items"]["properties"];
    let safe = |v: &Value| {
        let output = &v["outputs"][0];
        output["path"] == frame["path"]["const"]
            && output["sha256"].as_str().is_some_and(|h| {
                h.len() == 64
                    && h.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
    };
    assert!(safe(&valid));
    assert!(!safe(&invalid));
}
