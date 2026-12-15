# Project Codebase Map: Windows Jalali Calendar (`wjc`)

- **GitHub Repository**: [https://github.com/hamedhdd/wjc](https://github.com/hamedhdd/wjc)
- **Active Branch**: `main`
- **Version**: `1.5.1`
- **MSRV**: `Rust 1.82`
- **License**: `MIT`

## 1. Directory Tree & Component Index

```
wjc/
├── .cargo/config.toml       # Static CRT (+crt-static) for zero VCRUNTIME140.dll dependency
├── Cargo.toml               # Package manifest (v1.5.1, MSRV 1.82), Win32 features, release profile
├── LICENSE                  # MIT License
├── app.manifest             # Windows Application Manifest (PerMonitorV2 DPI, Common Controls v6)
├── app.ico                  # Embedded application icon resource
├── build.rs                 # Win32 icon + manifest resource compilation (hard error via winresource)
├── README.md                # Documentation, build/update instructions, uninstall guide
├── CHANGELOG.md             # Keep-a-Changelog release history
├── PROJECT_MAP.md           # Architecture map and codebase index (this file)
├── .github/workflows/
│   └── release.yml          # GitHub Actions CI (fmt, clippy, test, release binary + SHA-256)
├── data/
│   └── hijri_months.txt     # Official Iranian lunar month starts (Shawwal 1445 - Shawwal 1449)
├── docs/screenshots/
│   └── preview.png          # Visual UI & tray icon preview embedded in README
└── src/
    ├── main.rs              # Single-instance (`Local\`), TaskbarCreated/retry/theme/time hooks, menu
    ├── calendar/
    │   ├── mod.rs           # Module exports for calendar engine
    │   ├── jalali.rs        # Jalali <-> Gregorian <-> JDN engine, leap years, arithmetic
    │   ├── astro.rs         # Meeus new moon conjunction & Tehran crescent visibility fallback
    │   ├── hijri_table.rs   # Parser for hijri_months.txt (Persian/English digits + diagnostics)
    │   ├── hijri_source.rs  # Embedded loader + `<exe_dir>` & `%APPDATA%` override discovery
    │   ├── lunar.rs         # LunarDate, RwLock HijriCalendar, 29/30-day & ±3-day validation
    │   ├── user_events.rs   # Optional `events.txt` personal reminders/birthdays loader
    │   ├── holidays.rs      # Fixed solar & Hijri rules, user events merge, holiday-first sorting
    │   └── converter.rs     # FullDateInfo unified 3-calendar representation
    ├── ui/
    │   ├── mod.rs           # UI module exports
    │   ├── theme.rs         # Graphite Dark/Light ramps + Windows High Contrast (`GetSysColor`)
    │   ├── gdi.rs           # RAII GDI wrappers, DPI fonts, DT_RTLREADING & DT_CALCRECT text, vectors
    │   ├── tray.rs          # GetSystemMetricsForDpi icon renderer, NOTIFYICON_VERSION_4, RTL menus
    │   └── popup/
    │       ├── mod.rs       # Lock-free GWLP_USERDATA state, tray-rect anchoring, input/wheel/typing
    │       ├── state.rs     # CalendarWindowState, cached month GridCell list, date parser
    │       ├── layout.rs    # Single-source-of-truth 4px-grid geometry & hit-testing
    │       └── paint.rs     # Double-buffered GDI renderer with dynamic wrapped event measurement
    └── util/
        ├── mod.rs           # Utility exports
        ├── autostart.rs     # Registry Run key management with exe path verification
        ├── clipboard.rs     # Win32 UTF-16 clipboard copy helper
        ├── dpi.rs           # GetDpiForWindow / GetDpiForSystem / GetSystemMetricsForDpi helpers
        ├── dwm.rs           # Safe runtime dwmapi.dll loading (LOAD_LIBRARY_SEARCH_SYSTEM32)
        ├── panic_log.rs     # Panic hook logging to `%LOCALAPPDATA%\WJalaliCalendar\panic.log`
        ├── settings.rs      # Persisted ThemePreference & TrayIconStyle (HKCU\Software\WJalaliCalendar)
        ├── theme_detect.rs  # Windows taskbar & app theme registry readers
        └── time.rs          # Local system time helpers
```

## 2. Data & Event Flow

```
[Local Time / WM_TIMECHANGE / WM_SETTINGCHANGE / TaskbarCreated]
       │
       ▼
[FullDateInfo] = (GregorianDate, JalaliDate, LunarDate)
       │         ├─ HijriCalendar (RwLock: embedded + exe/AppData override + Meeus astro)
       │         └─ UserEvents (RwLock: exe/AppData events.txt)
       │
       ├─────────────────────────────┬─────────────────────────────────┐
       ▼                             ▼                                 ▼
[TrayIcon (src/ui/tray.rs)]   [PopupState (GWLP_USERDATA)]     [Settings (util/settings.rs)]
- GetSystemMetricsForDpi      - Lock-free RefCell state        - HKCU\Software\WJalaliCalendar
- 32-bit ARGB + 1-bit mask    - Cached GridCell & PopupFonts   - ThemePreference & TrayIconStyle
- NOTIFYICON_VERSION_4        - Shell_NotifyIconGetRect anchor
- NIM_ADD retry & recovery    - DT_RTLREADING & DT_CALCRECT
- Dark/Light/HighContrast     - Interactive date input & copy
```

## 3. Architecture & UI Elements

- **Lock-Free Per-Window State**: No global `Mutex`; both `main.rs` and `popup/mod.rs` store `RefCell` state in `GWLP_USERDATA`, and `show_context_menu` runs only after releasing all borrows so timers/notifications during an open menu never deadlock.
- **Tray Context Menu**: Show Calendar (default), Today, Tray Style submenu (Auto / Month+Day / Numeric), Popup Theme submenu (Auto / Dark / Light), Reload Holidays & Events (with report dialog), Start with Windows (verified), About, Exit.
- **Popup Header & Views**: RTL Prev/Next Month & Year vector chevrons, Today, Converter/Calendar toggle, Sun/Moon theme toggle (returns to Auto when matching OS), 7-column RTL grid, details card with `Ctrl+C`/copy button & measured wrapped events, and interactive Converter view supporting direct typing of Jalali/Gregorian dates.
