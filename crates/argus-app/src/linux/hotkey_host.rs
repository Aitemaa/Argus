//! Pure-Rust Wayland host for `argus_ui::HotkeyDialog` (`app_id = "argus.hotkeys"`).

use std::os::fd::{AsRawFd, BorrowedFd};

use argus_core::{HotkeysConfig, Point};
use argus_linux::shm::ShmSwapchain;
use argus_ui::hotkey_dialog::{DIALOG_H, DIALOG_W};
use argus_ui::{CursorKind, DialogAction, DialogInput, Font, HotkeyDialog, Palette};
use rustix::event::{PollFd, PollFlags, poll};
use wayrs_client::protocol::{
    WlCompositor, WlKeyboard, WlPointer, WlSeat, WlShm, WlSurface, wl_keyboard, wl_pointer, wl_seat,
};
use wayrs_client::{Connection, EventCtx, IoMode};
use wayrs_protocols::cursor_shape_v1::{
    WpCursorShapeDeviceV1, WpCursorShapeManagerV1, wp_cursor_shape_device_v1,
};
use wayrs_protocols::fractional_scale_v1::{
    WpFractionalScaleManagerV1, WpFractionalScaleV1, wp_fractional_scale_v1,
};
use wayrs_protocols::viewporter::{WpViewport, WpViewporter};
use wayrs_protocols::xdg_decoration_unstable_v1::{
    ZxdgDecorationManagerV1, ZxdgToplevelDecorationV1, zxdg_toplevel_decoration_v1,
};
use wayrs_protocols::xdg_shell::{
    XdgSurface, XdgToplevel, XdgWmBase, xdg_surface, xdg_toplevel, xdg_wm_base,
};

use super::keymap::{
    KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHTALT, KEY_RIGHTCTRL,
    KEY_RIGHTMETA, KEY_RIGHTSHIFT, evdev_to_vk,
};

const BTN_LEFT: u32 = 0x110;

struct HotkeyApp {
    shm: WlShm,
    seat: WlSeat,
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    decoration: Option<ZxdgToplevelDecorationV1>,
    viewport: Option<WpViewport>,
    fractional_scale: Option<WpFractionalScaleV1>,
    cursor_shape_mgr: Option<WpCursorShapeManagerV1>,
    cursor_shape_dev: Option<WpCursorShapeDeviceV1>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    swapchain: ShmSwapchain,

    dialog: HotkeyDialog,
    scale_120: u32,
    configured: bool,
    needs_redraw: bool,
    should_exit: bool,
    saved: Option<HotkeysConfig>,

    pointer_logical: (f64, f64),
    pointer_serial: u32,
    last_cursor: Option<CursorKind>,

    ctrl_down: bool,
    shift_down: bool,
    alt_down: bool,
    win_down: bool,
    xkb_ctrl: bool,
    xkb_shift: bool,
    xkb_alt: bool,
    xkb_win: bool,
}

impl HotkeyApp {
    fn scale(&self) -> f32 {
        (self.scale_120 as f32 / 120.0).clamp(1.0, 4.0)
    }

    fn pointer_phys(&self) -> Point {
        let s = self.scale() as f64;
        Point::new(
            (self.pointer_logical.0 * s).round() as i32,
            (self.pointer_logical.1 * s).round() as i32,
        )
    }

    fn mods(&self) -> (bool, bool, bool, bool) {
        (
            self.ctrl_down || self.xkb_ctrl,
            self.shift_down || self.xkb_shift,
            self.alt_down || self.xkb_alt,
            self.win_down || self.xkb_win,
        )
    }

    fn apply_action(&mut self, action: DialogAction) {
        match action {
            DialogAction::None | DialogAction::RecordingChanged(_) => {}
            DialogAction::Save(hk) => {
                self.saved = Some(hk);
                self.should_exit = true;
            }
            DialogAction::Cancel => {
                self.should_exit = true;
            }
        }
    }

    fn update_cursor(&mut self, conn: &mut Connection<Self>) {
        let kind = self.dialog.cursor();
        if self.last_cursor == Some(kind) {
            return;
        }
        self.last_cursor = Some(kind);
        if let Some(dev) = self.cursor_shape_dev {
            let shape = match kind {
                CursorKind::Hand => wp_cursor_shape_device_v1::Shape::Pointer,
                _ => wp_cursor_shape_device_v1::Shape::Default,
            };
            dev.set_shape(conn, self.pointer_serial, shape);
        }
    }

