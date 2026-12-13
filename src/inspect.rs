use std::{fmt::Write, path::Path};

use anyhow::{ensure, Context, Result};
use serde_json::json;

use crate::{mesh::load, stats::mesh_stats};

pub fn inspect(path: &Path, json: bool) -> Result<String> {
    let (mesh, glb) = load(path).with_context(|| format!("cannot inspect {}", path.display()))?;
    ensure!(
        !mesh.triangles.is_empty(),
        "{} has no triangles",
        path.display()
    );
    ensure!(
        matches!(mesh.unit.as_str(), "meter" | "millimeter"),
        "unsupported mesh unit '{}'",
        mesh.unit
    );
    ensure!(
        mesh.vertices.iter().flatten().all(|v| v.is_finite()),
        "non-finite vertex coordinates in {}",
        path.display()
    );
    let stats = mesh_stats(&mesh);
    let format = crate::mesh::format(path)?;
    if json {
        let mut report =
            json!({"artifact": path.to_string_lossy(), "format": format, "stats": stats});
        if let Some(info) = glb {
            report["glb"] = json!(info);
        }
        Ok(serde_json::to_string_pretty(&report)?)
    } else {
        let mut summary = format!(
            "{}  {}\n{stats}",
            format.to_ascii_uppercase(),
            path.display()
        );
        if let Some(g) = glb {
            writeln!(
                summary,
                "glTF {} | {} nodes, {} meshes, {} triangle primitives",
                g.gltf_version, g.node_count, g.mesh_count, g.primitive_count
            )?;
            writeln!(
                summary,
                "{} materials, {} skins, {} animations",
                g.material_count, g.skin_count, g.animation_count
            )?;
            writeln!(
                summary,
                "Normals {} | UVs {} | {} UVs outside [0, 1]",
                g.has_normals, g.has_uvs, g.uv_out_of_bounds
            )?;
        }
        for (label, count) in [
            ("Open edges", stats.open_edges),
            ("Non-manifold edges", stats.non_manifold_edges),
            (
                "Inconsistent winding edges",
                stats.inconsistent_winding_edges,
            ),
            ("Degenerate triangles", stats.degenerate_triangles),
            ("Non-finite vertices", stats.nan_vertices),
        ] {
            if count > 0 {
                writeln!(summary, "{label}: {count}")?;
            }
        }
        Ok(summary.trim_end().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn tetrahedron(path: &Path, open: bool) -> Result<()> {
        let mut archive = ZipWriter::new(fs::File::create(path)?);
        archive.start_file("3D/3dmodel.model", SimpleFileOptions::default())?;
        let model = r#"<model unit="millimeter"><resources><object id="1"><mesh>
            <vertices><vertex x="0" y="0" z="0"/><vertex x="2" y="0" z="0"/>
            <vertex x="0" y="3" z="0"/><vertex x="0" y="0" z="4"/></vertices>
            <triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/>
            <triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/></triangles>
            </mesh></object></resources><build><item objectid="1"/></build></model>"#;
        if open {
            archive.write_all(
                model
                    .replace(r#"<triangle v1="1" v2="2" v3="3"/>"#, "")
                    .as_bytes(),
            )?;
        } else {
            archive.write_all(model.as_bytes())?;
        }
        archive.finish()?;
        Ok(())
    }

    #[test]
    fn summary_shows_only_nonzero_defects() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("part.3mf");
        tetrahedron(&path, false)?;
        let summary = inspect(&path, false)?;
        for field in [
            "3MF",
            "4 vertices, 4 triangles, 1 shell, unit millimeter",
            "Bounds 2 x 3 x 4 mm",
            "Signed volume 4 mm^3",
            "Centroid (0.5, 0.75, 1) mm",
            "Total genus 0",
        ] {
            assert!(summary.contains(field), "{summary}");
        }
        assert!(!summary.contains("Open edges"));
        tetrahedron(&path, true)?;
        assert!(inspect(&path, false)?.contains("Open edges: 3"));
        Ok(())
    }

    #[test]
    fn standalone_json() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("part.3mf");
        tetrahedron(&path, false)?;
        let output = inspect(&path, true)?;
        let report: serde_json::Value = serde_json::from_str(&output)?;
        assert_eq!(output, serde_json::to_string_pretty(&report)?);
        assert_eq!(report["artifact"], json!(path));
        assert_eq!(report["format"], "3mf");
        let stats = &report["stats"];
        assert_eq!(stats["shell_genera"], json!([0]));
        assert_eq!(stats["shell_volumes_mm3"], json!([4.]));
        assert_eq!(stats["bbox_max_mm"], json!([2., 3., 4.]));
        assert_eq!(stats["centroid_mm"], json!([0.5, 0.75, 1.]));
        Ok(())
    }

    #[test]
    fn missing_or_invalid_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("invalid.3mf");
        assert!(inspect(&path, false).is_err());
        fs::write(&path, b"not a zip")?;
        assert!(inspect(&path, true)
            .unwrap_err()
            .to_string()
            .contains("invalid.3mf"));
        Ok(())
    }

    #[test]
    fn glb_summary_and_json() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("cube.GLB");
        fs::write(&path, crate::glb::tests::cube())?;
        let report: serde_json::Value = serde_json::from_str(&inspect(&path, true)?)?;
        assert_eq!(report["format"], "glb");
        assert_eq!(report["stats"]["bbox_size_m"], json!([1., 1., 1.]));
        assert_eq!(report["glb"]["has_uvs"], true);
        assert!(inspect(&path, false)?.contains("Bounds 1 x 1 x 1 m"));
        Ok(())
    }
}
