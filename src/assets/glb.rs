//! Static triangle geometry from an embedded glTF 2.x buffer.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, Serialize)]
pub struct GlbInfo {
    pub gltf_version: String,
    pub has_scene: bool,
    pub node_count: usize,
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub material_count: usize,
    pub skin_count: usize,
    pub morph_target_count: usize,
    pub animation_count: usize,
    // True only when every extracted triangle primitive supplies the attribute.
    pub has_normals: bool,
    pub has_uvs: bool,
    pub uv_out_of_bounds: usize,
}

#[derive(Debug, Default)]
pub struct GlbMesh {
    pub mesh: super::Mesh,
    pub info: GlbInfo,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Document {
    asset: Value,
    buffers: Vec<Buffer>,
    buffer_views: Vec<View>,
    accessors: Vec<Accessor>,
    meshes: Vec<Model>,
    nodes: Vec<Node>,
    scenes: Vec<Scene>,
    scene: Option<usize>,
    materials: Vec<serde::de::IgnoredAny>,
    animations: Vec<serde::de::IgnoredAny>,
    skins: Vec<serde::de::IgnoredAny>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    byte_length: usize,
    uri: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    buffer: usize,
    byte_length: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_stride: Option<usize>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: usize,
    count: usize,
    component_type: u32,
    #[serde(rename = "type")]
    shape: String,
    #[serde(default)]
    normalized: bool,
    sparse: Option<serde::de::IgnoredAny>,
}
#[derive(Deserialize)]
struct Model {
    primitives: Vec<Primitive>,
}
#[derive(Deserialize)]
struct Primitive {
    #[serde(default)]
    targets: Vec<serde::de::IgnoredAny>,
    mode: Option<u32>,
    indices: Option<usize>,
    attributes: std::collections::HashMap<String, usize>,
}
#[derive(Deserialize)]
struct Scene {
    #[serde(default)]
    nodes: Vec<usize>,
}
#[derive(Deserialize)]
struct Node {
    #[serde(default)]
    children: Vec<usize>,
    mesh: Option<usize>,
    matrix: Option<[f64; 16]>,
    translation: Option<[f64; 3]>,
    rotation: Option<[f64; 4]>,
    scale: Option<[f64; 3]>,
}

// Column-major affine transforms, as stored by glTF.
type Matrix = [[f64; 4]; 4];
const IDENTITY: Matrix = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];
fn apply(m: &Matrix, v: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|row| (0..4).map(|i| m[i][row] * v[i]).sum())
}
impl Node {
    fn local(&self) -> Result<Matrix> {
        if let Some(m) = self.matrix {
            ensure!(
                self.translation.is_none() && self.rotation.is_none() && self.scale.is_none(),
                "node mixes matrix and TRS"
            );
            ensure!(
                [m[3], m[7], m[11], m[15]] == [0., 0., 0., 1.],
                "non-affine matrix"
            );
            return Ok(std::array::from_fn(|i| {
                std::array::from_fn(|j| m[i * 4 + j])
            }));
        }
        let [x, y, z, w] = self.rotation.unwrap_or([0., 0., 0., 1.]);
        ensure!(
            (x * x + y * y + z * z + w * w - 1.).abs() < 0.001,
            "invalid rotation quaternion"
        );
        let [a, b, c] = self.translation.unwrap_or_default();
        let mut m = [
            [
                1. - 2. * (y * y + z * z),
                2. * (x * y + w * z),
                2. * (x * z - w * y),
                0.,
            ],
            [
                2. * (x * y - w * z),
                1. - 2. * (x * x + z * z),
                2. * (y * z + w * x),
                0.,
            ],
            [
                2. * (x * z + w * y),
                2. * (y * z - w * x),
                1. - 2. * (x * x + y * y),
                0.,
            ],
            [a, b, c, 1.],
        ];
        for (col, s) in m.iter_mut().zip(self.scale.unwrap_or([1.; 3])) {
            *col = col.map(|v| v * s);
        }
        Ok(m)
    }
}

