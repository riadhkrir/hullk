//! Auto-hide for the dock and the top bar: with it on, a bar gives its strip back to other windows, slides off its edge,
//! and slides back while the mouse touches that edge or is over the bar (or a panel opened from it is open).
//!
//! A bar with nothing on it is hidden the same way, with no edge to touch: it comes out only while something is being
//! dragged, to take it. While something is dragged both bars are out, whatever the settings.
//!
//! A strip two pixels thick, invisible, lies along each hidden bar's edge: the pointer touching it wakes the polling
//! (every 40 ms; every 15 for a bar that comes and goes at once) that shows the bar and hides it again; once both bars are
//! hidden and still, the polling stops, so an auto-hidden bar costs nothing while the pointer is elsewhere. Opening the
//! launcher or a panel by key wakes it too.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::UI::Input::{GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIM_TYPEMOUSE, RegisterRawInputDevices};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::anim::{Curve, Tween};
use super::config::Edge;
use super::screens::Host;
use super::{App, gdi, with_app};

pub const TIMER_AUTOHIDE: usize = 41;

pub struct Reveal {
    pub enabled: bool,
    pub t: Tween,
    out_since: Option<Instant>,
}

impl Reveal {
    pub fn new() -> Reveal {
        Reveal { enabled: false, t: Tween::new(1.0), out_since: None }
    }

    /// 1 shown, 0 hidden.
    pub fn value(&self) -> f32 {
        if self.enabled { self.t.value() } else { 1.0 }
    }

    pub fn moving(&self) -> bool {
        self.enabled && !self.t.done()
    }

    /// Slid away and still: `n` as it is. Pictures of Hull are taken of what is hidden, too.
    pub fn away(&self, n: usize) -> Option<usize> {
        (self.enabled && self.t.target() < 0.5 && self.t.done() && !super::shots::active() && !super::film::on()).then_some(n)
    }

    /// Where the window of a bar goes whose strip is `rest`: there, or past its edge while it is slid away (`far`: how many
    /// pixels take it off the screen).
    #[cfg(test)]
    pub fn spot(&self, rest: RECT, edge: Edge, far: i32) -> (i32, i32) {
        super::topbar::slid(rest, edge, if self.away(1).is_some() { far } else { 0 })
    }

    /// `instant`: at once, with no slide and no wait.
    fn want(&mut self, show: bool, linger_ms: u32, instant: bool) -> bool {
        if show {
            self.out_since = None;
            if self.t.target() < 0.5 {
                if instant { self.t.set(1.0) } else { self.t.to(1.0, 280, Curve::Drawer) }
                return true;
            }
            return false;
        }
        let since = *self.out_since.get_or_insert_with(Instant::now);
        if self.t.target() > 0.5 && (instant || since.elapsed() >= Duration::from_millis(linger_ms as u64)) {
            if instant { self.t.set(0.0) } else { self.t.to(0.0, 160, Curve::Out) }
            return true;
        }
        false
    }
}

impl Default for Reveal {
    fn default() -> Self {
        Reveal::new()
    }
}

