//! Popup calendar window lifecycle, tray-anchored positioning, and lock-free Win32 event loop.

pub mod layout;
pub mod paint;
pub mod state;

use std::cell::RefCell;
use std::mem::zeroed;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, HBRUSH, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DOWN,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};
use windows::Win32::UI::WindowsAndMessaging::{
    CalculatePopupWindowPosition, CreateWindowExW, DefWindowProcW, GetClientRect, GetCursorPos,
    GetWindowLongPtrW, KillTimer, RegisterClassExW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, CS_DROPSHADOW, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HCURSOR, HICON, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN, TPM_CENTERALIGN, TPM_TOPALIGN,
    TPM_WORKAREA, WM_ACTIVATE, WM_CHAR, WM_CREATE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_TIMER,
    WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use self::layout::{PopupLayout, BASE_HEIGHT, BASE_WIDTH};
use self::paint::paint_calendar;
use self::state::{ButtonId, CalendarWindowState, ViewMode};
use crate::util::clipboard::copy_text_to_clipboard;
use crate::util::dpi::{get_dpi_for_window_or_system, scale_for_dpi};
use crate::util::dwm::enable_win11_rounded_corners;
use crate::util::settings::ThemePreference;
use crate::util::time::get_current_jalali;

const CALENDAR_CLASS: PCWSTR = w!("WJalaliCalendarPopupClass");
const TIMER_COPY_FEEDBACK: usize = 10;
const TRAY_TOGGLE_DEBOUNCE_MS: u64 = 220;
const WHEEL_STEP: i32 = 120;

unsafe fn with_state<R>(hwnd: HWND, f: impl FnOnce(&CalendarWindowState) -> R) -> Option<R> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<CalendarWindowState>;
    if ptr.is_null() {
        return None;
    }
    let cell = &*ptr;
    cell.try_borrow().ok().map(|guard| f(&guard))
}

unsafe fn with_state_mut<R>(
    hwnd: HWND,
    f: impl FnOnce(&mut CalendarWindowState) -> R,
) -> Option<R> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<CalendarWindowState>;
    if ptr.is_null() {
        return None;
    }
    let cell = &*ptr;
    cell.try_borrow_mut().ok().map(|mut guard| f(&mut guard))
}

pub fn init_calendar_window(tray_owner: HWND) -> HWND {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap();

        let wnd_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(calendar_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance.into(),
            hIcon: HICON::default(),
            hCursor: HCURSOR::default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: CALENDAR_CLASS,
            hIconSm: HICON::default(),
        };

        let _ = RegisterClassExW(&wnd_class);

        let dpi = get_dpi_for_window_or_system(tray_owner);
        let today = get_current_jalali();
        let boxed = Box::new(RefCell::new(CalendarWindowState::new(
            tray_owner, today, dpi,
        )));
        let raw_ptr = Box::into_raw(boxed);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CALENDAR_CLASS,
            w!("تقویم خورشیدی"),
            WS_POPUP,
            0,
            0,
            BASE_WIDTH,
            BASE_HEIGHT,
            None,
            None,
            instance,
            Some(raw_ptr as *const std::ffi::c_void),
        )
        .unwrap_or_default();

        if hwnd.is_invalid() {
            let _ = Box::from_raw(raw_ptr);
        } else {
            enable_win11_rounded_corners(hwnd);
        }

        hwnd
    }
}

/// Toggles the popup window, debouncing the focus-loss hide that fires right
/// before a tray click arrives.
pub fn toggle_calendar_window(hwnd: HWND) {
    let should_show = unsafe {
        with_state(hwnd, |state| {
            if state.is_visible {
                false
            } else {
                let elapsed = GetTickCount64().saturating_sub(state.last_hidden_ms);
                elapsed >= TRAY_TOGGLE_DEBOUNCE_MS
            }
        })
        .unwrap_or(false)
    };

    if should_show {
        show_calendar_window(hwnd);
    } else {
        hide_calendar_window(hwnd);
    }
}