fn word(input: &mut &[u8]) -> Result<u32> {
    let bytes = input.split_off(..4).context("truncated GLB header")?;
    Ok(u32::from_le_bytes(bytes.try_into()?))
}
fn container(mut data: &[u8]) -> Result<(Document, &[u8])> {
    let len = data.len();
    ensure!(word(&mut data)? == 0x46546c67, "invalid GLB magic");
    ensure!(word(&mut data)? == 2, "expected GLB version 2");
    ensure!(word(&mut data)? as usize == len, "invalid GLB length");
    let mut json = None;
    let mut bin = None;
    let mut index = 0;
    while !data.is_empty() {
        let size = word(&mut data)? as usize;
        let kind = word(&mut data)?;
        ensure!(size.is_multiple_of(4), "unaligned GLB chunk");
        let bytes = data.split_off(..size).context("truncated GLB chunk")?;
        match (index, kind) {
            (0, 0x4e4f534a) => json = Some(bytes),
            (1, 0x004e4942) => bin = Some(bytes),
            (0, _) | (_, 0x4e4f534a | 0x004e4942) => bail!("invalid GLB chunk order"),
            _ => {} // Unknown extension chunks are skippable.
        }
        index += 1;
    }
    let doc: Document = serde_json::from_slice(json.context("missing JSON chunk")?)?;
    let bytes = if let Some(bin) = bin {
        let buffer = doc.buffers.first().context("missing GLB buffer")?;
        ensure!(
            buffer.uri.is_none()
                && buffer.byte_length <= bin.len()
                && bin.len() - buffer.byte_length <= 3,
            "invalid BIN buffer length or URI"
        );
        &bin[..buffer.byte_length]
    } else {
        &[]
    };
    Ok((doc, bytes))
}

struct Elements<'a> {
    bytes: &'a [u8],
    stride: usize,
    count: usize,
    component: u32,
}
impl Elements<'_> {
    // The complete last element and stride are checked before iteration.
    fn value(&self, i: usize, axis: usize) -> f64 {
        let row = &self.bytes[i * self.stride..];
        match self.component {
            5121 => row[axis] as f64,
            5123 => u16::from_le_bytes([row[axis * 2], row[axis * 2 + 1]]) as f64,
            kind => {
                let j = axis * 4;
                let bytes = [row[j], row[j + 1], row[j + 2], row[j + 3]];
                if kind == 5126 {
                    f32::from_le_bytes(bytes) as f64
                } else {
                    u32::from_le_bytes(bytes) as f64
                }
            }
        }
    }
    fn vec3(&self, i: usize) -> [f64; 3] {
        std::array::from_fn(|axis| self.value(i, axis))
    }
}

