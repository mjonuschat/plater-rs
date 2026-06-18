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

/// Resolved printable bed shape.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum BedShape {
    /// Axis-aligned rectangular bed using `BedSize { x, y }`.
    #[default]
    Rectangle,
    /// Circular bed represented by its diameter in millimeters.
    Circle {
        /// Circle diameter in millimeters.
        diameter: f64,
    },
}

/// Axis-aligned rectangle in printer-bed coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsableRect {
    /// Minimum X coordinate.
    pub left: f64,
    /// Minimum Y coordinate.
    pub bottom: f64,
    /// Maximum X coordinate.
    pub right: f64,
    /// Maximum Y coordinate.
    pub top: f64,
}

impl UsableRect {
    /// Width of this rectangle in millimeters.
    pub fn width(self) -> f64 {
        self.right - self.left
    }

    /// Height of this rectangle in millimeters.
    pub fn height(self) -> f64 {
        self.top - self.bottom
    }

    /// X coordinate of this rectangle's center.
    pub fn center_x(self) -> f64 {
        (self.left + self.right) / 2.0
    }

    /// Y coordinate of this rectangle's center.
    pub fn center_y(self) -> f64 {
        (self.bottom + self.top) / 2.0
    }

    /// Area in square millimeters.
    pub fn area(self) -> f64 {
        self.width() * self.height()
    }
}

/// Printer bed margins in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BedMargins {
    /// Top/back margin.
    pub top: f64,
    /// Right margin.
    pub right: f64,
    /// Bottom/front margin.
    pub bottom: f64,
    /// Left margin.
    pub left: f64,
}

impl Default for BedMargins {
    fn default() -> Self {
        Self {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        }
    }
}

impl BedMargins {
    /// Builds equal margins on all four sides.
    pub fn all(value: f64) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

/// Axis-aligned unavailable bed area in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeepOutZone {
    /// Minimum X coordinate.
    pub left: f64,
    /// Minimum Y coordinate.
    pub bottom: f64,
    /// Maximum X coordinate.
    pub right: f64,
    /// Maximum Y coordinate.
    pub top: f64,
}

impl KeepOutZone {
    /// Width in millimeters.
    pub fn width(self) -> f64 {
        self.right - self.left
    }

    /// Height in millimeters.
    pub fn height(self) -> f64 {
        self.top - self.bottom
    }

    /// Area in square millimeters.
    pub fn area(self) -> f64 {
        self.width() * self.height()
    }
}

/// Resolved physical bed constraints for one printer profile.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BedConstraints {
    /// Margin inset applied before placement.
    pub margins: BedMargins,
    /// Rectangular unavailable areas in full bed coordinates.
    pub keep_out_zones: Vec<KeepOutZone>,
}

/// Named printer profile with its printable bed dimensions and bed constraints.
#[derive(Debug, Clone, PartialEq)]
pub struct PrinterProfile {
    /// User-facing printer profile name.
    pub name: String,
    /// Full printable bed size before applying per-job spacing margins.
    pub bed: BedSize,
    /// Resolved printable bed shape.
    pub bed_shape: BedShape,
    /// Resolved physical bed constraints for this printer.
    pub constraints: BedConstraints,
}

impl PrinterProfile {
    /// Returns the margin-inset usable rectangle for this printer.
    pub fn usable_rect(&self) -> Result<UsableRect, String> {
        if !self.bed.x.is_finite()
            || !self.bed.y.is_finite()
            || self.bed.x <= 0.0
            || self.bed.y <= 0.0
        {
            return Err("bed dimensions must be finite and greater than zero".to_owned());
        }
        let margins = self.constraints.margins;
        for (name, value) in [
            ("top", margins.top),
            ("right", margins.right),
            ("bottom", margins.bottom),
            ("left", margins.left),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!("margin {name} must be finite and non-negative"));
            }
        }
        let rect = UsableRect {
            left: margins.left,
            bottom: margins.bottom,
            right: self.bed.x - margins.right,
            top: self.bed.y - margins.top,
        };
        if !rect.left.is_finite()
            || !rect.bottom.is_finite()
            || !rect.right.is_finite()
            || !rect.top.is_finite()
            || rect.left < 0.0
            || rect.bottom < 0.0
            || rect.width() <= 0.0
            || rect.height() <= 0.0
        {
            return Err("margins leave no usable rectangle".to_owned());
        }
        Ok(rect)
    }

    /// Validates bed dimensions, margins, and keep-out zones.
    pub fn validate_constraints(&self) -> Result<UsableRect, String> {
        let usable = self.usable_rect()?;
        match self.bed_shape {
            BedShape::Rectangle => {}
            BedShape::Circle { diameter } => {
                if !diameter.is_finite() || diameter <= 0.0 {
                    return Err(
                        "circular bed diameter must be finite and greater than zero".to_owned()
                    );
                }
                if (self.bed.x - diameter).abs() > 0.000_001
                    || (self.bed.y - diameter).abs() > 0.000_001
                {
                    return Err("circular bed diameter must match square bed bounds".to_owned());
                }
                let margins = self.constraints.margins;
                if (margins.top - margins.right).abs() > 0.000_001
                    || (margins.top - margins.bottom).abs() > 0.000_001
                    || (margins.top - margins.left).abs() > 0.000_001
                {
                    return Err("circular beds require equal margins".to_owned());
                }
            }
        }
        for zone in &self.constraints.keep_out_zones {
            for (name, value) in [
                ("left", zone.left),
                ("bottom", zone.bottom),
                ("right", zone.right),
                ("top", zone.top),
            ] {
                if !value.is_finite() {
                    return Err(format!("keep-out zone {name} must be finite"));
                }
            }
            if zone.left >= zone.right || zone.bottom >= zone.top {
                return Err("keep-out zone must have left < right and bottom < top".to_owned());
            }
            if zone.left < 0.0
                || zone.bottom < 0.0
                || zone.right > self.bed.x
                || zone.top > self.bed.y
            {
                return Err("keep-out zone is outside the bed".to_owned());
            }
        }

        Ok(usable)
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
