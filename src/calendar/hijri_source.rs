//! Loads the Hijri month-start table: embedded copy first, then optional
//! `hijri_months.txt` next to the executable and in `%APPDATA%\WJalaliCalendar\`.

use std::path::PathBuf;

use super::hijri_table::{parse_month_starts, parse_month_starts_with_report, MonthStarts};

const EMBEDDED_TABLE: &str = include_str!("../../data/hijri_months.txt");
pub const OVERRIDE_FILE_NAME: &str = "hijri_months.txt";

#[derive(Debug, Clone, Default)]
pub struct HijriLoadReport {
    pub starts: MonthStarts,
    pub override_starts: MonthStarts,
    pub override_files: Vec<PathBuf>,
    pub override_entries_parsed: usize,
    pub skipped_lines: usize,
}

pub fn candidate_override_paths(file_name: &str) -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(2);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join(file_name));
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let p = PathBuf::from(appdata)
            .join("WJalaliCalendar")
            .join(file_name);
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    paths
}

/// Loads embedded data merged with any user override files (`<exe_dir>` then `%APPDATA%`).
pub fn load_month_starts_report() -> HijriLoadReport {
    let mut report = HijriLoadReport {
        starts: parse_month_starts(EMBEDDED_TABLE),
        ..Default::default()
    };

    for path in candidate_override_paths(OVERRIDE_FILE_NAME) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            let parsed = parse_month_starts_with_report(&text);
            report.override_files.push(path);
            report.override_entries_parsed += parsed.loaded_entries;
            report.skipped_lines += parsed.skipped_lines;
            for (k, v) in parsed.starts {
                report.starts.insert(k, v);
                report.override_starts.insert(k, v);
            }
        }
    }

    report
}

/// The embedded table only (used by tests).
#[cfg(test)]
pub fn embedded_month_starts() -> MonthStarts {
    parse_month_starts(EMBEDDED_TABLE)
}
