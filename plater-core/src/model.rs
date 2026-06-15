use camino::Utf8PathBuf;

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

/// Part resolved from CLI configuration and directory discovery.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedPart {
    /// Stable display name used in reports and output metadata.
    pub display_name: String,
    /// Source location that produced this part.
    pub source: PartSource,
    /// Number of requested instances before expansion.
    pub quantity: usize,
}
