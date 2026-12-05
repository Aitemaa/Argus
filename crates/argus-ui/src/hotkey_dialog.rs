//! Pure-Rust interactive Hotkeys dialog: state machine + `tiny-skia` CPU renderer.
//!
//! Styled with the K·A·R·E·L·I suite palette ([`Palette`]) and embedded Archivo typeface.
//! Platform hosts (`argus-app` on Windows / Linux) forward pointer and virtual-key events into
//! [`HotkeyDialog::handle`] and blit [`HotkeyDialog::render`] (opaque BGRA8).

use argus_core::{Hotkey, HotkeySlot, HotkeysConfig, Image, Point, Rect, Rgba};
use tiny_skia::{LineCap, PathBuilder, Pixmap, Stroke, Transform};

use crate::brand;
use crate::canvas::{
    fill_circle, fill_rect_px, fill_rrect, paint, sk_color, stroke_rect_px, stroke_rrect,
};
use crate::font::Font;
use crate::overlay::CursorKind;
use crate::theme::{Palette, RADIUS_FIELD, mix};

/// Logical dialog width and height (scaled by monitor DPI factor).
pub const DIALOG_W: f32 = 456.0;
pub const DIALOG_H: f32 = 382.0;

const HEADER_H: f32 = 56.0;
const PAD_X: f32 = 20.0;
const ROWS_TOP: f32 = 68.0;
const ROW_H: f32 = 48.0;
const ROW_GAP: f32 = 4.0;
const PILL_W: f32 = 172.0;
const PILL_H: f32 = 32.0;
const STATUS_Y: f32 = 282.0;
const STATUS_H: f32 = 30.0;
const FOOTER_Y: f32 = 320.0;
const BTN_H: f32 = 34.0;
const BTN_Y: f32 = 334.0;

/// Platform-neutral input event for [`HotkeyDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogInput {
    PointerMove(Point),
    PointerLeave,
    MouseDown(Point),
    MouseUp(Point),
    /// Key press using Windows virtual-key codes (the same VK space as [`Hotkey`]).
    KeyDown {
        vk: u16,
        ctrl: bool,
        shift: bool,
        alt: bool,
        win: bool,
    },
    /// Modifier key state changed (e.g. a modifier was released while recording).
    ModsChanged {
        ctrl: bool,
        shift: bool,
        alt: bool,
        win: bool,
    },
}

/// Side effect returned by [`HotkeyDialog::handle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogAction {
    None,
    /// Recording started (`true`) or stopped (`false`). Hosts should suspend global hotkeys
    /// while recording so existing Argus shortcuts can be pressed directly.
    RecordingChanged(bool),
    /// User confirmed valid hotkeys.
    Save(HotkeysConfig),
    /// User closed or cancelled the dialog.
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Close,
    Slot(HotkeySlot),
    Reset,
    Cancel,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusTarget {
    Slot(HotkeySlot),
    Reset,
    Cancel,
    Save,
}

impl FocusTarget {
    const ORDER: [FocusTarget; 7] = [
        FocusTarget::Slot(HotkeySlot::Region),
        FocusTarget::Slot(HotkeySlot::Ocr),
        FocusTarget::Slot(HotkeySlot::Fullscreen),
        FocusTarget::Slot(HotkeySlot::ActiveWindow),
        FocusTarget::Reset,
        FocusTarget::Cancel,
        FocusTarget::Save,
    ];

