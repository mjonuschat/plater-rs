use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, anyhow, bail};
use camino::Utf8PathBuf;
use clap::ValueEnum;
use plater_core::{
    BedConstraints, BedMargins, BedShape, BedSize, KeepOutZone, ModelTransform, PrinterProfile,
};
use serde::Deserialize;

/// Slicer compatibility target selected for output generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ValueEnum)]
pub enum Slicer {
    /// Generate output targeting PrusaSlicer.
    #[serde(rename = "prusaslicer")]
    #[value(name = "prusaslicer")]
    PrusaSlicer,
    /// Generate output targeting OrcaSlicer.
    #[serde(rename = "orcaslicer")]
    #[value(name = "orcaslicer")]
    OrcaSlicer,
}

/// Output packaging layout selected for generated 3MF files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ValueEnum)]
pub enum Layout {
    /// Write one compatibility 3MF file per physical plate.
    #[serde(rename = "per-plate")]
    #[value(name = "per-plate")]
    PerPlate,
    /// Write all plates for a set into one slicer-specific project file.
    #[serde(rename = "multi")]
    #[value(name = "multi")]
    Multi,
}

/// Placement rotation step accepted from TOML config.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlacementRotationStepConfig {
    /// Try 0, 90, 180, and 270 degree rotations.
    #[default]
    Ninety,
    /// Try 0 and 180 degree rotations.
    OneEighty,
    /// Try only 0 degrees. This corresponds to TOML value `360`.
    None,
}

impl<'de> Deserialize<'de> for PlacementRotationStepConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = u16::deserialize(deserializer)?;
        match value {
            90 => Ok(Self::Ninety),
            180 => Ok(Self::OneEighty),
            360 => Ok(Self::None),
            other => Err(serde::de::Error::custom(format!(
                "unsupported placement_rotation_step_degrees value: {other}"
            ))),
        }
    }
}

impl From<PlacementRotationStepConfig> for plater_core::PlacementRotationStep {
    fn from(value: PlacementRotationStepConfig) -> Self {
        match value {
            PlacementRotationStepConfig::Ninety => Self::Ninety,
            PlacementRotationStepConfig::OneEighty => Self::OneEighty,
            PlacementRotationStepConfig::None => Self::None,
        }
    }
}

/// Maximum uniform model scale accepted from config or filename directives.
pub const MAX_SCALE_PERCENT: u64 = 10_000;

/// Built-in printer used when a set omits `printer`.
pub const DEFAULT_PRINTER_NAME: &str = "default";

/// Fully resolved default settings after applying built-in, global, project, and CLI values.
#[derive(Debug, Clone, PartialEq)]
pub struct DefaultsConfig {
    /// Directory where generated outputs should be written.
    pub output_dir: Utf8PathBuf,
    /// Slicer compatibility target for generated output.
    pub slicer: Slicer,
    /// Output packaging layout.
    pub layout: Layout,
    /// Requested spacing in millimeters.
    pub spacing: f64,
    /// Cardinal placement rotation step.
    pub placement_rotation_step_degrees: PlacementRotationStepConfig,
    /// Z-axis model rotation applied before footprint extraction.
    pub model_rotation_degrees: u16,
    /// Uniform model scale in percent applied before footprint extraction.
    pub scale_percent: u16,
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            output_dir: "output".into(),
            slicer: Slicer::PrusaSlicer,
            layout: Layout::Multi,
            spacing: 2.0,
            placement_rotation_step_degrees: PlacementRotationStepConfig::Ninety,
            model_rotation_degrees: 0,
            scale_percent: 100,
        }
    }
}

/// Optional defaults as they appear in one TOML config file.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct PartialDefaultsConfig {
    /// Optional output directory override.
    pub output_dir: Option<Utf8PathBuf>,
    /// Optional slicer compatibility target override.
    pub slicer: Option<Slicer>,
    /// Optional output packaging layout override.
    pub layout: Option<Layout>,
    /// Optional spacing override in millimeters.
    pub spacing: Option<f64>,
    /// Optional placement rotation step override.
    pub placement_rotation_step_degrees: Option<PlacementRotationStepConfig>,
    /// Optional model Z rotation override in degrees.
    pub model_rotation_degrees: Option<u64>,
    /// Optional uniform model scale override in percent.
    pub scale_percent: Option<u64>,
}

/// Two-dimensional printer bed definition from config.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum BedConfig {
    /// Current shorthand rectangle config: `{ x = ..., y = ... }`.
    Rectangle(RectangleBedConfig),
    /// Explicit shape-tagged config.
    Shaped(ShapedBedConfig),
}

/// Rectangle bed dimensions from config.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RectangleBedConfig {
    /// Printable width along the X axis, in millimeters.
    pub x: f64,
    /// Printable depth along the Y axis, in millimeters.
    pub y: f64,
}

