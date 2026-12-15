//! Optional user-defined personal events (`events.txt`) for birthdays & reminders.
//!
//! Locations checked: `<exe_dir>\events.txt` and `%APPDATA%\WJalaliCalendar\events.txt`.
//! Line formats (supports Persian and English digits):
//! - `MM/DD  Title`        (annual recurring event)
//! - `YYYY/MM/DD  Title`   (one-time event for a specific Jalali year)

use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

use super::hijri_source::{candidate_override_paths, read_utf8_if_present, Utf8FileRead};
use super::jalali::{to_english_digits, JalaliDate};

pub const USER_EVENTS_FILE_NAME: &str = "events.txt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEvent {
    pub year: Option<i32>,
    pub month: u32,
    pub day: u32,
    pub title: String,
}

#[derive(Debug, Clone, Default)]
pub struct UserEventsLoadReport {
    pub files: Vec<PathBuf>,
    pub unreadable_files: Vec<PathBuf>,
    pub loaded: usize,
    pub skipped: usize,
}

fn parse_event_line(line: &str) -> Option<UserEvent> {
    let content = line.split('#').next()?.trim();
    if content.is_empty() {
        return None;
    }
    let mut split = content.splitn(2, char::is_whitespace);
    let date_token = to_english_digits(split.next()?);
    let title = split.next()?.trim();
    if title.is_empty() {
        return None;
    }

    let parts: Vec<&str> = date_token.split('/').collect();
    let (year, month, day) = match parts.as_slice() {
        [mm, dd] => (None, mm.parse::<u32>().ok()?, dd.parse::<u32>().ok()?),
        [yyyy, mm, dd] => (
            Some(yyyy.parse::<i32>().ok()?),
            mm.parse::<u32>().ok()?,
            dd.parse::<u32>().ok()?,
        ),
        _ => return None,
    };

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if let Some(y) = year {
        if day > JalaliDate::days_in_year_month(y, month) {
            return None;
        }
    }

    Some(UserEvent {
        year,
        month,
        day,
        title: title.to_string(),
    })
}

pub fn parse_user_events(text: &str) -> (Vec<UserEvent>, usize) {
    let mut events = Vec::new();
    let mut skipped = 0usize;
    for raw in text.lines() {
        let line = raw.trim_start_matches('\u{feff}');
        let content = line.split('#').next().unwrap_or("").trim();
        if content.is_empty() {
            continue;
        }
        if let Some(ev) = parse_event_line(line) {
            events.push(ev);
        } else {
            skipped += 1;
        }
    }
    (events, skipped)
}

fn load_from_disk() -> (Vec<UserEvent>, UserEventsLoadReport) {
    let mut all = Vec::new();
    let mut report = UserEventsLoadReport::default();
    for path in candidate_override_paths(USER_EVENTS_FILE_NAME) {
        match read_utf8_if_present(&path) {
            Utf8FileRead::Missing => {}
            Utf8FileRead::Unreadable => report.unreadable_files.push(path),
            Utf8FileRead::Ok(text) => {
                let (parsed, skipped) = parse_user_events(&text);
                report.loaded += parsed.len();
                report.skipped += skipped;
                report.files.push(path);
                all.extend(parsed);
            }
        }
    }
    (all, report)
}

fn store_lock() -> &'static RwLock<Vec<UserEvent>> {
    static STORE: OnceLock<RwLock<Vec<UserEvent>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(load_from_disk().0))
}

pub fn reload_user_events() -> UserEventsLoadReport {
    let (fresh, report) = load_from_disk();
    if let Ok(mut guard) = store_lock().write() {
        *guard = fresh;
    }
    report
}

pub fn user_events_for_jalali(j: &JalaliDate) -> Vec<String> {
    let Ok(guard) = store_lock().read() else {
        return Vec::new();
    };
    guard
        .iter()
        .filter(|ev| ev.month == j.month && ev.day == j.day && ev.year.is_none_or(|y| y == j.year))
        .map(|ev| ev.title.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_recurring_and_dated_events_with_persian_digits() {
        let src = "# birthdays\n۰۵/۲۵  تولد دوست\n1405/09/10  قرار مهم\nbad\n13/01  invalid\n";
        let (evs, skipped) = parse_user_events(src);
        assert_eq!(evs.len(), 2);
        assert_eq!(skipped, 2);
        assert_eq!(evs[0].year, None);
        assert_eq!(evs[0].month, 5);
        assert_eq!(evs[0].day, 25);
        assert_eq!(evs[1].year, Some(1405));
    }
}
