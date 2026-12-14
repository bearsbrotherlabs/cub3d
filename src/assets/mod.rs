pub mod glb;
pub mod sheet;
pub mod stats;

use anyhow::{ensure, Context, Result};
use std::{ops::Range, path::Path};

#[derive(Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
    pub primitives: Vec<PrimitiveRange>,
}

/// One occurrence of a primitive in the active scene, including repeated instances.
#[derive(Debug)]
pub struct PrimitiveRange {
    pub mesh_index: usize,
    pub primitive_index: usize,
    pub vertices: Range<usize>,
    pub triangles: Range<usize>,
}

pub fn load(path: &Path) -> Result<(glb::GlbMesh, String)> {
    let (glb, bytes) = load_bytes(path)?;
    Ok((glb, crate::config::sha256(&bytes)))
}

pub fn load_bytes(path: &Path) -> Result<(glb::GlbMesh, Vec<u8>)> {
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("glb")),
        "expected a .glb file"
    );
    let bytes = crate::config::read_limited(path, 64 * 1024 * 1024)?;
    let glb = glb::parse(&bytes).with_context(|| format!("cannot parse {}", path.display()))?;
    ensure!(!glb.mesh.triangles.is_empty(), "GLB contains no triangles");
    Ok((glb, bytes))
}
