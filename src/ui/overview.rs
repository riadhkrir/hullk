//! Task View (Win+Tab): every window as a live preview on a dimmed screen, the virtual desktops along the top.
//! Click a preview (or arrows and Enter) to switch to it, the cross or a middle click closes that window, Esc, Win+Tab or a
//! click on the empty screen closes the view.
//!
//! The windows fly from where they are to their places, and back when it closes. Windows' compositor moves and scales them;
//! Hull draws the cards once and only fades them in. As the pointer goes from one to another, only those two are drawn again:
//! the window is as large as the screen.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::anim::{self, Curve, Tween};
use super::draw::{self, R, Surface, Text, icon, round, theme};
use super::{App, gdi, with_app};
use crate::sys::tasks::{self, Task};
use crate::sys::thumbs::{self, Thumbs};
use crate::util;

const HEAD: f32 = 34.0;
const GAP: f32 = 24.0;
const TIMER_REFRESH: usize = 1;
/// Words right on the dimmed screen, which is dark in a light theme too.
const ON_DARK: draw::Color = draw::hex(0xffffff, 0.62);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Card(usize),
    Close(usize),
    Desktop(usize),
    Monitor(usize),
}

pub struct Overview {
    pub hwnd: HWND,
    pub open: bool,
    items: Vec<Task>,
    sel: usize,
    hover: Option<Hit>,
    hits: Vec<(R, Hit)>,
    surf: Surface,
    thumbs: Thumbs,
    /// Each window's size in pixels (for its preview's shape), measured when the view opens.
    sizes: Vec<(f32, f32)>,
    desktops: (usize, usize),
    /// How far the windows have flown from where they are (0) to their places in the view (1), each from and to where.
    t: Tween,
    flying: bool,
    ways: Vec<(HWND, RECT, RECT)>,
    /// The window that was in front.
    before: HWND,
    /// All connected monitors (screen coordinates) for dragging windows between displays.
    monitors: Vec<RECT>,
    /// Pointer-down origin on a card `(index, px_x, px_y)` before drag threshold is crossed.
    drag_start: Option<(usize, i32, i32)>,
    /// Index of the card currently being dragged.
    dragging: Option<usize>,
    /// Current pointer position in DIPs while dragging.
    drag_pt: (f32, f32),
    /// Desktop or monitor chip currently hovered as drop target.
    drop_target: Option<Hit>,
}

