//! State model, month-grid caching, and converter date parsing for the calendar popup.

use windows::Win32::Foundation::HWND;

use crate::calendar::{
    is_official_holiday, to_english_digits, to_persian_digits, FullDateInfo, GregorianDate,
    JalaliDate, LunarDate,
};
use crate::ui::gdi::PopupFonts;
use crate::ui::theme::{is_windows_high_contrast, Theme};
use crate::util::settings::{load_theme_preference, save_theme_preference, ThemePreference};
use crate::util::theme_detect::is_windows_apps_light_theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Calendar,
    Converter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonId {
    PrevMonth,
    NextMonth,
    PrevYear,
    NextYear,
    Today,
    ThemeToggle,
    ViewToggle,
    CopyDate,
}

#[derive(Debug, Clone)]
pub struct GridCell {
    pub day: u32,
    pub is_current_month: bool,
    pub jalali: JalaliDate,
    pub gregorian: GregorianDate,
    pub lunar: LunarDate,
    pub is_today: bool,
    pub is_holiday: bool,
}

pub struct CalendarWindowState {
    pub tray_owner: HWND,
    pub is_visible: bool,
    pub view_mode: ViewMode,
    pub theme_pref: ThemePreference,
    pub theme: Theme,
    pub today_jalali: JalaliDate,
    pub viewing_year: i32,
    pub viewing_month: u32,
    pub selected_date: JalaliDate,
    pub hovered_day_index: Option<usize>,
    pub hovered_button: Option<ButtonId>,
    pub hovered_converter_row: Option<usize>,
    pub converter_input: String,
    pub converter_invalid: bool,
    pub dpi: u32,
    pub tracking_mouse: bool,
    pub wheel_delta: i32,
    pub last_hidden_ms: u64,
    pub copied_until_ms: u64,
    pub hijri_rev: u64,
    cached_key: Option<(i32, u32, JalaliDate, u64)>,
    cached_cells: Vec<GridCell>,
    pub fonts: Option<PopupFonts>,
}

impl CalendarWindowState {
    pub fn new(tray_owner: HWND, today: JalaliDate, dpi: u32) -> Self {
        let theme_pref = load_theme_preference();
        let theme = resolve_theme(theme_pref);
        let mut s = Self {
            tray_owner,
            is_visible: false,
            view_mode: ViewMode::Calendar,
            theme_pref,
            theme,
            today_jalali: today,
            viewing_year: today.year,
            viewing_month: today.month,
            selected_date: today,
            hovered_day_index: None,
            hovered_button: None,
            hovered_converter_row: None,
            converter_input: String::new(),
            converter_invalid: false,
            dpi,
            tracking_mouse: false,
            wheel_delta: 0,
            last_hidden_ms: 0,
            copied_until_ms: 0,
            hijri_rev: 0,
            cached_key: None,
            cached_cells: Vec::with_capacity(42),
            fonts: None,
        };
        s.ensure_grid_cache();
        s
    }

    pub fn sync_theme_with_system(&mut self) -> bool {
        if is_windows_high_contrast() {
            if !self.theme.is_high_contrast {
                self.theme = Theme::high_contrast();
                return true;
            }
            return false;
        }
        let target = if self.theme_pref == ThemePreference::Auto || self.theme.is_high_contrast {
            resolve_theme(self.theme_pref)
        } else {
            return false;
        };
        if target.is_dark != self.theme.is_dark
            || target.is_high_contrast != self.theme.is_high_contrast
        {
            self.theme = target;
            true
        } else {
            false
        }
    }

    pub fn set_theme_preference(&mut self, pref: ThemePreference) {
        self.theme_pref = pref;
        self.theme = resolve_theme(pref);
        save_theme_preference(pref);
    }