/// Shape-tagged bed config.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "shape", deny_unknown_fields)]
pub enum ShapedBedConfig {
    /// Explicit rectangle bed.
    #[serde(rename = "rectangle")]
    Rectangle {
        /// Printable width along the X axis, in millimeters.
        x: f64,
        /// Printable depth along the Y axis, in millimeters.
        y: f64,
    },
    /// Circular bed described by diameter.
    #[serde(rename = "circle")]
    Circle {
        /// Circular bed diameter in millimeters.
        diameter: f64,
    },
}

impl BedConfig {
    fn resolve(self) -> (BedSize, BedShape) {
        match self {
            Self::Rectangle(rectangle) => (
                BedSize {
                    x: rectangle.x,
                    y: rectangle.y,
                },
                BedShape::Rectangle,
            ),
            Self::Shaped(ShapedBedConfig::Rectangle { x, y }) => {
                (BedSize { x, y }, BedShape::Rectangle)
            }
            Self::Shaped(ShapedBedConfig::Circle { diameter }) => (
                BedSize {
                    x: diameter,
                    y: diameter,
                },
                BedShape::Circle { diameter },
            ),
        }
    }

    fn is_circle(self) -> bool {
        matches!(self, Self::Shaped(ShapedBedConfig::Circle { .. }))
    }
}

/// Printer bed margin config, either one value for every side or four sides.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum MarginConfig {
    /// Apply one margin to all four bed sides.
    All(f64),
    /// Apply margins as `[top, right, bottom, left]`.
    Sides(Vec<f64>),
}

/// Axis-aligned unavailable bed area parsed from config.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeepOutZoneConfig {
    /// Minimum X coordinate.
    pub left: f64,
    /// Minimum Y coordinate.
    pub bottom: f64,
    /// Maximum X coordinate.
    pub right: f64,
    /// Maximum Y coordinate.
    pub top: f64,
}

/// Printer profile parsed from config.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrinterConfig {
    /// Printable bed dimensions.
    pub bed: BedConfig,
    /// Optional bed margin, either scalar or `[top, right, bottom, left]`.
    pub margin: Option<MarginConfig>,
    /// Rectangular unavailable bed areas in full bed coordinates.
    #[serde(default)]
    pub keep_out_zones: Vec<KeepOutZoneConfig>,
}

impl PrinterConfig {
    /// Resolves parsed bed constraints into core model types.
    pub fn constraints(&self) -> Result<BedConstraints> {
        let margins = match &self.margin {
            None => BedMargins::default(),
            Some(MarginConfig::All(value)) => BedMargins::all(*value),
            Some(MarginConfig::Sides(values)) => {
                if values.len() != 4 {
                    bail!("margin must be a number or [top, right, bottom, left]");
                }
                BedMargins {
                    top: values[0],
                    right: values[1],
                    bottom: values[2],
                    left: values[3],
                }
            }
        };

        Ok(BedConstraints {
            margins,
            keep_out_zones: self
                .keep_out_zones
                .iter()
                .map(|zone| KeepOutZone {
                    left: zone.left,
                    bottom: zone.bottom,
                    right: zone.right,
                    top: zone.top,
                })
                .collect(),
        })
    }

    /// Converts this config printer into a validated core printer profile.
    pub fn to_profile(&self, name: &str) -> Result<PrinterProfile> {
        if self.bed.is_circle() && matches!(self.margin, Some(MarginConfig::Sides(_))) {
            bail!("circular beds support only scalar margin");
        }
        let (bed, bed_shape) = self.bed.resolve();
        let profile = PrinterProfile {
            name: name.to_owned(),
            bed,
            bed_shape,
            constraints: self.constraints()?,
        };
        profile
            .validate_constraints()
            .map_err(|message| anyhow!(message))?;
        Ok(profile)
    }
}

/// Source definition for one configured set.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum SourceConfig {
    /// Recursively discover STL files under the listed directories.
    #[serde(rename = "directories")]
    Directories {
        /// Source directories to scan.
        directories: Vec<Utf8PathBuf>,
    },
    /// Read an explicit ordered line-based manifest of STL files.
    #[serde(rename = "manifest")]
    Manifest {
        /// Manifest path, resolved relative to the project config directory.
        #[serde(default)]
        path: Option<Utf8PathBuf>,
        /// Inline manifest lines parsed with the same grammar as an external manifest file.
        #[serde(default)]
        files: Option<Vec<String>>,
    },
}