impl Overview {
    pub fn create() -> Overview {
        let class = gdi::register_class("HullOverview", Some(proc_));
        let hwnd = draw::layered_popup(class, WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
        Overview {
            hwnd,
            open: false,
            items: Vec::new(),
            sel: 0,
            hover: None,
            hits: Vec::new(),
            surf: Surface::new(hwnd),
            thumbs: Thumbs::default(),
            sizes: Vec::new(),
            desktops: (1, 0),
            t: Tween::new(0.0),
            flying: false,
            ways: Vec::new(),
            before: HWND::default(),
            monitors: Vec::new(),
            drag_start: None,
            dragging: None,
            drag_pt: (0.0, 0.0),
            drop_target: None,
        }
    }
}

pub fn toggle() {
    if with_app(|a| a.overview.open).unwrap_or(false) {
        leave(None);
    } else {
        open();
    }
}

pub fn open() {
    let Some(hwnd) = with_app(|a| a.overview.hwnd) else { return };
    let before = super::start::before();
    super::close_popups_except(hwnd);
    super::switcher::cancel();
    let mru = with_app(|a| a.mru.clone()).unwrap_or_default();
    let items = super::switcher::order(tasks::list(), &mru);
    let fg = tasks::front();
    let desktops = crate::sys::desktops::read();
    let monitors = gdi::monitors();
    with_app(|a| {
        let o = &mut a.overview;
        o.before = before;
        o.thumbs.clear();
        // The window in front last: its picture goes over the others', as it does on the screen.
        o.sizes = items
            .iter()
            .rev()
            .map(|t| {
                let mut r = RECT::default();
                unsafe {
                    let _ = GetWindowRect(t.hwnd, &mut r);
                }
                let s = o.thumbs.source_size(hwnd, t.hwnd).map(|(w, h)| (w as f32, h as f32));
                s.unwrap_or(((r.right - r.left).max(1) as f32, (r.bottom - r.top).max(1) as f32))
            })
            .collect();
        o.sizes.reverse();
        o.sel = items.iter().position(|t| t.hwnd == fg).unwrap_or(0);
        o.items = items;
        o.hover = None;
        o.open = true;
        o.desktops = desktops;
        o.monitors = monitors;
        o.drag_start = None;
        o.dragging = None;
        o.drop_target = None;
        o.flying = !anim::reduced() && (super::film::on() || !super::shots::active());
        o.t.set(if o.flying { 0.0 } else { 1.0 });
        // Across half the screen a spring would throw them past their cards.
        o.t.to(1.0, 360, Curve::Drawer);
        render(a);
    });
    draw::show(hwnd, true, true);
    tasks::activate(hwnd);
}

/// Closes it at once.
pub fn close() {
    with_app(|a| {
        if a.overview.open || a.overview.flying {
            gone(&mut a.overview);
        }
    });
}

fn gone(o: &mut Overview) {
    (o.open, o.flying) = (false, false);
    o.drag_start = None;
    o.dragging = None;
    o.drop_target = None;
    unsafe {
        let _ = ReleaseCapture();
    }
    o.thumbs.clear();
    o.ways.clear();
    gdi::hide(o.hwnd);
    // A screen-sized picture: not kept while closed.
    o.surf.rest();
    super::idle::trim_soon();
}

/// Closes it with the windows flying back. `to`, or the one that was in front, has the keyboard at once.
fn leave(to: Option<HWND>) {
    let Some(Some((hwnd, before))) = with_app(|a| {
        let o = &mut a.overview;
        if !o.open {
            return None;
        }
        o.open = false;
        o.flying = true;
        // The one that is gone to is over the others from here on.
        if let Some(i) = o.ways.iter().position(|w| Some(w.0) == to) {
            let w = o.ways.remove(i);
            o.ways.push(w);
            o.thumbs.on_top(o.hwnd, w.0);
        }
        o.t.to(0.0, 190, Curve::Out);
        gdi::invalidate(o.hwnd);
        Some((o.hwnd, o.before))
    }) else {
        return;
    };
    let to = to.unwrap_or(before);
    if unsafe { IsWindowVisible(to).as_bool() } {
        tasks::activate(to);
    }
    if unsafe { GetForegroundWindow() } == hwnd {
        // Nobody takes the keyboard: Windows finds one when this window goes.
        close();
    }
}

/// One frame of the flight: Windows moves the pictures, and what Hull drew is seen more or less of.
fn fly(o: &mut Overview) {
    let k = o.t.value();
    let between = |a: i32, b: i32| a + ((b - a) as f32 * k).round() as i32;
    let want: Vec<(HWND, RECT)> = o.ways.iter().map(|(h, a, b)| (*h, RECT { left: between(a.left, b.left), top: between(a.top, b.top), right: between(a.right, b.right), bottom: between(a.bottom, b.bottom) })).collect();
    o.thumbs.sync(o.hwnd, &want);
    if !o.flying {
        return;
    }
    o.surf.fade((k * 1.3).clamp(0.0, 1.0));
    if !o.t.done() {
        return anim::frame(o.hwnd);
    }
    o.flying = false;
    if o.open {
        // Pictures that came meanwhile.
        gdi::invalidate(o.hwnd);
    } else {
        gone(o);
    }
}

/// Draws again what looks different now that `now` is what the pointer is on, or what is chosen, and `was` no longer.
fn change(a: &mut App, was: Option<Hit>, now: Option<Hit>) {
    let of = |h: Hit| match h {
        Hit::Close(i) => Hit::Card(i),
        h => h,
    };
    let (was, now) = (was.map(of), now.map(of));
    let parts: Vec<R> = [was, now.filter(|n| Some(*n) != was)].into_iter().flatten().filter_map(|h| a.overview.hits.iter().find(|x| x.1 == h).map(|x| x.0.inset(-2.0))).collect();
    if a.overview.flying || !parts.into_iter().all(|p| paint(a, Some(p))) {
        gdi::invalidate(a.overview.hwnd);
    }
}

/// Where the previews go on a screen of this size: under the desktops, above the line of help. Pure.
fn room(sw: f32, sh: f32) -> R {
    let extra_mon = if gdi::monitors().len() > 1 { 40.0 } else { 0.0 };
    let top = super::topbar::height() + 18.0 + 36.0 + extra_mon + 16.0;
    R::new(28.0, top, sw - 56.0, (sh - top - 52.0).max(120.0))
}

/// The size of one preview's cell, its header included. A few windows do not fill the screen: it would look as if one of
/// them was open. Pure.
fn cell(cols: usize, rows: usize, area: R) -> (f32, f32) {
    let w = (area.w - GAP * (cols - 1) as f32) / cols as f32;
    let h = (area.h - GAP * (rows - 1) as f32) / rows as f32;
    (w.min(area.w * 0.7), h.min(area.h * 0.8))
}

/// Columns and rows for `n` previews in a `w` x `h` area, near the shape of a screen. Pure.
pub fn grid(n: usize, w: f32, h: f32) -> (usize, usize) {
    if n == 0 {
        return (1, 1);
    }
    let mut best = (1, n, 0.0f32);
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let cw = (w - GAP * (cols - 1) as f32) / cols as f32;
        let ch = (h - GAP * (rows - 1) as f32) / rows as f32 - HEAD;
        // The size a 16:10 preview gets in such a cell.
        let k = (cw / 16.0).min(ch / 10.0);
        if k > best.2 {
            best = (cols, rows, k);
        }
    }
    (best.0, best.1)
}

