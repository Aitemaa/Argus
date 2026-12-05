//! Win32 host for `argus_ui::HotkeyDialog`: interactive global hotkey configuration window.
//!
//! Re-entrancy: `HOST` is only borrowed around pure dialog updates and GDI blits, never across
//! Win32 calls that can pump messages (`DestroyWindow`, `SetForegroundWindow`, `ShowWindow`,
//! `SetWindowPos`, `toast_host::show`, etc.).

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DIB_RGB_COLORS, EndPaint, InvalidateRect, PAINTSTRUCT, ScreenToClient,
    SetDIBitsToDevice,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IDC_ARROW, IDC_HAND, LoadCursorW,
    PostQuitMessage, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor,
    SetForegroundWindow, SetWindowPos, ShowWindow, WM_ACTIVATE, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCHITTEST, WM_PAINT, WM_SETCURSOR, WM_SETICON, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_POPUP,
};
use windows::core::w;

use argus_core::{Point, Rect};
use argus_ui::toast::{Toast, ToastKind};
use argus_ui::{CursorKind, DialogAction, DialogInput, HotkeyDialog};

use super::winutil::{self, bmi, hi, lo};
use super::{settings, toast_host, with};

const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_LWIN: i32 = 0x5B;
const VK_RWIN: i32 = 0x5C;
const VK_SNAPSHOT: u16 = 0x2C;
const WM_MOUSELEAVE: u32 = 0x02A3;

const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;

struct Host {
    hwnd: HWND,
    daemon_hwnd: Option<HWND>,
    dialog: HotkeyDialog,
    tracking_leave: bool,
    hotkeys_suspended: bool,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

pub fn register() {
    winutil::register_class(w!("ArgusHotkeys"), Some(proc));
}

/// Close the Hotkeys dialog if currently open.
pub fn close() {
    let hwnd = HOST.with(|h| h.borrow().as_ref().map(|s| s.hwnd));
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

/// Open the Hotkeys dialog (or bring the existing one to the foreground).
/// Pass `Some(daemon_hwnd)` when invoked from the tray daemon, or `None` for standalone CLI mode.
pub fn open(daemon_hwnd: Option<HWND>) {
    if let Some(existing) = HOST.with(|h| h.borrow().as_ref().map(|s| s.hwnd)) {
        unsafe {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            let _ = SetFocus(Some(existing));
        }
        return;
    }

    if daemon_hwnd.is_some() {
        settings::check_reload();
    }
    let cfg = super::cfg();
    let palette = winutil::palette(cfg.ui.theme);
    let font = winutil::load_font();

    let cur = winutil::cursor_pos();
    let (work, scale) = argus_win::capture::desktop_layout()
        .ok()
        .and_then(|d| d.monitor_at(cur).map(|m| (m.work, m.scale)))
        .unwrap_or((Rect::new(0, 0, 1920, 1080), 1.0));

    let mut dialog = HotkeyDialog::new(cfg.hotkeys, font, palette, scale);
    let (w, h) = dialog.size_px();
    let x = work.x + (work.w - w as i32) / 2;
    let y = work.y + (work.h - h as i32) / 2;
    let _ = dialog.render();

    let res = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("ArgusHotkeys"),
            w!("Argus Hotkeys"),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            w as i32,
            h as i32,
            None,
            None,
            Some(winutil::hinstance()),
            None,
        )
    };
    let Ok(hwnd) = res else {
        return;
    };

    HOST.with(|slot| {
        *slot.borrow_mut() = Some(Host {
            hwnd,
            daemon_hwnd,
            dialog,
            tracking_leave: false,
            hotkeys_suspended: false,
        });
    });

    let app_icon = with(|a| a.icon);
    unsafe {
        if !app_icon.is_invalid() {
            let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL)),
                Some(LPARAM(app_icon.0 as isize)),
            );
            let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG)),
                Some(LPARAM(app_icon.0 as isize)),
            );
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn current_mods() -> (bool, bool, bool, bool) {
    (
        winutil::key_down(VK_CONTROL),
        winutil::key_down(VK_SHIFT),
        winutil::key_down(VK_MENU),
        winutil::key_down(VK_LWIN) || winutil::key_down(VK_RWIN),
    )
}