    fn render(&mut self, conn: &mut Connection<Self>) {
        if !self.configured || !self.needs_redraw || !self.swapchain.has_free_slot() {
            return;
        }
        self.dialog.set_scale(self.scale());
        let img = self.dialog.render();
        let (pw, ph) = (img.width, img.height);
        let Ok(Some((_idx, wl_buf, dst))) =
            self.swapchain
                .acquire(conn, self.shm, pw, ph, 0, on_buffer_release)
        else {
            return;
        };
        let n = dst.len().min(img.data.len());
        dst[..n].copy_from_slice(&img.data[..n]);

        if let Some(vp) = self.viewport {
            vp.set_destination(conn, DIALOG_W.round() as i32, DIALOG_H.round() as i32);
        } else {
            let int_scale = ((self.scale_120 + 60) / 120).max(1) as i32;
            self.surface.set_buffer_scale(conn, int_scale);
        }
        self.surface.attach(conn, Some(wl_buf), 0, 0);
        self.surface.damage_buffer(conn, 0, 0, pw as i32, ph as i32);
        self.surface.commit(conn);
        self.needs_redraw = false;
    }

    fn destroy_all(&mut self, conn: &mut Connection<Self>) {
        self.swapchain.destroy_all(conn);
        if let Some(d) = self.decoration.take() {
            d.destroy(conn);
        }
        if let Some(vp) = self.viewport.take() {
            vp.destroy(conn);
        }
        if let Some(fs) = self.fractional_scale.take() {
            fs.destroy(conn);
        }
        if let Some(dev) = self.cursor_shape_dev.take() {
            dev.destroy(conn);
        }
        if let Some(kb) = self.keyboard.take() {
            kb.release(conn);
        }
        if let Some(ptr) = self.pointer.take() {
            ptr.release(conn);
        }
        self.toplevel.destroy(conn);
        self.xdg_surface.destroy(conn);
        self.surface.destroy(conn);
        let _ = conn.flush(IoMode::NonBlocking);
    }
}

