use std::collections::{HashMap, HashSet};

use crate::{diagnostics::MeshStats, mesh::Mesh};

type Point = [f64; 3];

pub fn mesh_stats(mesh: &Mesh) -> MeshStats {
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
    let mut extent = 0.;
    // Keep native XYZ bounds (Y-up for GLB).
    if stats.nan_vertices == 0 && !mesh.vertices.is_empty() {
        let mut min = mesh.vertices[0];
        let mut max = min;
        for p in &mesh.vertices {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let size = sub(max, min);
        extent = size.into_iter().fold(0., f64::max);
        if mesh.unit == "meter" {
            stats.bbox_min_m = Some(min);
            stats.bbox_max_m = Some(max);
            stats.bbox_size_m = Some(size);
        } else if mesh.unit == "millimeter" {
            stats.bbox_min_mm = Some(min);
            stats.bbox_max_mm = Some(max);
            stats.bbox_size_mm = Some(size);
        }
    }
    let volumes = topology(mesh, &mut stats, extent);
    if stats.nan_vertices == 0 && mesh.unit == "millimeter" {
        stats.volume_mm3 = Some(volumes.iter().sum());
        stats.shell_volumes_mm3 = volumes;
    }
    stats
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

// GLB attribute seams split positions. Use exact coordinates (including signed
// zero equality) only for connectivity, retaining the original vertex budget.
fn position_ids(vertices: &[Point]) -> Vec<usize> {
    let mut ids = HashMap::new();
    vertices
        .iter()
        .enumerate()
        .map(|(i, point)| {
            if !point.iter().all(|x| x.is_finite()) {
                return i;
            }
            let key = point.map(|x| if x == 0. { 0 } else { x.to_bits() });
            *ids.entry(key).or_insert(i)
        })
        .collect()
}

fn topology(mesh: &Mesh, stats: &mut MeshStats, extent: f64) -> Vec<f64> {
    let ids = mesh.weld_seams.then(|| position_ids(&mesh.vertices));
    let face_ids = |face: [usize; 3]| match &ids {
        Some(ids) => face.map(|i| ids[i]),
        None => face,
    };
    let area_epsilon = 2e-12 * extent.powi(2);
    let volume_epsilon = 1e-12 * extent.powi(3);
    let mut edges = HashMap::new();
    let mut neighbors = vec![Vec::new(); mesh.triangles.len()];
    for (face, &triangle) in mesh.triangles.iter().enumerate() {
        let [a, b, c] = face_ids(triangle);
        let [p, q, r] = [a, b, c].map(|i| mesh.vertices[i]);
        let [x, y, z] = cross(sub(q, p), sub(r, p));
        if a == b || b == c || c == a || x.hypot(y).hypot(z) <= area_epsilon {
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
            let [i, j, k] = face_ids(mesh.triangles[face]);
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
        && total_six_volume.abs() / 6. > volume_epsilon
    {
        let centroid = moment.map(|m| m / total_six_volume);
        stats.centroid_mm = centroid.iter().all(|x| x.is_finite()).then_some(centroid);
    }
    volumes
}
