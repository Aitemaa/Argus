//! `%APPDATA%\Argus\config.toml` schema. Every field has a default so partial files work.

use serde::{Deserialize, Serialize};

use crate::hotkey::Hotkey;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub hotkeys: HotkeysConfig,
    pub capture: CaptureConfig,
    pub save: SaveConfig,
    pub ocr: OcrConfig,
    pub ui: UiConfig,
}

/// Which palette the overlay and toasts use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// Follow the Windows "app mode" (light / dark) setting.
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UiConfig {
    pub theme: ThemeMode,
}

/// One of the four configurable global capture hotkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeySlot {
    Region,
    Ocr,
    Fullscreen,
    ActiveWindow,
}

impl HotkeySlot {
    pub const ALL: [HotkeySlot; 4] = [
        HotkeySlot::Region,
        HotkeySlot::Ocr,
        HotkeySlot::Fullscreen,
        HotkeySlot::ActiveWindow,
    ];

    pub const fn index(self) -> usize {
        match self {
            HotkeySlot::Region => 0,
            HotkeySlot::Ocr => 1,
            HotkeySlot::Fullscreen => 2,
            HotkeySlot::ActiveWindow => 3,
        }
    }

    /// TOML key under `[hotkeys]` and CLI action name.
    pub const fn key(self) -> &'static str {
        match self {
            HotkeySlot::Region => "region",
            HotkeySlot::Ocr => "ocr",
            HotkeySlot::Fullscreen => "fullscreen",
            HotkeySlot::ActiveWindow => "active_window",
        }
    }

    /// Human-readable label for UI and messages.
    pub const fn label(self) -> &'static str {
        match self {
            HotkeySlot::Region => "Region capture",
            HotkeySlot::Ocr => "OCR text",
            HotkeySlot::Fullscreen => "Fullscreen",
            HotkeySlot::ActiveWindow => "Active window",
        }
    }

    /// Parse a CLI/config slot name (case-insensitive, accepts `"window"` and `"active-window"`).
    pub fn from_name(s: &str) -> Option<HotkeySlot> {
        match s.trim().to_ascii_lowercase().as_str() {
            "region" => Some(HotkeySlot::Region),
            "ocr" => Some(HotkeySlot::Ocr),
            "fullscreen" => Some(HotkeySlot::Fullscreen),
            "active_window" | "active-window" | "window" => Some(HotkeySlot::ActiveWindow),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeysConfig {
    pub region: String,
    pub ocr: String,
    pub fullscreen: String,
    pub active_window: String,
}

impl HotkeysConfig {
    pub fn get(&self, slot: HotkeySlot) -> &str {
        match slot {
            HotkeySlot::Region => &self.region,
            HotkeySlot::Ocr => &self.ocr,
            HotkeySlot::Fullscreen => &self.fullscreen,
            HotkeySlot::ActiveWindow => &self.active_window,
        }
    }

    pub fn set(&mut self, slot: HotkeySlot, value: impl Into<String>) {
        let v = value.into();
        match slot {
            HotkeySlot::Region => self.region = v,
            HotkeySlot::Ocr => self.ocr = v,
            HotkeySlot::Fullscreen => self.fullscreen = v,
            HotkeySlot::ActiveWindow => self.active_window = v,
        }
    }

    /// Validate all hotkey strings; returns human-readable problems (empty = OK).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut parsed: Vec<(HotkeySlot, Hotkey)> = Vec::new();
        for slot in HotkeySlot::ALL {
            let name = format!("hotkeys.{}", slot.key());
            match Hotkey::parse(self.get(slot)) {
                Ok(hk) => {
                    if let Some((other, _)) = parsed.iter().find(|(_, o)| *o == hk) {
                        problems.push(format!(
                            "{name} and hotkeys.{} use the same hotkey ({})",
                            other.key(),
                            hk.display()
                        ));
                    }
                    parsed.push((slot, hk));
                }
                Err(e) => problems.push(format!("{name}: {e}")),
            }
        }
        problems
    }

    /// Per-slot conflict/invalid flags and the first user-facing message (if any).
    pub fn conflicts(&self) -> ([bool; 4], Option<String>) {
        let mut bad = [false; 4];
        let mut msg = None;
        let mut parsed: Vec<(HotkeySlot, Hotkey)> = Vec::new();
        for slot in HotkeySlot::ALL {
            match Hotkey::parse(self.get(slot)) {
                Ok(hk) => {
                    if let Some((other, _)) = parsed.iter().find(|(_, o)| *o == hk) {
                        bad[slot.index()] = true;
                        bad[other.index()] = true;
                        if msg.is_none() {
                            msg = Some(format!(
                                "{} and {} use the same hotkey ({}).",
                                other.label(),
                                slot.label(),
                                hk.display()
                            ));
                        }
                    }
                    parsed.push((slot, hk));
                }
                Err(e) => {
                    bad[slot.index()] = true;
                    if msg.is_none() {
                        msg = Some(format!("{}: {e}", slot.label()));
                    }
                }
            }
        }
        (bad, msg)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DefaultAction {
    #[default]
    Annotate,
    InstantCopy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    pub default_action: DefaultAction,
    pub show_magnifier: bool,
    pub window_snap: bool,
    pub play_sound: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    #[default]
    Png,
    Jpeg,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveConfig {
    pub auto_save: bool,
    /// May contain `%ENV%` variables; expand with [`crate::template::expand_env`].
    pub directory: String,
    pub filename_template: String,
    pub format: ImageFormat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OcrConfig {
    /// `"auto"` = Windows user-profile languages; otherwise a BCP-47 tag like `"en-US"`.
    pub language: String,
    pub copy_notification: bool,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            region: "Ctrl+Shift+S".into(),
            ocr: "Ctrl+Shift+O".into(),
            fullscreen: "Ctrl+Shift+F".into(),
            active_window: "Ctrl+Shift+A".into(),
        }
    }
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            default_action: DefaultAction::Annotate,
            show_magnifier: true,
            window_snap: true,
            play_sound: false,
        }
    }
}

impl Default for SaveConfig {
    fn default() -> Self {
        Self {
            auto_save: false,
            directory: "%USERPROFILE%\\Pictures\\Argus".into(),
            filename_template: "Argus_{YYYY-MM-DD}_{HH-mm-ss}".into(),
            format: ImageFormat::Png,
        }
    }
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            copy_notification: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "config error: {}", self.0)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Parse TOML. Unknown keys are ignored; missing keys take defaults.
    pub fn parse(s: &str) -> Result<Config, ConfigError> {
        toml::from_str(s).map_err(|e| ConfigError(e.to_string()))
    }
    /// Commented default config file written on first run (must round-trip through `parse`
    /// to `Config::default()`).
    pub fn default_toml() -> &'static str {
        DEFAULT_TOML
    }
    /// Validate hotkey strings; returns human-readable problems (empty = OK).
    pub fn validate(&self) -> Vec<String> {
        self.hotkeys.validate()
    }
}