pub fn show_calendar_window(hwnd: HWND) {
    if hwnd.is_invalid() {
        return;
    }

    let tray_owner = unsafe { with_state(hwnd, |s| s.tray_owner).unwrap_or_default() };
    let today = get_current_jalali();
    let dpi = position_window_near_tray(hwnd, tray_owner);

    unsafe {
        with_state_mut(hwnd, |state| {
            state.dpi = dpi;
            state.today_jalali = today;
            state.sync_theme_with_system();
            state.ensure_grid_cache();
            state.hovered_button = None;
            state.hovered_day_index = None;
            state.hovered_converter_row = None;
            state.wheel_delta = 0;
            state.is_visible = true;
        });

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(hwnd, None, true);
    }
}

pub fn hide_calendar_window(hwnd: HWND) {
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let was_visible = with_state_mut(hwnd, |state| {
            let was = state.is_visible;
            if was {
                state.is_visible = false;
                state.last_hidden_ms = GetTickCount64();
                state.hovered_button = None;
                state.hovered_day_index = None;
                state.hovered_converter_row = None;
                state.tracking_mouse = false;
                state.wheel_delta = 0;
            }
            was
        })
        .unwrap_or(false);

        if was_visible {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn go_to_today(hwnd: HWND) {
    let today = get_current_jalali();
    unsafe {
        with_state_mut(hwnd, |state| {
            state.today_jalali = today;
            state.view_mode = ViewMode::Calendar;
            state.clear_converter_input();
            state.select_date(today);
        });
    }
    show_calendar_window(hwnd);
}

pub fn set_popup_theme_preference(hwnd: HWND, pref: ThemePreference) {
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        with_state_mut(hwnd, |state| {
            state.set_theme_preference(pref);
        });
        let _ = InvalidateRect(hwnd, None, false);
    }
}

pub fn current_popup_theme_preference(hwnd: HWND) -> ThemePreference {
    unsafe { with_state(hwnd, |s| s.theme_pref).unwrap_or(ThemePreference::Auto) }
}

/// Called when Windows system theme or high-contrast setting changes (`WM_SETTINGCHANGE`).
pub fn refresh_system_theme(hwnd: HWND) {
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let changed = with_state_mut(hwnd, |state| state.sync_theme_with_system()).unwrap_or(false);
        if changed {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

/// Called when `hijri_months.txt`, `events.txt`, or midnight/system clock changes.
pub fn refresh_calendar_data(hwnd: HWND) {
    if hwnd.is_invalid() {
        return;
    }
    let today = get_current_jalali();
    unsafe {
        with_state_mut(hwnd, |state| {
            state.today_jalali = today;
            state.invalidate_grid_cache();
            state.ensure_grid_cache();
        });
        let _ = InvalidateRect(hwnd, None, false);
    }
}

/// Anchors the popup directly to the tray icon using `Shell_NotifyIconGetRect` and
/// `CalculatePopupWindowPosition`, falling back to cursor + monitor work area if unavailable.
fn position_window_near_tray(hwnd: HWND, tray_owner: HWND) -> u32 {
    unsafe {
        let icon_rect = (!tray_owner.is_invalid())
            .then(|| {
                let nii = NOTIFYICONIDENTIFIER {
                    cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
                    hWnd: tray_owner,
                    uID: 1,
                    guidItem: zeroed(),
                };
                Shell_NotifyIconGetRect(&nii).ok()
            })
            .flatten();

        let anchor = if let Some(ir) = icon_rect {
            POINT {
                x: (ir.left + ir.right) / 2,
                y: (ir.top + ir.bottom) / 2,
            }
        } else {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            pt
        };

        // Move temporarily to the anchor point so GetDpiForWindow reads the target monitor's DPI
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            anchor.x,
            anchor.y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        );
        let dpi = get_dpi_for_window_or_system(hwnd);

        let win_w = scale_for_dpi(BASE_WIDTH, dpi);
        let win_h = scale_for_dpi(BASE_HEIGHT, dpi);
        let margin = scale_for_dpi(8, dpi);

        let hmon = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };

        let win_size = SIZE {
            cx: win_w,
            cy: win_h,
        };
        let mut popup_rect = RECT::default();

        let positioned = if let Some(ir) = icon_rect {
            let top_docked = anchor.y < (work.top + work.bottom) / 2;
            let align = if top_docked {
                TPM_TOPALIGN
            } else {
                TPM_BOTTOMALIGN
            };
            let adj_anchor = POINT {
                x: anchor.x,
                y: if top_docked {
                    ir.bottom + margin
                } else {
                    ir.top - margin
                },
            };
            CalculatePopupWindowPosition(
                &adj_anchor,
                &win_size,
                (align | TPM_CENTERALIGN | TPM_WORKAREA).0,
                Some(&ir),
                &mut popup_rect,
            )
            .is_ok()
        } else {
            false
        };

        let (x, y) = if positioned {
            (popup_rect.left, popup_rect.top)
        } else {
            let mut x = (anchor.x - win_w / 2).clamp(
                work.left + margin,
                (work.right - win_w - margin).max(work.left + margin),
            );
            let y = if anchor.y < (work.top + work.bottom) / 2 {
                (anchor.y + margin).min(work.bottom - win_h - margin)
            } else {
                (work.bottom - win_h - margin).max(work.top + margin)
            };
            x = x.max(work.left + margin);
            (x, y)
        };

        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            win_w,
            win_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        dpi
    }
}

fn current_layout(hwnd: HWND, state: &CalendarWindowState) -> PopupLayout {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    let w = (r.right - r.left).max(scale_for_dpi(BASE_WIDTH, state.dpi));
    let h = (r.bottom - r.top).max(scale_for_dpi(BASE_HEIGHT, state.dpi));
    PopupLayout::compute(w, h, state.dpi, state.grid_rows())
}

fn trigger_copy(hwnd: HWND, state: &mut CalendarWindowState, text: &str) {
    if copy_text_to_clipboard(hwnd, text) {
        unsafe {
            state.copied_until_ms = GetTickCount64() + 1400;
            let _ = SetTimer(hwnd, TIMER_COPY_FEEDBACK, 1450, None);
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

unsafe extern "system" fn calendar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr =
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<CalendarWindowState>;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            with_state_mut(hwnd, |state| paint_calendar(hwnd, hdc, state));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == 0 {
                hide_calendar_window(hwnd);
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            hide_calendar_window(hwnd);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            if new_dpi >= 96 {
                with_state_mut(hwnd, |state| {
                    state.dpi = new_dpi;
                    state.fonts = None;
                });
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_COPY_FEEDBACK {
                let _ = KillTimer(hwnd, TIMER_COPY_FEEDBACK);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if delta != 0 {
                let stepped = with_state_mut(hwnd, |state| {
                    state.wheel_delta += delta;
                    let mut moved = false;
                    while state.wheel_delta >= WHEEL_STEP {
                        state.wheel_delta -= WHEEL_STEP;
                        state.navigate_month(-1);
                        moved = true;
                    }
                    while state.wheel_delta <= -WHEEL_STEP {
                        state.wheel_delta += WHEEL_STEP;
                        state.navigate_month(1);
                        moved = true;
                    }
                    moved
                })
                .unwrap_or(false);
                if stepped {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let handled = with_state_mut(hwnd, |state| {
                if state.view_mode != ViewMode::Converter {
                    return false;
                }
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    if ch.is_ascii_digit()
                        || ('۰'..='۹').contains(&ch)
                        || matches!(ch, '/' | '-' | '.')
                    {
                        state.push_converter_char(ch);
                        return true;
                    }
                }
                false
            })
            .unwrap_or(false);
            if handled {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            if key == VK_ESCAPE.0 {
                hide_calendar_window(hwnd);
                return LRESULT(0);
            }

            let ctrl_down = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;

            let need_redraw = with_state_mut(hwnd, |state| {
                if ctrl_down && (key == b'C' as u16) {
                    let sel = state.selected_date;
                    let text = format!("{} {}", sel.weekday().name_fa(), sel.format_long_fa());
                    trigger_copy(hwnd, state, &text);
                    return false;
                }
                if state.view_mode == ViewMode::Converter {
                    if key == VK_BACK.0 {
                        state.pop_converter_char();
                        return true;
                    }
                    if key == VK_RETURN.0 {
                        state.clear_converter_input();
                        return true;
                    }
                }
                match key {
                    k if k == VK_HOME.0 => {
                        let today = get_current_jalali();
                        state.today_jalali = today;
                        state.select_date(today);
                    }
                    k if k == VK_PRIOR.0 => state.navigate_month(-1),
                    k if k == VK_NEXT.0 => state.navigate_month(1),
                    k if k == VK_LEFT.0 => state.select_date(state.selected_date.add_days(1)),
                    k if k == VK_RIGHT.0 => state.select_date(state.selected_date.add_days(-1)),
                    k if k == VK_UP.0 => state.select_date(state.selected_date.add_days(-7)),
                    k if k == VK_DOWN.0 => state.select_date(state.selected_date.add_days(7)),
                    _ => return false,
                }
                true
            })
            .unwrap_or(false);

            if need_redraw {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

            let changed = with_state_mut(hwnd, |state| {
                if !state.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    state.tracking_mouse = true;
                }

                let layout = current_layout(hwnd, state);
                let prev = (
                    state.hovered_button,
                    state.hovered_day_index,
                    state.hovered_converter_row,
                );

                state.hovered_button = layout.hit_test_button(x, y, state.view_mode);
                state.hovered_day_index =
                    layout.hit_test_grid(x, y, state.view_mode, state.cells().len());
                state.hovered_converter_row = layout.hit_test_converter_row(x, y, state.view_mode);

                prev != (
                    state.hovered_button,
                    state.hovered_day_index,
                    state.hovered_converter_row,
                )
            })
            .unwrap_or(false);

            if changed {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let changed = with_state_mut(hwnd, |state| {
                state.tracking_mouse = false;
                let any = state.hovered_button.is_some()
                    || state.hovered_day_index.is_some()
                    || state.hovered_converter_row.is_some();
                state.hovered_button = None;
                state.hovered_day_index = None;
                state.hovered_converter_row = None;
                any
            })
            .unwrap_or(false);

            if changed {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

            let redraw = with_state_mut(hwnd, |state| {
                let layout = current_layout(hwnd, state);
                if let Some(btn) = layout.hit_test_button(x, y, state.view_mode) {
                    match btn {
                        ButtonId::PrevMonth => state.navigate_month(-1),
                        ButtonId::NextMonth => state.navigate_month(1),
                        ButtonId::PrevYear => state.navigate_year(-1),
                        ButtonId::NextYear => state.navigate_year(1),
                        ButtonId::Today => {
                            let today = get_current_jalali();
                            state.today_jalali = today;
                            state.select_date(today);
                        }
                        ButtonId::ThemeToggle => state.toggle_theme(),
                        ButtonId::ViewToggle => {
                            state.view_mode = match state.view_mode {
                                ViewMode::Calendar => ViewMode::Converter,
                                ViewMode::Converter => ViewMode::Calendar,
                            };
                        }
                        ButtonId::CopyDate => {
                            let sel = state.selected_date;
                            let text =
                                format!("{} {}", sel.weekday().name_fa(), sel.format_long_fa());
                            trigger_copy(hwnd, state, &text);
                            return false;
                        }
                    }
                    true
                } else if let Some(day_idx) =
                    layout.hit_test_grid(x, y, state.view_mode, state.cells().len())
                {
                    if let Some(cell) = state.cells().get(day_idx).cloned() {
                        state.select_date(cell.jalali);
                        true
                    } else {
                        false
                    }
                } else if let Some(row_idx) = layout.hit_test_converter_row(x, y, state.view_mode) {
                    let rows = state.converter_rows();
                    if let Some((_, copy_val)) = rows.get(row_idx) {
                        let val = copy_val.clone();
                        trigger_copy(hwnd, state, &val);
                    }
                    false
                } else {
                    false
                }
            })
            .unwrap_or(false);

            if redraw {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
