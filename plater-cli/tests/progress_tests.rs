use chrono::{TimeZone, Utc};
use plater_cli::progress::{CliProgressEvent, format_progress_line};

#[test]
fn progress_line_uses_required_timestamp_format() {
    let timestamp = Utc.with_ymd_and_hms(2026, 6, 15, 14, 3, 12).unwrap();

    let line = format_progress_line(
        timestamp,
        CliProgressEvent::SetStarted {
            set_name: "brackets",
            file_count: 9,
            instance_count: 12,
        },
    );

    assert_eq!(
        line,
        "2026-06-15 14:03:12 Set brackets: 9 files, 12 instances"
    );
}

#[test]
fn completion_line_reports_elapsed_seconds() {
    let timestamp = Utc.with_ymd_and_hms(2026, 6, 15, 14, 4, 12).unwrap();

    let line = format_progress_line(
        timestamp,
        CliProgressEvent::CommandCompleted {
            elapsed_seconds: 58.7,
        },
    );

    assert_eq!(line, "2026-06-15 14:04:12 Completed in 58.7s");
}

#[test]
fn placement_line_reports_current_instance() {
    let timestamp = Utc.with_ymd_and_hms(2026, 6, 15, 14, 5, 12).unwrap();
    let line = format_progress_line(
        timestamp,
        CliProgressEvent::PlacementStarted {
            set_name: "brackets",
            current: 7,
            total: 104,
            display_name: "[a]_front_mount",
        },
    );

    assert_eq!(
        line,
        "2026-06-15 14:05:12 Set brackets: [7/104] Placing [a]_front_mount"
    );
}

#[test]
fn preparation_and_packing_lines_include_set_name() {
    let timestamp = Utc.with_ymd_and_hms(2026, 6, 15, 14, 6, 12).unwrap();

    let prepared = format_progress_line(
        timestamp,
        CliProgressEvent::PartPrepared {
            set_name: "brackets",
            current: 2,
            total: 9,
            display_name: "gear",
        },
    );
    let packing = format_progress_line(
        timestamp,
        CliProgressEvent::PackingStarted {
            set_name: "brackets",
            instance_count: 12,
        },
    );

    assert_eq!(
        prepared,
        "2026-06-15 14:06:12 Set brackets: [2/9] Prepared gear"
    );
    assert_eq!(
        packing,
        "2026-06-15 14:06:12 Set brackets: Packing 12 instances"
    );
}