    fn step(self, delta: isize) -> FocusTarget {
        let idx = Self::ORDER.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let n = Self::ORDER.len() as isize;
        Self::ORDER[(idx + delta).rem_euclid(n) as usize]
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LiveMods {
    ctrl: bool,
    shift: bool,
    alt: bool,
    win: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Idle,
    Recording,
    Hint(String),
    Error(String),
}

struct Layout {
    w: i32,
    h: i32,
    header: Rect,
    close: Rect,
    rows: [Rect; 4],
    pills: [Rect; 4],
    reset: Rect,
    cancel: Rect,
    save: Rect,
}

fn px(v: f32, s: f32) -> i32 {
    (v * s).round() as i32
}

fn layout(s: f32) -> Layout {
    let w = px(DIALOG_W, s).max(1);
    let h = px(DIALOG_H, s).max(1);
    let header_h = px(HEADER_H, s);
    let pad_x = px(PAD_X, s);
    let row_inset = px(10.0, s);
    let close_sz = px(28.0, s);
    let close = Rect::new(
        w - pad_x - close_sz,
        (header_h - close_sz) / 2,
        close_sz,
        close_sz,
    );

    let row_x = pad_x - row_inset;
    let row_w = w - 2 * row_x;
    let row_h = px(ROW_H, s);
    let row_step = px(ROW_H + ROW_GAP, s);
    let pill_w = px(PILL_W, s);
    let pill_h = px(PILL_H, s);
    let pill_x = w - pad_x - pill_w;

    let mut rows = [Rect::new(0, 0, 0, 0); 4];
    let mut pills = [Rect::new(0, 0, 0, 0); 4];
    for i in 0..4 {
        let ry = px(ROWS_TOP, s) + i as i32 * row_step;
        rows[i] = Rect::new(row_x, ry, row_w, row_h);
        pills[i] = Rect::new(pill_x, ry + (row_h - pill_h) / 2, pill_w, pill_h);
    }

    let btn_y = px(BTN_Y, s);
    let btn_h = px(BTN_H, s);
    let reset_w = px(124.0, s);
    let cancel_w = px(82.0, s);
    let save_w = px(86.0, s);
    let gap = px(10.0, s);

    let reset = Rect::new(pad_x, btn_y, reset_w, btn_h);
    let save = Rect::new(w - pad_x - save_w, btn_y, save_w, btn_h);
    let cancel = Rect::new(save.x - gap - cancel_w, btn_y, cancel_w, btn_h);

    Layout {
        w,
        h,
        header: Rect::new(0, 0, w, header_h),
        close,
        rows,
        pills,
        reset,
        cancel,
        save,
    }
}

fn slot_subtitle(slot: HotkeySlot) -> &'static str {
    match slot {
        HotkeySlot::Region => "Freeze screen, drag & annotate",
        HotkeySlot::Ocr => "Extract text from a region",
        HotkeySlot::Fullscreen => "Capture monitor under cursor",
        HotkeySlot::ActiveWindow => "Capture focused window",
    }
}

/// Interactive hotkey editor dialog state and renderer.
pub struct HotkeyDialog {
    hotkeys: HotkeysConfig,
    font: Font,
    palette: Palette,
    scale: f32,
    recording: Option<HotkeySlot>,
    live_mods: LiveMods,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    focus: Option<FocusTarget>,
    conflicts: [bool; 4],
    validation_error: Option<String>,
    external_conflicts: [bool; 4],
    external_error: Option<String>,
    hint: Option<String>,
    dirty: bool,
    surface: Image,
}

impl HotkeyDialog {
    pub fn new(initial: HotkeysConfig, font: Font, palette: Palette, scale: f32) -> Self {
        let scale = scale.clamp(1.0, 4.0);
        let (conflicts, validation_error) = initial.conflicts();
        let l = layout(scale);
        Self {
            hotkeys: initial,
            font,
            palette,
            scale,
            recording: None,
            live_mods: LiveMods::default(),
            hover: None,
            pressed: None,
            focus: None,
            conflicts,
            validation_error,
            external_conflicts: [false; 4],
            external_error: None,
            hint: None,
            dirty: true,
            surface: Image::new(l.w as u32, l.h as u32),
        }
    }

