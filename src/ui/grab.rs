//! Screenshot to text: the screen darkens, a box is drawn around some text with the mouse, and the text in it is on the
//! clipboard (`sys::ocr`). Esc, a right click or another window leaves it.
//!
//! One plain black window, partly see-through, with a hole where the box is: nothing is drawn anew but its thin edge.

use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::draw::icon;
use super::{gdi, island, spawn, ui_call};
use crate::{sys, util};

/// How dark the screen gets, of 255.
const DARK: u8 = 110;
/// A box smaller than this is a click.
const LEAST: i32 = 8;

#[derive(Clone, Copy, Default)]
struct Now {
    hwnd: HWND,
    /// Where the box began and where it goes to, in the window.
    from: Option<(i32, i32)>,
    to: (i32, i32),
    /// What was in front.
    before: HWND,
}

thread_local! {
    static NOW: Cell<Now> = const { Cell::new(Now { hwnd: HWND(std::ptr::null_mut()), from: None, to: (0, 0), before: HWND(std::ptr::null_mut()) }) };
}

/// The self test: what was read comes here, and the clipboard stays as it is.
pub static TRYING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The box between two corners. Pure.
fn between(a: (i32, i32), b: (i32, i32)) -> RECT {
    RECT { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0), bottom: a.1.max(b.1) }
}

pub fn is_open() -> bool {
    !NOW.get().hwnd.is_invalid()
}

pub fn open() {
    if is_open() {
        return close();
    }
    let before = unsafe { GetForegroundWindow() };
    super::close_popups_except(HWND::default());
    let h = gdi::popup(gdi::register_class("HullGrab", Some(proc_)), WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
    if h.is_invalid() {
        return;
    }
    NOW.set(Now { hwnd: h, before, ..Default::default() });
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), DARK, LWA_ALPHA);
        let at = |i| GetSystemMetrics(i);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), at(SM_XVIRTUALSCREEN), at(SM_YVIRTUALSCREEN), at(SM_CXVIRTUALSCREEN), at(SM_CYVIRTUALSCREEN), SWP_SHOWWINDOW);
    }
    // It has the keyboard, for Esc.
    sys::tasks::activate(h);
    island::hint(icon::TEXT, "Sélectionnez le texte à copier");
}

pub fn close() {
    let n = NOW.take();
    if n.hwnd.is_invalid() {
        return;
    }
    unsafe {
        let _ = ReleaseCapture();
        let mine = GetForegroundWindow() == n.hwnd;
        let _ = DestroyWindow(n.hwnd);
        if mine && IsWindow(Some(n.before)).as_bool() {
            sys::tasks::activate(n.before);
        }
    }
}

/// Reads what is in the box, once the dark is off the screen.
fn read(r: RECT) {
    super::popup::hush();
    spawn("hull-text", move || {
        unsafe {
            for _ in 0..3 {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
        }
        let t = sys::ocr::read(r);
        ui_call(move || match t {
            Ok(t) if t.is_empty() => island::hint(icon::TEXT, "Aucun texte détecté"),
            Ok(t) => {
                let h = super::with_app(|a| a.launcher.hwnd).unwrap_or_default();
                let kept = TRYING.lock().is_ok_and(|mut k| k.as_mut().map(|k| k.clone_from(&t)).is_some());
                if kept || sys::clip::write(h, &t) {
                    let n = t.split_whitespace().count();
                    island::hint(icon::TEXT, if n == 1 { "1 word copied".to_string() } else { format!("{n} words copied") });
                } else {
                    island::hint(icon::WARN, "Le presse-papiers est occupé");
                }
            }
            Err(e) => island::hint(icon::WARN, e),
        });
    });
}

/// The hole follows the pointer.
fn show(n: &Now) {
    let Some(from) = n.from else { return };
    let r = between(from, n.to);
    unsafe {
        let mut all = RECT::default();
        let _ = GetClientRect(n.hwnd, &mut all);
        let whole = CreateRectRgn(0, 0, all.right, all.bottom);
        let hole = CreateRectRgn(r.left, r.top, r.right, r.bottom);
        CombineRgn(Some(whole), Some(whole), Some(hole), RGN_DIFF);
        let _ = DeleteObject(hole.into());
        // Windows owns the region from here on.
        if SetWindowRgn(n.hwnd, Some(whole), true) == 0 {
            let _ = DeleteObject(whole.into());
        }
        let _ = InvalidateRect(Some(n.hwnd), None, false);
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let mut n = NOW.get();
    if n.hwnd != hwnd {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    match msg {
        WM_SETCURSOR => unsafe {
            SetCursor(LoadCursorW(None, IDC_CROSS).ok());
            LRESULT(1)
        },
        WM_LBUTTONDOWN => {
            let at = util::lparam_point(lparam);
            (n.from, n.to) = (Some(at), at);
            NOW.set(n);
            unsafe {
                SetCapture(hwnd);
            }
            // It may lie on the text.
            super::popup::hush();
            LRESULT(0)
        }
        WM_MOUSEMOVE if n.from.is_some() => {
            n.to = util::lparam_point(lparam);
            NOW.set(n);
            show(&n);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(from) = n.from {
                let mut r = between(from, util::lparam_point(lparam));
                let mut p = POINT::default();
                unsafe {
                    let _ = ClientToScreen(hwnd, &mut p);
                }
                (r.left, r.top, r.right, r.bottom) = (r.left + p.x, r.top + p.y, r.right + p.x, r.bottom + p.y);
                close();
                if r.right - r.left >= LEAST && r.bottom - r.top >= LEAST {
                    read(r);
                } else {
                    super::popup::hush();
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            super::popup::hush();
            close();
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == 0x1B => {
            super::popup::hush();
            close();
            LRESULT(0)
        }
        WM_ACTIVATE if util::loword(wparam.0) as u32 == WA_INACTIVE => {
            // Not from within the message that says another window comes.
            ui_call(close);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            FillRect(dc, &ps.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            if let Some(from) = n.from {
                let r = between(from, n.to);
                for k in 1..=2 {
                    FrameRect(dc, &RECT { left: r.left - k, top: r.top - k, right: r.right + k, bottom: r.bottom + k }, HBRUSH(GetStockObject(WHITE_BRUSH).0));
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawn_from_any_corner() {
        let r = RECT { left: 10, top: 20, right: 30, bottom: 50 };
        for (a, b) in [((10, 20), (30, 50)), ((30, 50), (10, 20)), ((30, 20), (10, 50))] {
            assert_eq!(between(a, b), r);
        }
    }
}