fn render(a: &mut App) {
    paint(a, None);
}

/// Draws it, or only `part` of it. Returns whether it is drawn.
fn paint(a: &mut App, part: Option<R>) -> bool {
    let pics = a.taskbar.pics.clone();
    let o = &mut a.overview;
    if !o.open {
        return true;
    }
    let s = gdi::screen();
    let scale = o.surf.scale;
    let (sw, sh) = ((s.right - s.left) as f32 / scale, (s.bottom - s.top) as f32 / scale);
    let items = o.items.clone();
    let sizes = o.sizes.clone();
    let (sel, hover, desktops) = (o.sel, o.hover, o.desktops);
    let monitors = o.monitors.clone();
    let dragging = o.dragging;
    let drag_pt = o.drag_pt;
    let drop_target = o.drop_target;
    let mut hits = Vec::new();
    let mut thumbs: Vec<(usize, R)> = Vec::new();
    let picture = |c: &mut draw::Canvas| {
        c.rect(0.0, 0.0, sw, sh, theme::BLACK.alpha(0.62));
        // The desktops, along the top.
        let top = super::topbar::height() + 18.0;
        let (n_d, cur_d) = desktops;
        let dw = 116.0;
        // One piece, the desktop there is now lit in it.
        let all = R::new((sw - n_d as f32 * dw) / 2.0 - 3.0, top, n_d as f32 * dw + 6.0, 36.0);
        c.rrect(all.x, all.y, all.w, all.h, round::CARD, theme::solid());
        for i in 0..n_d {
            let r = R::new(all.x + 3.0 + i as f32 * dw, top, dw, all.h);
            let on = i == cur_d;
            let hov = hover == Some(Hit::Desktop(i));
            let drop_here = dragging.is_some() && drop_target == Some(Hit::Desktop(i)) && !on;
            if drop_here {
                c.rrect(r.x, r.y + 3.0, r.w, r.h - 6.0, round::CARD - 3.0, theme::accent().alpha(0.32));
                c.rrect_line(r.x, r.y + 3.0, r.w, r.h - 6.0, round::CARD - 3.0, theme::accent(), 1.6);
            } else if on || hov {
                c.rrect(r.x, r.y + 3.0, r.w, r.h - 6.0, round::CARD - 3.0, if on { theme::fill_sel().alpha(1.4) } else { theme::fill() });
            }
            let lbl = if drop_here { format!("→ Bureau {}", i + 1) } else { format!("Bureau {}", i + 1) };
            c.text(&lbl, r.x, r.y + 8.0, r.w, 20.0, &Text::new(13.0, if drop_here { theme::accent() } else if on { theme::text() } else { theme::muted() }).w(if on || drop_here { 600 } else { 500 }).center());
            hits.push((r, Hit::Desktop(i)));
        }
        // Screens strip (shown when 2+ monitors are connected) for drag-to-monitor.
        if monitors.len() > 1 {
            let mtop = top + 44.0;
            let mw = 132.0;
            let mall = R::new((sw - monitors.len() as f32 * mw) / 2.0 - 3.0, mtop, monitors.len() as f32 * mw + 6.0, 30.0);
            c.rrect(mall.x, mall.y, mall.w, mall.h, round::CARD, theme::solid());
            let dragged_mon = dragging.and_then(|di| items.get(di)).map(|t| gdi::monitor_of(t.hwnd));
            for (mi, mr) in monitors.iter().enumerate() {
                let r = R::new(mall.x + 3.0 + mi as f32 * mw, mtop, mw, mall.h);
                let is_src = dragged_mon.is_some_and(|dm| super::taskbar::same(&dm, mr));
                let drop_here = dragging.is_some() && drop_target == Some(Hit::Monitor(mi));
                if drop_here {
                    c.rrect(r.x, r.y + 3.0, r.w, r.h - 6.0, round::CARD - 3.0, theme::accent().alpha(0.32));
                    c.rrect_line(r.x, r.y + 3.0, r.w, r.h - 6.0, round::CARD - 3.0, theme::accent(), 1.6);
                } else if is_src {
                    c.rrect(r.x, r.y + 3.0, r.w, r.h - 6.0, round::CARD - 3.0, theme::fill_sel());
                }
                let lbl = if drop_here { format!("→ Écran {}", mi + 1) } else { format!("Écran {}", mi + 1) };
                c.text(&lbl, r.x, r.y + 6.0, r.w, 18.0, &Text::new(12.0, if drop_here { theme::accent() } else if is_src { theme::text() } else { theme::muted() }).w(if drop_here || is_src { 600 } else { 500 }).center());
                hits.push((r, Hit::Monitor(mi)));
            }
        }
        if items.is_empty() {
            c.text("Aucune fenêtre ouverte", 0.0, sh / 2.0 - 12.0, sw, 24.0, &Text::new(16.0, ON_DARK).center());
            return;
        }
        // The previews.
        let area = room(sw, sh);
        let (cols, rows) = grid(items.len(), area.w, area.h);
        let (cw, ch) = cell(cols, rows, area);
        let total_h = rows as f32 * ch + (rows - 1) as f32 * GAP;
        for (i, t) in items.iter().enumerate() {
            let (row, col) = (i / cols, i % cols);
            let in_row = if row == rows - 1 { items.len() - row * cols } else { cols };
            let row_w = in_row as f32 * cw + (in_row - 1) as f32 * GAP;
            let cell = R::new(area.cx() - row_w / 2.0 + col as f32 * (cw + GAP), area.cy() - total_h / 2.0 + row as f32 * (ch + GAP), cw, ch);
            let on = i == sel;
            let hov = matches!(hover, Some(Hit::Card(j)) | Some(Hit::Close(j)) if j == i);
            // The preview's own shape inside the cell, under a header row.
            let (w, h) = sizes.get(i).copied().unwrap_or((16.0, 10.0));
            let (px_, py_, pw, ph) = thumbs::fit(w, h, cell.x, cell.y + HEAD, cell.w, cell.h - HEAD);
            let card = R::new(px_ - 8.0, py_ - HEAD, pw + 16.0, ph + HEAD + 8.0);
            c.rrect(card.x, card.y, card.w, card.h, round::CARD, if on || hov { theme::solid_sel() } else { theme::solid() });
            if on {
                c.rrect_line(card.x, card.y, card.w, card.h, round::CARD, theme::accent(), 1.5);
            }
            // Header: icon, title, and a close button on hover.
            let ir = R::new(card.x + 10.0, card.y + 8.0, 18.0, 18.0);
            match pics.get(&(t.hwnd.0 as isize)).cloned().flatten() {
                _ if util::class_name(t.hwnd) == "HullSettings" => c.keel(ir, theme::icon()),
                Some(p) => c.picture(&p, ir.x, ir.y, ir.w, 1.0),
                None => c.letter_tile(&t.title, ir, 5.0),
            }
            let exe = t.exe.as_deref().map(util::file_name).unwrap_or("");
            let label = if t.title.is_empty() { exe.to_string() } else { t.title.clone() };
            c.text(&label, ir.right() + 8.0, card.y + 8.0, card.w - 72.0, 20.0, &Text::new(12.5, theme::text()).w(500));
            if hov {
                let xr = R::new(card.right() - 32.0, card.y + 5.0, 24.0, 24.0);
                if hover == Some(Hit::Close(i)) {
                    c.rrect(xr.x, xr.y, xr.w, xr.h, round::CHIP, theme::DANGER.alpha(0.9));
                }
                c.icon(icon::CLOSE, xr.cx(), xr.cy(), 14.0, theme::text(), 1.8);
                hits.push((xr, Hit::Close(i)));
            }
            let pr = R::new(px_, py_, pw, ph);
            if t.minimized {
                // A minimized window has no picture to show: its icon, larger.
                c.rrect(pr.x, pr.y, pr.w, pr.h, round::CHIP, theme::fill());
                let isz = (pr.h * 0.4).min(64.0);
                match pics.get(&(t.hwnd.0 as isize)).cloned().flatten() {
                    Some(p) => c.picture(&p, pr.cx() - isz / 2.0, pr.cy() - isz / 2.0 - 8.0, isz, 0.8),
                    None => c.letter_tile(&t.title, R::new(pr.cx() - isz / 2.0, pr.cy() - isz / 2.0 - 8.0, isz, isz), 10.0),
                }
                c.text("Réduite", pr.x, pr.cy() + isz / 2.0, pr.w, 18.0, &Text::new(11.5, theme::muted()).center());
            } else {
                c.rrect(pr.x, pr.y, pr.w, pr.h, round::CHIP, theme::fill());
                thumbs.push((i, pr));
            }
            hits.push((card, Hit::Card(i)));
        }
        // Floating drag chip under pointer while dragging a window card.
        if let Some(di) = dragging {
            if let Some(t) = items.get(di) {
                let exe = t.exe.as_deref().map(util::file_name).unwrap_or("");
                let name = if t.title.is_empty() { exe } else { t.title.as_str() };
                let badge = match drop_target {
                    Some(Hit::Desktop(d)) if d != desktops.1 => format!(" → Bureau {}", d + 1),
                    Some(Hit::Monitor(m)) => format!(" → Écran {}", m + 1),
                    _ => String::new(),
                };
                let pill_text = format!("{name}{badge}");
                let pw = (draw::measure(&pill_text, &Text::new(12.5, theme::text()).w(600)) + 44.0).clamp(140.0, 320.0);
                let g = R::new((drag_pt.0 - pw / 2.0).clamp(8.0, sw - pw - 8.0), (drag_pt.1 - 18.0).clamp(8.0, sh - 44.0), pw, 36.0);
                c.rrect(g.x, g.y, g.w, g.h, round::CARD, theme::solid_sel().alpha(0.95));
                c.rrect_line(g.x, g.y, g.w, g.h, round::CARD, theme::accent(), 1.5);
                let ir = R::new(g.x + 10.0, g.y + 9.0, 18.0, 18.0);
                match pics.get(&(t.hwnd.0 as isize)).cloned().flatten() {
                    Some(p) => c.picture(&p, ir.x, ir.y, ir.w, 1.0),
                    None => c.letter_tile(&t.title, ir, 5.0),
                }
                c.text(&pill_text, ir.right() + 8.0, g.y + 8.0, g.w - 40.0, 20.0, &Text::new(12.5, theme::text()).w(600));
            }
        }
        let hint = if monitors.len() > 1 {
            "Cliquez pour basculer   ·   Glissez vers un bureau ou un écran   ·   Échap pour fermer"
        } else {
            "Cliquez pour basculer   ·   Glissez vers un bureau   ·   Échap pour fermer"
        };
        c.text(hint, 0.0, sh - 34.0, sw, 20.0, &Text::new(12.0, ON_DARK).center());
    };
    if let Some(p) = part {
        if !o.surf.patch(p, picture) {
            return false;
        }
    } else {
        o.surf.draw(sw, sh, picture);
    }
    // Close buttons first: they sit on top of their card.
    hits.sort_by_key(|(_, h)| !matches!(h, Hit::Close(_)));
    o.hits = hits;
    if part.is_some() {
        return true;
    }
    o.surf.present(s.left, s.top, if o.flying { 0.0 } else { 1.0 });
    o.ways = thumbs
        .iter()
        .rev()
        .filter_map(|(i, r)| {
            let t = items.get(*i)?;
            let at = gdi::window_rect(t.hwnd);
            let from = RECT { left: at.left - s.left, top: at.top - s.top, right: at.right - s.left, bottom: at.bottom - s.top };
            Some((t.hwnd, from, RECT { left: o.surf.px(r.x), top: o.surf.px(r.y), right: o.surf.px(r.right()), bottom: o.surf.px(r.bottom()) }))
        })
        .collect();
    fly(o);
    true
}

