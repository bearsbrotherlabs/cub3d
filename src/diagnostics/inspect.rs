use super::{Analysis, Bounds, Coordinates, Diagnostics, MeshSummary, Primitive};
use crate::assets::{self, stats};
use anyhow::Result;
use std::{collections::BTreeMap, path::Path};

pub fn analyze(path: &Path) -> Result<Diagnostics> {
    let (asset, sha256) = assets::load(path)?;
    report(path, asset, sha256)
}

pub fn analyze_bytes(path: &Path, bytes: &[u8]) -> Result<Diagnostics> {
    let asset = assets::glb::parse(bytes)?;
    anyhow::ensure!(
        !asset.mesh.triangles.is_empty(),
        "GLB contains no triangles"
    );
    report(path, asset, crate::config::sha256(bytes))
}

fn report(path: &Path, asset: assets::glb::GlbMesh, sha256: String) -> Result<Diagnostics> {
    let (min, max) = stats::bounds(&asset.mesh.vertices)?;
    let mut totals = stats::Stats::default();
    let mut meshes = BTreeMap::<usize, stats::Stats>::new();
    let mut primitives = Vec::new();
    for range in &asset.mesh.primitives {
        let stats = stats::primitive(&asset.mesh, range)?;
        totals.add(&stats);
        meshes.entry(range.mesh_index).or_default().add(&stats);
        primitives.push(Primitive {
            mesh_index: range.mesh_index,
            primitive_index: range.primitive_index,
            stats,
        });
    }
    let glb = asset.info;
    let deformed = glb.skin_count > 0 || glb.morph_target_count > 0 || glb.animation_count > 0;
    let coordinates = Coordinates {
        up: "Y",
        unit: "m",
        handedness: "right",
        space: if glb.has_scene { "world" } else { "local" },
    };
    Ok(Diagnostics {
        schema_version: "cub3d.diagnostics.v1",
        artifact: path.to_string_lossy().into_owned(),
        sha256,
        bounds: Bounds {
            min,
            max,
            up: coordinates.up,
            unit: coordinates.unit,
        },
        coordinates,
        analysis: Analysis {
            geometry: if deformed { "partial" } else { "complete" },
            materials: if glb.material_count > 0 {
                "partial"
            } else {
                "unsupported"
            },
            animation: "unsupported",
        },
        welding: "per-primitive",
        glb,
        stats: totals,
        meshes: meshes
            .into_iter()
            .map(|(mesh_index, stats)| MeshSummary { mesh_index, stats })
            .collect(),
        primitives,
    })
}
