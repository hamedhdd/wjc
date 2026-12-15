//! Parser for the Hijri month-start table (`hijri_months.txt`).
//!
//! Line format: `<hijri year>/<hijri month>  <jalali yyyy/mm/dd>   # optional comment`
//! Accepts both ASCII and Persian/Arabic digits.

use std::collections::BTreeMap;

pub use super::jalali::gregorian_to_jdn;
use super::jalali::{jalali_to_jdn, to_english_digits, JalaliDate};

/// Day 1 of each listed Hijri month, as a Julian Day Number.
pub type MonthStarts = BTreeMap<(i32, u32), i64>;

#[derive(Debug, Clone, Default)]
pub struct ParseReport {
    pub starts: MonthStarts,
    pub loaded_entries: usize,
    pub skipped_lines: usize,
}

fn parse_pair(s: &str) -> Option<(i32, u32)> {
    let (a, b) = s.split_once('/')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

fn parse_line(line: &str) -> Option<((i32, u32), i64)> {
    let content = line.split('#').next()?.trim();
    if content.is_empty() {
        return None;
    }
    let normalized = to_english_digits(content);
    let mut parts = normalized.split_whitespace();
    let (hy, hm) = parse_pair(parts.next()?)?;
    let mut date = parts.next()?.splitn(3, '/');
    let jy: i32 = date.next()?.parse().ok()?;
    let jm: u32 = date.next()?.parse().ok()?;
    let jd: u32 = date.next()?.parse().ok()?;
    let max_day = JalaliDate::days_in_year_month(jy, jm);
    let valid = (1..=12).contains(&hm) && (1..=12).contains(&jm) && (1..=max_day).contains(&jd);
    valid.then(|| ((hy, hm), jalali_to_jdn(jy, jm as i32, jd as i32)))
}

/// Parses the table and returns both valid entries and diagnostics.
pub fn parse_month_starts_with_report(text: &str) -> ParseReport {
    let mut report = ParseReport::default();
    for raw in text.lines() {
        let stripped = raw.trim_start_matches('\u{feff}');
        let content = stripped.split('#').next().unwrap_or("").trim();
        if content.is_empty() {
            continue;
        }
        if let Some((k, v)) = parse_line(stripped) {
            report.starts.insert(k, v);
            report.loaded_entries += 1;
        } else {
            report.skipped_lines += 1;
        }
    }
    report
}

/// Parses the table. Malformed lines are skipped.
pub fn parse_month_starts(text: &str) -> MonthStarts {
    parse_month_starts_with_report(text).starts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries_persian_digits_and_skips_comments() {
        let t = "# header\n\n1448/03  1405/05/23   # note\n۱۴۴۸/۰۴  ۱۴۰۵/۰۶/۲۲\nbad line\n1448/13 1405/01/01\n";
        let r = parse_month_starts_with_report(t);
        assert_eq!(r.loaded_entries, 2);
        assert_eq!(r.skipped_lines, 2);
        assert_eq!(r.starts[&(1448, 3)], gregorian_to_jdn(2026, 8, 14));
        assert_eq!(r.starts[&(1448, 4)], gregorian_to_jdn(2026, 9, 13));
    }

    #[test]
    fn jdn_known_value() {
        assert_eq!(gregorian_to_jdn(2000, 1, 1), 2451545);
    }
}
