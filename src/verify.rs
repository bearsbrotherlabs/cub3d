use crate::mesh;
use anyhow::{ensure, Context, Result};
use std::{fs, path::Path};

use serde_json::{json, Value};

use crate::{
    diagnostics::VerificationReport,
    manifest::{sha256, BuildManifest, ProjectManifest},
    mesh::Mesh,
    stats::mesh_stats,
};

pub fn verify_project(path: &Path, json: bool) -> Result<()> {
    let project = ProjectManifest::load(path).inspect_err(|err| {
        if json {
            println!("{}", json!({"status":"fail", "failures":[{"check":"manifest", "actual":format!("{err:#}")}]}));
        }
    })?;
    let root = path.parent().context("manifest has no parent")?;
    let mut report = match mesh::load(&root.join(&project.outputs.mesh)) {
        Ok((mesh, glb)) => verify_mesh(&project, &mesh, glb.as_ref()),
        Err(err) => {
            let mut report = VerificationReport::new(&project);
            report.fail(mesh::format(&project.outputs.mesh)?, "readable triangle mesh with valid indices", format!("{err:#}"), serde_json::Value::Null,
                "Run cub3d build to export one mesh with transforms applied and valid vertex indices.");
            report
        }
    };
    if root.join(&project.outputs.preview).is_file() {
        report.preview = Some(project.outputs.preview.clone());
    }
    if let Err(err) = check_provenance(root, &project, &mut report) {
        report.fail(
            "provenance",
            "readable build record and artifacts",
            format!("{err:#}"),
            serde_json::Value::Null,
            "Run cub3d build to refresh the build manifest and artifacts.",
        );
    }
    let encoded = serde_json::to_string_pretty(&report)?;
    if json {
        println!("{encoded}");
    } else {
        println!("{report}");
    }
    fs::create_dir_all(root.join("out"))?;
    fs::write(root.join("out/verification.json"), &encoded)?;
    ensure!(report.status == "pass", "mesh verification failed");
    Ok(())
}

pub fn check_provenance(
    root: &Path,
    project: &ProjectManifest,
    report: &mut VerificationReport,
) -> anyhow::Result<()> {
    let path = root.join("out/build-manifest.json");
    if !path.try_exists()? {
        return Ok(());
    }
    let record: BuildManifest = serde_json::from_slice(&fs::read(path)?)?;
    let preview = project.outputs.preview.display();
    for (artifact, expected, check, suggestion) in [
        (&project.outputs.mesh, record.mesh_sha256, "provenance_mesh_hash",
         format!("The exported mesh does not match out/build-manifest.json and may no longer match {preview}. Run cub3d build again.")),
        (&project.outputs.preview, record.preview_sha256, "provenance_preview_hash",
         format!("The preview ({preview}) does not match out/build-manifest.json and may show a different mesh. Run cub3d build again.")),
    ] {
        let Some(expected) = expected else { continue };
        let file = root.join(artifact);
        if !file.try_exists()? {
            report.fail(check, expected, "missing", Value::Null, suggestion);
            continue;
        }
        let actual = sha256(&file)?;
        if actual != expected {
            report.fail(check, expected, actual, Value::Null, suggestion);
        }
    }
    Ok(())
}

fn within(actual: f64, target: f64, tolerance: f64) -> bool {
    actual.is_finite()
        && target.is_finite()
        && tolerance.is_finite()
        && (target - tolerance..=target + tolerance).contains(&actual)
}

