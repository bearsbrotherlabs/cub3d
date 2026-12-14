//! Deterministic, original geometry and texture data. See fixtures/README.md.
use anyhow::Result;
use serde_json::{json, Value};
use std::{fs, path::Path};

struct Glb {
    doc: Value,
    bin: Vec<u8>,
}

impl Glb {
    fn new() -> Self {
        Self {
            doc: json!({
                "asset":{"version":"2.0","generator":"Cub3D fixture builder"},
                "scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
                "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
                "accessors":[],"bufferViews":[]
            }),
            bin: vec![],
        }
    }

    fn view(&mut self, bytes: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let views = self.doc["bufferViews"].as_array_mut().unwrap();
        views.push(json!({"buffer":0,"byteOffset":self.bin.len(),"byteLength":bytes.len()}));
        self.bin.extend(bytes);
        views.len() - 1
    }

    fn accessor(&mut self, bytes: &[u8], shape: &str, component: u32, count: usize) -> usize {
        let view = self.view(bytes);
        let list = self.doc["accessors"].as_array_mut().unwrap();
        list.push(json!({"bufferView":view,"componentType":component,"count":count,"type":shape}));
        list.len() - 1
    }

    fn floats<const N: usize>(&mut self, rows: &[[f32; N]]) -> usize {
        let shape = match N {
            1 => "SCALAR",
            2 => "VEC2",
            3 => "VEC3",
            4 => "VEC4",
            16 => "MAT4",
            _ => unreachable!(),
        };
        let bytes: Vec<_> = rows
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let index = self.accessor(&bytes, shape, 5126, rows.len());
        if N == 3 || N == 1 {
            let mut min = rows[0];
            let mut max = min;
            for row in rows {
                for i in 0..N {
                    min[i] = min[i].min(row[i]);
                    max[i] = max[i].max(row[i]);
                }
            }
            self.doc["accessors"][index]["min"] = json!(min.as_slice());
            self.doc["accessors"][index]["max"] = json!(max.as_slice());
        }
        index
    }

    fn primitive(&mut self) -> &mut Value {
        &mut self.doc["meshes"][0]["primitives"][0]
    }

    fn finish(mut self) -> Vec<u8> {
        let primitive = self.doc["meshes"][0]["primitives"][0].clone();
        // Each accessor in this builder has its own view at the same index.
        for attribute in primitive["attributes"].as_object().unwrap().values().chain(
            primitive["targets"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| &t["POSITION"]),
        ) {
            let index = attribute.as_u64().unwrap() as usize;
            self.doc["bufferViews"][index]["target"] = json!(34962);
        }
        if let Some(index) = primitive["indices"].as_u64() {
            self.doc["bufferViews"][index as usize]["target"] = json!(34963);
        }
        self.doc["buffers"] = json!([{"byteLength":self.bin.len()}]);
        let mut doc = serde_json::to_vec(&self.doc).unwrap();
        doc.resize(doc.len().next_multiple_of(4), b' ');
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut bytes = b"glTF".to_vec();
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(((28 + doc.len() + self.bin.len()) as u32).to_le_bytes());
        for (tag, data) in [(b"JSON", doc), (b"BIN\0", self.bin)] {
            bytes.extend((data.len() as u32).to_le_bytes());
            bytes.extend(tag);
            bytes.extend(data);
        }
        bytes
    }
}

fn texture() -> Result<Vec<u8>> {
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&[34, 184, 154, 247, 186, 86, 250, 111, 74, 31, 81, 145])?;
    writer.finish()?;
    Ok(bytes)
}

