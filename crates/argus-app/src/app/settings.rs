//! config.toml loading, change detection (mtime compared lazily, no watcher/timer) and hotkeys.

use std::path::PathBuf;
use std::time::SystemTime;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};

use argus_core::{Config, Hotkey, HotkeySlot, HotkeysConfig};
use argus_ui::toast::{Toast, ToastKind};

use super::{toast_host, tray, with};

pub const HK_REGION: i32 = 1;
pub const HK_OCR: i32 = 2;
pub const HK_FULLSCREEN: i32 = 3;
pub const HK_WINDOW: i32 = 4;

fn path() -> Option<PathBuf> {
    argus_win::paths::config_path().ok()
}

fn mtime() -> Option<SystemTime> {
    std::fs::metadata(path()?).ok()?.modified().ok()
}

/// Read + parse the config. A missing file yields defaults (and is created when `write_default`).
fn read(write_default: bool) -> Result<Config, String> {
    let p = path().ok_or("cannot locate %APPDATA%")?;
    if !p.exists() {
        if write_default {
            let _ = std::fs::write(&p, Config::default_toml());
        }
        return Ok(Config::default());
    }
    let text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
    Config::parse(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

/// CLI: best-effort config (never writes, never fails).
pub fn load_quiet() -> Config {
    read(false).unwrap_or_default()
}

/// Daemon startup: load (creating the default file), bind hotkeys, report problems.
pub fn init(hwnd: HWND) {
    let mut errs = Vec::new();
    match read(true) {
        Ok(c) => with(|a| a.cfg = c),
        Err(e) => errs.push(("Config error — using defaults", e)),
    }
    with(|a| a.cfg_mtime = mtime());
    apply(hwnd, &mut errs);
    report(errs, false);
}

/// Reload when the file changed since the last load (called before every trigger).
pub fn check_reload() {
    if mtime() != with(|a| a.cfg_mtime) {
        reload(false);
    }
}

pub fn reload(explicit: bool) {
    let mut errs = Vec::new();
    match read(false) {
        Ok(c) => with(|a| a.cfg = c),
        Err(e) => errs.push(("Config error — keeping previous", e)),
    }
    with(|a| a.cfg_mtime = mtime());
    let hwnd = with(|a| a.hwnd);
    apply(hwnd, &mut errs);
    tray::update_tip();
    report(errs, explicit);
}

fn report(errs: Vec<(&'static str, String)>, announce: bool) {
    if let Some((title, body)) = errs.into_iter().next() {
        let body: String = body.lines().next().unwrap_or("").chars().take(90).collect();
        toast_host::show(
            Toast {
                kind: ToastKind::Error,
                title: title.into(),
                body,
            },
            Default::default(),
            None,
        );
    } else if announce {
        toast_host::show(
            Toast {
                kind: ToastKind::Info,
                title: "Config reloaded".into(),
                body: String::new(),
            },
            Default::default(),
            None,
        );
    }
}

/// (Re)bind all hotkeys for the current config; push problems into `errs`.
fn apply(hwnd: HWND, errs: &mut Vec<(&'static str, String)>) {
    let cfg = super::cfg();
    for p in cfg.validate() {
        errs.push(("Invalid hotkey in config", p));
    }
    let list = [
        (HK_REGION, "region", &cfg.hotkeys.region),
        (HK_OCR, "ocr", &cfg.hotkeys.ocr),
        (HK_FULLSCREEN, "fullscreen", &cfg.hotkeys.fullscreen),
        (HK_WINDOW, "active window", &cfg.hotkeys.active_window),
    ];
    let mut taken = Vec::new();
    for (id, name, s) in list {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), id);
        }
        let Ok(h) = Hotkey::parse(s) else { continue };
        let mut m = MOD_NOREPEAT;
        for (on, flag) in [
            (h.ctrl, MOD_CONTROL),
            (h.shift, MOD_SHIFT),
            (h.alt, MOD_ALT),
            (h.win, MOD_WIN),
        ] {
            if on {
                m |= flag;
            }
        }
        if unsafe { RegisterHotKey(Some(hwnd), id, HOT_KEY_MODIFIERS(m.0), h.vk as u32) }.is_err() {
            taken.push(format!("{} ({name})", h.display()));
        }
    }
    if !taken.is_empty() {
        errs.push(("Hotkey unavailable (already in use)", taken.join(", ")));
    }
}

fn slot_id(slot: HotkeySlot) -> i32 {
    match slot {
        HotkeySlot::Region => HK_REGION,
        HotkeySlot::Ocr => HK_OCR,
        HotkeySlot::Fullscreen => HK_FULLSCREEN,
        HotkeySlot::ActiveWindow => HK_WINDOW,
    }
}

fn register_one(hwnd: HWND, slot: HotkeySlot, h: Hotkey) -> bool {
    let mut m = MOD_NOREPEAT;
    for (on, flag) in [
        (h.ctrl, MOD_CONTROL),
        (h.shift, MOD_SHIFT),
        (h.alt, MOD_ALT),
        (h.win, MOD_WIN),
    ] {
        if on {
            m |= flag;
        }
    }
    unsafe {
        RegisterHotKey(
            Some(hwnd),
            slot_id(slot),
            HOT_KEY_MODIFIERS(m.0),
            h.vk as u32,
        )
    }
    .is_ok()
}

/// Re-register the currently active config hotkeys silently (used after recording ends).
pub fn reapply_current(hwnd: HWND) {
    let mut errs = Vec::new();
    apply(hwnd, &mut errs);
}

/// Write `hotkeys` into `%APPDATA%\Argus\config.toml` while preserving comments and other keys.
pub fn write_hotkeys_file(hotkeys: &HotkeysConfig) -> Result<(), String> {
    let p = path().ok_or("cannot locate %APPDATA%")?;
    let existing = if p.exists() {
        std::fs::read_to_string(&p).map_err(|e| e.to_string())?
    } else {
        Config::default_toml().to_string()
    };
    let updated = argus_core::config::update_hotkeys_toml(&existing, hotkeys);
    std::fs::write(&p, updated).map_err(|e| e.to_string())
}

/// Test-register `hotkeys` (when running inside the daemon), save to `config.toml`, and update
/// in-memory config + tray tooltip. On OS conflict, restores previous hotkeys and returns a
/// human-readable error plus the conflicting slot mask.
pub fn save_hotkeys(
    daemon_hwnd: Option<HWND>,
    hotkeys: &HotkeysConfig,
) -> Result<(), (String, [bool; 4])> {
    let (bad, msg) = hotkeys.conflicts();
    if let Some(m) = msg {
        return Err((m, bad));
    }

    if let Some(hwnd) = daemon_hwnd {
        unregister_all(hwnd);
        let mut failed = [false; 4];
        let mut taken = Vec::new();
        for slot in HotkeySlot::ALL {
            let Ok(h) = Hotkey::parse(hotkeys.get(slot)) else {
                failed[slot.index()] = true;
                continue;
            };
            if !register_one(hwnd, slot, h) {
                failed[slot.index()] = true;
                taken.push(format!("{} ({})", h.display(), slot.label()));
            }
        }
        if !taken.is_empty() {
            reapply_current(hwnd);
            return Err((
                format!("Already in use by another app: {}", taken.join(", ")),
                failed,
            ));
        }
    }

    if let Err(e) = write_hotkeys_file(hotkeys) {
        if let Some(hwnd) = daemon_hwnd {
            reapply_current(hwnd);
        }
        return Err((format!("Could not save config: {e}"), [false; 4]));
    }

    with(|a| {
        a.cfg.hotkeys = hotkeys.clone();
        a.cfg_mtime = mtime();
    });
    if daemon_hwnd.is_some() {
        tray::update_tip();
    }
    Ok(())
}

pub fn unregister_all(hwnd: HWND) {
    for id in [HK_REGION, HK_OCR, HK_FULLSCREEN, HK_WINDOW] {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), id);
        }
    }
}
