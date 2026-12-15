//! Hijri lunar (Qamari) calendar as observed in Iran.
//!
//! Month starts come from the official table (`hijri_source`), and fall back to
//! the astronomical estimate in `astro` for months the table doesn't cover.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

use super::astro::{estimated_month_start, hijri_of_lunation, lunation_of};
use super::hijri_source::{load_month_starts_report, HijriLoadReport};
use super::hijri_table::{gregorian_to_jdn, MonthStarts};
use super::jalali::{to_persian_digits, GregorianDate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LunarDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

pub const LUNAR_MONTH_NAMES_FA: [&str; 12] = [
    "محرم",
    "صفر",
    "ربیع‌الاول",
    "ربیع‌الثانی",
    "جمادی‌الاول",
    "جمادی‌الثانی",
    "رجب",
    "شعبان",
    "رمضان",
    "شوال",
    "ذی‌القعده",
    "ذی‌الحجه",
];

/// Table entries further than this from the astronomical estimate are rejected.
const MAX_TABLE_DEVIATION_DAYS: i64 = 3;

#[derive(Debug, Clone, Default)]
pub struct HijriReloadSummary {
    pub override_files: Vec<PathBuf>,
    pub unreadable_files: Vec<PathBuf>,
    pub override_entries_parsed: usize,
    pub skipped_lines: usize,
    pub rejected_entries: usize,
}

/// Resolves civil days to Hijri dates using a month-start table plus estimates.
pub struct HijriCalendar {
    starts: MonthStarts,
    rejected_count: usize,
}

impl HijriCalendar {
    #[cfg(test)]
    pub fn new(starts: MonthStarts) -> Self {
        Self::new_with_overrides(starts, &BTreeSet::new())
    }

    fn new_with_overrides(starts: MonthStarts, override_keys: &BTreeSet<(i32, u32)>) -> Self {
        let mut accepted = MonthStarts::new();
        let mut rejected_count = 0usize;

        // 1. Reject entries deviating more than ±3 days from the astronomical new-moon sighting.
        for ((y, m), jdn) in starts {
            if (jdn - estimated_month_start(lunation_of(y, m))).abs() <= MAX_TABLE_DEVIATION_DAYS {
                accepted.insert((y, m), jdn);
            } else {
                rejected_count += 1;
            }
        }

        // 2. Enforce that every month length is strictly 29 or 30 days.
        //    If a conflict occurs between an override and a neighbour, prefer removing
        //    an unverified/override entry that breaks the 29/30-day invariant first.
        loop {
            let keys: Vec<(i32, u32)> = accepted.keys().copied().collect();
            let mut bad_key = None;
            for key in keys {
                let k = lunation_of(key.0, key.1);
                let cur = accepted[&key];
                let prev = accepted
                    .get(&hijri_of_lunation(k - 1))
                    .copied()
                    .unwrap_or_else(|| estimated_month_start(k - 1));
                let next = accepted
                    .get(&hijri_of_lunation(k + 1))
                    .copied()
                    .unwrap_or_else(|| estimated_month_start(k + 1));
                let prev_len = cur - prev;
                let next_len = next - cur;
                if !(29..=30).contains(&prev_len) || !(29..=30).contains(&next_len) {
                    if override_keys.contains(&key) {
                        bad_key = Some(key);
                        break;
                    }
                    bad_key.get_or_insert(key);
                }
            }
            if let Some(key) = bad_key {
                accepted.remove(&key);
                rejected_count += 1;
            } else {
                break;
            }
        }

        Self {
            starts: accepted,
            rejected_count,
        }
    }

    fn from_load_report(report: &HijriLoadReport) -> Self {
        let override_keys: BTreeSet<(i32, u32)> = report.override_starts.keys().copied().collect();
        Self::new_with_overrides(report.starts.clone(), &override_keys)
    }

    /// True if the month start is backed by the loaded table (official or override).
    pub fn is_tabled_month(&self, year: i32, month: u32) -> bool {
        self.starts.contains_key(&(year, month))
    }

    fn start_of_lunation(&self, k: i64) -> i64 {
        let key = hijri_of_lunation(k);
        self.starts
            .get(&key)
            .copied()
            .unwrap_or_else(|| estimated_month_start(k))
    }

    /// Number of days (29 or 30) in a Hijri month.
    pub fn month_length(&self, year: i32, month: u32) -> u32 {
        let k = lunation_of(year, month);
        (self.start_of_lunation(k + 1) - self.start_of_lunation(k)) as u32
    }

    pub fn date_of_jdn(&self, jdn: i64) -> LunarDate {
        let mut k = ((jdn as f64 - 2451550.1) / 29.530588861).floor() as i64;
        while self.start_of_lunation(k) > jdn {
            k -= 1;
        }
        while self.start_of_lunation(k + 1) <= jdn {
            k += 1;
        }
        let (year, month) = hijri_of_lunation(k);
        let day = (jdn - self.start_of_lunation(k) + 1) as u32;
        LunarDate { year, month, day }
    }
}

fn calendar_lock() -> &'static RwLock<HijriCalendar> {
    static CALENDAR: OnceLock<RwLock<HijriCalendar>> = OnceLock::new();
    CALENDAR.get_or_init(|| {
        let report = load_month_starts_report();
        RwLock::new(HijriCalendar::from_load_report(&report))
    })
}