fn generate(name: &str) -> Result<Vec<u8>> {
    let mut g = Glb::new();
    if name == "malformed" {
        return Ok(b"glTF\x02\0\0\0\x80\0\0\0truncated".to_vec());
    }
    if name == "asymmetric-object" {
        g.floats(&[[0., 0., 0.], [3., 0., 0.], [0., 2., 0.], [0.25, 0.5, 1.]]);
        let indices = g.accessor(&[0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3], "SCALAR", 5121, 12);
        g.primitive()["indices"] = json!(indices);
    } else if name == "triangle" {
        g.floats(&[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]);
    } else {
        g.floats(&[[-0.5, 0., 0.], [0.5, 0., 0.], [0.5, 2., 0.], [-0.5, 2., 0.]]);
        let indices = g.accessor(&[0, 1, 2, 0, 2, 3], "SCALAR", 5121, 6);
        g.primitive()["indices"] = json!(indices);
    }
    match name {
        "triangle" | "asymmetric-object" | "open-edges" => (),
        "textured-pbr" => {
            let normal = g.floats(&[[0., 0., 1.]; 4]);
            let uv = g.floats(&[[0., 1.], [1., 1.], [1., 0.], [0., 0.]]);
            let image = g.view(&texture()?);
            g.primitive()["attributes"] = json!({"POSITION":0,"NORMAL":normal,"TEXCOORD_0":uv});
            g.primitive()["material"] = json!(0);
            g.doc["images"] = json!([{"bufferView":image,"mimeType":"image/png"}]);
            g.doc["textures"] = json!([{"source":0}]);
            g.doc["materials"] = json!([{"doubleSided":true,"pbrMetallicRoughness":{
                "baseColorTexture":{"index":0},"metallicFactor":0.25,"roughnessFactor":0.55
            }}]);
        }
        "transparent-material" => {
            g.primitive()["material"] = json!(0);
            g.doc["materials"] = json!([{"doubleSided":true,"alphaMode":"BLEND",
                "pbrMetallicRoughness":{"baseColorFactor":[0.1,0.7,1.0,0.4],"metallicFactor":0.0}}]);
        }
        "animated-character" => {
            let joints = g.accessor(
                &[0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0],
                "VEC4",
                5121,
                4,
            );
            let weights = g.floats(&[[1., 0., 0., 0.]; 4]);
            let identity = [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
            ];
            let mut inverse = identity;
            inverse[13] = -1.;
            let matrices = g.floats(&[identity, inverse]);
            let times = g.floats(&[[0.], [1.], [2.]]);
            let shifts = g.floats(&[[0., 1., 0.], [0.5, 1., 0.], [0., 1., 0.]]);
            g.primitive()["attributes"] =
                json!({"POSITION":0,"JOINTS_0":joints,"WEIGHTS_0":weights});
            g.doc["nodes"] = json!([{"mesh":0,"skin":0},{"name":"root","children":[2]},
                {"name":"torso","translation":[0,1,0]}]);
            g.doc["scenes"][0]["nodes"] = json!([0, 1]);
            g.doc["skins"] = json!([{"joints":[1,2],"skeleton":1,"inverseBindMatrices":matrices}]);
            g.doc["animations"] = json!([{"name":"sway","samplers":[{"input":times,"output":shifts,"interpolation":"LINEAR"}],
                "channels":[{"sampler":0,"target":{"node":2,"path":"translation"}}]}]);
        }
        "morph-targets" => {
            let widen = g.floats(&[[0.; 3], [0.; 3], [0.4, 0., 0.], [-0.4, 0., 0.]]);
            let bend = g.floats(&[[0.; 3], [0.; 3], [0., 0., 0.5], [0., 0., 0.5]]);
            g.primitive()["targets"] = json!([{"POSITION":widen},{"POSITION":bend}]);
            g.doc["meshes"][0]["weights"] = json!([0.5, 0.25]);
        }
        _ => unreachable!(),
    }
    Ok(g.finish())
}

#[test]
fn fixtures_match_generator() -> Result<()> {
    for name in [
        "triangle",
        "asymmetric-object",
        "open-edges",
        "textured-pbr",
        "transparent-material",
        "animated-character",
        "morph-targets",
        "malformed",
    ] {
        let bytes = generate(name)?;
        let path = Path::new("fixtures").join(format!("{name}.glb"));
        if std::env::var("CUB3D_REGENERATE_FIXTURES").as_deref() == Ok("1") {
            fs::write(&path, &bytes)?;
        }
        assert!(fs::read(&path)? == bytes, "stale fixture {name}");
    }
    Ok(())
}