    /// Toggles Dark <-> Light; returns to `ThemePreference::Auto` when toggling back
    /// to match the current Windows app theme.
    pub fn toggle_theme(&mut self) {
        if is_windows_high_contrast() {
            return;
        }
        let next_dark = !self.theme.is_dark;
        let system_dark = !is_windows_apps_light_theme();
        self.theme_pref = if next_dark == system_dark {
            ThemePreference::Auto
        } else if next_dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        };
        self.theme = resolve_theme(self.theme_pref);
        save_theme_preference(self.theme_pref);
    }

    pub fn invalidate_grid_cache(&mut self) {
        self.hijri_rev = self.hijri_rev.wrapping_add(1);
        self.cached_key = None;
    }

    pub fn ensure_grid_cache(&mut self) {
        let key = (
            self.viewing_year,
            self.viewing_month,
            self.today_jalali,
            self.hijri_rev,
        );
        if self.cached_key == Some(key) {
            return;
        }
        self.cached_cells =
            build_month_grid(self.viewing_year, self.viewing_month, self.today_jalali);
        self.cached_key = Some(key);
    }

    pub fn cells(&self) -> &[GridCell] {
        &self.cached_cells
    }

    pub fn grid_rows(&self) -> usize {
        self.cached_cells.len().div_ceil(7).max(5)
    }

    pub fn select_date(&mut self, date: JalaliDate) {
        self.selected_date = date;
        self.viewing_year = date.year;
        self.viewing_month = date.month;
        self.ensure_grid_cache();
    }

    pub fn navigate_month(&mut self, delta: i32) {
        let base = JalaliDate::new(self.viewing_year, self.viewing_month, 1);
        let next = if delta < 0 {
            base.prev_month()
        } else {
            base.next_month()
        };
        self.viewing_year = next.year;
        self.viewing_month = next.month;
        self.ensure_grid_cache();
    }

    pub fn navigate_year(&mut self, delta: i32) {
        self.viewing_year = (self.viewing_year + delta).clamp(1, 3000);
        self.ensure_grid_cache();
    }

    pub fn push_converter_char(&mut self, ch: char) {
        if self.converter_input.chars().count() >= 12 {
            return;
        }
        if ch.is_ascii_digit() || ('۰'..='۹').contains(&ch) || matches!(ch, '/' | '-' | '.') {
            self.converter_input.push(ch);
            self.apply_converter_input();
        }
    }

    pub fn pop_converter_char(&mut self) {
        self.converter_input.pop();
        if self.converter_input.is_empty() {
            self.converter_invalid = false;
        } else {
            self.apply_converter_input();
        }
    }

    pub fn clear_converter_input(&mut self) {
        self.converter_input.clear();
        self.converter_invalid = false;
    }

    fn apply_converter_input(&mut self) {
        match parse_user_date_input(&self.converter_input) {
            Some(j) => {
                self.converter_invalid = false;
                self.select_date(j);
            }
            None => {
                self.converter_invalid = true;
            }
        }
    }

    pub fn converter_rows(&self) -> [(String, String); 6] {
        let info = FullDateInfo::from_jalali(self.selected_date);
        let j = info.jalali;
        let g = info.gregorian;
        let l = info.lunar;
        let total_days = JalaliDate::days_in_year(j.year);
        let doy = j.day_of_year();
        let lunar_val = if l.is_estimated() {
            format!("{} (تقریبی)", l.format_long_fa())
        } else {
            l.format_long_fa()
        };

        [
            (
                format!("تاریخ خورشیدی: {}", j.format_long_fa()),
                j.format_long_fa(),
            ),
            (
                format!(
                    "تاریخ میلادی: {} (\u{202A}{}\u{202C})",
                    g.format_long_fa(),
                    g.format_long()
                ),
                g.format_long(),
            ),
            (format!("تاریخ قمری: {lunar_val}"), l.format_long_fa()),
            (
                format!("روز هفته: {}", j.weekday().name_fa()),
                j.weekday().name_fa().to_string(),
            ),
            (
                format!(
                    "روز سال: {} از {}",
                    to_persian_digits(doy.to_string()),
                    to_persian_digits(total_days.to_string())
                ),
                format!("{doy}/{total_days}"),
            ),
            (
                format!(
                    "وضعیت سال {}: {}",
                    to_persian_digits(j.year.to_string()),
                    if JalaliDate::is_leap_year(j.year) {
                        "سال کبیسه (۳۶۶ روز)"
                    } else {
                        "سال عادی (۳۶۵ روز)"
                    }
                ),
                j.format_numeric(),
            ),
        ]
    }
}

