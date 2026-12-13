use crate::mesh;
use anyhow::{ensure, Context, Result};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

use serde_json::{json, Value};

use crate::{
    diagnostics::{MeshStats, VerificationReport},
    manifest::{sha256, BuildManifest, ProjectManifest},
    mesh::Mesh,
};

type Point = [f64; 3];

pub fn verify_project(path: &Path, json: bool) -> Result<()> {
    let project = ProjectManifest::load(path)?;
    let root = path.parent().context("manifest has no parent")?;
    let mut report = match mesh::load_3mf(&root.join(&project.outputs.mesh)) {
        Ok(mesh) => verify_mesh(&project, &mesh),
        Err(err) => {
            let mut report = VerificationReport::new(&project);
            report.fail("3mf", "single indexed mesh with explicit units", format!("{err:#}"), serde_json::Value::Null,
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
    fs::create_dir_all(root.join("out"))?;
    fs::write(root.join("out/verification.json"), &encoded)?;
    if json {
        println!("{encoded}");
    } else {
        println!("{report}");
    }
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
    for (artifact, expected, check, suggestion) in [
        (&project.outputs.mesh, record.mesh_sha256, "provenance_mesh_hash",
         "The mesh (out/part.3mf) does not match out/build-manifest.json and may no longer match out/preview.png. Run cub3d build again."),
        (&project.outputs.preview, record.preview_sha256, "provenance_preview_hash",
         "The preview (out/preview.png) does not match out/build-manifest.json and may show a different mesh. Run cub3d build again."),
    ] {
        let Some(expected) = expected else { continue };
        let file = root.join(artifact);
        if file.try_exists()? {
            let actual = sha256(&file)?;
            if actual != expected {
                report.fail(check, expected, actual, Value::Null, suggestion);
            }
        }
    }
    Ok(())
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross([x, y, z]: Point, [a, b, c]: Point) -> Point {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

struct Edge {
    first_face: usize,
    // Directed half-edge counts in ascending and descending index order.
    directions: [usize; 2],
}

fn topology(mesh: &Mesh, stats: &mut MeshStats) -> Vec<f64> {
    let mut edges = HashMap::new();
    let mut neighbors = vec![Vec::new(); mesh.triangles.len()];
    for (face, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        let [p, q, r] = [a, b, c].map(|i| mesh.vertices[i]);
        let [x, y, z] = cross(sub(q, p), sub(r, p));
        if a == b || b == c || c == a || x.hypot(y).hypot(z) <= 2e-12 {
            stats.degenerate_triangles += 1;
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let edge = edges.entry((u.min(v), u.max(v))).or_insert(Edge {
                first_face: face,
                directions: [0, 0],
            });
            edge.directions[usize::from(u > v)] += 1;
            if edge.first_face != face {
                neighbors[face].push(edge.first_face);
                neighbors[edge.first_face].push(face);
            }
        }
    }
    let mut moment = [0.; 3];
    let mut total_six_volume = 0.;
    let mut volumes = Vec::new();
    let mut seen = vec![false; neighbors.len()];
    for seed in 0..neighbors.len() {
        if seen[seed] {
            continue;
        }
        // A local origin reduces cancellation for closed shells far from zero.
        let origin = mesh.vertices[mesh.triangles[seed][0]];
        let mut pending = vec![seed];
        let mut six_volume = 0.;
        let mut local_moment = [0.; 3];
        let mut vertices = HashSet::new();
        let mut face_count = 0i64;
        let mut edge_count = 0i64;
        let mut closed = true;
        while let Some(face) = pending.pop() {
            if seen[face] {
                continue;
            }
            seen[face] = true;
            face_count += 1;
            let [i, j, k] = mesh.triangles[face];
            vertices.extend([i, j, k]);
            for (u, v) in [(i, j), (j, k), (k, i)] {
                // All faces incident to an edge belong to this shell. Count it once.
                if let Some(edge) = edges.remove(&(u.min(v), u.max(v))) {
                    edge_count += 1;
                    let [forward, reverse] = edge.directions;
                    closed &= forward + reverse == 2;
                    match forward + reverse {
                        1 => stats.open_edges += 1,
                        2 if forward != reverse => stats.inconsistent_winding_edges += 1,
                        2 => (),
                        _ => stats.non_manifold_edges += 1,
                    }
                }
            }
            let [a, b, c] = mesh.triangles[face].map(|i| sub(mesh.vertices[i], origin));
            let weight = dot(a, cross(b, c));
            six_volume += weight;
            for axis in 0..3 {
                local_moment[axis] += (a[axis] + b[axis] + c[axis]) / 4. * weight;
            }
            pending.extend(&neighbors[face]);
        }
        let chi = vertices.len() as i64 - edge_count + face_count;
        stats
            .shell_genera
            .push((closed && (2 - chi) % 2 == 0).then_some((2 - chi) / 2));
        // Translate the signed first moment back to model coordinates.
        for axis in 0..3 {
            moment[axis] += local_moment[axis] + origin[axis] * six_volume;
        }
        total_six_volume += six_volume;
        volumes.push(six_volume / 6.);
    }
    stats.components = volumes.len();
    stats.total_genus = stats.shell_genera.iter().copied().sum();
    if mesh.unit == "millimeter"
        && stats.nan_vertices == 0
        && total_six_volume.is_finite()
        && total_six_volume.abs() / 6. > 1e-12
    {
        let centroid = moment.map(|m| m / total_six_volume);
        stats.centroid_mm = centroid.iter().all(|x| x.is_finite()).then_some(centroid);
    }
    volumes
}

fn within(actual: f64, target: f64, tolerance: f64) -> bool {
    actual.is_finite()
        && target.is_finite()
        && tolerance.is_finite()
        && (target - tolerance..=target + tolerance).contains(&actual)
}

pub fn verify_mesh(project: &ProjectManifest, mesh: &Mesh) -> VerificationReport {
    let mut report = VerificationReport::new(project);
    let spec = &project.verify;
    let mut stats = MeshStats {
        unit: mesh.unit.clone(),
        vertices: mesh.vertices.len(),
        triangles: mesh.triangles.len(),
        nan_vertices: mesh
            .vertices
            .iter()
            .filter(|v| v.iter().any(|x| !x.is_finite()))
            .count(),
        ..MeshStats::default()
    };
    // ProjectManifest::load accepts only mm projects.
    if mesh.unit != "millimeter" {
        report.fail(
            "unit",
            "millimeter",
            mesh.unit.as_str(),
            Value::Null,
            "Re-export the model with --unit mm.",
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
    let volumes = topology(mesh, &mut stats);
    for (check, count, suggestion) in [
        (
            "nan_vertices",
            stats.nan_vertices,
            "Remove divisions by zero and non-finite dimensions from the recipe.",
        ),
        (
            "degenerate_triangles",
            stats.degenerate_triangles,
            "Remove duplicate indices and collapsed or collinear faces.",
        ),
        (
            "open_edges",
            stats.open_edges,
            "Cap boundary loops and weld coincident seam vertices.",
        ),
        (
            "non_manifold_edges",
            stats.non_manifold_edges,
            "Remove duplicate faces and union solids sharing an edge.",
        ),
        (
            "inconsistent_winding_edges",
            stats.inconsistent_winding_edges,
            "Orient adjacent faces to traverse each shared edge in opposite directions.",
        ),
    ] {
        if count > 0 {
            report.fail(check, 0, count, 0, suggestion);
        }
    }
    if stats.components != spec.expected_components {
        report.fail(
            "components",
            spec.expected_components,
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
    // Do not label measurements in raw model units as mm or mm^3.
    if mesh.unit != "millimeter" || stats.nan_vertices > 0 {
        report.stats = Some(stats);
        return report;
    }
    let total: f64 = volumes.iter().sum();
    stats.volume_mm3 = Some(total);
    stats.shell_volumes_mm3 = volumes;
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

    if !mesh.vertices.is_empty() {
        let mut min = mesh.vertices[0];
        let mut max = min;
        for p in &mesh.vertices {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let size = sub(max, min);
        stats.bbox_min_mm = Some(min);
        stats.bbox_max_mm = Some(max);
        stats.bbox_size_mm = Some(size);
        let bbox = &spec.bbox_mm;
        if (0..3).any(|i| !within(size[i], bbox.target[i], bbox.tolerance[i])) {
            report.fail(
                "bbox_mm",
                json!(bbox.target),
                json!(size),
                json!(bbox.tolerance),
                "Adjust the recipe's X, Y and Z spans to match the target dimensions in mm.",
            );
        }
    }
    report.stats = Some(stats);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let report = verify_mesh(project, mesh);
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
        assert_eq!(verify_mesh(&p, &cube()).status, "pass");
        for axis in 0..3 {
            let mut mesh = cube();
            for point in &mut mesh.vertices {
                point[axis] += 2.;
            }
            let report = verify_mesh(&p, &mesh);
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
        p.verify.bbox_mm.target[0] = 5.;
        assert_eq!(failed(&p, &mesh, "components").components, 2);
        p.verify.expected_components = 2;
        assert_eq!(verify_mesh(&p, &mesh).status, "pass");
    }

    #[test]
    fn centroid_weights_shells_by_signed_volume() {
        let mut mesh = cube();
        add_box(&mut mesh, 4., 1., false);
        let stats = verify_mesh(&project(), &mesh).stats.unwrap();
        assert_eq!(stats.total_genus, Some(0));
        assert_eq!(stats.centroid_mm, Some([12.5 / 9., 8.5 / 9., 8.5 / 9.]));

        let mut mesh = cube();
        add_box(&mut mesh, 4., 2., true);
        let stats = verify_mesh(&project(), &mesh).stats.unwrap();
        assert_eq!(stats.centroid_mm, None);
    }

    #[test]
    fn positive_total_cannot_hide_inverted_shell() {
        let mut mesh = cube();
        add_box(&mut mesh, 4., 1., true);
        let mut p = project();
        p.verify.expected_components = 2;
        p.verify.bbox_mm.target[0] = 5.;
        let stats = failed(&p, &mesh, "shell_volumes_mm3");
        assert_eq!(stats.shell_volumes_mm3, [8., -1.]);
        assert_eq!(stats.volume_mm3, Some(7.));
    }

    #[test]
    fn per_axis_tolerance() {
        let mut p = project();
        p.verify.bbox_mm.target = [2.05, 2.15, 2.25];
        let mesh = cube();
        assert_eq!(verify_mesh(&p, &mesh).status, "pass");
        for i in 0..3 {
            let mut bad = project();
            bad.verify.bbox_mm.target[i] += bad.verify.bbox_mm.tolerance[i] + 0.01;
            failed(&bad, &mesh, "bbox_mm");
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
        assert_eq!(verify_mesh(&p, &mesh).status, "pass");
        p.verify.volume_mm3.as_mut().unwrap().target = 10.;
        failed(&p, &mesh, "volume_mm3");
    }
}