struct Reader<'a> {
    doc: &'a Document,
    bin: &'a [u8],
}
impl Reader<'_> {
    fn elements(&self, index: usize, shape: &str) -> Result<Elements<'_>> {
        let a = self
            .doc
            .accessors
            .get(index)
            .context("invalid accessor index")?;
        ensure!(
            a.shape == shape && a.count > 0 && a.sparse.is_none(),
            "expected nonempty dense {shape} accessor"
        );
        let v = self
            .doc
            .buffer_views
            .get(a.buffer_view.context("missing bufferView")?)
            .context("invalid bufferView index")?;
        ensure!(v.buffer == 0, "external buffers unsupported");
        let width = match (shape, a.component_type, a.normalized) {
            ("SCALAR", 5121, false) | ("VEC2", 5121, true) => 1,
            ("SCALAR", 5123, false) | ("VEC2", 5123, true) => 2,
            ("SCALAR", 5125, false) | ("VEC2" | "VEC3", 5126, false) => 4,
            _ => bail!("unsupported {shape} component type or normalization"),
        };
        let size = width
            * match shape {
                "SCALAR" => 1,
                "VEC2" => 2,
                _ => 3,
            };
        let stride = v.byte_stride.unwrap_or(size);
        ensure!(
            v.byte_offset % width == 0
                && a.byte_offset % width == 0
                && stride >= size
                && v.byte_stride.is_none_or(|s| s % 4 == 0 && s <= 252),
            "invalid accessor alignment or stride"
        );
        let bytes = self
            .bin
            .get(v.byte_offset..)
            .and_then(|b| b.get(..v.byte_length))
            .and_then(|b| b.get(a.byte_offset..))
            .context("bufferView or accessor outside buffer")?;
        ensure!(
            bytes.len() >= size && a.count - 1 <= (bytes.len() - size) / stride,
            "accessor exceeds bufferView"
        );
        Ok(Elements {
            bytes,
            stride,
            count: a.count,
            component: a.component_type,
        })
    }

    fn append(&self, index: usize, m: &Matrix, out: &mut GlbMesh) -> Result<()> {
        let model = self.doc.meshes.get(index).context("invalid mesh index")?;
        let GlbMesh { mesh, info } = out;
        let [[a, b, c, _], [d, e, f, _], [g, h, i, _], _] = *m;
        let mirrored = a * (e * i - f * h) - d * (b * i - c * h) + g * (b * f - c * e) < 0.;
        for (primitive_index, p) in model.primitives.iter().enumerate() {
            let mode = p.mode.unwrap_or(4);
            ensure!(
                mode == 4,
                "unsupported primitive mode {mode}, expected TRIANGLES (4)"
            );
            let pos = self.elements(
                *p.attributes.get("POSITION").context("missing POSITION")?,
                "VEC3",
            )?;
            let indices = p
                .indices
                .map(|id| self.elements(id, "SCALAR"))
                .transpose()?;
            let count = indices.as_ref().map_or(pos.count, |idx| idx.count);
            ensure!(count % 3 == 0, "incomplete triangle");
            let base = mesh.vertices.len();
            // Bound expansion from repeated instances of shared binary data.
            ensure!(
                base + pos.count <= 1_000_000
                    && mesh.triangles.len() + count / 3 <= 1_000_000
                    && mesh.primitives.len() < 65_536,
                "expanded GLB exceeds geometry limit"
            );
            if let Some(&id) = p.attributes.get("NORMAL") {
                let n = self.elements(id, "VEC3")?;
                ensure!(
                    n.count == pos.count
                        && (0..n.count).all(|i| n.vec3(i).into_iter().all(f64::is_finite)),
                    "invalid NORMAL data"
                );
            } else {
                info.has_normals = false
            }
            if let Some(&id) = p.attributes.get("TEXCOORD_0") {
                let uv = self.elements(id, "VEC2")?;
                ensure!(uv.count == pos.count, "invalid TEXCOORD_0 count");
                let divisor = match uv.component {
                    5121 => 255.,
                    5123 => 65535.,
                    _ => 1.,
                };
                for j in 0..uv.count {
                    let pair = [0, 1].map(|axis| uv.value(j, axis) / divisor);
                    ensure!(
                        pair.into_iter().all(f64::is_finite),
                        "non-finite TEXCOORD_0"
                    );
                    if pair.iter().any(|v| !(0.0..=1.0).contains(v)) {
                        info.uv_out_of_bounds += 1
                    }
                }
            } else {
                info.has_uvs = false
            }
            for j in 0..pos.count {
                let [x, y, z] = pos.vec3(j);
                let [x, y, z, _] = apply(m, [x, y, z, 1.]);
                ensure!(
                    [x, y, z].into_iter().all(f64::is_finite),
                    "non-finite POSITION"
                );
                mesh.vertices.push([x, y, z]);
            }
            for j in (0..count).step_by(3) {
                let mut face = [j, j + 1, j + 2];
                for vertex in &mut face {
                    if let Some(idx) = &indices {
                        *vertex = idx.value(*vertex, 0) as usize;
                    }
                    ensure!(*vertex < pos.count, "triangle index out of bounds");
                    *vertex += base;
                }
                if mirrored {
                    face.swap(1, 2)
                }
                mesh.triangles.push(face);
            }
            mesh.primitives.push(super::PrimitiveRange {
                mesh_index: index,
                primitive_index,
                vertices: base..mesh.vertices.len(),
                triangles: mesh.triangles.len() - count / 3..mesh.triangles.len(),
            });
            info.morph_target_count += p.targets.len();
            info.primitive_count += 1;
        }
        Ok(())
    }
}