fn repaint(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn apply_action(hwnd: HWND, action: DialogAction) {
    match action {
        DialogAction::None => {}
        DialogAction::RecordingChanged(recording) => {
            let daemon = HOST.with(|slot| {
                let mut g = slot.borrow_mut();
                let h = g.as_mut()?;
                if recording == h.hotkeys_suspended {
                    return None;
                }
                h.hotkeys_suspended = recording;
                h.daemon_hwnd
            });
            if let Some(d_hwnd) = daemon {
                if recording {
                    settings::unregister_all(d_hwnd);
                } else {
                    settings::reapply_current(d_hwnd);
                }
            }
        }
        DialogAction::Cancel => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        DialogAction::Save(new_hotkeys) => {
            let daemon = HOST.with(|slot| {
                let mut g = slot.borrow_mut();
                let h = g.as_mut()?;
                h.hotkeys_suspended = false;
                Some(h.daemon_hwnd)
            });
            let Some(daemon) = daemon else { return };
            match settings::save_hotkeys(daemon, &new_hotkeys) {
                Ok(()) => {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    if daemon.is_some() {
                        toast_host::show(
                            Toast {
                                kind: ToastKind::Success,
                                title: "Hotkeys updated".into(),
                                body: format!("Region: {}", new_hotkeys.region),
                            },
                            Default::default(),
                            None,
                        );
                    }
                }
                Err((msg, failed)) => {
                    HOST.with(|slot| {
                        if let Some(h) = slot.borrow_mut().as_mut() {
                            h.dialog.set_external_error(msg, failed);
                        }
                    });
                    repaint(hwnd);
                }
            }
        }
    }
}

fn dispatch(hwnd: HWND, input: DialogInput) {
    let action = HOST.with(|slot| {
        let mut g = slot.borrow_mut();
        let Some(h) = g.as_mut() else {
            return DialogAction::None;
        };
        h.dialog.handle(input)
    });
    repaint(hwnd);
    apply_action(hwnd, action);
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        HOST.with(|slot| {
            let mut g = slot.borrow_mut();
            let Some(h) = g.as_mut() else { return };
            let img = h.dialog.render();
            let (w, hh) = (img.width as i32, img.height as i32);
            SetDIBitsToDevice(
                hdc,
                0,
                0,
                img.width,
                img.height,
                0,
                0,
                0,
                img.height,
                winutil::image_bytes(img),
                &bmi(w, hh),
                DIB_RGB_COLORS,
            );
        });
        let _ = EndPaint(hwnd, &ps);
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => paint(hwnd),
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: lo(lp),
                y: hi(lp),
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let drag = HOST.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .is_some_and(|h| h.dialog.is_drag_region(Point::new(pt.x, pt.y)))
            });
            return LRESULT(if drag { 2 } else { 1 }); // HTCAPTION : HTCLIENT
        }
        WM_SETCURSOR if (lp.0 as u32 & 0xFFFF) == 1 => {
            let kind = HOST.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .map_or(CursorKind::Arrow, |h| h.dialog.cursor())
            });
            let id = match kind {
                CursorKind::Hand => IDC_HAND,
                _ => IDC_ARROW,
            };
            unsafe {
                if let Ok(c) = LoadCursorW(None, id) {
                    SetCursor(Some(c));
                }
            }
            return LRESULT(1);
        }
        WM_MOUSEMOVE => {
            let need_track = HOST.with(|slot| {
                let mut g = slot.borrow_mut();
                let Some(h) = g.as_mut() else { return false };
                if !h.tracking_leave {
                    h.tracking_leave = true;
                    true
                } else {
                    false
                }
            });
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
            dispatch(hwnd, DialogInput::PointerMove(Point::new(lo(lp), hi(lp))));
        }
        WM_MOUSELEAVE => {
            HOST.with(|slot| {
                if let Some(h) = slot.borrow_mut().as_mut() {
                    h.tracking_leave = false;
                }
            });
            dispatch(hwnd, DialogInput::PointerLeave);
        }
        WM_LBUTTONDOWN => {
            unsafe {
                let _ = SetFocus(Some(hwnd));
                SetCapture(hwnd);
            }
            dispatch(hwnd, DialogInput::MouseDown(Point::new(lo(lp), hi(lp))));
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            dispatch(hwnd, DialogInput::MouseUp(Point::new(lo(lp), hi(lp))));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wp.0 as u16;
            let repeat = (lp.0 & (1 << 30)) != 0;
            if repeat && !argus_core::Hotkey::is_modifier_vk(vk) {
                return LRESULT(0);
            }
            let (ctrl, shift, alt, win) = current_mods();
            dispatch(
                hwnd,
                DialogInput::KeyDown {
                    vk,
                    ctrl,
                    shift,
                    alt,
                    win,
                },
            );
            return LRESULT(0);
        }
        WM_KEYUP | WM_SYSKEYUP => {
            let vk = wp.0 as u16;
            let (ctrl, shift, alt, win) = current_mods();
            // Windows normally delivers PrintScreen (`VK_SNAPSHOT`) only on key-up.
            if vk == VK_SNAPSHOT {
                let recording = HOST.with(|slot| {
                    slot.borrow()
                        .as_ref()
                        .is_some_and(|h| h.dialog.is_recording())
                });
                if recording {
                    dispatch(
                        hwnd,
                        DialogInput::KeyDown {
                            vk,
                            ctrl,
                            shift,
                            alt,
                            win,
                        },
                    );
                    return LRESULT(0);
                }
            }
            dispatch(
                hwnd,
                DialogInput::ModsChanged {
                    ctrl,
                    shift,
                    alt,
                    win,
                },
            );
            return LRESULT(0);
        }
        WM_SYSCHAR => {
            // Suppress default system beep on Alt+key while recording.
            return LRESULT(0);
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 => {
            let stopped = HOST.with(|slot| {
                slot.borrow_mut()
                    .as_mut()
                    .is_some_and(|h| h.dialog.cancel_recording())
            });
            if stopped {
                repaint(hwnd);
                apply_action(hwnd, DialogAction::RecordingChanged(false));
            }
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as f32;
            let scale = (dpi / 96.0).clamp(1.0, 4.0);
            let new_size = HOST.with(|slot| {
                let mut g = slot.borrow_mut();
                let h = g.as_mut()?;
                h.dialog.set_scale(scale);
                Some(h.dialog.size_px())
            });
            if let Some((w, h)) = new_size {
                let suggested = unsafe { &*(lp.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        w as i32,
                        h as i32,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                repaint(hwnd);
            }
        }
        WM_CLOSE => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        WM_DESTROY => {
            let host = HOST.with(|slot| slot.borrow_mut().take());
            if let Some(h) = host {
                if let Some(d_hwnd) = h.daemon_hwnd {
                    if h.hotkeys_suspended {
                        settings::reapply_current(d_hwnd);
                    }
                } else {
                    // Standalone CLI invocation: end the modal pump.
                    unsafe { PostQuitMessage(0) };
                }
            }
            winutil::trim_working_set();
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