/// The pointer goes to another window (`selftest frames`).
pub fn point_now() {
    with_app(|a| {
        let was = a.overview.hover;
        a.overview.hover = Some(Hit::Card(if was == Some(Hit::Card(0)) { 1 } else { 0 }));
        change(a, was, a.overview.hover);
    });
}

fn hit_at(x: i32, y: i32) -> Option<Hit> {
    with_app(|a| {
        let (dx, dy) = a.overview.surf.dip(x, y);
        a.overview.hits.iter().find(|(r, _)| r.contains(dx, dy)).map(|(_, h)| *h)
    })
    .flatten()
}

fn pick(i: usize) {
    leave(with_app(|a| a.overview.items.get(i).map(|t| t.hwnd)).flatten());
}

/// Moves `target` onto monitor rectangle `mon`, preserving its maximized state and clamping size to fit.
fn move_window_to_monitor(target: HWND, mon: RECT) {
    let was_max = unsafe { IsZoomed(target).as_bool() };
    if was_max {
        unsafe {
            let _ = ShowWindow(target, SW_RESTORE);
        }
    }
    let mut rc = RECT::default();
    unsafe {
        let _ = GetWindowRect(target, &mut rc);
    }
    let mw = (mon.right - mon.left).max(1);
    let mh = (mon.bottom - mon.top).max(1);
    let w = (rc.right - rc.left).clamp(160, mw);
    let h = (rc.bottom - rc.top).clamp(120, mh);
    let x = mon.left + (mw - w) / 2;
    let y = mon.top + (mh - h) / 2;
    unsafe {
        let _ = SetWindowPos(target, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    if was_max {
        unsafe {
            let _ = ShowWindow(target, SW_MAXIMIZE);
        }
    }
}

fn close_window(i: usize) {
    let Some((target, hwnd)) = with_app(|a| a.overview.items.get(i).map(|t| (t.hwnd, a.overview.hwnd))).flatten() else { return };
    tasks::close(target);
    // The list again once the window had time to go.
    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER_REFRESH, 350, None);
    }
}