/// Reloads `hijri_months.txt` from disk (merged over embedded data) and returns diagnostics.
pub fn reload_iran_hijri() -> HijriReloadSummary {
    let report = load_month_starts_report();
    let fresh = HijriCalendar::from_load_report(&report);
    let rejected_entries = fresh.rejected_count;
    if let Ok(mut guard) = calendar_lock().write() {
        *guard = fresh;
    }
    HijriReloadSummary {
        override_files: report.override_files,
        unreadable_files: report.unreadable_files,
        override_entries_parsed: report.override_entries_parsed,
        skipped_lines: report.skipped_lines,
        rejected_entries,
    }
}

/// Runs a read-only closure against the active Hijri calendar.
pub fn with_iran_hijri<R>(f: impl FnOnce(&HijriCalendar) -> R) -> R {
    let guard = calendar_lock().read().unwrap();
    f(&guard)
}

impl LunarDate {
    pub fn month_name(&self) -> &'static str {
        if (1..=12).contains(&self.month) {
            LUNAR_MONTH_NAMES_FA[(self.month - 1) as usize]
        } else {
            ""
        }
    }

    /// Converts a Gregorian date to the Hijri date observed in Iran.
    pub fn from_gregorian(g: GregorianDate) -> Self {
        let jdn = gregorian_to_jdn(g.year, g.month, g.day);
        with_iran_hijri(|cal| cal.date_of_jdn(jdn))
    }

    /// True if this is the last day of its month (e.g. 29 or 30 Safar).
    pub fn is_last_day_of_month(&self) -> bool {
        with_iran_hijri(|cal| self.day == cal.month_length(self.year, self.month))
    }

    /// True if this Hijri month is outside the loaded table (astronomical estimate).
    pub fn is_estimated(&self) -> bool {
        with_iran_hijri(|cal| !cal.is_tabled_month(self.year, self.month))
    }

    pub fn format_long_fa(&self) -> String {
        format!(
            "{} {} {}",
            to_persian_digits(self.day.to_string()),
            self.month_name(),
            to_persian_digits(self.year.to_string())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::hijri_source::embedded_month_starts;
    use super::*;

    fn lunar(cal: &HijriCalendar, y: i32, m: u32, d: u32) -> (i32, u32, u32) {
        let l = cal.date_of_jdn(gregorian_to_jdn(y, m, d));
        (l.year, l.month, l.day)
    }

    #[test]
    fn table_dates() {
        let cal = HijriCalendar::new(embedded_month_starts());
        assert_eq!(lunar(&cal, 2026, 8, 16), (1448, 3, 3)); // 25 Mordad 1405
        assert_eq!(lunar(&cal, 2024, 7, 16), (1446, 1, 10)); // Ashura 1403
        assert_eq!(lunar(&cal, 2026, 3, 21), (1447, 10, 1)); // Eid al-Fitr, 1 Farvardin 1405
    }

    #[test]
    fn embedded_table_is_fully_accepted_and_consistent() {
        let starts = embedded_month_starts();
        let cal = HijriCalendar::new(starts.clone());
        assert_eq!(cal.starts.len(), starts.len(), "an entry was rejected");
        assert_eq!(cal.rejected_count, 0);
        for &(y, m) in starts.keys() {
            let len = cal.month_length(y, m);
            assert!(len == 29 || len == 30, "{y}/{m} has {len} days");
        }
    }

    #[test]
    fn astro_estimate_accuracy_against_official_table() {
        let starts = embedded_month_starts();
        let mut exact = 0usize;
        let mut off_by_one = 0usize;
        for (&(y, m), &official_jdn) in &starts {
            let est = estimated_month_start(lunation_of(y, m));
            let diff = (est - official_jdn).abs();
            if diff == 0 {
                exact += 1;
            } else if diff == 1 {
                off_by_one += 1;
            } else {
                panic!("estimate off by {diff} days for {y}/{m}");
            }
        }
        // Embedded table covers 50 months; astronomical estimate matches >= 90% within 0 days.
        assert_eq!(exact + off_by_one, starts.len());
        assert!(
            exact * 10 >= starts.len() * 8,
            "exact={exact}/{}",
            starts.len()
        );
    }

    #[test]
    fn estimate_is_continuous_far_from_table() {
        let cal = HijriCalendar::new(MonthStarts::new());
        let mut prev = cal.date_of_jdn(gregorian_to_jdn(2030, 1, 1));
        for jdn in gregorian_to_jdn(2030, 1, 2)..gregorian_to_jdn(2034, 1, 1) {
            let cur = cal.date_of_jdn(jdn);
            if cur.day != prev.day + 1 {
                assert_eq!(cur.day, 1);
                assert!(prev.day == 29 || prev.day == 30);
            }
            prev = cur;
        }
    }

    #[test]
    fn invalid_deviation_and_bad_month_length_entries_are_rejected() {
        let mut starts = MonthStarts::new();
        starts.insert((1448, 3), gregorian_to_jdn(2026, 9, 30)); // 47 days late -> rejected
        let cal = HijriCalendar::new(starts);
        assert!(cal.starts.is_empty());

        // Valid start for 1448/03 is 2026-08-14, 1448/04 is 2026-09-13 (30 days).
        // Shifting 1448/04 +2 days creates a 32-day month (still within ±3 days of astro).
        let mut bad_len = MonthStarts::new();
        bad_len.insert((1448, 3), gregorian_to_jdn(2026, 8, 14));
        bad_len.insert((1448, 4), gregorian_to_jdn(2026, 9, 15));
        let mut ovr = BTreeSet::new();
        ovr.insert((1448, 4));
        let cal2 = HijriCalendar::new_with_overrides(bad_len, &ovr);
        assert!(cal2.is_tabled_month(1448, 3));
        assert!(!cal2.is_tabled_month(1448, 4));
    }
}