/// Show the interactive Hotkeys window on Wayland. Returns `Ok(Some(hotkeys))` if saved, or
/// `Ok(None)` if cancelled.
pub fn run_hotkeys_dialog(
    initial: HotkeysConfig,
    font: Font,
    palette: Palette,
) -> Result<Option<HotkeysConfig>, String> {
    let mut conn: Connection<HotkeyApp> =
        Connection::connect().map_err(|e| format!("cannot connect to Wayland display: {e}"))?;
    conn.blocking_roundtrip()
        .map_err(|e| format!("Wayland initial roundtrip failed: {e}"))?;

    let compositor: WlCompositor = conn
        .bind_singleton(4..=6)
        .or_else(|_| conn.bind_singleton(1..=6))
        .map_err(|e| format!("missing wl_compositor: {e}"))?;
    let shm: WlShm = conn
        .bind_singleton(1..=2)
        .map_err(|e| format!("missing wl_shm: {e}"))?;
    let xdg_wm_base: XdgWmBase = conn
        .bind_singleton_with_cb(1..=7, |ctx: EventCtx<'_, HotkeyApp, XdgWmBase>| {
            if let xdg_wm_base::Event::Ping(serial) = ctx.event {
                ctx.proxy.pong(ctx.conn, serial);
            }
        })
        .map_err(|e| format!("missing xdg_wm_base: {e}"))?;
    let seat: WlSeat = conn
        .bind_singleton_with_cb(1..=9, seat_cb)
        .map_err(|e| format!("missing wl_seat: {e}"))?;
    let decoration_mgr: Option<ZxdgDecorationManagerV1> = conn.bind_singleton(1..=1).ok();
    let viewporter: Option<WpViewporter> = conn.bind_singleton(1..=1).ok();
    let frac_mgr: Option<WpFractionalScaleManagerV1> = conn.bind_singleton(1..=1).ok();
    let cursor_shape_mgr: Option<WpCursorShapeManagerV1> = conn.bind_singleton(1..=2).ok();

    let surface = compositor.create_surface(&mut conn);
    let viewport = viewporter.map(|vp| vp.get_viewport(&mut conn, surface));
    let fractional_scale = frac_mgr.map(|fm| {
        fm.get_fractional_scale_with_cb(&mut conn, surface, |ctx| {
            if let wp_fractional_scale_v1::Event::PreferredScale(scale) = ctx.event {
                let s = scale.max(120);
                if ctx.state.scale_120 != s {
                    ctx.state.scale_120 = s;
                    ctx.state.needs_redraw = true;
                }
            }
        })
    });
    let xdg_surface = xdg_wm_base.get_xdg_surface_with_cb(&mut conn, surface, |ctx| {
        if let xdg_surface::Event::Configure(serial) = ctx.event {
            ctx.proxy.ack_configure(ctx.conn, serial);
            ctx.state.configured = true;
            ctx.state.needs_redraw = true;
        }
    });
    let toplevel = xdg_surface.get_toplevel_with_cb(&mut conn, |ctx| {
        if let xdg_toplevel::Event::Close = ctx.event {
            ctx.state.should_exit = true;
        }
    });
    toplevel.set_app_id(&mut conn, c"argus.hotkeys".to_owned());
    toplevel.set_title(&mut conn, c"Argus Hotkeys".to_owned());
    let (lw, lh) = (DIALOG_W.round() as i32, DIALOG_H.round() as i32);
    toplevel.set_min_size(&mut conn, lw, lh);
    toplevel.set_max_size(&mut conn, lw, lh);

    let decoration = decoration_mgr.map(|mgr| {
        let dec = mgr.get_toplevel_decoration(&mut conn, toplevel);
        dec.set_mode(&mut conn, zxdg_toplevel_decoration_v1::Mode::ClientSide);
        dec
    });

    surface.commit(&mut conn);

    let mut state = HotkeyApp {
        shm,
        seat,
        surface,
        xdg_surface,
        toplevel,
        decoration,
        viewport,
        fractional_scale,
        cursor_shape_mgr,
        cursor_shape_dev: None,
        keyboard: None,
        pointer: None,
        swapchain: ShmSwapchain::new(),
        dialog: HotkeyDialog::new(initial, font, palette, 1.0),
        scale_120: 120,
        configured: false,
        needs_redraw: true,
        should_exit: false,
        saved: None,
        pointer_logical: (0.0, 0.0),
        pointer_serial: 0,
        last_cursor: None,
        ctrl_down: false,
        shift_down: false,
        alt_down: false,
        win_down: false,
        xkb_ctrl: false,
        xkb_shift: false,
        xkb_alt: false,
        xkb_win: false,
    };

    conn.flush(IoMode::Blocking)
        .map_err(|e| format!("Wayland flush failed: {e}"))?;

    while !state.should_exit {
        // SAFETY: `conn` outlives `fds` and owns the Wayland socket fd.
        let wl_fd = unsafe { BorrowedFd::borrow_raw(conn.as_raw_fd()) };
        let mut fds = [PollFd::new(&wl_fd, PollFlags::IN)];
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => {
                state.destroy_all(&mut conn);
                return Err(format!("poll failed: {e}"));
            }
        }

        if fds[0].revents().contains(PollFlags::IN) {
            match conn.recv_events(IoMode::NonBlocking) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
            conn.dispatch_events(&mut state);
        }

        if !state.should_exit {
            state.render(&mut conn);
            if let Err(e) = conn.flush(IoMode::Blocking)
                && e.kind() != std::io::ErrorKind::WouldBlock
            {
                break;
            }
        }
    }

    let saved = state.saved.take();
    state.destroy_all(&mut conn);
    Ok(saved)
}

fn on_buffer_release(state: &mut HotkeyApp, _surf: usize, slot_idx: usize) {
    state.swapchain.mark_released(slot_idx);
}

fn seat_cb(ctx: EventCtx<HotkeyApp, WlSeat>) {
    if let wl_seat::Event::Capabilities(caps) = ctx.event {
        if caps.contains(wl_seat::Capability::Keyboard) && ctx.state.keyboard.is_none() {
            ctx.state.keyboard = Some(ctx.proxy.get_keyboard_with_cb(ctx.conn, keyboard_cb));
        }
        if caps.contains(wl_seat::Capability::Pointer) && ctx.state.pointer.is_none() {
            let ptr = ctx.proxy.get_pointer_with_cb(ctx.conn, pointer_cb);
            if let Some(mgr) = ctx.state.cursor_shape_mgr {
                ctx.state.cursor_shape_dev = Some(mgr.get_pointer(ctx.conn, ptr));
            }
            ctx.state.pointer = Some(ptr);
        }
    }
}