/// Parses `YYYY/MM/DD` (Jalali for year < 1800, Gregorian for year >= 1800) or `YYYY-MM-DD`.
pub fn parse_user_date_input(raw: &str) -> Option<JalaliDate> {
    let norm = to_english_digits(raw.trim());
    let parts: Vec<&str> = norm.split(['/', '-', '.']).collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i32 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    if !(1..=12).contains(&m) || d == 0 {
        return None;
    }

    if y >= 1800 {
        // Interpret as Gregorian date
        let max_g = gregorian_days_in_month(y, m);
        if y > 2500 || d > max_g {
            return None;
        }
        Some(JalaliDate::from_gregorian(GregorianDate::new(y, m, d)))
    } else if (1..=1799).contains(&y) {
        let max_j = JalaliDate::days_in_year_month(y, m);
        if d > max_j {
            return None;
        }
        Some(JalaliDate::new(y, m, d))
    } else {
        None
    }
}

fn gregorian_days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn resolve_theme(pref: ThemePreference) -> Theme {
    if is_windows_high_contrast() {
        return Theme::high_contrast();
    }
    match pref {
        ThemePreference::Dark => Theme::dark(),
        ThemePreference::Light => Theme::light(),
        ThemePreference::Auto => {
            if is_windows_apps_light_theme() {
                Theme::light()
            } else {
                Theme::dark()
            }
        }
    }
}

fn build_month_grid(year: i32, month: u32, today: JalaliDate) -> Vec<GridCell> {
    let mut cells = Vec::with_capacity(42);

    let first_day = JalaliDate::new(year, month, 1);
    let first_weekday = first_day.weekday() as usize;
    let days_in_cur = first_day.days_in_month();

    let prev_m = first_day.prev_month();
    let days_in_prev = prev_m.days_in_month();

    for i in (0..first_weekday).rev() {
        let d = days_in_prev - i as u32;
        cells.push(make_cell(
            JalaliDate::new(prev_m.year, prev_m.month, d),
            false,
            today,
        ));
    }
    for d in 1..=days_in_cur {
        cells.push(make_cell(JalaliDate::new(year, month, d), true, today));
    }

    let total_cells = if cells.len() <= 35 { 35 } else { 42 };
    let next_m = first_day.next_month();
    let mut next_d = 1;
    while cells.len() < total_cells {
        cells.push(make_cell(
            JalaliDate::new(next_m.year, next_m.month, next_d),
            false,
            today,
        ));
        next_d += 1;
    }

    cells
}

fn make_cell(jalali: JalaliDate, is_current_month: bool, today: JalaliDate) -> GridCell {
    let gregorian = jalali.to_gregorian();
    let lunar = LunarDate::from_gregorian(gregorian);
    let is_holiday = is_official_holiday(&jalali, &lunar);
    GridCell {
        day: jalali.day,
        is_current_month,
        jalali,
        gregorian,
        lunar,
        is_today: jalali == today,
        is_holiday,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_jalali_and_gregorian_user_input() {
        assert_eq!(
            parse_user_date_input("۱۴۰۵/۰۱/۰۱"),
            Some(JalaliDate::new(1405, 1, 1))
        );
        assert_eq!(
            parse_user_date_input("2026-08-16"),
            Some(JalaliDate::new(1405, 5, 25))
        );
        assert_eq!(parse_user_date_input("1404/12/30"), None); // 1404 is not a leap year
        assert_eq!(
            parse_user_date_input("1403/12/30"),
            Some(JalaliDate::new(1403, 12, 30))
        );
    }
}
