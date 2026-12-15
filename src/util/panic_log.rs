//! Panic hook logger for GUI builds (`windows_subsystem = "windows"`).
//! Writes crash details to `%LOCALAPPDATA%\WJalaliCalendar\panic.log` (or `%TEMP%`).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use windows::Win32::System::SystemInformation::GetLocalTime;

fn panic_log_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("WJalaliCalendar"))
        .unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&base);
    base.join("panic.log")
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let st = unsafe { GetLocalTime() };
        let timestamp = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        );
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".to_string()
        };

        let path = panic_log_path();
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(
                file,
                "[{timestamp}] v{} panic at {location}: {payload}",
                env!("CARGO_PKG_VERSION")
            );
        }
    }));
}
