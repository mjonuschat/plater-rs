use plater_core::ResolvedPart;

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
