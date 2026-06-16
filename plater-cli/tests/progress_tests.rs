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