fn move_sel(vk: usize) {
    with_app(|a| {
        let o = &mut a.overview;
        let n = o.items.len();
        if n == 0 {
            return;
        }
        let s = gdi::screen();
        let area = room((s.right - s.left) as f32 / o.surf.scale, (s.bottom - s.top) as f32 / o.surf.scale);
        let (cols, _) = grid(n, area.w, area.h);
        let was = o.sel;
        o.sel = match vk {
            0x25 => (o.sel + n - 1) % n,
            0x27 | 0x09 => (o.sel + 1) % n,
            0x26 => o.sel.saturating_sub(cols),
            0x28 => (o.sel + cols).min(n - 1),
            _ => o.sel,
        };
        let now = o.sel;
        change(a, Some(Hit::Card(was)), Some(Hit::Card(now)));
    });
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // On its way out it takes nothing any more.
    if matches!(msg, WM_KEYDOWN | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONUP | WM_MOUSEACTIVATE) && !with_app(|a| a.overview.open).unwrap_or(true) {
        return LRESULT(if msg == WM_MOUSEACTIVATE { MA_NOACTIVATE as isize } else { 0 });
    }
    match msg {
        super::WM_HULL_REDRAW => {
            gdi::redraw_taken(hwnd);
            with_app(|a| if a.overview.flying { fly(&mut a.overview) } else { render(a) });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_REFRESH => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_REFRESH);
            }
            if with_app(|a| a.overview.open).unwrap_or(false) {
                let sel = with_app(|a| a.overview.sel).unwrap_or(0);
                with_app(|a| {
                    a.overview.open = false;
                    a.overview.thumbs.clear();
                });
                let before = with_app(|a| a.overview.before).unwrap_or_default();
                open();
                with_app(|a| {
                    // The others only close up.
                    (a.overview.before, a.overview.flying) = (before, false);
                    a.overview.t.set(1.0);
                    a.overview.sel = sel.min(a.overview.items.len().saturating_sub(1));
                    render(a);
                });
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = util::lparam_point(lparam);
            if let Some(Hit::Card(i)) = hit_at(x, y) {
                with_app(|a| {
                    a.overview.drag_start = Some((i, x, y));
                    a.overview.dragging = None;
                    a.overview.drop_target = None;
                    a.overview.sel = i;
                });
                unsafe {
                    SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let had_drag = with_app(|a| {
                let was = a.overview.dragging.is_some();
                a.overview.drag_start = None;
                a.overview.dragging = None;
                a.overview.drop_target = None;
                was
            })
            .unwrap_or(false);
            if had_drag {
                gdi::invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = util::lparam_point(lparam);
            let h = hit_at(x, y);
            let mut redraw_full = false;
            with_app(|a| {
                if let Some((di, sx, sy)) = a.overview.drag_start {
                    if a.overview.dragging.is_none() && ((x - sx).abs() > 8 || (y - sy).abs() > 8) {
                        a.overview.dragging = Some(di);
                    }
                    if a.overview.dragging.is_some() {
                        let pt = a.overview.surf.dip(x, y);
                        a.overview.drag_pt = pt;
                        a.overview.drop_target = a.overview.hits.iter().find(|(r, ht)| matches!(ht, Hit::Desktop(_) | Hit::Monitor(_)) && r.contains(pt.0, pt.1)).map(|(_, ht)| *ht);
                        redraw_full = true;
                        return;
                    }
                }
                let was = std::mem::replace(&mut a.overview.hover, h);
                if was != h {
                    change(a, was, h);
                }
            });
            if redraw_full {
                gdi::invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            let (x, y) = util::lparam_point(lparam);
            if msg == WM_LBUTTONUP {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let dragged = with_app(|a| {
                    a.overview.drag_start = None;
                    let d = a.overview.dragging.take();
                    let t = a.overview.drop_target.take();
                    (d, t)
                });
                if let Some((Some(di), target)) = dragged {
                    match target {
                        Some(Hit::Desktop(to)) => {
                            let info = with_app(|a| {
                                let cur = a.overview.desktops.1;
                                let win = a.overview.items.get(di).map(|t| t.hwnd)?;
                                Some((win, cur))
                            })
                            .flatten();
                            if let Some((win, cur)) = info {
                                if to != cur {
                                    close();
                                    let raw = win.0 as isize;
                                    super::spawn("hull-carry-desktop", move || {
                                        let h = HWND(raw as *mut _);
                                        if let Err(e) = crate::sys::desktops::carry(h, to) {
                                            super::ui_call(move || super::island::hint(icon::WARN, e));
                                        }
                                    });
                                } else {
                                    gdi::invalidate(hwnd);
                                }
                            }
                        }
                        Some(Hit::Monitor(mi)) => {
                            let info = with_app(|a| {
                                let win = a.overview.items.get(di).map(|t| t.hwnd)?;
                                let mr = *a.overview.monitors.get(mi)?;
                                Some((win, mr))
                            })
                            .flatten();
                            if let Some((win, mr)) = info {
                                move_window_to_monitor(win, mr);
                                super::island::hint(icon::DESKTOP, format!("Fenêtre déplacée sur l'écran {}", mi + 1));
                                unsafe {
                                    let _ = SetTimer(Some(hwnd), TIMER_REFRESH, 120, None);
                                }
                            }
                        }
                        _ => gdi::invalidate(hwnd),
                    }
                    return LRESULT(0);
                }
            }
            match (hit_at(x, y), msg == WM_MBUTTONUP) {
                (Some(Hit::Close(i)), _) | (Some(Hit::Card(i)), true) => close_window(i),
                (Some(Hit::Card(i)), false) => pick(i),
                (Some(Hit::Desktop(i)), _) => {
                    let cur = with_app(|a| a.overview.desktops.1).unwrap_or(0);
                    close();
                    crate::sys::desktops::switch(i as i32 - cur as i32);
                }
                (None, false) => leave(None),
                _ => {}
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wparam.0 {
                0x1B => leave(None),
                0x0D => {
                    let i = with_app(|a| a.overview.sel).unwrap_or(0);
                    pick(i);
                }
                k @ (0x25..=0x28 | 0x09) => move_sel(k),
                0x2E => {
                    let i = with_app(|a| a.overview.sel).unwrap_or(0);
                    close_window(i);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if util::loword(wparam.0) as u32 == WA_INACTIVE && with_app(|a| a.overview.open).unwrap_or(false) {
                close();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            super::request_quit();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grid_is_near_square_on_a_wide_screen() {
        assert_eq!(super::grid(1, 1300.0, 700.0), (1, 1));
        assert_eq!(super::grid(4, 1300.0, 700.0), (2, 2));
        let (c, r) = super::grid(7, 1300.0, 700.0);
        assert!(c * r >= 7 && c >= r);
    }

    #[test]
    fn previews_use_the_room_there_is() {
        let area = super::room(1440.0, 900.0);
        for n in 1..=12 {
            let (cols, rows) = super::grid(n, area.w, area.h);
            let (w, h) = super::cell(cols, rows, area);
            assert!(cols as f32 * w + (cols - 1) as f32 * super::GAP <= area.w + 0.1 && rows as f32 * h + (rows - 1) as f32 * super::GAP <= area.h + 0.1, "{n} fit");
        }
        let (w, _) = super::cell(1, 1, area);
        assert!(w > 900.0 && w < area.w * 0.75, "one is large, and still a preview: {w}");
    }
}
