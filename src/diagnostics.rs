use std::{fmt, path::PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::manifest::ProjectManifest;

#[derive(Default, Serialize)]
pub struct MeshStats {
    pub unit: String,
    pub vertices: usize,
    pub triangles: usize,
    pub bbox_min_mm: Option<[f64; 3]>,
    pub bbox_max_mm: Option<[f64; 3]>,
    pub bbox_size_mm: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bbox_min_m: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bbox_max_m: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bbox_size_m: Option<[f64; 3]>,
    pub volume_mm3: Option<f64>,
    pub centroid_mm: Option<[f64; 3]>,
    pub shell_genera: Vec<Option<i64>>,
    pub total_genus: Option<i64>,
    pub shell_volumes_mm3: Vec<f64>,
    pub components: usize,
    pub open_edges: usize,
    pub non_manifold_edges: usize,
    pub inconsistent_winding_edges: usize,
    pub degenerate_triangles: usize,
    pub nan_vertices: usize,
}

pub fn meter_bounds(dims: [f64; 3]) -> String {
    let [x, y, z] = dims.map(|v| {
        if v != 0. && !(1e-5..1e6).contains(&v) {
            return format!("{v:.5e}");
        }
        format!("{:.6}", v)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    });
    format!("{x} x {y} x {z} m")
}

impl fmt::Display for MeshStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} vertices, {} triangles, {} shell{}, unit {}",
            self.vertices,
            self.triangles,
            self.components,
            if self.components == 1 { "" } else { "s" },
            self.unit
        )?;
        if let Some([x, y, z]) = self.bbox_size_mm {
            writeln!(f, "Bounds {x} x {y} x {z} mm")?;
        }
        if let Some(size) = self.bbox_size_m {
            writeln!(f, "Bounds {}", meter_bounds(size))?;
        }
        if let Some(volume) = self.volume_mm3 {
            writeln!(f, "Signed volume {volume} mm^3")?;
        }
        if let Some([x, y, z]) = self.centroid_mm {
            writeln!(f, "Centroid ({x}, {y}, {z}) mm")?;
        }
        if let Some(genus) = self.total_genus {
            writeln!(f, "Total genus {genus}")?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Failure {
    pub check: &'static str,
    expected: Value,
    actual: Value,
    tolerance: Value,
    suggestion: String,
}

#[derive(Serialize)]
pub struct VerificationReport {
    pub status: &'static str,
    profile: &'static str,
    artifact: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<PathBuf>,
    pub stats: Option<MeshStats>,
    pub failures: Vec<Failure>,
    scope_note: &'static str,
}

impl VerificationReport {
    pub fn new(project: &ProjectManifest) -> Self {
        Self {
            status: "pass",
            profile: if project.is_game() {
                "game"
            } else {
                "mesh_basic"
            },
            artifact: project.outputs.mesh.clone(),
            preview: None,
            stats: None,
            failures: Vec::new(),
            scope_note: if project.is_game() {
                "game checks static triangles, finite positions, configured budgets, bounds, edge rules and requested vertex attributes. Materials, skinning and animation are not evaluated."
            } else {
                "mesh_basic checks units, bounding box, edge incidence, closure and winding, shell genus and signed volume, and centroid. It does not perform full self-intersection testing or CAD B-rep verification."
            },
        }
    }

    pub fn fail(
        &mut self,
        check: &'static str,
        expected: impl Into<Value>,
        actual: impl Into<Value>,
        tolerance: impl Into<Value>,
        suggestion: impl Into<String>,
    ) {
        self.status = "fail";
        self.failures.push(Failure {
            check,
            expected: expected.into(),
            actual: actual.into(),
            tolerance: tolerance.into(),
            suggestion: suggestion.into(),
        });
    }
}

impl fmt::Display for VerificationReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} {}  {}",
            self.profile,
            self.status,
            self.artifact.display()
        )?;
        if let Some(s) = &self.stats {
            write!(f, "{s}")?;
        }
        for failure in &self.failures {
            write!(
                f,
                "- {} expected {}, got {}",
                failure.check, failure.expected, failure.actual
            )?;
            if !failure.tolerance.is_null() {
                write!(f, " (tolerance {})", failure.tolerance)?;
            }
            writeln!(f, ". {}", failure.suggestion)?;
        }
        write!(f, "{}", self.scope_note)
    }
}