/// One named batch of parts to discover and pack.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetConfig {
    /// User-facing set name.
    pub name: String,
    /// Optional printer profile name used by this set.
    pub printer: Option<String>,
    /// Filesystem source for this set.
    pub source: SourceConfig,
    /// Substrings that must appear in filenames when non-empty.
    #[serde(default)]
    pub include: Vec<String>,
    /// Substrings that exclude matching filenames.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Optional set-level model Z rotation override in degrees.
    pub model_rotation_degrees: Option<u64>,
    /// Optional set-level uniform model scale override in percent.
    pub scale_percent: Option<u64>,
}

/// Set config after default printer resolution and validation.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSetConfig {
    /// User-facing set name.
    pub name: String,
    /// Resolved printer profile name used by this set.
    pub printer: String,
    /// Filesystem source for this set.
    pub source: SourceConfig,
    /// Substrings that must appear in filenames when non-empty.
    pub include: Vec<String>,
    /// Substrings that exclude matching filenames.
    pub exclude: Vec<String>,
    /// Optional set-level model Z rotation override in degrees.
    pub model_rotation_degrees: Option<u64>,
    /// Optional set-level uniform model scale override in percent.
    pub scale_percent: Option<u64>,
}

/// Config loaded from a TOML file before merge and validation.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    /// Optional default overrides.
    #[serde(default)]
    pub defaults: PartialDefaultsConfig,
    /// Named printer profiles.
    #[serde(default)]
    pub printers: BTreeMap<String, PrinterConfig>,
    /// Project-local sets. Global config files must not define sets.
    #[serde(default)]
    pub sets: Vec<SetConfig>,
}

/// Values supplied by command-line flags that override TOML config.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CliOverrides {
    /// Optional output directory override.
    pub output_dir: Option<Utf8PathBuf>,
    /// Optional slicer compatibility target override.
    pub slicer: Option<Slicer>,
    /// Optional output packaging layout override.
    pub layout: Option<Layout>,
}

/// Config after applying merge order and validation.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedConfig {
    /// Resolved default settings.
    pub defaults: DefaultsConfig,
    /// Resolved printer profiles by name.
    pub printers: BTreeMap<String, PrinterConfig>,
    /// Project-local sets to process.
    pub sets: Vec<ResolvedSetConfig>,
    /// Human-readable config warnings emitted by CLI resolution.
    pub warnings: Vec<String>,
}

/// Parses a TOML config file into an unmerged config structure.
pub fn load_project_config(input: &str) -> Result<ProjectConfig> {
    toml::from_str(input).context("config TOML could not be parsed")
}

/// Merges optional global config, project config, and CLI overrides into a resolved config.
pub fn merge_configs(
    global: Option<ProjectConfig>,
    project: ProjectConfig,
    cli: CliOverrides,
) -> Result<ResolvedConfig> {
    let mut defaults = DefaultsConfig::default();
    let mut printers =
        BTreeMap::from([(DEFAULT_PRINTER_NAME.to_owned(), built_in_default_printer())]);
    let mut warnings = Vec::new();
    let mut global_user_printer_names = BTreeSet::new();
    let mut user_defined_default_printer = false;

    if let Some(global_config) = global {
        if !global_config.sets.is_empty() {
            bail!("global config must not define sets");
        }
        apply_defaults(&mut defaults, global_config.defaults)?;
        user_defined_default_printer |= global_config.printers.contains_key(DEFAULT_PRINTER_NAME);
        global_user_printer_names = global_config.printers.keys().cloned().collect();
        printers.extend(global_config.printers);
    }

    for name in project.printers.keys() {
        if global_user_printer_names.contains(name) {
            warnings.push(format!("local printer overrides global profile: {name}"));
        }
    }

    apply_defaults(&mut defaults, project.defaults)?;
    user_defined_default_printer |= project.printers.contains_key(DEFAULT_PRINTER_NAME);
    printers.extend(project.printers);

    if let Some(output_dir) = cli.output_dir {
        defaults.output_dir = output_dir;
    }
    if let Some(slicer) = cli.slicer {
        defaults.slicer = slicer;
    }
    if let Some(layout) = cli.layout {
        defaults.layout = layout;
    }

    validate_defaults(&defaults)?;
    validate_printers(&printers)?;

    let mut resolved_sets = Vec::new();
    for set in project.sets {
        resolved_sets.push(resolve_set_config(
            &defaults,
            set,
            &printers,
            user_defined_default_printer,
            &mut warnings,
        )?);
    }

    Ok(ResolvedConfig {
        defaults,
        printers,
        sets: resolved_sets,
        warnings,
    })
}

fn built_in_default_printer() -> PrinterConfig {
    PrinterConfig {
        bed: BedConfig::Rectangle(RectangleBedConfig { x: 300.0, y: 300.0 }),
        margin: None,
        keep_out_zones: vec![],
    }
}

