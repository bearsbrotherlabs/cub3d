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

#[derive(Serialize)]
pub struct Failure {
    pub check: &'static str,
    expected: Value,
    actual: Value,
    tolerance: Value,
    suggestion: &'static str,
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
            profile: "mesh_basic",
            artifact: project.outputs.mesh.clone(),
            preview: None,
            stats: None,
            failures: Vec::new(),
            scope_note: "mesh_basic checks units, bounding box, edge incidence, closure and winding, shell genus and signed volume, and centroid. It does not perform full self-intersection testing or CAD B-rep verification.",
        }
    }

    pub fn fail(
        &mut self,
        check: &'static str,
        expected: impl Into<Value>,
        actual: impl Into<Value>,
        tolerance: impl Into<Value>,
        suggestion: &'static str,
    ) {
        self.status = "fail";
        self.failures.push(Failure {
            check,
            expected: expected.into(),
            actual: actual.into(),
            tolerance: tolerance.into(),
            suggestion,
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
            writeln!(
                f,
                "{} vertices, {} triangles, {} shells, unit {}",
                s.vertices, s.triangles, s.components, s.unit
            )?;
            if let Some([x, y, z]) = s.bbox_size_mm {
                writeln!(f, "Bounds {x} x {y} x {z} mm")?;
            }
            if let Some(volume) = s.volume_mm3 {
                writeln!(f, "Signed volume {volume} mm^3")?;
            }
            if let Some([x, y, z]) = s.centroid_mm {
                writeln!(f, "Centroid ({x}, {y}, {z}) mm")?;
            }
            if let Some(genus) = s.total_genus {
                writeln!(f, "Total genus {genus}")?;
            }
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
