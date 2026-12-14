use super::{Mesh, PrimitiveRange};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::collections::HashMap;

type Point = [f64; 3];

pub fn bounds(vertices: &[Point]) -> Result<(Point, Point)> {
    let mut min = *vertices.first().context("missing vertices")?;
    let mut max = min;
    for p in vertices {
        for i in 0..3 {
            ensure!(p[i].is_finite(), "non-finite coordinate");
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    ensure!(
        sub(max, min).into_iter().all(f64::is_finite),
        "bounds overflow"
    );
    Ok((min, max))
}

#[derive(Default, Serialize, Debug)]
pub struct Stats {
    pub vertices: usize,
    pub triangles: usize,
    pub components: usize,
    pub open_edges: usize,
    pub non_manifold_edges: usize,
    pub inconsistent_winding_edges: usize,
    pub degenerate_triangles: usize,
}

impl Stats {
    pub fn add(&mut self, other: &Self) {
        self.vertices += other.vertices;
        self.triangles += other.triangles;
        self.components += other.components;
        self.open_edges += other.open_edges;
        self.non_manifold_edges += other.non_manifold_edges;
        self.inconsistent_winding_edges += other.inconsistent_winding_edges;
        self.degenerate_triangles += other.degenerate_triangles;
    }
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross([x, y, z]: Point, [a, b, c]: Point) -> Point {
    [y * c - z * b, z * a - x * c, x * b - y * a]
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

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// All connectivity state, including the position map, lives for one primitive.
pub fn primitive(mesh: &Mesh, range: &PrimitiveRange) -> Result<Stats> {
    let vertices = &mesh.vertices[range.vertices.clone()];
    let faces = &mesh.triangles[range.triangles.clone()];
    let (min, max) = bounds(vertices)?;
    let extent = sub(max, min).into_iter().fold(0., f64::max);
    let ids = position_ids(vertices);
    let mut stats = Stats {
        vertices: vertices.len(),
        triangles: faces.len(),
        components: faces.len(),
        ..Stats::default()
    };
    let mut edges = HashMap::new();
    let mut parent: Vec<_> = (0..faces.len()).collect();
    for (face, triangle) in faces.iter().enumerate() {
        let [a, b, c] = triangle.map(|i| ids[i - range.vertices.start]);
        let [p, q, r] = [a, b, c].map(|i| vertices[i]);
        let normalized = |v: Point| sub(v, p).map(|d| d / extent);
        let [x, y, z] = cross(normalized(q), normalized(r));
        if extent == 0. || x.hypot(y).hypot(z) <= 2e-12 {
            stats.degenerate_triangles += 1;
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u == v {
                continue;
            }
            let edge = edges.entry((u.min(v), u.max(v))).or_insert(Edge {
                first_face: face,
                directions: [0, 0],
            });
            edge.directions[usize::from(u > v)] += 1;
            let a = root(&mut parent, face);
            let b = root(&mut parent, edge.first_face);
            if a != b {
                parent[a] = b;
                stats.components -= 1;
            }
        }
    }
    for edge in edges.values() {
        let [forward, reverse] = edge.directions;
        match forward + reverse {
            1 => stats.open_edges += 1,
            2 if forward != reverse => stats.inconsistent_winding_edges += 1,
            2 => (),
            _ => stats.non_manifold_edges += 1,
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_zero_seams_and_repeated_indices() -> Result<()> {
        let mesh = Mesh {
            vertices: vec![
                [0.; 3],
                [1., 0., 0.],
                [0., 1., 0.],
                [-0., 0., 0.],
                [1., 0., 0.],
                [0., -1., 0.],
            ],
            triangles: vec![[0, 1, 2], [4, 3, 5], [0, 0, 1]],
            ..Default::default()
        };
        let mut range = PrimitiveRange {
            mesh_index: 0,
            primitive_index: 0,
            vertices: 0..6,
            triangles: 0..2,
        };
        let s = primitive(&mesh, &range)?;
        assert_eq!(
            (s.components, s.open_edges, s.inconsistent_winding_edges),
            (1, 4, 0)
        );
        range.triangles = 0..3;
        let s = primitive(&mesh, &range)?;
        assert_eq!((s.non_manifold_edges, s.degenerate_triangles), (1, 1));
        Ok(())
    }
}