fn keyboard_cb(ctx: EventCtx<HotkeyApp, WlKeyboard>) {
    match ctx.event {
        wl_keyboard::Event::Modifiers(m) => {
            ctx.state.xkb_shift = (m.mods_depressed & 0x01) != 0;
            ctx.state.xkb_ctrl = (m.mods_depressed & 0x04) != 0;
            ctx.state.xkb_alt = (m.mods_depressed & 0x08) != 0;
            ctx.state.xkb_win = (m.mods_depressed & 0x40) != 0;
            let (ctrl, shift, alt, win) = ctx.state.mods();
            ctx.state.dialog.handle(DialogInput::ModsChanged {
                ctrl,
                shift,
                alt,
                win,
            });
            ctx.state.needs_redraw = true;
        }
        wl_keyboard::Event::Key(ev) => {
            let pressed = ev.state == wl_keyboard::KeyState::Pressed;
            match ev.key {
                KEY_LEFTSHIFT | KEY_RIGHTSHIFT => ctx.state.shift_down = pressed,
                KEY_LEFTCTRL | KEY_RIGHTCTRL => ctx.state.ctrl_down = pressed,
                KEY_LEFTALT | KEY_RIGHTALT => ctx.state.alt_down = pressed,
                KEY_LEFTMETA | KEY_RIGHTMETA => ctx.state.win_down = pressed,
                _ => {}
            }
            let (ctrl, shift, alt, win) = ctx.state.mods();
            if pressed {
                let vk = evdev_to_vk(ev.key).unwrap_or(0);
                let action = ctx.state.dialog.handle(DialogInput::KeyDown {
                    vk,
                    ctrl,
                    shift,
                    alt,
                    win,
                });
                ctx.state.apply_action(action);
            } else {
                ctx.state.dialog.handle(DialogInput::ModsChanged {
                    ctrl,
                    shift,
                    alt,
                    win,
                });
            }
            ctx.state.needs_redraw = true;
        }
        wl_keyboard::Event::Leave(_) if ctx.state.dialog.cancel_recording() => {
            ctx.state.needs_redraw = true;
        }
        _ => {}
    }
}

fn pointer_cb(ctx: EventCtx<HotkeyApp, WlPointer>) {
    match ctx.event {
        wl_pointer::Event::Enter(ev) => {
            ctx.state.pointer_serial = ev.serial;
            ctx.state.pointer_logical = (ev.surface_x.as_f64(), ev.surface_y.as_f64());
            let pt = ctx.state.pointer_phys();
            ctx.state.dialog.handle(DialogInput::PointerMove(pt));
            ctx.state.last_cursor = None;
            ctx.state.update_cursor(ctx.conn);
            ctx.state.needs_redraw = true;
        }
        wl_pointer::Event::Motion(ev) => {
            ctx.state.pointer_logical = (ev.surface_x.as_f64(), ev.surface_y.as_f64());
            let pt = ctx.state.pointer_phys();
            ctx.state.dialog.handle(DialogInput::PointerMove(pt));
            ctx.state.update_cursor(ctx.conn);
            ctx.state.needs_redraw = true;
        }
        wl_pointer::Event::Leave(_) => {
            ctx.state.dialog.handle(DialogInput::PointerLeave);
            ctx.state.needs_redraw = true;
        }
        wl_pointer::Event::Button(ev) if ev.button == BTN_LEFT => {
            let pt = ctx.state.pointer_phys();
            if ev.state == wl_pointer::ButtonState::Pressed {
                if ctx.state.dialog.is_drag_region(pt) {
                    ctx.state
                        .toplevel
                        .r#move(ctx.conn, ctx.state.seat, ev.serial);
                    return;
                }
                let action = ctx.state.dialog.handle(DialogInput::MouseDown(pt));
                ctx.state.apply_action(action);
            } else {
                let action = ctx.state.dialog.handle(DialogInput::MouseUp(pt));
                ctx.state.apply_action(action);
            }
            ctx.state.update_cursor(ctx.conn);
            ctx.state.needs_redraw = true;
        }
        _ => {}
    }
}
