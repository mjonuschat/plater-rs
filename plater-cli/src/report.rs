use plater_core::{PackWarning, ResolvedPart};

use crate::config::{ResolvedConfig, SetConfig};

/// Builds the human-readable dry-run report from resolved config and discovered parts.
pub fn dry_run_report(config: &ResolvedConfig, rows: &[(SetConfig, Vec<ResolvedPart>)]) -> String {
    let mut output = String::new();

    output.push_str("plater-rs dry run\n");
    output.push_str(&format!(
        "Output directory: {}\n",
        config.defaults.output_dir
    ));
    output.push_str(&format!("Spacing: {:.3} mm\n", config.defaults.spacing));

    for warning in &config.warnings {
        output.push_str(&format!("Warning: {warning}\n"));
    }

    for (set, parts) in rows {
        output.push_str(&format!("Set: {}\n", set.name));
        output.push_str(&format!("Printer: {}\n", set.printer));
        for part in parts {
            output.push_str(&format!("  {} x{}\n", part.display_name, part.quantity));
        }
    }

    output.push_str(
        "Dry-run limit: mesh loading was not validated; footprint extraction was not validated; \
         per-part bed-fit checks were not validated; part-fit checks were not validated; output \
         writing was not validated.\n",
    );

    output
}

pub fn pack_report(set_name: &str, plate_count: usize, warnings: &[PackWarning]) -> String {
    let noun = if plate_count == 1 { "plate" } else { "plates" };
    let mut output = format!("Set: {set_name}\nWrote {plate_count} {noun}\n");

    for warning in warnings {
        output.push_str(&format!("Warning: {}\n", pack_warning_text(warning)));
    }

    output
}

fn pack_warning_text(warning: &PackWarning) -> String {
    match warning {
        PackWarning::MultiIslandFootprint { part } => {
            format!("{part} has a disconnected multi-island footprint")
        }
        PackWarning::HighPlateCount { plates } => {
            format!("packing produced a high plate count: {plates} plates")
        }
        PackWarning::PoorUtilization { plate, utilization } => {
            format!(
                "plate {plate} has poor utilization: {:.1}% occupied",
                utilization * 100.0
            )
        }
        PackWarning::OutputMetadataFallback { detail } => {
            format!("output metadata fallback was used: {detail}")
        }
    }
}
