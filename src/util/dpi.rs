//! High-DPI Scaling Utilities (Per-Monitor aware on Win10 1607+, safe fallback on older Windows)

use windows::core::{s, w};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSY};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SYSTEM_METRICS_INDEX};

type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;
type GetDpiForSystemFn = unsafe extern "system" fn() -> u32;
type GetSystemMetricsForDpiFn = unsafe extern "system" fn(i32, u32) -> i32;

/// Queries the window's live monitor DPI via `GetDpiForWindow` (Win10 1607+),
/// falling back gracefully to `GetDeviceCaps(LOGPIXELSY)`.
pub fn get_dpi_for_window_or_system(hwnd: HWND) -> u32 {
    unsafe {
        if !hwnd.0.is_null() {
            if let Ok(user32) = GetModuleHandleW(w!("user32.dll")) {
                if let Some(proc) = GetProcAddress(user32, s!("GetDpiForWindow")) {
                    let func: GetDpiForWindowFn = std::mem::transmute(proc);
                    let dpi = func(hwnd);
                    if dpi >= 96 {
                        return dpi;
                    }
                }
            }
        }

        let hdc = GetDC(hwnd);
        if !hdc.is_invalid() {
            let dpi = GetDeviceCaps(hdc, LOGPIXELSY);
            ReleaseDC(hwnd, hdc);
            if dpi > 0 {
                return dpi as u32;
            }
        }
        96
    }
}

/// Queries current system DPI (`GetDpiForSystem` on Win10 1607+, fallback `LOGPIXELSY`).
pub fn get_system_dpi() -> u32 {
    unsafe {
        if let Ok(user32) = GetModuleHandleW(w!("user32.dll")) {
            if let Some(proc) = GetProcAddress(user32, s!("GetDpiForSystem")) {
                let func: GetDpiForSystemFn = std::mem::transmute(proc);
                let dpi = func();
                if dpi >= 96 {
                    return dpi;
                }
            }
        }
        get_dpi_for_window_or_system(HWND::default())
    }
}

/// Queries a DPI-aware system metric (`GetSystemMetricsForDpi` on Win10 1607+, fallback `GetSystemMetrics`).
pub fn get_system_metrics_for_dpi(index: SYSTEM_METRICS_INDEX, dpi: u32) -> i32 {
    unsafe {
        if let Ok(user32) = GetModuleHandleW(w!("user32.dll")) {
            if let Some(proc) = GetProcAddress(user32, s!("GetSystemMetricsForDpi")) {
                let func: GetSystemMetricsForDpiFn = std::mem::transmute(proc);
                let v = func(index.0, dpi);
                if v > 0 {
                    return v;
                }
            }
        }
        GetSystemMetrics(index)
    }
}

pub fn scale_for_dpi(val: i32, dpi: u32) -> i32 {
    (val * (dpi as i32) + 48) / 96
}