/// Update (or insert) the `[hotkeys]` section in an existing `config.toml` string while
/// preserving all user comments, blank lines, line endings, and other sections.
pub fn update_hotkeys_toml(existing: &str, hotkeys: &HotkeysConfig) -> String {
    let eol = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let text = existing.trim_start_matches('\u{feff}');
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();

    let mut written = [false; 4];
    let mut in_hotkeys = false;
    let mut found_section = false;
    let mut insert_at = lines.len();

    for (idx, line) in lines.iter_mut().enumerate() {
        let trimmed = line.trim();
        if let Some(sec) = parse_section_header(trimmed) {
            if in_hotkeys {
                in_hotkeys = false;
            }
            if sec == "hotkeys" && !found_section {
                found_section = true;
                in_hotkeys = true;
                insert_at = idx + 1;
            }
            continue;
        }
        if !in_hotkeys {
            continue;
        }
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            insert_at = idx + 1;
            if let Some((indent, key, comment)) = parse_assignment(line)
                && let Some(slot) = HotkeySlot::ALL.iter().copied().find(|s| s.key() == key)
            {
                let escaped = escape_toml_string(hotkeys.get(slot));
                *line = format!("{indent}{key} = \"{escaped}\"{comment}");
                written[slot.index()] = true;
            }
        }
    }

    if found_section {
        let missing: Vec<String> = HotkeySlot::ALL
            .iter()
            .copied()
            .filter(|s| !written[s.index()])
            .map(|s| format!("{} = \"{}\"", s.key(), escape_toml_string(hotkeys.get(s))))
            .collect();
        if !missing.is_empty() {
            lines.splice(insert_at..insert_at, missing);
        }
    } else {
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push("[hotkeys]".to_string());
        for slot in HotkeySlot::ALL {
            lines.push(format!(
                "{} = \"{}\"",
                slot.key(),
                escape_toml_string(hotkeys.get(slot))
            ));
        }
    }

    let mut out = lines.join(eol);
    out.push_str(eol);
    out
}

fn parse_section_header(trimmed: &str) -> Option<&str> {
    let rest = trimmed.strip_prefix('[')?;
    if rest.starts_with('[') {
        return None; // [[array-of-tables]]
    }
    let close = rest.find(']')?;
    let after = rest[close + 1..].trim();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    Some(rest[..close].trim())
}