fn resolve_set_config(
    defaults: &DefaultsConfig,
    set: SetConfig,
    printers: &BTreeMap<String, PrinterConfig>,
    user_defined_default_printer: bool,
    warnings: &mut Vec<String>,
) -> Result<ResolvedSetConfig> {
    let used_built_in_default = set.printer.is_none() && !user_defined_default_printer;
    let printer = set
        .printer
        .clone()
        .unwrap_or_else(|| DEFAULT_PRINTER_NAME.to_owned());

    validate_output_component_name("set", &set.name)?;
    validate_output_component_name("printer", &printer)?;

    if !printers.contains_key(&printer) {
        bail!(
            "set references missing printer profile: {} -> {}",
            set.name,
            printer
        );
    }

    validate_source_config(&set.name, &set.source)?;

    let resolved = ResolvedSetConfig {
        name: set.name,
        printer,
        source: set.source,
        include: set.include,
        exclude: set.exclude,
        model_rotation_degrees: set.model_rotation_degrees,
        scale_percent: set.scale_percent,
    };

    if used_built_in_default {
        warnings.push(format!(
            "set {} uses built-in default printer default (300 x 300 mm)",
            resolved.name
        ));
    }

    if matches!(resolved.source, SourceConfig::Manifest { .. })
        && (!resolved.include.is_empty() || !resolved.exclude.is_empty())
    {
        warnings.push(format!(
            "set {} uses manifest source; include/exclude filters are ignored",
            resolved.name
        ));
    }

    set_model_transform(defaults, &resolved)
        .with_context(|| format!("invalid model transform for set {}", resolved.name))?;

    Ok(resolved)
}

fn validate_source_config(set_name: &str, source: &SourceConfig) -> Result<()> {
    if let SourceConfig::Manifest { path, files } = source {
        match (path.is_some(), files.is_some()) {
            (true, false) | (false, true) => {}
            _ => bail!("set {set_name} manifest source requires exactly one of path or files"),
        }
    }

    Ok(())
}

fn apply_defaults(defaults: &mut DefaultsConfig, partial: PartialDefaultsConfig) -> Result<()> {
    if let Some(output_dir) = partial.output_dir {
        defaults.output_dir = output_dir;
    }
    if let Some(slicer) = partial.slicer {
        defaults.slicer = slicer;
    }
    if let Some(layout) = partial.layout {
        defaults.layout = layout;
    }
    if let Some(spacing) = partial.spacing {
        defaults.spacing = spacing;
    }
    if let Some(step) = partial.placement_rotation_step_degrees {
        defaults.placement_rotation_step_degrees = step;
    }
    if let Some(rotation) = partial.model_rotation_degrees {
        defaults.model_rotation_degrees = normalize_model_rotation_degrees(rotation)?;
    }
    if let Some(scale) = partial.scale_percent {
        defaults.scale_percent = validate_scale_percent(scale)?;
    }
    Ok(())
}

/// Normalizes a non-negative model rotation degree value into `0..=359`.
pub fn normalize_model_rotation_degrees(value: u64) -> Result<u16> {
    Ok((value % 360) as u16)
}

/// Validates uniform model scale percent and converts it to the core type.
pub fn validate_scale_percent(value: u64) -> Result<u16> {
    if !(1..=MAX_SCALE_PERCENT).contains(&value) {
        bail!("scale_percent must be in 1..={MAX_SCALE_PERCENT}");
    }
    Ok(value as u16)
}

/// Resolves the effective transform for a set before filename overrides.
pub fn set_model_transform(
    defaults: &DefaultsConfig,
    set: &ResolvedSetConfig,
) -> Result<ModelTransform> {
    let model_rotation_degrees = match set.model_rotation_degrees {
        Some(value) => normalize_model_rotation_degrees(value)?,
        None => defaults.model_rotation_degrees,
    };
    let scale_percent = match set.scale_percent {
        Some(value) => validate_scale_percent(value)?,
        None => defaults.scale_percent,
    };

    Ok(ModelTransform {
        model_rotation_degrees,
        scale_percent,
    })
}

fn validate_defaults(defaults: &DefaultsConfig) -> Result<()> {
    if !defaults.spacing.is_finite() || defaults.spacing < 0.0 {
        return Err(anyhow!("spacing must be finite and non-negative"));
    }

    Ok(())
}

fn validate_printers(printers: &BTreeMap<String, PrinterConfig>) -> Result<()> {
    for (name, printer) in printers {
        validate_output_component_name("printer", name)?;
        printer
            .to_profile(name)
            .with_context(|| format!("invalid printer profile {name}"))?;
    }

    Ok(())
}

fn validate_output_component_name(kind: &str, name: &str) -> Result<()> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        bail!("{kind} name is not safe for output paths: {name}");
    }

    Ok(())
}