thread_local! {
    /// The edge strips, made as needed and kept: one for each auto-hidden dock and bar, on its screen's edge.
    static EDGES: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    static POLLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Where the pointer was last, and for how many looks in a row.
    static STILL: std::cell::Cell<((i32, i32), u32)> = const { std::cell::Cell::new(((0, 0), 0)) };
    /// It is looked at seldom now: it rests on a bar that is out.
    static SLOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The screen a full-screen app covers: no strips there.
    static FULL: std::cell::Cell<Option<RECT>> = const { std::cell::Cell::new(None) };
    /// Per-monitor raw mouse edge push accumulators: monitor key -> (pressure, last_push, unlocked).
    static DOCK_PUSH: std::cell::RefCell<std::collections::HashMap<(i32, i32, i32, i32), (i32, Option<Instant>, bool)>> = std::cell::RefCell::new(std::collections::HashMap::new());
    static BAR_PUSH: std::cell::RefCell<std::collections::HashMap<(i32, i32, i32, i32), (i32, Option<Instant>, bool)>> = std::cell::RefCell::new(std::collections::HashMap::new());
    static MOUSE_BUF: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn mon_key(r: &RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

/// Registers raw mouse input on the dock window so hidden bars can require a deliberate edge push.
pub fn install_mouse(hwnd: HWND) {
    let d = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: hwnd,
    };
    let _ = unsafe { RegisterRawInputDevices(&[d], std::mem::size_of::<RAWINPUTDEVICE>() as u32) };
}

/// Positive motion toward `edge` (pure, testable).
fn push_delta(edge: Edge, dx: i32, dy: i32) -> i32 {
    match edge {
        Edge::Bottom => dy.max(0),
        Edge::Top => (-dy).max(0),
        Edge::Left => (-dx).max(0),
        Edge::Right => dx.max(0),
    }
}

fn accumulate_push(slot: &mut (i32, Option<Instant>, bool), at_edge_now: bool, edge: Edge, dx: i32, dy: i32, threshold: u32) -> bool {
    if threshold == 0 {
        *slot = (0, None, true);
        return at_edge_now;
    }
    if !at_edge_now {
        *slot = (0, None, false);
        return false;
    }
    let now = Instant::now();
    let (mut p, last, mut open) = *slot;
    if last.is_some_and(|t| now.duration_since(t) > Duration::from_millis(400)) {
        p = 0;
    }
    let add = push_delta(edge, dx, dy);
    if add > 0 {
        p = p.saturating_add(add);
        if p >= threshold as i32 {
            open = true;
        }
        *slot = (p, Some(now), open);
    }
    open
}

/// Reads raw mouse deltas from WM_INPUT to detect deliberate edge pushing.
pub fn raw_mouse(lparam: LPARAM) {
    let cfg = super::config::get();
    let want_dock = (cfg.dock_auto_hide || cfg.dock_dodge) && cfg.dock_push > 0;
    let want_bar = (cfg.bar_auto_hide || cfg.bar_dodge) && cfg.bar_push > 0;
    if !want_dock && !want_bar {
        return;
    }
    let h = HRAWINPUT(lparam.0 as *mut _);
    let head = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    let (dx, dy) = MOUSE_BUF.with(|buf| {
        let mut b = buf.borrow_mut();
        unsafe {
            let mut n = 0u32;
            GetRawInputData(h, RID_INPUT, None, &mut n, head);
            if n == 0 || n > 1024 {
                return None;
            }
            b.resize(n as usize / 8 + 1, 0);
            if GetRawInputData(h, RID_INPUT, Some(b.as_mut_ptr() as *mut _), &mut n, head) != n {
                return None;
            }
            let ri = &*(b.as_ptr() as *const RAWINPUT);
            if ri.header.dwType != RIM_TYPEMOUSE.0 {
                return None;
            }
            let mouse = &ri.data.mouse;
            let flags: u16 = std::mem::transmute(mouse.usFlags);
            if flags & 0x01 != 0 {
                return None;
            }
            Some((mouse.lLastX, mouse.lLastY))
        }
    }).unwrap_or((0, 0));
    if dx == 0 && dy == 0 {
        return;
    }
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let here = gdi::monitor_at(pt.x, pt.y);
    let ds = if cfg.dock_all_monitors { here } else { gdi::screen() };
    let bs = if cfg.bar_all_monitors { here } else { gdi::screen() };
    let mut trigger = false;
    if want_dock {
        let on_edge = at_edge(&ds, cfg.dock_edge, &pt, 2);
        let k = mon_key(&ds);
        if DOCK_PUSH.with(|m| accumulate_push(m.borrow_mut().entry(k).or_insert((0, None, false)), on_edge, cfg.dock_edge, dx, dy, cfg.dock_push)) {
            trigger = true;
        }
    }
    if want_bar {
        let on_edge = at_edge(&bs, cfg.bar_edge, &pt, 2);
        let k = mon_key(&bs);
        if BAR_PUSH.with(|m| accumulate_push(m.borrow_mut().entry(k).or_insert((0, None, false)), on_edge, cfg.bar_edge, dx, dy, cfg.bar_push)) {
            trigger = true;
        }
    }
    if trigger {
        wake();
        poll();
    }
}

/// A full-screen app came to the front of a screen (or went).
pub fn set_fullscreen(on: Option<RECT>) {
    FULL.with(|f| f.set(on));
}

/// The screens with a dock (`bottom`) or a top bar: the main one, and the others when the settings ask.
fn screens_with(bottom: bool) -> Vec<RECT> {
    let c = super::config::get();
    if (bottom && c.dock_all_monitors) || (!bottom && c.bar_all_monitors) { gdi::monitors() } else { vec![gdi::screen()] }
}

unsafe extern "system" fn edge_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            // Looked at now, not at the next turn of the polling: the bar starts to move as the pointer arrives.
            wake();
            poll();
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Something is being dragged along an edge strip: at the dock's edge, the dock comes out. Not the top bar, which has nowhere
/// to drop it and would be in the way of what is there.
pub fn dragged_to(x: i32, y: i32) {
    let c = super::config::get();
    let s = if c.dock_all_monitors { gdi::monitor_at(x, y) } else { gdi::screen() };
    let b = if c.bar_all_monitors { gdi::monitor_at(x, y) } else { gdi::screen() };
    if (c.dock_auto_hide || c.dock_dodge) && at_edge(&s, c.dock_edge, &POINT { x, y }, 2) || (c.bar_auto_hide || c.bar_dodge) && super::shelf::on_bar() && at_edge(&b, c.bar_edge, &POINT { x, y }, 2) {
        wake();
        poll();
    }
}

fn edge_window() -> HWND {
    let class = gdi::register_class("HullEdge", Some(edge_proc));
    let h = super::draw::layered_popup(class, WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
    // Nearly clear: unseen, but the pointer still finds it.
    unsafe {
        let _ = SetLayeredWindowAttributes(h, windows::Win32::Foundation::COLORREF(0), 1, LWA_ALPHA);
    }
    super::drop::register_strip(h);
    h
}

/// Puts a strip along each auto-hidden bar's edge, on every screen it is on (none where a full-screen app is, none for a
/// bar with nothing on it).
fn place_edges() {
    let c = super::config::get();
    let (dock_empty, bar_empty) = super::config::empty();
    let (dock, bar) = ((c.dock_auto_hide || c.dock_dodge) && !dock_empty, (c.bar_auto_hide || c.bar_dodge) && !bar_empty);
    let full = FULL.with(|f| f.get());
    let not_full = |m: &RECT| !full.is_some_and(|f| f.left == m.left && f.top == m.top && f.right == m.right && f.bottom == m.bottom);
    let mut want: Vec<RECT> = Vec::new();
    if dock {
        want.extend(screens_with(true).into_iter().filter(not_full).map(|m| crate::sys::appbar::strip(m, c.dock_edge, 2)));
    }
    if bar {
        want.extend(screens_with(false).into_iter().filter(not_full).map(|m| crate::sys::appbar::strip(m, c.bar_edge, 2)));
    }
    EDGES.with(|e| {
        let mut e = e.borrow_mut();
        while e.len() < want.len() {
            e.push(edge_window());
        }
        for (i, h) in e.iter().enumerate() {
            unsafe {
                match want.get(i) {
                    Some(r) => {
                        let _ = SetWindowPos(*h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    }
                    None => {
                        let _ = ShowWindow(*h, SW_HIDE);
                    }
                }
            }
        }
    });
}

/// How often the pointer is looked at while a hidden bar is out, in ms: every frame for one that goes at once.
fn pace() -> u32 {
    let c = super::config::get();
    if ((c.dock_auto_hide || c.dock_dodge) && c.dock_instant) || ((c.bar_auto_hide || c.bar_dodge) && c.bar_instant) { 15 } else { 40 }
}

/// Looks in a row that find the pointer where it was before it is looked at less often, and how often then (ms).
const RESTS: u32 = 25;
const SLOWLY: u32 = 400;

/// The pointer moved over the dock or the bar: it may be about to leave, so it is looked at as often as before.
pub fn stirred() {
    if SLOW.with(|s| s.replace(false)) {
        STILL.with(|s| s.set((s.get().0, 0)));
        with_app(|a| unsafe {
            let _ = SetTimer(Some(a.taskbar.hwnd), TIMER_AUTOHIDE, pace(), None);
        });
    }
}

/// Starts the polling (the pointer reached an edge, or a key opened something a hidden bar belongs to).
pub fn wake() {
    if POLLING.with(|p| p.replace(true)) {
        return;
    }
    let on = with_app(|a| {
        let on = a.dock_reveal.enabled || a.bar_reveal.enabled;
        on && unsafe { SetTimer(Some(a.taskbar.hwnd), TIMER_AUTOHIDE, pace(), None) } != 0
    });
    SLOW.with(|s| s.set(false));
    STILL.with(|s| s.set(((0, 0), 0)));
    // Not started (nothing hides, or Hull was in the middle of something): the next touch of the edge tries again.
    if on != Some(true) {
        POLLING.with(|p| p.set(false));
    }
}

fn sleep_(a: &App) {
    POLLING.with(|p| p.set(false));
    unsafe {
        let _ = KillTimer(Some(a.taskbar.hwnd), TIMER_AUTOHIDE);
    }
}

/// Turns hiding on or off for each bar (auto-hide, or nothing on it), and starts or stops the polling.
pub fn configure(a: &mut App) {
    let c = super::config::get();
    let (dock_empty, bar_empty) = super::config::empty();
    let (dock, bar) = (c.dock_auto_hide || c.dock_dodge || dock_empty, c.bar_auto_hide || c.bar_dodge || bar_empty);
    let sync_reveal = |r: &mut Reveal, on: bool, hide_now: bool| {
        if r.enabled != on {
            r.enabled = on;
            r.out_since = None;
            if on && hide_now {
                r.t.to(0.0, 160, Curve::Out);
            } else {
                r.t.set(1.0);
            }
        }
    };
    sync_reveal(&mut a.dock_reveal, dock, c.dock_auto_hide || dock_empty);
    let bar_hide_now = c.bar_auto_hide || bar_empty;
    sync_reveal(&mut a.bar_reveal, bar, bar_hide_now);
    for v in a.topbar.views.iter_mut().skip(1) {
        sync_reveal(&mut v.reveal, bar, bar_hide_now);
    }
    place_edges();
    POLLING.with(|p| p.set(false));
    SLOW.with(|s| s.set(false));
    unsafe {
        if dock || bar {
            POLLING.with(|p| p.set(true));
            let _ = SetTimer(Some(a.taskbar.hwnd), TIMER_AUTOHIDE, pace(), None);
        } else {
            let _ = KillTimer(Some(a.taskbar.hwnd), TIMER_AUTOHIDE);
        }
    }
}

/// The screen changed size: the strips follow.
pub fn screen_changed() {
    place_edges();
}

/// Whether two rectangles overlap (touching strictly inside). Pure.
fn rects_touch(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn same_rect(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Snapshot of visible, non-minimized task windows: `(monitor, maximized, bounds)`.
/// Built once per `poll()` tick when smart dodge is active to avoid redundant DWM queries per monitor.
fn window_snapshot(a: &App) -> Vec<(RECT, bool, RECT)> {
    let mut out = Vec::with_capacity(a.taskbar.tasks.len());
    for task in &a.taskbar.tasks {
        let h = task.hwnd;
        if task.minimized || !unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() } {
            continue;
        }
        let mon = gdi::monitor_of(h);
        if unsafe { IsZoomed(h).as_bool() } {
            out.push((mon, true, RECT::default()));
            continue;
        }
        let mut rc = RECT::default();
        let ok = unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut rc as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32) }.is_ok();
        if ok || unsafe { GetWindowRect(h, &mut rc) }.is_ok() {
            out.push((mon, false, rc));
        }
    }
    out
}

/// Whether any window in `snap` on `scr` is maximized or overlaps the strip along `edge`.
fn bar_blocked_in(snap: &[(RECT, bool, RECT)], scr: &RECT, edge: Edge, hwnd: HWND, thick_dip: i32) -> bool {
    let t = gdi::px(hwnd, thick_dip);
    let strip = crate::sys::appbar::strip(*scr, edge, t);
    snap.iter().any(|(mon, zoomed, rc)| same_rect(mon, scr) && (*zoomed || rects_touch(rc, &strip)))
}

/// Whether `pt` is at an edge of `s` (within `d` pixels of it). Pure.
fn at_edge(s: &RECT, edge: Edge, pt: &POINT, d: i32) -> bool {
    let r = crate::sys::appbar::strip(*s, edge, d);
    // The pointer stops a pixel short of the far edges: count those, and the pixel past them.
    pt.x >= r.left && pt.x <= r.right && pt.y >= r.top && pt.y <= r.bottom
}

/// A menu another program opened (a tray icon's) is showing.
fn foreign_menu() -> bool {
    unsafe { FindWindowW(windows::core::w!("#32768"), None).is_ok_and(|h| IsWindowVisible(h).as_bool()) }
}

pub fn poll() {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let cfg = super::config::get();
    let (dock_empty, bar_empty) = super::config::empty();
    let dragging = super::itemdrag::moving().is_some();
    // The screen the pointer is on, when it has a dock or bar of its own; else the main screen.
    let here = gdi::monitor_at(pt.x, pt.y);
    let ds = if cfg.dock_all_monitors { here } else { gdi::screen() };
    let menu = super::trayhold::showing() || foreign_menu();
    let bar_thick_dip = super::topbar::thickness() as i32;
    let dock_thick_dip = super::taskbar::thickness() as i32;
    with_app(|a| {
        let dragging = dragging || a.topbar.dragging();
        // The bar an open panel belongs to stays as long as the panel.
        let panel = a.quick.pres.open || a.notif.pres.open || a.calendar.open || a.topbar.flyout_open() || a.menu.open || a.power.open || a.shelf.open || a.downloads.open;
        let host = super::screens::host().filter(|_| panel);
        let dodging_dock = a.dock_reveal.enabled && cfg.dock_dodge && !cfg.dock_auto_hide;
        let bar_dodge_on = cfg.bar_dodge && !cfg.bar_auto_hide;
        let snap = if dodging_dock || bar_dodge_on { window_snapshot(a) } else { Vec::new() };
        let mut held = false;
        if a.dock_reveal.enabled {
            let dh = a.taskbar.views.iter().find(|v| same_rect(&v.monitor, &ds)).map_or(a.taskbar.hwnd, |v| v.hwnd);
            let t = gdi::px(dh, dock_thick_dip);
            let shown = a.dock_reveal.t.target() > 0.5;
            let on_edge = at_edge(&ds, cfg.dock_edge, &pt, 2);
            let dk = mon_key(&ds);
            if !on_edge && !shown {
                DOCK_PUSH.with(|m| { m.borrow_mut().remove(&dk); });
            }
            let pushed = cfg.dock_push == 0 || DOCK_PUSH.with(|m| m.borrow().get(&dk).is_some_and(|s| s.2));
            let over = (on_edge && (shown || pushed)) || (shown && at_edge(&ds, cfg.dock_edge, &pt, t));
            let keep = a.launcher.open || a.peek.showing() || host == Some(Host::Dock) || (shown && menu);
            let clear = dodging_dock && !bar_blocked_in(&snap, &ds, cfg.dock_edge, dh, dock_thick_dip);
            held |= dragging || (!dock_empty && (keep || clear));
            let show = dragging || (!dock_empty && (over || keep || clear));
            if a.dock_reveal.want(show, cfg.dock_hide_delay, cfg.dock_instant) {
                for v in &a.taskbar.views {
                    gdi::invalidate(v.hwnd);
                }
            }
        }
        let bar_enabled = cfg.bar_auto_hide || cfg.bar_dodge || bar_empty;
        if bar_enabled {
            let nviews = a.topbar.views.len();
            for vi in 0..nviews {
                let bmon = a.topbar.views[vi].monitor;
                let bhwnd = a.topbar.views[vi].hwnd;
                let t = gdi::px(bhwnd, bar_thick_dip);
                let shown = if vi == 0 { a.bar_reveal.t.target() > 0.5 } else { a.topbar.views[vi].reveal.t.target() > 0.5 };
                let on_edge = at_edge(&bmon, cfg.bar_edge, &pt, 2);
                let bk = mon_key(&bmon);
                if !on_edge && !shown {
                    BAR_PUSH.with(|m| { m.borrow_mut().remove(&bk); });
                }
                let pushed = cfg.bar_push == 0 || BAR_PUSH.with(|m| m.borrow().get(&bk).is_some_and(|s| s.2));
                let over = (on_edge && (shown || pushed)) || (shown && at_edge(&bmon, cfg.bar_edge, &pt, t));
                let keep = (host == Some(Host::Bar) && same_rect(&bmon, &here)) || (shown && menu);
                let clear = bar_dodge_on && !bar_blocked_in(&snap, &bmon, cfg.bar_edge, bhwnd, bar_thick_dip);
                held |= dragging || (!bar_empty && (keep || clear));
                let show = dragging || (!bar_empty && (over || keep || clear));
                let changed = if vi == 0 {
                    a.bar_reveal.enabled = true;
                    a.bar_reveal.want(show, cfg.bar_hide_delay, cfg.bar_instant)
                } else {
                    let r = &mut a.topbar.views[vi].reveal;
                    r.enabled = true;
                    r.want(show, cfg.bar_hide_delay, cfg.bar_instant)
                };
                if changed {
                    gdi::invalidate(bhwnd);
                    if vi == 0 {
                        gdi::invalidate(a.island.hwnd);
                    }
                }
            }
        }
        // Both hidden and still, the pointer away and nothing open that needs them: sleep until an edge is touched.
        // When smart dodge is active, keep a light poll running so unmaximizing or moving windows away brings bars back.
        let still = |r: &Reveal| !r.enabled || (r.t.target() < 0.5 && r.t.done());
        let dodge_any = cfg.dock_dodge || cfg.bar_dodge;
        let all_bar_still = still(&a.bar_reveal) && a.topbar.views.iter().skip(1).all(|v| still(&v.reveal));
        if !dodge_any && still(&a.dock_reveal) && all_bar_still && !held {
            sleep_(a);
            return;
        }
        // Out, and going nowhere as long as the pointer rests there.
        let settled = |r: &Reveal| !r.enabled || r.t.done() && (r.t.target() < 0.5 || r.out_since.is_none());
        let rests = STILL.with(|s| {
            let (was, n) = s.get();
            let n = if was == (pt.x, pt.y) { n.saturating_add(1) } else { 0 };
            s.set(((pt.x, pt.y), n));
            n >= RESTS
        });
        let all_bar_settled = settled(&a.bar_reveal) && a.topbar.views.iter().skip(1).all(|v| settled(&v.reveal));
        let slow = rests && settled(&a.dock_reveal) && all_bar_settled;
        let slow_ms = if dodge_any { 180 } else { SLOWLY };
        if SLOW.with(|s| s.replace(slow)) != slow {
            unsafe {
                let _ = SetTimer(Some(a.taskbar.hwnd), TIMER_AUTOHIDE, if slow { slow_ms } else { pace() }, None);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_once_or_after_a_while() {
        let mut r = Reveal { enabled: true, ..Reveal::new() };
        assert!(!r.want(false, 60_000, false), "it stays for a while");
        assert!(r.want(false, 60_000, true) && r.value() == 0.0 && !r.moving(), "gone, with nothing in between");
        assert!(r.want(true, 60_000, true) && r.value() == 1.0 && !r.moving());
    }

    #[test]
    fn a_hidden_bar_is_put_where_it_hides() {
        let rest = RECT { left: 0, top: 0, right: 100, bottom: 40 };
        let mut r = Reveal { enabled: true, ..Reveal::new() };
        assert_eq!(r.spot(rest, Edge::Top, 44), (0, 0));
        r.want(false, 0, true);
        assert_eq!(r.spot(rest, Edge::Top, 44), (0, -44), "a new screen size does not bring it back");
        r.enabled = false;
        assert_eq!(r.spot(rest, Edge::Top, 44), (0, 0));
    }

    #[test]
    fn rects_overlap() {
        let dock = RECT { left: 0, top: 1020, right: 1920, bottom: 1080 };
        let above = RECT { left: 100, top: 100, right: 900, bottom: 1020 };
        let touching = RECT { left: 100, top: 100, right: 900, bottom: 1021 };
        assert!(!rects_touch(&above, &dock));
        assert!(rects_touch(&touching, &dock));
    }

    #[test]
    fn edge_push_direction() {
        assert_eq!(push_delta(Edge::Bottom, 0, 25), 25);
        assert_eq!(push_delta(Edge::Bottom, 0, -25), 0);
        assert_eq!(push_delta(Edge::Top, 0, -20), 20);
        assert_eq!(push_delta(Edge::Left, -15, 0), 15);
        assert_eq!(push_delta(Edge::Right, 15, 0), 15);
    }

    #[test]
    fn edges() {
        let s = RECT { left: 0, top: 0, right: 100, bottom: 50 };
        let p = |x, y| POINT { x, y };
        assert!(at_edge(&s, Edge::Top, &p(50, 0), 1));
        assert!(!at_edge(&s, Edge::Top, &p(50, 10), 1));
        assert!(at_edge(&s, Edge::Bottom, &p(50, 49), 1), "the last row the pointer reaches");
        assert!(at_edge(&s, Edge::Right, &p(99, 20), 1));
        assert!(at_edge(&s, Edge::Left, &p(30, 20), 34));
        assert!(!at_edge(&s, Edge::Left, &p(50, 20), 34));
    }
}