pub fn parse(bytes: &[u8]) -> Result<GlbMesh> {
    let (doc, bin) = container(bytes)?;
    let version = doc.asset["version"]
        .as_str()
        .context("missing asset.version")?;
    ensure!(
        version
            .strip_prefix("2.")
            .is_some_and(|minor| !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit())),
        "expected glTF 2.x"
    );
    let info = GlbInfo {
        gltf_version: version.into(),
        has_scene: !doc.scenes.is_empty(),
        node_count: doc.nodes.len(),
        mesh_count: doc.meshes.len(),
        material_count: doc.materials.len(),
        skin_count: doc.skins.len(),
        animation_count: doc.animations.len(),
        has_normals: true,
        has_uvs: true,
        ..Default::default()
    };
    let mut out = GlbMesh {
        info,
        ..Default::default()
    };
    ensure!(
        doc.nodes.len() <= 100_000
            && doc.scenes.iter().all(|s| s.nodes.len() <= 100_000)
            && doc.nodes.iter().map(|n| n.children.len()).sum::<usize>() <= 100_000,
        "scene graph exceeds node limit"
    );
    let reader = Reader { doc: &doc, bin };
    if doc.scenes.is_empty() && doc.scene.is_none() {
        for index in 0..doc.meshes.len() {
            reader.append(index, &IDENTITY, &mut out)?;
        }
    } else {
        let scene = doc
            .scenes
            .get(doc.scene.unwrap_or(0))
            .context("invalid scene index")?;
        let mut pending: Vec<_> = scene.nodes.iter().rev().map(|&i| (i, IDENTITY)).collect();
        let mut seen = vec![false; doc.nodes.len()];
        while let Some((index, parent)) = pending.pop() {
            let node = doc.nodes.get(index).context("invalid node index")?;
            ensure!(!seen[index], "cycle or repeated node in scene");
            seen[index] = true;
            let world = node.local()?.map(|col| apply(&parent, col));
            if let Some(mesh) = node.mesh {
                reader.append(mesh, &world, &mut out)?;
            }
            pending.extend(node.children.iter().rev().map(|&i| (i, world)));
        }
    }
    if out.info.primitive_count == 0 {
        out.info.has_normals = false;
        out.info.has_uvs = false;
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn pack(doc: Value, mut bin: Vec<u8>) -> Vec<u8> {
        let mut json = serde_json::to_vec(&doc).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        bin.resize(bin.len().next_multiple_of(4), 0);
        let mut data = b"glTF".to_vec();
        data.extend(2u32.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        for (kind, bytes) in [(0x4e4f534au32, json), (0x004e4942, bin)] {
            if bytes.is_empty() {
                continue;
            }
            data.extend((bytes.len() as u32).to_le_bytes());
            data.extend(kind.to_le_bytes());
            data.extend(bytes);
        }
        let len = data.len() as u32;
        data[8..12].copy_from_slice(&len.to_le_bytes());
        data
    }

    fn fixture() -> (Value, Vec<u8>) {
        let mut bin = Vec::new();
        for i in 0..8 {
            let [x, y, z] = [0, 1, 2].map(|bit| ((i >> bit) & 1) as f32);
            for v in [x, y, z, 0., 0., 1., x, y] {
                bin.extend(v.to_le_bytes());
            }
        }
        bin.extend([
            0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6, 0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3, 0, 4, 6, 0, 6,
            2, 1, 3, 7, 1, 7, 5,
        ]);
        (
            json!({
                "asset":{"version":"2.0"},
                "buffers":[{"byteLength":bin.len()}],
                "bufferViews":[{"buffer":0,"byteLength":256,"byteStride":32},{"buffer":0,"byteOffset":256,"byteLength":36}],
                "accessors":[
                    {"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[0,0,0],"max":[1,1,1]},
                    {"bufferView":0,"byteOffset":12,"componentType":5126,"count":8,"type":"VEC3"},
                    {"bufferView":0,"byteOffset":24,"componentType":5126,"count":8,"type":"VEC2"},
                    {"bufferView":1,"componentType":5121,"count":36,"type":"SCALAR"}],
                "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"indices":3}]}],
                "nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]
            }),
            bin,
        )
    }

    pub fn cube() -> Vec<u8> {
        let (doc, bin) = fixture();
        pack(doc, bin)
    }

    #[test]
    fn coincident_primitives_do_not_share_connectivity() -> Result<()> {
        let (mut doc, bin) = fixture();
        let primitive = doc["meshes"][0]["primitives"][0].clone();
        doc["meshes"][0]["primitives"] = json!([primitive, primitive]);
        let mesh = parse(&pack(doc, bin))?.mesh;
        assert_eq!(mesh.primitives.len(), 2);
        for range in &mesh.primitives {
            let stats = crate::assets::stats::primitive(&mesh, range)?;
            assert_eq!(
                (stats.components, stats.open_edges, stats.non_manifold_edges),
                (1, 0, 0)
            );
        }
        Ok(())
    }

    #[test]
    fn interleaved_cube_and_uv_bounds() -> Result<()> {
        let g = parse(&cube())?;
        assert_eq!(g.mesh.primitives[0].vertices, 0..8);
        assert_eq!(g.mesh.vertices.len(), 8);
        assert_eq!(g.mesh.triangles.len(), 12);
        assert!(g.info.has_normals && g.info.has_uvs);
        assert_eq!(g.info.uv_out_of_bounds, 0);
        let (mut doc, mut bin) = fixture();
        bin[24..28].copy_from_slice(&1.1f32.to_le_bytes());
        assert_eq!(
            parse(&pack(doc.clone(), bin.clone()))?
                .info
                .uv_out_of_bounds,
            1
        );
        for ty in [5121, 5123] {
            doc["accessors"][2]["componentType"] = json!(ty);
            doc["accessors"][2]["normalized"] = json!(true);
            assert_eq!(
                parse(&pack(doc.clone(), bin.clone()))?
                    .info
                    .uv_out_of_bounds,
                0
            );
        }
        Ok(())
    }

    #[test]
    fn active_scene_hierarchy_and_instances() -> Result<()> {
        let (mut doc, bin) = fixture();
        doc["nodes"] = json!([{"mesh":0},{"children":[2],"translation":[2,3,4],"rotation":[0,0,1,0],"scale":[2,3,4]},
            {"mesh":0,"matrix":[1,0,0,0,0,1,0,0,0,0,1,0,1,0,0,1]}]);
        doc["scenes"] = json!([{"nodes":[0]},{"nodes":[1,0]}]);
        doc["scene"] = json!(1);
        let g = parse(&pack(doc, bin))?;
        assert_eq!(g.mesh.vertices[7], [-2., 0., 8.]);
        assert_eq!(g.mesh.vertices[15], [1.; 3]);
        assert_eq!(g.mesh.triangles[12], [8, 10, 11]);
        assert_eq!(g.info.primitive_count, 2);
        Ok(())
    }

    #[test]
    fn no_scenes_sequential_and_wide_indices() -> Result<()> {
        let (mut doc, bin) = fixture();
        doc.as_object_mut().unwrap().remove("scenes");
        for (ty, width) in [(5123, 2), (5125, 4)] {
            let mut doc = doc.clone();
            let mut bytes = bin[..256].to_vec();
            for &i in &bin[256..] {
                bytes.extend(&u32::from(i).to_le_bytes()[..width]);
            }
            doc["buffers"][0]["byteLength"] = json!(bytes.len());
            doc["bufferViews"][1]["byteLength"] = json!(36 * width);
            doc["accessors"][3]["componentType"] = json!(ty);
            assert_eq!(parse(&pack(doc, bytes))?.mesh.triangles[0], [0, 2, 3]);
        }
        doc["meshes"][0]["primitives"] = json!([{"attributes":{"POSITION":0},"mode":4}]);
        doc["accessors"][0]["count"] = json!(6);
        let g = parse(&pack(doc, bin))?;
        assert_eq!(g.mesh.triangles, [[0, 1, 2], [3, 4, 5]]);
        assert!(!g.info.has_normals && !g.info.has_uvs);
        Ok(())
    }

    #[test]
    fn malformed_headers_chunks_and_references() {
        let bytes = cube();
        for n in 0..bytes.len() {
            assert!(parse(&bytes[..n]).is_err());
        }
        for i in [0, 4, 8, 12, 16, bytes.len() - 300, bytes.len() - 296] {
            let mut bad = bytes.clone();
            bad[i] ^= 1;
            assert!(parse(&bad).is_err());
        }
        for (path, value) in [
            ("/asset/version", json!("3.0")),
            ("/accessors/0/count", json!(u64::MAX)),
            ("/bufferViews/0/byteStride", json!(8)),
            ("/bufferViews/1/byteOffset", json!(u64::MAX)),
        ] {
            let (mut doc, bin) = fixture();
            *doc.pointer_mut(path).unwrap() = value;
            assert!(parse(&pack(doc, bin)).is_err());
        }
        let (mut doc, mut bin) = fixture();
        doc["nodes"][0]["children"] = json!([0]);
        assert!(parse(&pack(doc.clone(), bin.clone())).is_err());
        doc["nodes"][0]["children"] = json!([]);
        bin[256] = 8;
        assert!(parse(&pack(doc, bin)).is_err());
        assert!(parse(&pack(json!({"asset":{"version":"2.0"}}), vec![])).is_ok());
    }

    #[test]
    fn rejects_mixed_modes_and_nonfinite_positions() {
        let (doc, bin) = fixture();
        for mode in [0, 1, 2, 3, 5, 6, 7] {
            let mut mixed = doc.clone();
            let mut extra = mixed["meshes"][0]["primitives"][0].clone();
            extra["mode"] = json!(mode);
            mixed["meshes"][0]["primitives"]
                .as_array_mut()
                .unwrap()
                .push(extra);
            let err = parse(&pack(mixed, bin.clone())).err().unwrap();
            assert!(err.to_string().contains("primitive mode"), "{err}");
        }
        for value in [f32::NAN, f32::INFINITY] {
            let mut data = bin.clone();
            data[..4].copy_from_slice(&value.to_le_bytes());
            assert!(parse(&pack(doc.clone(), data))
                .err()
                .unwrap()
                .to_string()
                .contains("POSITION"));
        }
    }
}
