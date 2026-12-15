#![windows_subsystem = "windows"]

mod calendar;
mod ui;
mod util;

use std::cell::RefCell;
use std::mem::zeroed;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId, KillTimer, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetTimer,
    SetWindowLongPtrW, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HCURSOR, HICON,
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_RTLREADING, MSG, WM_CONTEXTMENU, WM_CREATE,
    WM_DESTROY, WM_LBUTTONUP, WM_NCDESTROY, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMECHANGE,
    WM_TIMER, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

use crate::calendar::lunar::reload_iran_hijri;
use crate::calendar::user_events::reload_user_events;
use crate::calendar::{to_persian_digits, FullDateInfo, JalaliDate};
use crate::ui::tray::{
    show_context_menu, TrayIcon, IDM_ABOUT, IDM_AUTOSTART, IDM_EXIT, IDM_RELOAD_HOLIDAYS,
    IDM_SHOW_CALENDAR, IDM_STYLE_AUTO, IDM_STYLE_MONTH_DAY, IDM_STYLE_NUMERIC, IDM_THEME_AUTO,
    IDM_THEME_DARK, IDM_THEME_LIGHT, IDM_TODAY, WM_TRAYICON,
};
use crate::ui::{
    current_popup_theme_preference, go_to_today, init_calendar_window, refresh_calendar_data,
    refresh_system_theme, set_popup_theme_preference, show_calendar_window, toggle_calendar_window,
};
use crate::util::autostart::{is_autostart_enabled, set_autostart};
use crate::util::panic_log::install_panic_hook;
use crate::util::settings::{ThemePreference, TrayIconStyle};
use crate::util::time::{get_current_gregorian, get_current_jalali};

const MAIN_WINDOW_CLASS: PCWSTR = w!("WJalaliCalendarMainClass");
const TIMER_DATE_CHECK: usize = 1;
const TIMER_TRAY_RETRY: usize = 2;
const WM_SHOW_EXISTING: u32 = 0x8000 + 202; // WM_APP + 202
const NIN_KEYSELECT: u32 = NIN_SELECT + 1; // 0x0401 (WM_USER + 1)

static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

struct MainWindowState {
    hwnd_calendar: HWND,
    tray: TrayIcon,
    last_today: JalaliDate,
}

unsafe fn with_main_state_mut<R>(
    hwnd: HWND,
    f: impl FnOnce(&mut MainWindowState) -> R,
) -> Option<R> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<MainWindowState>;
    if ptr.is_null() {
        return None;
    }
    let cell = &*ptr;
    cell.try_borrow_mut().ok().map(|mut guard| f(&mut guard))
}

unsafe fn with_main_state<R>(hwnd: HWND, f: impl FnOnce(&MainWindowState) -> R) -> Option<R> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<MainWindowState>;
    if ptr.is_null() {
        return None;
    }
    let cell = &*ptr;
    cell.try_borrow().ok().map(|guard| f(&guard))
}