    pub fn size_px(&self) -> (u32, u32) {
        let l = layout(self.scale);
        (l.w as u32, l.h as u32)
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn set_scale(&mut self, scale: f32) {
        let scale = scale.clamp(1.0, 4.0);
        if (self.scale - scale).abs() > 0.01 {
            self.scale = scale;
            self.dirty = true;
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn hotkeys(&self) -> &HotkeysConfig {
        &self.hotkeys
    }

    pub fn can_save(&self) -> bool {
        self.validation_error.is_none()
    }

    pub fn is_default(&self) -> bool {
        self.hotkeys == HotkeysConfig::default()
    }

    /// True if `pt` (client physical px) lies in the draggable header strip (excluding close).
    pub fn is_drag_region(&self, pt: Point) -> bool {
        let l = layout(self.scale);
        l.header.contains(pt) && !l.close.contains(pt)
    }

    pub fn cursor(&self) -> CursorKind {
        match self.hover {
            Some(Hit::Reset) if self.is_default() => CursorKind::Arrow,
            Some(Hit::Save) if !self.can_save() => CursorKind::Arrow,
            Some(_) => CursorKind::Hand,
            None => CursorKind::Arrow,
        }
    }

    /// Cancel an active recording (e.g. when the dialog loses window focus).
    /// Returns `true` if recording was active and stopped.
    pub fn cancel_recording(&mut self) -> bool {
        if self.recording.take().is_some() {
            self.live_mods = LiveMods::default();
            self.hint = None;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Show an OS-level error (e.g. another application already registered the hotkey).
    pub fn set_external_error(&mut self, msg: impl Into<String>, failed_slots: [bool; 4]) {
        self.external_error = Some(msg.into());
        self.external_conflicts = failed_slots;
        self.hint = None;
        self.dirty = true;
    }

    pub fn handle(&mut self, input: DialogInput) -> DialogAction {
        match input {
            DialogInput::PointerMove(pt) => {
                let hit = self.hit_test(pt);
                if hit != self.hover {
                    self.hover = hit;
                    self.dirty = true;
                }
                DialogAction::None
            }
            DialogInput::PointerLeave => {
                if self.hover.take().is_some() {
                    self.dirty = true;
                }
                DialogAction::None
            }
            DialogInput::MouseDown(pt) => {
                let hit = self.hit_test(pt);
                if hit != self.hover {
                    self.hover = hit;
                    self.dirty = true;
                }
                self.pressed = hit;
                if hit.is_some() {
                    self.dirty = true;
                }
                DialogAction::None
            }
            DialogInput::MouseUp(pt) => {
                let down = self.pressed.take();
                let up = self.hit_test(pt);
                self.hover = up;
                self.dirty = true;
                if down.is_some() && down == up {
                    self.activate_hit(up.unwrap())
                } else if down.is_none() && up.is_none() && self.cancel_recording() {
                    DialogAction::RecordingChanged(false)
                } else {
                    DialogAction::None
                }
            }
            DialogInput::ModsChanged {
                ctrl,
                shift,
                alt,
                win,
            } => {
                let m = LiveMods {
                    ctrl,
                    shift,
                    alt,
                    win,
                };
                if self.recording.is_some() && self.live_mods != m {
                    self.live_mods = m;
                    self.dirty = true;
                }
                DialogAction::None
            }
            DialogInput::KeyDown {
                vk,
                ctrl,
                shift,
                alt,
                win,
            } => self.handle_key(vk, ctrl, shift, alt, win),
        }
    }

    fn hit_test(&self, pt: Point) -> Option<Hit> {
        let l = layout(self.scale);
        if l.close.contains(pt) {
            return Some(Hit::Close);
        }
        for slot in HotkeySlot::ALL {
            if l.rows[slot.index()].contains(pt) {
                return Some(Hit::Slot(slot));
            }
        }
        if l.reset.contains(pt) {
            return Some(Hit::Reset);
        }
        if l.cancel.contains(pt) {
            return Some(Hit::Cancel);
        }
        if l.save.contains(pt) {
            return Some(Hit::Save);
        }
        None
    }

    fn activate_hit(&mut self, hit: Hit) -> DialogAction {
        match hit {
            Hit::Close | Hit::Cancel => {
                self.recording = None;
                self.live_mods = LiveMods::default();
                DialogAction::Cancel
            }
            Hit::Slot(slot) => {
                self.focus = Some(FocusTarget::Slot(slot));
                self.hint = None;
                self.external_error = None;
                self.external_conflicts = [false; 4];
                if self.recording == Some(slot) {
                    self.recording = None;
                    self.live_mods = LiveMods::default();
                    self.dirty = true;
                    DialogAction::RecordingChanged(false)
                } else {
                    let was_recording = self.recording.is_some();
                    self.recording = Some(slot);
                    self.live_mods = LiveMods::default();
                    self.dirty = true;
                    if was_recording {
                        DialogAction::None
                    } else {
                        DialogAction::RecordingChanged(true)
                    }
                }
            }
            Hit::Reset => {
                if self.is_default() {
                    return DialogAction::None;
                }
                let stopped = self.cancel_recording();
                self.hotkeys = HotkeysConfig::default();
                self.hint = None;
                self.external_error = None;
                self.external_conflicts = [false; 4];
                self.recompute_validation();
                self.dirty = true;
                if stopped {
                    DialogAction::RecordingChanged(false)
                } else {
                    DialogAction::None
                }
            }
            Hit::Save => {
                if !self.can_save() {
                    return DialogAction::None;
                }
                self.recording = None;
                self.live_mods = LiveMods::default();
                DialogAction::Save(self.hotkeys.clone())
            }
        }
    }

    fn handle_key(
        &mut self,
        vk: u16,
        ctrl: bool,
        shift: bool,
        alt: bool,
        win: bool,
    ) -> DialogAction {
        if let Some(slot) = self.recording {
            // Escape cancels recording without closing the dialog.
            if vk == 0x1B {
                self.cancel_recording();
                return DialogAction::RecordingChanged(false);
            }
            if Hotkey::is_modifier_vk(vk) {
                let m = LiveMods {
                    ctrl,
                    shift,
                    alt,
                    win,
                };
                if self.live_mods != m {
                    self.live_mods = m;
                    self.dirty = true;
                }
                return DialogAction::None;
            }
            let Some(hk) = Hotkey::from_vk(ctrl, shift, alt, win, vk) else {
                self.hint = Some("That key is not supported as a global hotkey.".into());
                self.dirty = true;
                return DialogAction::None;
            };
            if !hk.has_modifier() && !Hotkey::allows_unmodified(hk.vk) {
                self.hint =
                    Some("Add Ctrl, Shift, Alt, or Win (or use PrintScreen / F1–F24).".into());
                self.dirty = true;
                return DialogAction::None;
            }
            self.hotkeys.set(slot, hk.display());
            self.recording = None;
            self.live_mods = LiveMods::default();
            self.hint = None;
            self.external_error = None;
            self.external_conflicts = [false; 4];
            self.recompute_validation();
            self.dirty = true;
            return DialogAction::RecordingChanged(false);
        }

        match vk {
            0x1B => DialogAction::Cancel, // Escape
            0x09 => {
                // Tab / Shift+Tab
                let next = match self.focus {
                    Some(cur) => cur.step(if shift { -1 } else { 1 }),
                    None => {
                        if shift {
                            FocusTarget::Save
                        } else {
                            FocusTarget::Slot(HotkeySlot::Region)
                        }
                    }
                };
                self.focus = Some(next);
                self.dirty = true;
                DialogAction::None
            }
            0x26 => {
                // Up
                let next = match self.focus {
                    Some(FocusTarget::Slot(s)) => {
                        let i = (s.index() + 3) % 4;
                        FocusTarget::Slot(HotkeySlot::ALL[i])
                    }
                    _ => FocusTarget::Slot(HotkeySlot::ActiveWindow),
                };
                self.focus = Some(next);
                self.dirty = true;
                DialogAction::None
            }
            0x28 => {
                // Down
                let next = match self.focus {
                    Some(FocusTarget::Slot(s)) => {
                        let i = (s.index() + 1) % 4;
                        FocusTarget::Slot(HotkeySlot::ALL[i])
                    }
                    _ => FocusTarget::Slot(HotkeySlot::Region),
                };
                self.focus = Some(next);
                self.dirty = true;
                DialogAction::None
            }
            0x0D | 0x20 => {
                // Enter / Space
                match self.focus {
                    Some(FocusTarget::Slot(slot)) => self.activate_hit(Hit::Slot(slot)),
                    Some(FocusTarget::Reset) => self.activate_hit(Hit::Reset),
                    Some(FocusTarget::Cancel) => self.activate_hit(Hit::Cancel),
                    Some(FocusTarget::Save) => self.activate_hit(Hit::Save),
                    None if vk == 0x0D => self.activate_hit(Hit::Save),
                    None => DialogAction::None,
                }
            }
            _ => DialogAction::None,
        }
    }

    fn recompute_validation(&mut self) {
        let (conflicts, msg) = self.hotkeys.conflicts();
        self.conflicts = conflicts;
        self.validation_error = msg;
    }

    fn status(&self) -> Status {
        if let Some(msg) = &self.validation_error {
            Status::Error(msg.clone())
        } else if let Some(msg) = &self.external_error {
            Status::Error(msg.clone())
        } else if let Some(msg) = &self.hint {
            Status::Hint(msg.clone())
        } else if self.recording.is_some() {
            Status::Recording
        } else {
            Status::Idle
        }
    }

    /// Re-render if state changed and return the latest opaque BGRA8 frame.
    pub fn render(&mut self) -> &Image {
        if self.dirty {
            self.surface = self.draw();
            self.dirty = false;
        }
        &self.surface
    }

    /// Re-render only when dirty; returns `None` if nothing changed since the last call.
    pub fn paint(&mut self) -> Option<&Image> {
        if !self.dirty {
            return None;
        }
        self.surface = self.draw();
        self.dirty = false;
        Some(&self.surface)
    }

    fn draw(&self) -> Image {
        let s = self.scale;
        let p = &self.palette;
        let l = layout(s);
        let mut pm = Pixmap::new(l.w as u32, l.h as u32).expect("non-empty dialog");
        pm.fill(sk_color(p.panel));

        // ---- Header ----
        let icon_sz = px(28.0, s).max(16) as u32;
        let icon = brand::render_app_icon(icon_sz);
        let icon_x = px(PAD_X, s);
        let icon_y = (l.header.h - icon_sz as i32) / 2;
        composite_premul(&mut pm, &icon, icon_x, icon_y);

        let title_x = (icon_x + icon_sz as i32 + px(12.0, s)) as f32;
        let head = self.font.heading();
        let reg = self.font.regular();
        let med = self.font.medium();

        head.draw(&mut pm, "Hotkeys", title_x, 12.0 * s, 15.0 * s, p.text);
        reg.draw(
            &mut pm,
            "Global capture shortcuts",
            title_x,
            32.0 * s,
            11.5 * s,
            p.muted,
        );

        // Close button (×)
        let close_hover = self.hover == Some(Hit::Close);
        let close_pressed = self.pressed == Some(Hit::Close) && close_hover;
        if close_hover {
            let bg = if close_pressed {
                p.surface_2
            } else {
                p.surface
            };
            fill_rrect(&mut pm, l.close, (RADIUS_FIELD * 0.75) * s, bg);
        }
        draw_close_x(
            &mut pm,
            l.close,
            s,
            if close_hover { p.text } else { p.muted },
        );

        // Header bottom hairline
        fill_rect_px(&mut pm, Rect::new(0, l.header.bottom() - 1, l.w, 1), p.line);

        // ---- Hotkey Rows ----
        for slot in HotkeySlot::ALL {
            let idx = slot.index();
            let row = l.rows[idx];
            let pill = l.pills[idx];
            let is_rec = self.recording == Some(slot);
            let is_hover = self.hover == Some(Hit::Slot(slot));
            let is_focus = self.focus == Some(FocusTarget::Slot(slot));
            let is_err = self.conflicts[idx] || self.external_conflicts[idx];

            if is_rec {
                let tint = mix(p.red, p.panel, if p.is_dark { 0.10 } else { 0.06 });
                fill_rrect(&mut pm, row, RADIUS_FIELD * s, tint);
            } else if is_hover {
                let tint = mix(p.surface, p.panel, 0.55);
                fill_rrect(&mut pm, row, RADIUS_FIELD * s, tint);
            }

            let lx = px(PAD_X, s) as f32;
            med.draw(
                &mut pm,
                slot.label(),
                lx,
                row.y as f32 + 7.5 * s,
                13.0 * s,
                p.text,
            );
            reg.draw(
                &mut pm,
                slot_subtitle(slot),
                lx,
                row.y as f32 + 25.5 * s,
                11.0 * s,
                p.muted,
            );

            // Recorder pill
            let (pill_bg, border_col, border_w) = if is_rec {
                (
                    mix(p.red, p.panel, if p.is_dark { 0.18 } else { 0.10 }),
                    p.red,
                    (1.5 * s).max(1.5),
                )
            } else if is_err {
                (
                    mix(p.red_text, p.panel, if p.is_dark { 0.16 } else { 0.08 }),
                    p.red_text,
                    (1.5 * s).max(1.5),
                )
            } else if is_focus {
                (p.surface_2, p.focus, (1.5 * s).max(1.5))
            } else if is_hover {
                (p.surface_2, p.line_strong, 1.0)
            } else {
                (p.surface, p.line, 1.0)
            };

            let r = RADIUS_FIELD * s;
            fill_rrect(&mut pm, pill, r, pill_bg);
            stroke_rrect(&mut pm, pill, r, border_w, border_col);

            let (label_text, label_col) = if is_rec {
                let mods = Hotkey::format_modifiers(
                    self.live_mods.ctrl,
                    self.live_mods.shift,
                    self.live_mods.alt,
                    self.live_mods.win,
                );
                if mods.is_empty() {
                    ("Press keys...".to_string(), p.red_text)
                } else {
                    (format!("{mods}..."), p.text)
                }
            } else {
                let raw = self.hotkeys.get(slot);
                let shown = Hotkey::parse(raw).map_or_else(|_| raw.to_string(), |h| h.display());
                (shown, if is_err { p.red_text } else { p.text })
            };

            let pill_px = 12.5 * s;
            let (tw, th) = med.measure(&label_text, pill_px);
            let tx = pill.x as f32 + ((pill.w as f32 - tw) / 2.0).max(6.0 * s);
            let ty = pill.y as f32 + (pill.h as f32 - th) / 2.0;
            med.draw(&mut pm, &label_text, tx, ty, pill_px, label_col);
        }

        // ---- Status Strip ----
        let status_y = px(STATUS_Y, s);
        let status_h = px(STATUS_H, s);
        let status_px = 11.5 * s;
        let (_, sth) = reg.measure("Ag", status_px);
        let sty = status_y as f32 + (status_h as f32 - sth) / 2.0;
        let sx = px(PAD_X, s) as f32;
        let max_status_w = (l.w - 2 * px(PAD_X, s)) as f32;

        match self.status() {
            Status::Idle => {
                reg.draw(
                    &mut pm,
                    "Click any shortcut and press a new key combination.",
                    sx,
                    sty,
                    status_px,
                    p.muted,
                );
            }
            Status::Recording => {
                let dot_r = 3.2 * s;
                fill_circle(
                    &mut pm,
                    sx + dot_r,
                    status_y as f32 + status_h as f32 / 2.0,
                    dot_r,
                    p.red,
                );
                reg.draw(
                    &mut pm,
                    "Press a key combination now  ·  Esc cancels",
                    sx + dot_r * 2.0 + 7.0 * s,
                    sty,
                    status_px,
                    p.muted,
                );
            }
            Status::Hint(msg) => {
                let dot_r = 3.2 * s;
                fill_circle(
                    &mut pm,
                    sx + dot_r,
                    status_y as f32 + status_h as f32 / 2.0,
                    dot_r,
                    p.amber,
                );
                let text_x = sx + dot_r * 2.0 + 7.0 * s;
                let clipped = clip_text(&reg, &msg, status_px, max_status_w - (text_x - sx));
                reg.draw(&mut pm, &clipped, text_x, sty, status_px, p.amber);
            }
            Status::Error(msg) => {
                let dot_r = 3.2 * s;
                fill_circle(
                    &mut pm,
                    sx + dot_r,
                    status_y as f32 + status_h as f32 / 2.0,
                    dot_r,
                    p.red_text,
                );
                let text_x = sx + dot_r * 2.0 + 7.0 * s;
                let clipped = clip_text(&med, &msg, status_px, max_status_w - (text_x - sx));
                med.draw(&mut pm, &clipped, text_x, sty, status_px, p.red_text);
            }
        }

        // ---- Footer ----
        fill_rect_px(&mut pm, Rect::new(0, px(FOOTER_Y, s), l.w, 1), p.line);

        // Reset defaults
        let reset_enabled = !self.is_default();
        self.draw_secondary_button(
            &mut pm,
            l.reset,
            "Reset defaults",
            reset_enabled,
            self.hover == Some(Hit::Reset),
            self.pressed == Some(Hit::Reset),
            self.focus == Some(FocusTarget::Reset),
        );

        // Cancel
        self.draw_secondary_button(
            &mut pm,
            l.cancel,
            "Cancel",
            true,
            self.hover == Some(Hit::Cancel),
            self.pressed == Some(Hit::Cancel),
            self.focus == Some(FocusTarget::Cancel),
        );

        // Save (primary)
        let save_enabled = self.can_save();
        let save_hover = self.hover == Some(Hit::Save) && save_enabled;
        let save_pressed = self.pressed == Some(Hit::Save) && save_hover;
        let save_focus = self.focus == Some(FocusTarget::Save);
        let r = RADIUS_FIELD * s;
        let (bg, fg) = if !save_enabled {
            (p.surface, p.faint)
        } else if save_pressed {
            (mix(p.lit, p.panel, 0.80), p.on_lit)
        } else if save_hover {
            (mix(p.lit, p.panel, 0.90), p.on_lit)
        } else {
            (p.lit, p.on_lit)
        };
        fill_rrect(&mut pm, l.save, r, bg);
        if !save_enabled {
            stroke_rrect(&mut pm, l.save, r, 1.0, p.line);
        } else if save_focus {
            stroke_rrect(&mut pm, l.save, r, (1.5 * s).max(1.5), p.red);
        }
        let bpx = 12.5 * s;
        let (tw, th) = med.measure("Save", bpx);
        med.draw(
            &mut pm,
            "Save",
            l.save.x as f32 + (l.save.w as f32 - tw) / 2.0,
            l.save.y as f32 + (l.save.h as f32 - th) / 2.0,
            bpx,
            fg,
        );

        // Crisp 1 px window frame border
        stroke_rect_px(&mut pm, Rect::new(0, 0, l.w, l.h), 1, p.line_strong);

        crate::canvas::pixmap_to_image(pm)
    }

    fn draw_secondary_button(
        &self,
        pm: &mut Pixmap,
        rect: Rect,
        label: &str,
        enabled: bool,
        hovered: bool,
        pressed: bool,
        focused: bool,
    ) {
        let s = self.scale;
        let p = &self.palette;
        let r = RADIUS_FIELD * s;
        let (bg, border, bw, fg) = if !enabled {
            (p.panel, p.line, 1.0, p.faint)
        } else if pressed && hovered {
            (p.surface_2, p.line_strong, 1.0, p.text)
        } else if focused {
            (p.surface_2, p.focus, (1.5 * s).max(1.5), p.text)
        } else if hovered {
            (p.surface_2, p.line_strong, 1.0, p.text)
        } else {
            (p.surface, p.line, 1.0, p.text)
        };
        fill_rrect(pm, rect, r, bg);
        stroke_rrect(pm, rect, r, bw, border);
        let med = self.font.medium();
        let bpx = 12.5 * s;
        let (tw, th) = med.measure(label, bpx);
        med.draw(
            pm,
            label,
            rect.x as f32 + (rect.w as f32 - tw) / 2.0,
            rect.y as f32 + (rect.h as f32 - th) / 2.0,
            bpx,
            fg,
        );
    }
}

fn draw_close_x(pm: &mut Pixmap, rect: Rect, s: f32, color: Rgba) {
    let cx = rect.x as f32 + rect.w as f32 / 2.0;
    let cy = rect.y as f32 + rect.h as f32 / 2.0;
    let arm = 4.6 * s;
    let stroke = Stroke {
        width: (1.6 * s).max(1.4),
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    for (x0, y0, x1, y1) in [
        (cx - arm, cy - arm, cx + arm, cy + arm),
        (cx + arm, cy - arm, cx - arm, cy + arm),
    ] {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            pm.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
        }
    }
}

fn clip_text(font: &Font, text: &str, px: f32, max_w: f32) -> String {
    if font.measure(text, px).0 <= max_w {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let mut cand = out.clone();
        cand.push(ch);
        cand.push_str("...");
        if font.measure(&cand, px).0 > max_w {
            break;
        }
        out.push(ch);
    }
    out.push_str("...");
    out
}

/// Source-over composite a premultiplied BGRA [`Image`] onto an opaque BGRA [`Pixmap`].
fn composite_premul(dst: &mut Pixmap, src: &Image, dx: i32, dy: i32) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let sw = src.width as i32;
    let sh = src.height as i32;
    let ddata = dst.data_mut();
    for y in 0..sh {
        let ty = dy + y;
        if ty < 0 || ty >= dh {
            continue;
        }
        for x in 0..sw {
            let tx = dx + x;
            if tx < 0 || tx >= dw {
                continue;
            }
            let si = (y as usize * src.width as usize + x as usize) * 4;
            let s = &src.data[si..si + 4];
            let a = s[3] as u32;
            if a == 0 {
                continue;
            }
            let di = (ty as usize * dw as usize + tx as usize) * 4;
            let inv = 255 - a;
            for c in 0..3 {
                ddata[di + c] =
                    (s[c] as u32 + (ddata[di + c] as u32 * inv + 127) / 255).min(255) as u8;
            }
            ddata[di + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::test_font;

    fn make(scale: f32) -> HotkeyDialog {
        HotkeyDialog::new(
            HotkeysConfig::default(),
            test_font::load(),
            Palette::DARK,
            scale,
        )
    }

    fn click(d: &mut HotkeyDialog, pt: Point) -> DialogAction {
        d.handle(DialogInput::MouseDown(pt));
        d.handle(DialogInput::MouseUp(pt))
    }

    #[test]
    fn records_hotkey_and_saves() {
        let mut d = make(1.0);
        let l = layout(1.0);
        assert_eq!(
            click(&mut d, l.pills[0].center()),
            DialogAction::RecordingChanged(true)
        );
        assert!(d.is_recording());

        // Modifier alone keeps recording and previews modifiers
        assert_eq!(
            d.handle(DialogInput::KeyDown {
                vk: 0x11,
                ctrl: true,
                shift: false,
                alt: false,
                win: false,
            }),
            DialogAction::None
        );
        assert!(d.is_recording());

        // Bare letter is rejected with a hint
        assert_eq!(
            d.handle(DialogInput::KeyDown {
                vk: b'X' as u16,
                ctrl: false,
                shift: false,
                alt: false,
                win: false,
            }),
            DialogAction::None
        );
        assert!(d.is_recording());

        // Valid combo commits and leaves recording
        assert_eq!(
            d.handle(DialogInput::KeyDown {
                vk: b'X' as u16,
                ctrl: false,
                shift: false,
                alt: true,
                win: false,
            }),
            DialogAction::RecordingChanged(false)
        );
        assert!(!d.is_recording());
        assert_eq!(d.hotkeys().region, "Alt+X");

        // Save returns the updated config
        let DialogAction::Save(saved) = click(&mut d, l.save.center()) else {
            panic!("expected Save");
        };
        assert_eq!(saved.region, "Alt+X");
        assert_eq!(saved.ocr, "Ctrl+Shift+O");
    }

    #[test]
    fn printscreen_and_function_keys_work_unmodified() {
        let mut d = make(1.0);
        let l = layout(1.0);
        click(&mut d, l.pills[0].center());
        assert_eq!(
            d.handle(DialogInput::KeyDown {
                vk: 0x2C, // PrintScreen
                ctrl: false,
                shift: false,
                alt: false,
                win: false,
            }),
            DialogAction::RecordingChanged(false)
        );
        assert_eq!(d.hotkeys().region, "PrintScreen");

        click(&mut d, l.pills[1].center());
        assert_eq!(
            d.handle(DialogInput::KeyDown {
                vk: 0x78, // F9
                ctrl: false,
                shift: false,
                alt: false,
                win: false,
            }),
            DialogAction::RecordingChanged(false)
        );
        assert_eq!(d.hotkeys().ocr, "F9");
    }

    #[test]
    fn duplicate_disables_save_and_reset_restores() {
        let mut d = make(1.0);
        let l = layout(1.0);
        click(&mut d, l.pills[1].center());
        d.handle(DialogInput::KeyDown {
            vk: b'S' as u16,
            ctrl: true,
            shift: true,
            alt: false,
            win: false,
        });
        assert!(!d.can_save());
        assert_eq!(click(&mut d, l.save.center()), DialogAction::None);

        click(&mut d, l.reset.center());
        assert!(d.can_save());
        assert_eq!(*d.hotkeys(), HotkeysConfig::default());
    }

    #[test]
    fn escape_cancels_recording_first_then_dialog() {
        let mut d = make(1.0);
        let l = layout(1.0);
        click(&mut d, l.pills[0].center());
        assert_eq!(
            d.handle(DialogInput::KeyDown {
                vk: 0x1B,
                ctrl: false,
                shift: false,
                alt: false,
                win: false,
            }),
            DialogAction::RecordingChanged(false)
        );
        assert!(!d.is_recording());
        assert_eq!(
            d.handle(DialogInput::KeyDown {
                vk: 0x1B,
                ctrl: false,
                shift: false,
                alt: false,
                win: false,
            }),
            DialogAction::Cancel
        );
    }

    #[test]
    fn renders_cleanly_in_both_themes_and_scales() {
        for pal in [Palette::DARK, Palette::LIGHT] {
            for scale in [1.0, 1.5] {
                let mut d =
                    HotkeyDialog::new(HotkeysConfig::default(), test_font::load(), pal, scale);
                let img = d.paint().expect("initial dirty frame");
                assert_eq!((img.width, img.height), d.size_px());
                assert!(d.paint().is_none(), "clean after paint");
            }
        }
    }
}