/// Parse `indent + key = value + trailing_comment` for simple bare keys.
fn parse_assignment(line: &str) -> Option<(&str, &str, &str)> {
    let trimmed = line.trim_start();
    let indent_len = line.len() - trimmed.len();
    let indent = &line[..indent_len];
    let eq = trimmed.find('=')?;
    let key = trimmed[..eq].trim();
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let rhs = &trimmed[eq + 1..];
    let comment = trailing_comment(rhs);
    Some((indent, key, comment))
}

/// Return any `# ...` comment (including preceding whitespace) outside quoted strings.
fn trailing_comment(rhs: &str) -> &str {
    let bytes = rhs.as_bytes();
    let mut i = 0;
    let mut in_double = false;
    let mut in_single = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'#' => {
                    let mut start = i;
                    while start > 0 && matches!(bytes[start - 1], b' ' | b'\t') {
                        start -= 1;
                    }
                    return &rhs[start..];
                }
                _ => {}
            }
        }
        i += 1;
    }
    ""
}

fn escape_toml_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

const DEFAULT_TOML: &str = r#"# Argus Snap configuration. Delete a line to fall back to its default.

[hotkeys]
region = "Ctrl+Shift+S"
ocr = "Ctrl+Shift+O"
fullscreen = "Ctrl+Shift+F"
active_window = "Ctrl+Shift+A"

[capture]
# "annotate" (show floating toolbar) | "instant_copy" (copy immediately on release)
default_action = "annotate"
show_magnifier = true
window_snap = true
play_sound = false

[save]
auto_save = false
directory = "%USERPROFILE%\\Pictures\\Argus"
filename_template = "Argus_{YYYY-MM-DD}_{HH-mm-ss}"
format = "png" # png | jpeg

[ocr]
# "auto" uses Windows user profile languages; or BCP-47 tag e.g. "en-US", "ja"
language = "auto"
copy_notification = true