pub fn verify_mesh(
    project: &ProjectManifest,
    mesh: &Mesh,
    glb: Option<&crate::glb::GlbInfo>,
) -> VerificationReport {
    let mut report = VerificationReport::new(project);
    let spec = &project.verify;
    let stats = mesh_stats(mesh);
    let game = project.is_game();
    let open = spec.allow_open_edges.unwrap_or(game);
    if mesh.unit != "millimeter" && !(game && mesh.unit == "meter") {
        report.fail(
            "unit",
            if game {
                "millimeter or meter"
            } else {
                "millimeter"
            },
            mesh.unit.as_str(),
            Value::Null,
            if game {
                r#"Set units = "mm" or "m" in cub3d.toml to match the recipe, then run cub3d build."#
            } else {
                r#"Set units = "mm" in cub3d.toml, then run cub3d build."#
            },
        );
    }
    if stats.triangles == 0 {
        report.fail(
            "triangles",
            "> 0",
            0,
            Value::Null,
            "Ensure the recipe produces a solid after all cuts.",
        );
    }
    if let Some(limit) = spec.max_triangles {
        if stats.triangles > limit {
            report.fail(
                "max_triangles",
                limit,
                stats.triangles,
                Value::Null,
                "Reduce tessellation or simplify small features.",
            );
        }
    }
    if let Some(limit) = spec.max_vertices {
        if stats.vertices > limit {
            report.fail(
                "max_vertices",
                limit,
                stats.vertices,
                Value::Null,
                "Reduce vertex count or simplify the mesh.",
            );
        }
    }
    for (enabled, check, count, suggestion) in [
        (
            true,
            "nan_vertices",
            stats.nan_vertices,
            "Remove divisions by zero and non-finite dimensions from the recipe.",
        ),
        (
            !game,
            "degenerate_triangles",
            stats.degenerate_triangles,
            "Remove duplicate indices and collapsed or collinear faces.",
        ),
        (
            !open,
            "open_edges",
            stats.open_edges,
            "Cap boundary loops and weld coincident seam vertices.",
        ),
        (
            !game || !open,
            "non_manifold_edges",
            stats.non_manifold_edges,
            "Remove duplicate faces and union solids sharing an edge.",
        ),
        (
            !game,
            "inconsistent_winding_edges",
            stats.inconsistent_winding_edges,
            "Orient adjacent faces to traverse each shared edge in opposite directions.",
        ),
    ] {
        if enabled && count > 0 {
            report.fail(check, 0, count, 0, suggestion);
        }
    }
    // Convert only the comparison, preserving native units in the report.
    let mm = stats.bbox_size_mm.or_else(|| {
        stats
            .bbox_size_m
            .filter(|_| game)
            .map(|v| v.map(|x| x * 1000.))
    });
    let meters = stats
        .bbox_size_m
        .or_else(|| stats.bbox_size_mm.map(|v| v.map(|x| x / 1000.)));
    for (check, target, size) in [
        ("bbox_mm", &spec.bbox_mm, mm),
        ("bbox_m", &spec.bbox_m, meters),
    ] {
        if let (Some(bbox), Some(size)) = (target, size) {
            if (0..3).any(|i| !within(size[i], bbox.target[i], bbox.tolerance[i])) {
                report.fail(
                    check,
                    json!(bbox.target),
                    json!(size),
                    json!(bbox.tolerance),
                    if check == "bbox_m" {
                        "Check the source units. Y-up GLB bounds map Z-up recipe spans [X, Y, Z] to [X, Z, Y] in meters."
                    } else {
                        "Check the exported XYZ spans and source units."
                    },
                );
            }
        }
    }
    if game {
        for (check, required, present, hint) in [
            (
                "require_normals",
                spec.require_normals,
                glb.is_some_and(|g| g.has_normals),
                "Export NORMAL on every triangle primitive.",
            ),
            (
                "require_uvs",
                spec.require_uvs,
                glb.is_some_and(|g| g.has_uvs),
                if project.condition.is_none() {
                    "Export TEXCOORD_0 on every triangle primitive. Add [condition] with backend = \"hullyeah\" and inline = \"fix_normals() | uv_pack(angle=45, margin=0.01)\"."
                } else {
                    "Export TEXCOORD_0 on every triangle primitive."
                },
            ),
        ] {
            if required == Some(true) && !present {
                report.fail(check, true, false, Value::Null, hint);
            }
        }
        let outside = glb.map_or(0, |g| g.uv_out_of_bounds);
        if spec.uv_bounds_0_1 == Some(true) && outside > 0 {
            report.fail(
                "uv_bounds_0_1",
                0,
                outside,
                0,
                "Move UV coordinates into [0, 1].",
            );
        }
        report.stats = Some(stats);
        return report;
    }
    let expected_components = spec.expected_components.unwrap_or(1);
    if stats.components != expected_components {
        report.fail(
            "components",
            expected_components,
            stats.components,
            0,
            "Remove detached fragments or union parts with overlapping material.",
        );
    }
    if let Some(expected) = spec.expected_genus {
        if stats.total_genus != Some(expected) {
            report.fail("expected_genus", expected, stats.total_genus, 0,
                "Check for missing or extra through-holes and repair any open or non-manifold edges.");
        }
    }
    if let Some(spec) = &spec.centroid_mm {
        if !stats.centroid_mm.is_some_and(|point| {
            (0..3).all(|i| within(point[i], spec.target[i], spec.tolerance[i]))
        }) {
            report.fail(
                "centroid_mm",
                json!(spec.target),
                json!(stats.centroid_mm),
                json!(spec.tolerance),
                "Check for shifted holes, slots, or unequal wall thickness.",
            );
        }
    }
    let Some(total) = stats.volume_mm3 else {
        report.stats = Some(stats);
        return report;
    };
    if stats
        .shell_volumes_mm3
        .iter()
        .any(|v| !v.is_finite() || *v <= 0.)
    {
        report.fail(
            "shell_volumes_mm3",
            "each finite and > 0",
            json!(stats.shell_volumes_mm3),
            Value::Null,
            "Reverse inverted shells and repair collapsed shells before rebuilding.",
        );
    }
    if let Some(volume) = &spec.volume_mm3 {
        if !within(total, volume.target, volume.tolerance) {
            report.fail(
                "volume_mm3",
                volume.target,
                total,
                volume.tolerance,
                "Check stock dimensions and the depth of cuts against the volume target.",
            );
        }
    } else if !total.is_finite() {
        report.fail(
            "volume_mm3",
            "finite",
            Value::Null,
            Value::Null,
            "Check for extreme dimensions or invalid coordinates.",
        );
    }

    report.stats = Some(stats);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::MeshStats;

    fn project() -> ProjectManifest {
        toml::from_str(
            r#"
            schema_version = "0.1"
            project = { name = "cube", profile = "mesh_basic", units = "mm" }
            source = { entry = "src/part.pipe" }
            outputs = { mesh = "out/part.3mf", preview = "out/preview.png" }
            [verify]
            bbox_mm = { target = [2.0,2.0,2.0], tolerance = [0.1,0.2,0.3] }
        "#,
        )
        .unwrap()
    }

    fn add_box(mesh: &mut Mesh, x_offset: f64, side: f64, inverted: bool) {
        let base = mesh.vertices.len();
        for [x, y, z] in [
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ] {
            mesh.vertices
                .push([x_offset + x * side, y * side, z * side]);
        }
        for [a, b, c, d] in [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ] {
            for mut face in [[a, b, c], [a, c, d]] {
                if inverted {
                    face.reverse();
                }
                mesh.triangles.push(face.map(|i| i + base));
            }
        }
    }

    fn cube() -> Mesh {
        let mut mesh = Mesh {
            unit: "millimeter".into(),
            ..Mesh::default()
        };
        add_box(&mut mesh, 0., 2., false);
        mesh
    }

    fn failed(project: &ProjectManifest, mesh: &Mesh, check: &str) -> MeshStats {
        let report = verify_mesh(project, mesh, None);
        assert_eq!(report.status, "fail", "{report}");
        assert!(report.failures.iter().any(|f| f.check == check), "{report}");
        report.stats.unwrap()
    }

    #[test]
    fn missing_through_hole() {
        let mut p = project();
        p.verify.expected_genus = Some(1);
        let stats = failed(&p, &cube(), "expected_genus");
        assert_eq!(stats.shell_genera, [Some(0)]);
        assert_eq!(stats.total_genus, Some(0));
    }

    #[test]
    fn shifted_box_preserves_spans_and_volume() {
        use crate::manifest::Measurement;
        let mut p = project();
        p.verify.centroid_mm = Some(Measurement {
            target: [1.; 3],
            tolerance: [0.1; 3],
        });
        p.verify.volume_mm3 = Some(Measurement {
            target: 8.,
            tolerance: 0.,
        });
        assert_eq!(verify_mesh(&p, &cube(), None).status, "pass");
        for axis in 0..3 {
            let mut mesh = cube();
            for point in &mut mesh.vertices {
                point[axis] += 2.;
            }
            let report = verify_mesh(&p, &mesh, None);
            assert_eq!(report.failures.len(), 1);
            assert_eq!(report.failures[0].check, "centroid_mm");
            let stats = report.stats.unwrap();
            assert_eq!(stats.centroid_mm.unwrap()[axis], 3.);
            assert_eq!(stats.volume_mm3, Some(8.));
            assert_eq!(stats.bbox_size_mm, Some([2.; 3]));
        }
    }

    #[test]
    fn open_shell() {
        let mut mesh = cube();
        mesh.triangles.truncate(10);
        add_box(&mut mesh, 4., 1., false);
        let stats = failed(&project(), &mesh, "open_edges");
        assert_eq!(stats.open_edges, 4);
        assert_eq!(stats.shell_genera, [None, Some(0)]);
        assert_eq!(stats.total_genus, None);
    }

    #[test]
    fn inverted_shell() {
        let mut mesh = cube();
        for t in &mut mesh.triangles {
            t.reverse();
        }
        let stats = failed(&project(), &mesh, "shell_volumes_mm3");
        assert_eq!(stats.shell_volumes_mm3, [-8.]);
        assert_eq!(stats.inconsistent_winding_edges, 0);
    }

    #[test]
    fn detached_component() {
        let mut mesh = cube();
        add_box(&mut mesh, 4., 1., false);
        let mut p = project();
        p.verify.bbox_mm.as_mut().unwrap().target[0] = 5.;
        assert_eq!(failed(&p, &mesh, "components").components, 2);
        p.verify.expected_components = Some(2);
        assert_eq!(verify_mesh(&p, &mesh, None).status, "pass");
    }

    #[test]
    fn centroid_weights_shells_by_signed_volume() {
        let mut mesh = cube();
        add_box(&mut mesh, 4., 1., false);
        let stats = verify_mesh(&project(), &mesh, None).stats.unwrap();
        assert_eq!(stats.total_genus, Some(0));
        assert_eq!(stats.centroid_mm, Some([12.5 / 9., 8.5 / 9., 8.5 / 9.]));

        let mut mesh = cube();
        add_box(&mut mesh, 4., 2., true);
        let stats = verify_mesh(&project(), &mesh, None).stats.unwrap();
        assert_eq!(stats.centroid_mm, None);
    }

    #[test]
    fn positive_total_cannot_hide_inverted_shell() {
        let mut mesh = cube();
        add_box(&mut mesh, 4., 1., true);
        let mut p = project();
        p.verify.expected_components = Some(2);
        p.verify.bbox_mm.as_mut().unwrap().target[0] = 5.;
        let stats = failed(&p, &mesh, "shell_volumes_mm3");
        assert_eq!(stats.shell_volumes_mm3, [8., -1.]);
        assert_eq!(stats.volume_mm3, Some(7.));
    }

    #[test]
    fn per_axis_tolerance() {
        let mut p = project();
        p.verify.bbox_mm.as_mut().unwrap().target = [2.05, 2.15, 2.25];
        let mesh = cube();
        assert_eq!(verify_mesh(&p, &mesh, None).status, "pass");
        for i in 0..3 {
            let mut bad = project();
            let bbox = bad.verify.bbox_mm.as_mut().unwrap();
            bbox.target[i] += bbox.tolerance[i] + 0.01;
            failed(&bad, &mesh, "bbox_mm");
        }
    }

    #[test]
    fn scale_relative_geometry() {
        for side in [1e-6, 1e-4, 1e6] {
            let mut mesh = cube();
            for x in mesh.vertices.iter_mut().flatten() {
                *x *= side / 2.;
            }
            let stats = mesh_stats(&mesh);
            assert_eq!(stats.degenerate_triangles, 0);
            for x in stats.centroid_mm.unwrap() {
                assert!((x / side - 0.5).abs() < 1e-12);
            }
            mesh.vertices.push([0.5 * side, side * 1e-15, 0.]);
            mesh.triangles.push([0, 8, 1]);
            assert_eq!(mesh_stats(&mesh).degenerate_triangles, 1);
        }
    }

    #[test]
    fn degenerate_faces() {
        let mut mesh = cube();
        mesh.vertices.extend([[1., 0., 0.], [1., 1e-12, 0.]]);
        mesh.triangles.extend([[0, 8, 1], [1, 1, 2], [0, 1, 9]]);
        assert_eq!(
            failed(&project(), &mesh, "degenerate_triangles").degenerate_triangles,
            3
        );
    }

    #[test]
    fn unit_suggestions_match_profile() {
        let mut mesh = cube();
        mesh.unit = "centimeter".into();
        let mut p = project();
        for profile in ["mesh_basic", "game"] {
            p.project.profile = profile.into();
            let report = verify_mesh(&p, &mesh, None);
            let failure = report.failures.iter().find(|f| f.check == "unit").unwrap();
            let json = json!(failure);
            let hint = json["suggestion"].as_str().unwrap();
            assert!(hint.contains(r#"units = "mm""#));
            assert_eq!(hint.contains(r#""m""#), profile == "game");
            assert!(hint.contains("cub3d.toml") && hint.contains("cub3d build"));
            assert!(!hint.contains("--unit"));
        }
    }

    #[test]
    fn wrong_unit() {
        let mut mesh = cube();
        mesh.unit = "meter".into();
        let stats = failed(&project(), &mesh, "unit");
        assert!(stats.bbox_size_mm.is_none());
        assert!(stats.volume_mm3.is_none());
        assert!(stats.shell_volumes_mm3.is_empty());
    }

    #[test]
    fn winding_and_non_manifold_counts() {
        let mut mesh = cube();
        mesh.triangles[0].reverse();
        assert_eq!(
            failed(&project(), &mesh, "inconsistent_winding_edges").inconsistent_winding_edges,
            3
        );
        mesh.triangles.push(mesh.triangles[0]);
        assert_eq!(
            failed(&project(), &mesh, "non_manifold_edges").non_manifold_edges,
            3
        );
    }

    #[test]
    fn invalid_coordinates_and_empty_mesh() {
        let mut mesh = cube();
        mesh.vertices[0][1] = f64::NAN;
        mesh.vertices[1][0] = f64::INFINITY;
        assert_eq!(failed(&project(), &mesh, "nan_vertices").nan_vertices, 2);
        failed(&project(), &Mesh::default(), "triangles");
    }

    #[test]
    fn optional_limits() {
        let mesh = cube();
        let mut p = project();
        p.verify.max_triangles = Some(11);
        failed(&p, &mesh, "max_triangles");
        p.verify.max_triangles = Some(12);
        p.verify.volume_mm3 = Some(crate::manifest::Measurement {
            target: 9.,
            tolerance: 1.,
        });
        assert_eq!(verify_mesh(&p, &mesh, None).status, "pass");
        p.verify.volume_mm3.as_mut().unwrap().target = 10.;
        failed(&p, &mesh, "volume_mm3");
    }

    fn game() -> ProjectManifest {
        toml::from_str(
            r#"
            schema_version="0.1"
            project={name="cube",profile="game",units="m"}
            source={entry="part.pipe"}
            outputs={mesh="out/cube.glb",preview="out/preview.png"}
            [verify]
            bbox_m={target=[1.0,1.0,1.0],tolerance=[0.0,0.0,0.0]}
            require_normals=true
            require_uvs=true
            uv_bounds_0_1=true
            max_vertices=8
            max_triangles=12
        "#,
        )
        .unwrap()
    }

    #[test]
    fn strict_game_welds_split_glb_seams() -> Result<()> {
        let mut p = game();
        p.verify.allow_open_edges = Some(false);
        let mut g = crate::glb::parse(&crate::glb::tests::cube())?;
        // Give each quad its own four vertices.
        let original = std::mem::take(&mut g.mesh.vertices);
        for quad in g.mesh.triangles.chunks_mut(2) {
            let mut ids = std::collections::HashMap::new();
            for index in quad.iter_mut().flatten() {
                *index = *ids.entry(*index).or_insert_with(|| {
                    g.mesh.vertices.push(original[*index]);
                    g.mesh.vertices.len() - 1
                });
            }
        }
        let report = verify_mesh(&p, &g.mesh, Some(&g.info));
        assert_eq!(report.failures[0].check, "max_vertices");
        let stats = report.stats.unwrap();
        assert_eq!(stats.vertices, 24);
        assert_eq!(stats.components, 1);
        assert_eq!(stats.open_edges, 0);
        assert_eq!(stats.non_manifold_edges, 0);
        assert_eq!(stats.inconsistent_winding_edges, 0);
        assert_eq!(stats.total_genus, Some(0));
        p.verify.max_vertices = Some(24);
        p.verify.max_triangles = None;
        assert_eq!(verify_mesh(&p, &g.mesh, Some(&g.info)).status, "pass");
        g.mesh.triangles.push(g.mesh.triangles[0]);
        assert_eq!(
            verify_mesh(&p, &g.mesh, Some(&g.info)).failures[0].check,
            "non_manifold_edges"
        );
        g.mesh.triangles.truncate(11);
        assert_eq!(
            verify_mesh(&p, &g.mesh, Some(&g.info)).failures[0].check,
            "open_edges"
        );
        Ok(())
    }

    #[test]
    fn game_open_edges_and_native_bounds() -> Result<()> {
        let mut p = game();
        p.validate(Path::new("."))?;
        let mut g = crate::glb::parse(&crate::glb::tests::cube())?;
        g.mesh.triangles.pop();
        let report = verify_mesh(&p, &g.mesh, Some(&g.info));
        assert_eq!(report.status, "pass", "{report}");
        assert_eq!(json!(report)["profile"], "game");
        let stats = report.stats.unwrap();
        assert_eq!(stats.open_edges, 3);
        assert_eq!(stats.bbox_size_m, Some([1.; 3]));
        assert_eq!(stats.bbox_size_mm, None);
        p.verify.allow_open_edges = Some(false);
        let report = verify_mesh(&p, &g.mesh, Some(&g.info));
        assert_eq!(report.failures[0].check, "open_edges");
        Ok(())
    }

    #[test]
    fn game_attribute_budget_and_bounds_failures() -> Result<()> {
        let mut p = game();
        let mut g = crate::glb::parse(&crate::glb::tests::cube())?;
        p.verify.max_vertices = Some(7);
        p.verify.max_triangles = Some(11);
        p.verify.bbox_m.as_mut().unwrap().target[1] = 2.;
        g.info.has_normals = false;
        g.info.has_uvs = false;
        g.info.uv_out_of_bounds = 1;
        let report = verify_mesh(&p, &g.mesh, Some(&g.info));
        assert!(report.to_string().contains(
            r#"backend = "hullyeah" and inline = "fix_normals() | uv_pack(angle=45, margin=0.01)""#
        ));
        p.condition = Some(toml::from_str("inline = 'fix_normals()'")?);
        assert!(!verify_mesh(&p, &g.mesh, Some(&g.info))
            .to_string()
            .contains("Add [condition]"));
        for check in [
            "require_normals",
            "require_uvs",
            "uv_bounds_0_1",
            "max_vertices",
            "max_triangles",
            "bbox_m",
        ] {
            assert!(report.failures.iter().any(|f| f.check == check), "{report}");
        }
        Ok(())
    }

    #[test]
    fn game_3mf_and_cross_unit_bounds() {
        let mut p = project();
        p.project.profile = "game".into();
        p.verify.bbox_m = Some(crate::manifest::Measurement {
            target: [0.002; 3],
            tolerance: [0.; 3],
        });
        assert_eq!(verify_mesh(&p, &cube(), None).status, "pass");
        let mut mesh = cube();
        mesh.unit = "meter".into();
        for x in mesh.vertices.iter_mut().flatten() {
            *x /= 1000.;
        }
        assert_eq!(verify_mesh(&p, &mesh, None).status, "pass");
        p.verify.bbox_mm.as_mut().unwrap().target[0] = 5.;
        failed(&p, &mesh, "bbox_mm");
        p.verify.bbox_m.as_mut().unwrap().target[1] = 0.003;
        let report = verify_mesh(&p, &mesh, None);
        let failure = report
            .failures
            .iter()
            .find(|f| f.check == "bbox_m")
            .unwrap();
        assert!(json!(failure)["suggestion"]
            .as_str()
            .unwrap()
            .contains("[X, Z, Y] in meters"));
    }
}
