mod inspect;
pub use inspect::{analyze, analyze_bytes};

use crate::assets::{glb::GlbInfo, stats::Stats};
use serde::Serialize;
use std::fmt;

#[derive(Serialize)]
pub struct Coordinates {
    up: &'static str,
    unit: &'static str,
    handedness: &'static str,
    space: &'static str,
}

#[derive(Serialize)]
pub struct Bounds {
    min: [f64; 3],
    max: [f64; 3],
    unit: &'static str,
    up: &'static str,
}

#[derive(Serialize)]
pub struct Analysis {
    geometry: &'static str,
    materials: &'static str,
    animation: &'static str,
}

#[derive(Serialize)]
pub struct Primitive {
    mesh_index: usize,
    primitive_index: usize,
    stats: Stats,
}

#[derive(Serialize)]
struct MeshSummary {
    mesh_index: usize,
    stats: Stats,
}

#[derive(Serialize)]
pub struct Diagnostics {
    schema_version: &'static str,
    artifact: String,
    sha256: String,
    coordinates: Coordinates,
    bounds: Bounds,
    analysis: Analysis,
    welding: &'static str,
    glb: GlbInfo,
    stats: Stats,
    meshes: Vec<MeshSummary>,
    primitives: Vec<Primitive>,
}

impl fmt::Display for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let g = &self.glb;
        let s = &self.stats;
        let a = &self.analysis;
        writeln!(f, "GLB {} (glTF {})", self.artifact, g.gltf_version)?;
        writeln!(
            f,
            "{} meshes, {} primitives, {} vertices, {} triangles",
            g.mesh_count, g.primitive_count, s.vertices, s.triangles
        )?;
        writeln!(
            f,
            "Bounds {:?} to {:?} m (Y up, right-handed, {})",
            self.bounds.min, self.bounds.max, self.coordinates.space
        )?;
        writeln!(
            f,
            "{} components, {} open edges, {} non-manifold edges (per-primitive welding)",
            s.components, s.open_edges, s.non_manifold_edges
        )?;
        writeln!(
            f,
            "{} inconsistent winding edges, {} degenerate triangles",
            s.inconsistent_winding_edges, s.degenerate_triangles
        )?;
        writeln!(
            f,
            "{} materials, {} skins, {} animations, {} morph targets",
            g.material_count, g.skin_count, g.animation_count, g.morph_target_count
        )?;
        writeln!(
            f,
            "Normals {} | UVs {} | {} UVs outside [0, 1]",
            g.has_normals, g.has_uvs, g.uv_out_of_bounds
        )?;
        write!(
            f,
            "Static geometry {} | materials {} | animation {}",
            a.geometry, a.materials, a.animation
        )
    }
}