fn main() {
    install_panic_hook();

    unsafe {
        // Per-session single-instance check (`Local\` avoids multi-user ACCESS_DENIED)
        let mutex_name = w!("Local\\WJalaliCalendarUniqueMutex");
        let mutex = CreateMutexW(None, true, mutex_name).unwrap_or_default();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(existing) = FindWindowW(MAIN_WINDOW_CLASS, PCWSTR::null()) {
                let mut pid: u32 = 0;
                let _ = GetWindowThreadProcessId(existing, Some(&mut pid));
                if pid != 0 {
                    let _ = AllowSetForegroundWindow(pid);
                }
                let _ = PostMessageW(existing, WM_SHOW_EXISTING, WPARAM(0), LPARAM(0));
            }
            let _ = CloseHandle(mutex);
            return;
        }

        let taskbar_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        WM_TASKBAR_CREATED.store(taskbar_msg, Ordering::Relaxed);

        let instance = GetModuleHandleW(None).unwrap();

        let wnd_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(main_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance.into(),
            hIcon: HICON::default(),
            hCursor: HCURSOR::default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: MAIN_WINDOW_CLASS,
            hIconSm: HICON::default(),
        };

        let _ = RegisterClassExW(&wnd_class);

        let hwnd_main = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            MAIN_WINDOW_CLASS,
            w!("WJalaliCalendarDaemon"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            None,
            None,
            instance,
            None,
        )
        .unwrap_or_default();

        let hwnd_calendar = init_calendar_window(hwnd_main);
        let mut tray = TrayIcon::new(hwnd_main);
        let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
        let tray_ok = tray.init(&date_info);

        let main_state = Box::new(RefCell::new(MainWindowState {
            hwnd_calendar,
            tray,
            last_today: date_info.jalali,
        }));
        SetWindowLongPtrW(hwnd_main, GWLP_USERDATA, Box::into_raw(main_state) as isize);

        // Retry tray registration every 2s if Explorer shell wasn't ready at logon
        if !tray_ok {
            let _ = SetTimer(hwnd_main, TIMER_TRAY_RETRY, 2_000, None);
        }
        // Check midnight date transition every 30 seconds
        let _ = SetTimer(hwnd_main, TIMER_DATE_CHECK, 30_000, None);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = DestroyWindow(hwnd_calendar);
        let _ = ReleaseMutex(mutex);
        let _ = CloseHandle(mutex);
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_created = WM_TASKBAR_CREATED.load(Ordering::Relaxed);
    if taskbar_created != 0 && msg == taskbar_created {
        let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
        let added = with_main_state_mut(hwnd, |s| s.tray.readd(&date_info)).unwrap_or(false);
        if added {
            let _ = KillTimer(hwnd, TIMER_TRAY_RETRY);
        } else {
            let _ = SetTimer(hwnd, TIMER_TRAY_RETRY, 2_000, None);
        }
        return LRESULT(0);
    }

    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            if !cs.lpCreateParams.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<MainWindowState>;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            LRESULT(0)
        }
        WM_SHOW_EXISTING => {
            if let Some(cal) = with_main_state(hwnd, |s| s.hwnd_calendar) {
                show_calendar_window(cal);
            }
            LRESULT(0)
        }
        WM_TRAYICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            let info = with_main_state(hwnd, |s| {
                (s.hwnd_calendar, s.tray.is_v4_enabled(), s.tray.style())
            });
            let Some((hwnd_calendar, v4_enabled, style)) = info else {
                return LRESULT(0);
            };

            let is_select = if v4_enabled {
                event == NIN_SELECT || event == NIN_KEYSELECT
            } else {
                event == WM_LBUTTONUP
            };
            let is_context = if v4_enabled {
                event == WM_CONTEXTMENU
            } else {
                event == WM_RBUTTONUP
            };

            if is_select {
                toggle_calendar_window(hwnd_calendar);
            } else if is_context {
                // No RefCell borrow held while TrackPopupMenu pumps messages!
                let anchor = v4_enabled.then_some(POINT {
                    x: (wparam.0 & 0xFFFF) as i16 as i32,
                    y: ((wparam.0 >> 16) & 0xFFFF) as i16 as i32,
                });
                let theme_pref = current_popup_theme_preference(hwnd_calendar);
                let cmd = show_context_menu(hwnd, anchor, style, theme_pref);
                if cmd != 0 {
                    handle_menu_command(hwnd, hwnd_calendar, cmd);
                }
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
            let hwnd_cal = with_main_state_mut(hwnd, |s| {
                s.tray.update(&date_info, false);
                s.hwnd_calendar
            });
            if let Some(cal) = hwnd_cal {
                refresh_system_theme(cal);
            }
            LRESULT(0)
        }
        WM_TIMECHANGE => {
            let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
            let hwnd_cal = with_main_state_mut(hwnd, |s| {
                s.last_today = date_info.jalali;
                s.tray.update(&date_info, true);
                s.hwnd_calendar
            });
            if let Some(cal) = hwnd_cal {
                refresh_calendar_data(cal);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_TRAY_RETRY {
                let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
                let added = with_main_state_mut(hwnd, |s| s.tray.init(&date_info)).unwrap_or(false);
                if added {
                    let _ = KillTimer(hwnd, TIMER_TRAY_RETRY);
                }
            } else if wparam.0 == TIMER_DATE_CHECK {
                let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
                let rollover = with_main_state_mut(hwnd, |s| {
                    s.tray.update(&date_info, false);
                    if date_info.jalali != s.last_today {
                        s.last_today = date_info.jalali;
                        Some(s.hwnd_calendar)
                    } else {
                        None
                    }
                })
                .flatten();
                if let Some(cal) = rollover {
                    refresh_calendar_data(cal);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            with_main_state_mut(hwnd, |s| s.tray.remove());
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_rtl_msgbox(hwnd: HWND, title: PCWSTR, text: &str, is_error: bool) {
    let wrapped = format!("\u{202B}{text}\u{202C}");
    let wide: Vec<u16> = wrapped.encode_utf16().chain(std::iter::once(0)).collect();
    let icon = if is_error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    let _ = MessageBoxW(
        hwnd,
        PCWSTR(wide.as_ptr()),
        title,
        MB_OK | icon | MB_RTLREADING,
    );
}

unsafe fn handle_menu_command(hwnd: HWND, hwnd_calendar: HWND, cmd: u32) {
    match cmd {
        IDM_SHOW_CALENDAR => show_calendar_window(hwnd_calendar),
        IDM_TODAY => go_to_today(hwnd_calendar),
        IDM_STYLE_AUTO | IDM_STYLE_MONTH_DAY | IDM_STYLE_NUMERIC => {
            let style = match cmd {
                IDM_STYLE_MONTH_DAY => TrayIconStyle::MonthDay,
                IDM_STYLE_NUMERIC => TrayIconStyle::Numeric,
                _ => TrayIconStyle::Auto,
            };
            let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
            with_main_state_mut(hwnd, |s| s.tray.set_style(style, &date_info));
        }
        IDM_THEME_AUTO | IDM_THEME_DARK | IDM_THEME_LIGHT => {
            let pref = match cmd {
                IDM_THEME_DARK => ThemePreference::Dark,
                IDM_THEME_LIGHT => ThemePreference::Light,
                _ => ThemePreference::Auto,
            };
            set_popup_theme_preference(hwnd_calendar, pref);
        }
        IDM_RELOAD_HOLIDAYS => {
            let hijri = reload_iran_hijri();
            let evs = reload_user_events();
            let date_info = FullDateInfo::from_gregorian(get_current_gregorian());
            with_main_state_mut(hwnd, |s| {
                s.last_today = get_current_jalali();
                s.tray.update(&date_info, true);
            });
            refresh_calendar_data(hwnd_calendar);

            let mut msg = format!(
                "فایل‌های ماه قمری یافت‌شده: {}\n\
                 موارد معتبر بارگذاری‌شده: {}\n\
                 خطوط نامعتبر نادیده‌گرفته‌شده: {}\n\
                 موارد ردشده (اختلاف بیش از ۳ روز یا طول ماه نادرست): {}\n\n\
                 فایل‌های رویداد شخصی یافت‌شده: {}\n\
                 رویدادهای شخصی بارگذاری‌شده: {} (نادیده‌گرفته‌شده: {})",
                to_persian_digits(hijri.override_files.len().to_string()),
                to_persian_digits(hijri.override_entries_parsed.to_string()),
                to_persian_digits(hijri.skipped_lines.to_string()),
                to_persian_digits(hijri.rejected_entries.to_string()),
                to_persian_digits(evs.files.len().to_string()),
                to_persian_digits(evs.loaded.to_string()),
                to_persian_digits(evs.skipped.to_string()),
            );
            let mut unreadable = hijri.unreadable_files;
            unreadable.extend(evs.unreadable_files);
            if !unreadable.is_empty() {
                msg.push_str("\n\nفایل‌های غیرقابل خواندن (لطفاً با فرمت UTF-8 ذخیره کنید):");
                for p in unreadable {
                    msg.push_str(&format!("\n\u{202A}{}\u{202C}", p.display()));
                }
            }
            show_rtl_msgbox(hwnd, w!("نتیجه بارگذاری مجدد"), &msg, false);
        }
        IDM_AUTOSTART => {
            let new_state = !is_autostart_enabled();
            if set_autostart(new_state) {
                let text = if new_state {
                    "اجرای خودکار برنامه هنگام روشن شدن ویندوز فعال شد."
                } else {
                    "اجرای خودکار برنامه هنگام روشن شدن ویندوز غیرفعال شد."
                };
                show_rtl_msgbox(hwnd, w!("تنظیمات شروع خودکار"), text, false);
            } else {
                show_rtl_msgbox(
                    hwnd,
                    w!("خطا در تنظیمات شروع خودکار"),
                    "تغییر کلید شروع خودکار در رجیستری ویندوز انجام نشد.",
                    true,
                );
            }
        }
        IDM_ABOUT => {
            let version_fa = to_persian_digits(env!("CARGO_PKG_VERSION"));
            let about_str = format!(
                "تقویم خورشیدی ویندوز (\u{202A}Windows Jalali Calendar\u{202C})\n\n\
                نسخه: {version_fa}\n\
                توسعه‌یافته با \u{202A}Rust\u{202C} و \u{202A}Win32 Native API\u{202C}\n\
                سبک، سریع و بدون نیاز به دات‌نت (\u{202A}.NET\u{202C})\n\
                برای افزودن سال‌های جدید، \u{202A}hijri_months.txt\u{202C} و برای رویدادهای شخصی \u{202A}events.txt\u{202C} را کنار \u{202A}wjc.exe\u{202C} یا در \u{202A}%APPDATA%\\WJalaliCalendar\u{202C} قرار دهید."
            );
            show_rtl_msgbox(hwnd, w!("درباره تقویم خورشیدی"), &about_str, false);
        }
        IDM_EXIT => {
            with_main_state_mut(hwnd, |s| s.tray.remove());
            PostQuitMessage(0);
        }
        _ => {}
    }
}
