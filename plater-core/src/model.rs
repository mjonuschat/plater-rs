use camino::Utf8PathBuf;
use geo::MultiPolygon;

use crate::PackWarning;

/// Two-dimensional printer bed dimensions in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BedSize {
    /// Printable width along the X axis, in millimeters.
    pub x: f64,
    /// Printable depth along the Y axis, in millimeters.
    pub y: f64,
}

/// Named printer profile with its printable bed dimensions.
#[derive(Debug, Clone, PartialEq)]
pub struct PrinterProfile {
    /// User-facing printer profile name.
    pub name: String,
    /// Full printable bed size before applying per-job spacing margins.
    pub bed: BedSize,
}

impl PrinterProfile {
    /// Returns the bed remaining after applying `spacing` as an edge margin on all sides.
    ///
    /// `spacing` is measured in millimeters. Negative or non-finite spacing is rejected.
    pub fn inner_bed(&self, spacing: f64) -> Option<BedSize> {
        if !spacing.is_finite() || spacing < 0.0 {
            return None;
        }

        let x = self.bed.x - spacing * 2.0;
        let y = self.bed.y - spacing * 2.0;
        (x > 0.0 && y > 0.0).then_some(BedSize { x, y })
    }
}

/// Cardinal placement rotation step supported by v0.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementRotationStep {
    /// Try 0, 90, 180, and 270 degree rotations.
    Ninety,
    /// Try 0 and 180 degree rotations.
    OneEighty,
    /// Try only 0 degrees. This corresponds to config value `360`.
    None,
}

impl PlacementRotationStep {
    /// Returns the allowed placement angles in deterministic trial order.
    pub fn angles(self) -> Vec<u16> {
        match self {
            Self::Ninety => vec![0, 90, 180, 270],
            Self::OneEighty => vec![0, 180],
            Self::None => vec![0],
        }
    }
}

impl TryFrom<u16> for PlacementRotationStep {
    type Error = u16;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        match value {
            90 => Ok(Self::Ninety),
            180 => Ok(Self::OneEighty),
            360 => Ok(Self::None),
            other => Err(other),
        }
    }
}

/// Source identity for a discovered part.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PartSource {
    /// Filesystem path discovered from a configured set.
    ///
    /// The CLI normalizes discovery ordering; this path records the discovered UTF-8 path.
    Path(Utf8PathBuf),
}

/// Uniform model preprocessing transform applied before footprint extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelTransform {
    /// Z-axis model rotation in degrees, normalized to `0..=359`.
    pub model_rotation_degrees: u16,
    /// Uniform scale in percent. `100` is identity.
    pub scale_percent: u16,
}

impl Default for ModelTransform {
    fn default() -> Self {
        Self {
            model_rotation_degrees: 0,
            scale_percent: 100,
        }
    }
}

/// Part resolved from CLI configuration and directory discovery.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedPart {
    /// Stable display name used in reports and output metadata.
    pub display_name: String,
    /// Source location that produced this part.
    pub source: PartSource,
    /// Number of requested instances before expansion.
    pub quantity: usize,
    /// Model preprocessing transform resolved from config and filename directives.
    pub transform: ModelTransform,
}

/// Fully resolved packing request for one configured set.
#[derive(Debug, Clone, PartialEq)]
pub struct PackRequest {
    /// User-facing set name.
    pub set_name: String,
    /// Printer profile selected for the set.
    pub printer: PrinterProfile,
    /// Requested item-item and item-bed spacing in millimeters.
    pub spacing: f64,
    /// Cardinal rotation mode selected for placement search.
    pub rotation_step: PlacementRotationStep,
    /// Resolved unique parts before quantity expansion.
    pub parts: Vec<ResolvedPart>,
}

/// Three-dimensional mesh point in STL coordinate units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point3 {
    /// X coordinate.
    pub x: f32,
    /// Y coordinate.
    pub y: f32,
    /// Z coordinate.
    pub z: f32,
}

/// Triangle from an STL mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    /// Triangle vertices in source mesh order.
    pub vertices: [Point3; 3],
}

/// Loaded STL mesh represented as triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// Mesh triangles after STL parsing.
    pub triangles: Vec<Triangle>,
}

/// Topology-preserving XY occupied region for one part.
#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    /// Occupied XY geometry, preserving holes and disconnected islands.
    pub occupied: MultiPolygon<f64>,
    /// Total occupied area in square millimeters.
    pub area: f64,
    /// Number of disconnected occupied islands.
    pub island_count: usize,
    /// Stable normalized geometry fingerprint for deterministic checks.
    pub canonical_fingerprint: String,
    /// Directed simplification error budget in millimeters for clearance inflation.
    pub simplification_tolerance: f64,
}

/// Part with loaded mesh and extracted footprint ready for placement.
#[derive(Debug, Clone, PartialEq)]
pub struct PackablePart {
    /// Stable display name used in reports and output metadata.
    pub display_name: String,
    /// Source location that produced this part.
    pub source: PartSource,
    /// Model preprocessing transform that was baked into `mesh` before footprint extraction.
    pub transform: ModelTransform,
    /// Loaded source mesh.
    pub mesh: Mesh,
    /// Extracted topology-preserving XY footprint.
    pub footprint: Footprint,
}

/// Placement of one part instance on one plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Index into `PackResult::parts`.
    pub part_index: usize,
    /// X coordinate of the transformed footprint bounding-box min corner.
    pub x: f64,
    /// Y coordinate of the transformed footprint bounding-box min corner.
    pub y: f64,
    /// Applied cardinal rotation in degrees.
    pub rotation_degrees: u16,
}

/// One physical print plate.
#[derive(Debug, Clone, PartialEq)]
pub struct Plate {
    /// One-based plate index in output order.
    pub index: usize,
    /// Placements assigned to this plate.
    pub placements: Vec<Placement>,
    /// Occupied area divided by full bed area.
    pub utilization: f64,
}

/// Complete packing result for one request.
#[derive(Debug, Clone, PartialEq)]
pub struct PackResult {
    /// Unique loaded parts referenced by placements.
    pub parts: Vec<PackablePart>,
    /// Physical plates produced by the packer.
    pub plates: Vec<Plate>,
    /// Non-fatal diagnostics produced during packing.
    pub warnings: Vec<PackWarning>,
}