[ui]
# "system" follows the Windows app mode (light/dark) | "dark" | "light"
theme = "system"
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_toml_round_trips() {
        assert_eq!(
            Config::parse(Config::default_toml()).unwrap(),
            Config::default()
        );
        assert!(Config::default_toml().contains('#'));
        assert_eq!(
            Config::default().save.directory,
            "%USERPROFILE%\\Pictures\\Argus"
        );
    }

    #[test]
    fn defaults_match_prd() {
        let c = Config::default();
        assert_eq!(c.hotkeys.region, "Ctrl+Shift+S");
        assert_eq!(c.hotkeys.active_window, "Ctrl+Shift+A");
        assert_eq!(c.capture.default_action, DefaultAction::Annotate);
        assert!(c.capture.show_magnifier && c.capture.window_snap && !c.capture.play_sound);
        assert!(!c.save.auto_save);
        assert_eq!(c.save.filename_template, "Argus_{YYYY-MM-DD}_{HH-mm-ss}");
        assert_eq!(c.save.format.extension(), "png");
        assert_eq!(ImageFormat::Jpeg.extension(), "jpg");
        assert_eq!(c.ocr.language, "auto");
        assert!(c.ocr.copy_notification);
        assert_eq!(c.ui.theme, ThemeMode::System);
        assert!(c.validate().is_empty());
    }

    #[test]
    fn partial_and_empty_files_keep_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        let c =
            Config::parse("[hotkeys]\nregion = \"Ctrl+Alt+X\"\n[ocr]\nlanguage = \"ja\"").unwrap();
        assert_eq!(c.hotkeys.region, "Ctrl+Alt+X");
        assert_eq!(c.hotkeys.ocr, "Ctrl+Shift+O");
        assert_eq!(c.ocr.language, "ja");
        assert!(c.ocr.copy_notification);
        assert_eq!(c.save, SaveConfig::default());
    }

    #[test]
    fn unknown_keys_ignored() {
        let c = Config::parse(
            "future = 1\n[capture]\nplay_sound = true\nwhatever = \"x\"\n[extra]\na = 1",
        )
        .unwrap();
        assert!(c.capture.play_sound);
        assert!(c.capture.window_snap);
    }

    #[test]
    fn enums_parse() {
        let c = Config::parse("[capture]\ndefault_action = \"instant_copy\"\n[save]\nformat = \"jpeg\"\nauto_save = true").unwrap();
        assert_eq!(c.capture.default_action, DefaultAction::InstantCopy);
        assert_eq!(c.save.format, ImageFormat::Jpeg);
        assert!(c.save.auto_save);
        assert!(Config::parse("[capture]\ndefault_action = \"bogus\"").is_err());
        let c = Config::parse("[ui]\ntheme = \"light\"").unwrap();
        assert_eq!(c.ui.theme, ThemeMode::Light);
        let c = Config::parse("[ui]\ntheme = \"dark\"").unwrap();
        assert_eq!(c.ui.theme, ThemeMode::Dark);
        assert!(Config::parse("[ui]\ntheme = \"neon\"").is_err());
    }

    #[test]
    fn invalid_toml_errors() {
        let e = Config::parse("[hotkeys\nregion =").unwrap_err();
        assert!(e.to_string().starts_with("config error:"));
        assert!(Config::parse("[capture]\nshow_magnifier = \"yes\"").is_err());
    }

    #[test]
    fn validate_reports_bad_and_duplicates() {
        let mut c = Config::default();
        c.hotkeys.ocr = "Ctrl+Shift".into();
        c.hotkeys.fullscreen = "ctrl+shift+s".into();
        let p = c.validate();
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p.iter().any(|m| m.contains("hotkeys.ocr")));
        assert!(
            p.iter()
                .any(|m| m.contains("hotkeys.fullscreen") && m.contains("hotkeys.region"))
        );
    }

    #[test]
    fn slot_helpers_and_conflicts() {
        assert_eq!(HotkeySlot::from_name("region"), Some(HotkeySlot::Region));
        assert_eq!(HotkeySlot::from_name("OCR"), Some(HotkeySlot::Ocr));
        assert_eq!(
            HotkeySlot::from_name("window"),
            Some(HotkeySlot::ActiveWindow)
        );
        assert_eq!(
            HotkeySlot::from_name("active-window"),
            Some(HotkeySlot::ActiveWindow)
        );
        assert_eq!(HotkeySlot::from_name("bogus"), None);

        let mut h = HotkeysConfig::default();
        assert_eq!(h.conflicts(), ([false; 4], None));
        h.set(HotkeySlot::Ocr, "ctrl+shift+s");
        let (bad, msg) = h.conflicts();
        assert_eq!(bad, [true, true, false, false]);
        assert!(msg.unwrap().contains("Region capture"));
    }

    #[test]
    fn update_hotkeys_preserves_comments_and_other_sections() {
        let hk = HotkeysConfig {
            region: "Alt+S".into(),
            ocr: "PrintScreen".into(),
            ..HotkeysConfig::default()
        };

        let updated = update_hotkeys_toml(Config::default_toml(), &hk);
        assert!(updated.contains("# Argus Snap configuration."));
        assert!(updated.contains("[capture]"));
        assert!(updated.contains("format = \"png\" # png | jpeg"));
        let parsed = Config::parse(&updated).unwrap();
        assert_eq!(parsed.hotkeys, hk);
        assert_eq!(parsed.capture, CaptureConfig::default());
        assert_eq!(parsed.save, SaveConfig::default());
    }

    #[test]
    fn update_hotkeys_inserts_missing_keys_and_missing_section() {
        let hk = HotkeysConfig {
            region: "Alt+1".into(),
            ocr: "Alt+2".into(),
            fullscreen: "Alt+3".into(),
            active_window: "Alt+4".into(),
        };

        // Partial [hotkeys] section with inline comment and CRLF
        let partial =
            "[hotkeys]\r\nregion = \"Ctrl+Shift+S\" # custom\r\n\r\n[ui]\r\ntheme = \"dark\"\r\n";
        let out = update_hotkeys_toml(partial, &hk);
        assert!(out.contains("region = \"Alt+1\" # custom\r\n"));
        assert!(out.contains("ocr = \"Alt+2\"\r\n"));
        assert!(out.contains("[ui]\r\ntheme = \"dark\"\r\n"));
        let parsed = Config::parse(&out).unwrap();
        assert_eq!(parsed.hotkeys, hk);
        assert_eq!(parsed.ui.theme, ThemeMode::Dark);

        // File without [hotkeys] at all (e.g. Linux default config)
        let no_hk = "# header\n[ui]\ntheme = \"light\"\n";
        let out2 = update_hotkeys_toml(no_hk, &hk);
        assert!(out2.contains("# header\n[ui]\ntheme = \"light\"\n\n[hotkeys]\n"));
        let parsed2 = Config::parse(&out2).unwrap();
        assert_eq!(parsed2.hotkeys, hk);
        assert_eq!(parsed2.ui.theme, ThemeMode::Light);

        // Empty file
        let out3 = update_hotkeys_toml("", &hk);
        assert_eq!(Config::parse(&out3).unwrap().hotkeys, hk);
    }
}
