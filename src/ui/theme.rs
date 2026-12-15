//! Visual Theme and Color Palette for Jalali Calendar
//! - Unified graphite neutral ramp (Dark & Light)
//! - Windows High Contrast accessibility palette via `GetSysColor`

use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_BTNFACE, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWFRAME, COLOR_WINDOWTEXT,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub is_dark: bool,
    pub is_high_contrast: bool,
    pub background: COLORREF,
    pub surface: COLORREF,
    pub surface_hover: COLORREF,
    pub surface_selected: COLORREF,
    pub border: COLORREF,
    pub primary: COLORREF,
    pub primary_light: COLORREF,
    pub text_primary: COLORREF,
    pub text_secondary: COLORREF,
    pub text_muted: COLORREF,
    pub holiday_red: COLORREF,
    pub holiday_bg: COLORREF,
    pub today_ring: COLORREF,
    pub event_accent: COLORREF,
    pub header_bg: COLORREF,
}

pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
}

pub fn is_windows_high_contrast() -> bool {
    unsafe {
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut _ as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0
        } else {
            false
        }
    }
}

impl Theme {
    /// Refined dark theme: Quiet graphite ramp, subtle hairline borders, clear typography
    pub const fn dark() -> Self {
        Self {
            is_dark: true,
            is_high_contrast: false,
            background: rgb(20, 20, 24),
            surface: rgb(28, 28, 34),
            surface_hover: rgb(38, 38, 46),
            surface_selected: rgb(48, 50, 62),
            border: rgb(44, 44, 54),
            primary: rgb(99, 102, 241),
            primary_light: rgb(165, 180, 252),
            text_primary: rgb(244, 244, 246),
            text_secondary: rgb(156, 161, 174),
            text_muted: rgb(100, 104, 118),
            holiday_red: rgb(239, 68, 68),
            holiday_bg: rgb(46, 26, 28),
            today_ring: rgb(129, 140, 248),
            event_accent: rgb(224, 160, 48),
            header_bg: rgb(24, 24, 30),
        }
    }

    /// Refined light theme: Crisp warm-tinted paper ramp, clear reading contrast
    pub const fn light() -> Self {
        Self {
            is_dark: false,
            is_high_contrast: false,
            background: rgb(246, 246, 248),
            surface: rgb(255, 255, 255),
            surface_hover: rgb(240, 241, 245),
            surface_selected: rgb(228, 232, 248),
            border: rgb(224, 226, 234),
            primary: rgb(79, 70, 229),
            primary_light: rgb(99, 102, 241),
            text_primary: rgb(24, 24, 32),
            text_secondary: rgb(90, 94, 108),
            text_muted: rgb(148, 152, 166),
            holiday_red: rgb(220, 38, 38),
            holiday_bg: rgb(254, 242, 242),
            today_ring: rgb(79, 70, 229),
            event_accent: rgb(180, 83, 9),
            header_bg: rgb(240, 241, 246),
        }
    }

    /// System High Contrast accessibility theme derived from Windows `GetSysColor`.
    pub fn high_contrast() -> Self {
        unsafe {
            let win_bg = COLORREF(GetSysColor(COLOR_WINDOW));
            let btn_face = COLORREF(GetSysColor(COLOR_BTNFACE));
            let win_text = COLORREF(GetSysColor(COLOR_WINDOWTEXT));
            let gray_text = COLORREF(GetSysColor(COLOR_GRAYTEXT));
            let highlight = COLORREF(GetSysColor(COLOR_HIGHLIGHT));
            let highlight_text = COLORREF(GetSysColor(COLOR_HIGHLIGHTTEXT));
            let hotlight = COLORREF(GetSysColor(COLOR_HOTLIGHT));
            let border = COLORREF(GetSysColor(COLOR_WINDOWFRAME));

            let lum = |c: COLORREF| -> u32 {
                let r = c.0 & 0xFF;
                let g = (c.0 >> 8) & 0xFF;
                let b = (c.0 >> 16) & 0xFF;
                (r * 299 + g * 587 + b * 114) / 1000
            };
            let is_dark = lum(win_bg) < 128;

            Self {
                is_dark,
                is_high_contrast: true,
                background: win_bg,
                surface: btn_face,
                surface_hover: highlight,
                surface_selected: highlight,
                border: if border.0 == win_bg.0 {
                    win_text
                } else {
                    border
                },
                primary: highlight,
                primary_light: if hotlight.0 != win_bg.0 {
                    hotlight
                } else {
                    highlight_text
                },
                text_primary: win_text,
                text_secondary: win_text,
                text_muted: gray_text,
                holiday_red: hotlight,
                holiday_bg: btn_face,
                today_ring: highlight_text,
                event_accent: hotlight,
                header_bg: win_bg,
            }
        }
    }
}
