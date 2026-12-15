//! Loads the Hijri month-start table: embedded copy first, then optional
//! `hijri_months.txt` next to the executable and in `%APPDATA%\WJalaliCalendar\`.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::hijri_table::{parse_month_starts, parse_month_starts_with_report, MonthStarts};

const EMBEDDED_TABLE: &str = include_str!("../../data/hijri_months.txt");
pub const OVERRIDE_FILE_NAME: &str = "hijri_months.txt";

#[derive(Debug, Clone, Default)]
pub struct HijriLoadReport {
    pub starts: MonthStarts,
    pub override_starts: MonthStarts,
    pub override_files: Vec<PathBuf>,
    pub unreadable_files: Vec<PathBuf>,
    pub override_entries_parsed: usize,
    pub skipped_lines: usize,
}

pub enum Utf8FileRead {
    Missing,
    Ok(String),
    Unreadable,
}

pub fn read_utf8_if_present(path: &Path) -> Utf8FileRead {
    match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Utf8FileRead::Ok(text),
            Err(_) => Utf8FileRead::Unreadable,
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Utf8FileRead::Missing,
        Err(_) => Utf8FileRead::Unreadable,
    }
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
        match read_utf8_if_present(&path) {
            Utf8FileRead::Missing => {}
            Utf8FileRead::Unreadable => report.unreadable_files.push(path),
            Utf8FileRead::Ok(text) => {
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
    }

    report
}

/// The embedded table only (used by tests).
#[cfg(test)]
pub fn embedded_month_starts() -> MonthStarts {
    parse_month_starts(EMBEDDED_TABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_utf8_file_is_reported_unreadable() {
        let mut path = std::env::temp_dir();
        path.push("wjc_test_utf16_check.txt");
        // Write UTF-16 LE BOM + content (typical Notepad "Unicode" encoding)
        let _ = std::fs::write(&path, [0xFF, 0xFE, b'1', 0x00, b'4', 0x00]);
        assert!(matches!(
            read_utf8_if_present(&path),
            Utf8FileRead::Unreadable
        ));
        let _ = std::fs::remove_file(&path);
    }
}
