//! Safe runtime Windows 11 DWM integration (`LOAD_LIBRARY_SEARCH_SYSTEM32`).
//! Loads dwmapi.dll strictly from System32 so no stray DLL next to the exe can be hijacked,
//! and degrades gracefully on Windows versions before Windows 11.

use windows::core::{s, w};
use windows::Win32::Foundation::{FreeLibrary, HWND};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

type DwmSetWindowAttributeFn =
    unsafe extern "system" fn(HWND, u32, *const std::ffi::c_void, u32) -> i32;

const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUND: u32 = 2;

/// Applies native Windows 11 rounded corners when supported; safely no-ops on older Windows.
pub fn enable_win11_rounded_corners(hwnd: HWND) {
    unsafe {
        let Ok(dwm) = LoadLibraryExW(w!("dwmapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return;
        };
        if let Some(proc) = GetProcAddress(dwm, s!("DwmSetWindowAttribute")) {
            let func: DwmSetWindowAttributeFn = std::mem::transmute(proc);
            let pref = DWMWCP_ROUND;
            let _ = func(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&pref) as u32,
            );
        }
        let _ = FreeLibrary(dwm);
    }
}
