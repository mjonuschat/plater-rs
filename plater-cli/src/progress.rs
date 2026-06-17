use std::io::{self, Write as _};

use camino::Utf8Path;
use chrono::{DateTime, Local};

/// CLI-owned progress events rendered as plain stderr lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CliProgressEvent<'a> {
    /// A set is about to run.
    SetStarted {
        set_name: &'a str,
        file_count: usize,
        instance_count: usize,
    },
    /// One unique STL has been loaded and its footprint extracted.
    PartPrepared {
        set_name: &'a str,
        current: usize,
        total: usize,
        display_name: &'a str,
    },
    /// Instance packing is about to start for one set.
    PackingStarted {
        set_name: &'a str,
        instance_count: usize,
    },
    /// One expanded part instance is about to be placed.
    PlacementStarted {
        set_name: &'a str,
        current: usize,
        total: usize,
        display_name: &'a str,
    },
    /// A 3MF file is about to be written.
    OutputWriteStarted { path: &'a Utf8Path },
    /// One set completed successfully.
    SetCompleted {
        set_name: &'a str,
        plate_count: usize,
        elapsed_seconds: f64,
    },
    /// The full command completed successfully.
    CommandCompleted { elapsed_seconds: f64 },
}

/// Formats one timestamped progress line.
pub fn format_progress_line<Tz: chrono::TimeZone>(
    timestamp: DateTime<Tz>,
    event: CliProgressEvent<'_>,
) -> String {
    let prefix = timestamp.naive_local().format("%Y-%m-%d %H:%M:%S");
    match event {
        CliProgressEvent::SetStarted {
            set_name,
            file_count,
            instance_count,
        } => format!("{prefix} Set {set_name}: {file_count} files, {instance_count} instances"),
        CliProgressEvent::PartPrepared {
            set_name,
            current,
            total,
            display_name,
        } => format!("{prefix} Set {set_name}: [{current}/{total}] Prepared {display_name}"),
        CliProgressEvent::PackingStarted {
            set_name,
            instance_count,
        } => format!("{prefix} Set {set_name}: Packing {instance_count} instances"),
        CliProgressEvent::PlacementStarted {
            set_name,
            current,
            total,
            display_name,
        } => format!("{prefix} Set {set_name}: [{current}/{total}] Placing {display_name}"),
        CliProgressEvent::OutputWriteStarted { path } => format!("{prefix} Writing {path}"),
        CliProgressEvent::SetCompleted {
            set_name,
            plate_count,
            elapsed_seconds,
        } => format!(
            "{prefix} Set {set_name} completed: {plate_count} plates in {elapsed_seconds:.1}s"
        ),
        CliProgressEvent::CommandCompleted { elapsed_seconds } => {
            format!("{prefix} Completed in {elapsed_seconds:.1}s")
        }
    }
}

/// Writes one progress line to stderr using local wall-clock time.
pub fn render_progress(event: CliProgressEvent<'_>) -> io::Result<()> {
    let line = format_progress_line(Local::now(), event);
    let mut stderr = io::stderr().lock();
    writeln!(stderr, "{line}")
}
