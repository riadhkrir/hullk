//! The island: one black pill at the top centre with the date and time, and what goes on beside them. On a bar in one piece
//! the bar shows them itself, and there is no island. Volume, brightness, confirmations and notifications come in pop-ups of
//! their own below it (see `popup`), so nothing ever covers it.
//!
//! The window is fixed in size and mostly transparent: clicks pass through every pixel the pill does not cover.

use std::sync::atomic::AtomicU8;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::anim::{self, Curve, Tween};
use super::draw::{self, R, Surface, Text, icon, theme};
use super::config::BarForm;
use super::notif::Item;
use super::topbar::Geo;
use super::{App, gdi, with_app};
use crate::util;

/// What the pop-ups show now (0 nothing, 1 level, 2 notification, 3 hint), for the self-tests.
pub static MODE: AtomicU8 = AtomicU8::new(0);

const WIN_W: f32 = 640.0;
const WIN_H: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Volume,
    Brightness,
}

#[derive(Clone, Debug)]
pub enum Show {
    /// `None`: muted.
    Level(Level, Option<f32>),
    Note(Item),
    Hint(&'static str, String),
}

pub struct Island {
    pub hwnd: HWND,
    surf: Surface,
    w: Tween,
    h: Tween,
    pill: R,
    minute: String,
    /// What is beside the clock now, and where each was drawn last.
    row: Vec<Part>,
    hits: Vec<(R, &'static str)>,
    /// Where the top bar's layout puts the island: its centre's offset from the screen's centre (DIPs), and whether the
    /// it shows at all.
    pub dx: f32,
    pub idle_shown: bool,
    /// Nothing of it can be seen, and it was drawn since.
    pub away: bool,
}

impl Island {
    pub fn create() -> Island {
        let class = gdi::register_class("HullIsland", Some(proc_));
        let hwnd = draw::layered_popup(class, WS_EX_TOPMOST | WS_EX_NOACTIVATE);
        Island {
            hwnd,
            surf: Surface::new(hwnd),
            w: Tween::new(140.0),
            h: Tween::new(26.0),
            pill: R::default(),
            minute: String::new(),
            row: Vec::new(),
            hits: Vec::new(),
            dx: 0.0,
            idle_shown: true,
            away: false,
        }
    }
}

impl Island {
    /// See `Surface::rest_when_still`.
    pub fn rest_when_still(&mut self) {
        self.surf.rest_when_still();
    }
}

pub fn start() {
    with_app(|a| {
        let s = idle_size(a);
        a.island.w.set(s.0);
        a.island.h.set(s.1);
        render(a);
        draw::show(a.island.hwnd, true, false);
    });
}

pub fn clock() -> (String, String) {
    let t = super::film::local_time();
    let h24 = super::config::get().clock_24h;
    const DAYS: [&str; 7] = ["Dimanche", "Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi"];
    const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    (
        format!("{} {} {} {}", DAYS[t.wDayOfWeek as usize % 7], t.wDay, MONTHS[(t.wMonth as usize).saturating_sub(1) % 12], t.wYear),
        if h24 { format!("{:02}:{:02}", t.wHour, t.wMinute) } else { format!("{}:{:02} {}", (t.wHour + 11) % 12 + 1, t.wMinute, if t.wHour < 12 { "AM" } else { "PM" }) },
    )
}

pub fn date_t() -> Text {
    Text::new(12.5, theme::text()).num()
}
pub fn time_t() -> Text {
    Text::new(12.5, theme::text()).w(600).num()
}

/// One thing in the idle island: the clock, or what is live beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// "clock", or an id of `config::ISLAND_SHOWS`.
    pub id: &'static str,
    icon: &'static str,
    text: String,
    colour: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tone {
    Plain,
    Accent,
    Warn,
    Good,
}

/// The longest a title gets in there (DIPs); an appointment has its time before it.
const PART_W: f32 = 130.0;
const EVENT_W: f32 = 200.0;
const PART_GAP: f32 = 12.0;

/// What the idle island shows, from left to right: at most one thing before the clock and one after it, the most pressing
/// first, then what uses the microphone or the camera. Nothing: there is no island until something goes on.
pub fn parts(a: &App) -> Vec<Part> {
    let c = super::config::get();
    let x = &a.extras;
    let part = |id, icon, text: String, colour| Part { id, icon, text, colour };
    let mut v = Vec::new();
    if let Some(k) = x.code.as_ref().filter(|_| c.island_shows("codes")) {
        v.push(part("codes", icon::KEY, k.code.clone(), Tone::Accent));
    }
    if let Some(t) = x.timer.as_ref().filter(|_| c.island_shows("timer")) {
        v.push(part("timer", if t.running() { icon::TIMER } else { icon::PAUSE }, crate::sys::when::countdown(t.left()), if t.running() { Tone::Accent } else { Tone::Plain }));
    }
    if c.island_shows("event") {
        let now = super::extras::now();
        if let Some(e) = x.next(now)
            && let Some(when) = super::extras::nears(&e, now, c.clock_24h)
        {
            v.push(part("event", icon::CALENDAR, format!("{when}  {}", e.title), if !e.all_day && e.start - now <= 5 { Tone::Warn } else { Tone::Plain }));
        }
    }
    if let Some(m) = a.quick.media.as_ref().filter(|m| c.island_shows("media") && m.playing) {
        v.push(part("media", icon::MUSIC, m.title.clone(), Tone::Plain));
    }
    v.truncate(2);
    // One clock is enough: with one of its own on the bar or the dock, only what goes on shows here.
    if c.zone_of("clock").is_none() {
        let at = v.len().min(1);
        v.insert(at, part("clock", "", String::new(), Tone::Plain));
    }
    if c.island_shows("in-use") {
        if !x.in_use.camera.is_empty() {
            v.push(part("in-use", icon::CAMERA, String::new(), Tone::Good));
        }
        if !x.in_use.mic.is_empty() {
            v.push(part("in-use", icon::MIC, String::new(), Tone::Warn));
        }
    }
    v
}

fn part_t(p: &Part) -> Text {
    Text::new(12.5, tone(p.colour)).w(600).num()
}

fn tone(t: Tone) -> draw::Color {
    match t {
        Tone::Plain => theme::text(),
        Tone::Accent => theme::accent(),
        Tone::Warn => theme::low(),
        Tone::Good => theme::good(),
    }
}

fn part_width(p: &Part) -> f32 {
    match p.id {
        "clock" => clock_width(),
        _ if p.text.is_empty() => 14.0,
        _ => 14.0 + 6.0 + draw::measure(&p.text, &part_t(p)).min(if p.id == "event" { EVENT_W } else { PART_W }),
    }
}

/// How wide the date and the time are on one line.
pub fn clock_width() -> f32 {
    let (d, t) = clock();
    draw::measure(&d, &date_t()) + draw::measure(&t, &time_t()) + 10.0
}

/// Draws them on one line, `x` being where it begins.
pub fn draw_clock(c: &mut draw::Canvas, x: f32, y: f32, h: f32) {
    let (d, t) = clock();
    let dw = draw::measure(&d, &date_t());
    c.text(&d, x, y, dw + 2.0, h, &date_t());
    c.text(&t, x + dw + 10.0, y, draw::measure(&t, &time_t()) + 2.0, h, &time_t());
}

/// How wide the idle island is with these: nothing to say, no island.
pub fn row_width(v: &[Part]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    span(v, clock_width()) + 32.0
}

/// How long they are side by side, the clock being `clock` wide.
pub fn span(v: &[Part], clock: f32) -> f32 {
    v.iter().map(|p| if p.id == "clock" { clock } else { part_width(p) }).sum::<f32>() + PART_GAP * v.len().saturating_sub(1) as f32
}

/// Draws them in the middle of `r`; returns where each is.
pub fn draw_row(c: &mut draw::Canvas, r: R, v: &[Part]) -> Vec<(R, &'static str)> {
    draw_parts(c, r, v, clock_width(), |c, x| draw_clock(c, x, r.y, r.h))
}

/// The same with another clock, `cw` wide: the dock's has two lines.
pub fn draw_parts(c: &mut draw::Canvas, r: R, v: &[Part], cw: f32, clock: impl Fn(&mut draw::Canvas, f32)) -> Vec<(R, &'static str)> {
    let mut x = r.cx() - span(v, cw) / 2.0;
    let mut hits = Vec::new();
    for p in v {
        let w = if p.id == "clock" { cw } else { part_width(p) };
        if p.id == "clock" {
            clock(c, x);
        } else {
            c.icon(p.icon, x + 7.0, r.cy(), 14.0, tone(p.colour), 1.9);
            c.text(&p.text, x + 20.0, r.y, w - 18.0, r.h, &part_t(p));
        }
        hits.push((R::new(x - PART_GAP / 2.0, r.y, w + PART_GAP, r.h), p.id));
        x += w + PART_GAP;
    }
    hits
}

/// The picture of one alone, where there is no room for its words.
pub fn draw_icon(c: &mut draw::Canvas, p: &Part, cx: f32, cy: f32) {
    c.icon(p.icon, cx, cy, 15.0, tone(p.colour), 1.9);
}

/// What the tip of one says.
pub fn part_said(a: &App, id: &str) -> String {
    let x = &a.extras;
    match id {
        "codes" => x.code.as_ref().map(|c| format!("Copy the code from {}", c.from)).unwrap_or_default(),
        "timer" => x.timer.as_ref().map(|t| if t.name.is_empty() { format!("Timer of {}", crate::sys::when::length_said(t.total)) } else { t.name.clone() }).unwrap_or_default(),
        "event" => x.tell("event", super::config::get().clock_24h).sub,
        "media" => a.quick.media.as_ref().map(|m| if m.artist.is_empty() { m.title.clone() } else { format!("{}\n{}", m.title, m.artist) }).unwrap_or_default(),
        "in-use" => x.tell("in-use", true).sub,
        _ => String::new(),
    }
}

/// A click on one.
pub fn part_click(id: &'static str) {
    match id {
        "codes" => super::extras::code_take(),
        "timer" => super::quick::toggle_detail("timer"),
        "media" => super::quick::toggle(),
        "in-use" => super::opening::uri(if with_app(|a| a.extras.in_use.mic.is_empty()).unwrap_or(false) { "ms-settings:privacy-webcam" } else { "ms-settings:privacy-microphone" }),
        _ => super::calendar::toggle(),
    }
}

fn idle_size(a: &App) -> (f32, f32) {
    // On a bar in one piece the date and time are the bar's own, and there is no island while nothing goes on.
    let g = Geo::now();
    (row_width(&parts(a)).min(WIN_W), if g.form.whole() { 0.0 } else { g.tall })
}

/// Volume or brightness changed: the pop-up shows a level meter for a moment (apart from the bar).
pub fn level(kind: Level, value: Option<f32>) {
    super::popup::show(Show::Level(kind, value));
}

/// A short confirmation ("Wi-Fi off"), in the pop-up.
pub fn hint(icon: &'static str, text: impl Into<String>) {
    super::popup::show(Show::Hint(icon, text.into()));
}

/// Once a second: redraw when the minute changes.
pub fn tick() {
    with_app(|a| {
        let (d, t) = clock();
        let m = format!("{d}{t}");
        // A timer or an event beside the clock: they change by themselves.
        let row = parts(a);
        if m != a.island.minute || row != a.island.row {
            if m != a.island.minute {
                // The clock elsewhere, and what is said of the time until something.
                super::extras::redraw(a, &["clock", "island", "event"]);
            }
            a.island.minute = m;
            if super::config::get().bar_form().whole() || (row_width(&row) - row_width(&a.island.row)).abs() > 0.5 {
                gdi::invalidate(a.topbar.hwnd);
            }
            if row != a.island.row && drawn_elsewhere() {
                super::extras::redraw(a, &["island"]);
                a.island.row = row;
            }
            let (w, h) = idle_size(a);
            a.island.w.to(w, 420, Curve::Settle);
            a.island.h.to(h, 420, Curve::Settle);
            gdi::invalidate(a.island.hwnd);
        }
    });
}

/// The dock or a side bar shows what goes on, and not the pill at the top.
fn drawn_elsewhere() -> bool {
    let c = super::config::get();
    c.bar_edge != super::config::Edge::Top || c.zone_of("island").is_some_and(|z| z > 2)
}

/// The settings changed (font, size, clock): the idle pill takes its new size.
pub fn refit() {
    with_app(|a| {
        let (w, h) = idle_size(a);
        a.island.w.to(w, 300, Curve::Settle);
        a.island.h.to(h, 300, Curve::Settle);
        gdi::invalidate(a.island.hwnd);
        // The bar keeps its place free.
        gdi::invalidate(a.topbar.hwnd);
        if drawn_elsewhere() {
            super::extras::redraw(a, &["island"]);
        }
    });
}

pub fn hwnd() -> HWND {
    with_app(|a| a.island.hwnd).unwrap_or_default()
}

pub fn hidden(on: bool) {
    with_app(|a| unsafe {
        let _ = ShowWindow(a.island.hwnd, if on { SW_HIDE } else { SW_SHOWNOACTIVATE });
    });
}

fn render(a: &mut App) {
    let hwnd = a.island.hwnd;
    let row = parts(a);
    let reveal = if a.island.idle_shown { a.bar_reveal.value() } else { 0.0 };
    let is = &mut a.island;
    let (w, h) = (is.w.value(), is.h.value());
    let moving = !is.w.done() || !is.h.done() || a.bar_reveal.moving();
    is.surf.set_zoom(super::config::get().bar_zoom());
    let geo = Geo::now().sharp(is.surf.scale);
    let pill = R::new((WIN_W - w) / 2.0, geo.gap, w, if is.h.done() { h.min(geo.tall) } else { h });
    is.pill = pill;
    // Slid away with the bar, or the bar shows the time itself: not drawn again until it shows.
    let away = !moving && (reveal <= 0.0 || h < 1.0) && !super::shots::active() && !super::film::on();
    if std::mem::replace(&mut is.away, away) && away {
        is.row = row;
        return;
    }
    let mut hits = Vec::new();
    let bar_look = super::config::get().bar_bar_look();
    draw::with_bar_look(bar_look, || is.surf.draw(WIN_W, WIN_H, |c| {
        if h < 1.0 || w < 1.0 {
            return;
        }
        if geo.form == BarForm::Hanging {
            c.hanging(pill, super::config::Edge::Top, 13.0);
        } else {
            c.ground(pill.x, pill.y, pill.w, pill.h, 13.0);
            c.rim(pill.x, pill.y, pill.w, pill.h, 13.0);
        }
        c.with_clip(pill.x, pill.y, pill.w, pill.h, 13.0, 1.0, |c| hits = draw_row(c, pill, &row));
    }));
    (is.row, is.hits) = (row, hits);
    let (sx, sy) = origin(&is.surf);
    let s = is.surf.scale;
    is.surf.present(sx + (is.dx * s) as i32, sy - ((1.0 - reveal) * (geo.strip + 10.0) * s) as i32, 1.0);
    if moving {
        anim::frame(hwnd);
    }
}

/// What a pop-up shows, drawn inside `pill`.
pub fn draw_content(c: &mut draw::Canvas, pill: R, show: &Show, lv: f32) {
    match show {
            Show::Level(kind, value) => {
                let cy = pill.cy();
                let ix = pill.x + 22.0;
                match kind {
                    Level::Volume => speaker(c, ix, cy, 16.0, *value, theme::text()),
                    Level::Brightness => c.icon(icon::SUN, ix, cy, 16.0, theme::text(), 1.8),
                }
                // Every number has the same room, so the line keeps its length while it fills.
                let t = Text::new(12.5, if value.is_some() { theme::text() } else { theme::muted() }).w(500).num().right();
                let nw = draw::measure(if value.is_some() { "100" } else { "Muet" }, &t).ceil() + 1.0;
                let (tx, nx) = (pill.x + 42.0, pill.right() - 16.0 - nw);
                let tw = nx - 12.0 - tx;
                c.rrect(tx, cy - 3.0, tw, 6.0, 3.0, theme::fill_sel().alpha(1.4));
                if value.is_some() {
                    c.rrect(tx, cy - 3.0, (tw * lv).max(6.0), 6.0, 3.0, theme::accent());
                }
                let label = value.map(|v| format!("{:.0}", v * 100.0)).unwrap_or_else(|| "Muet".into());
                c.text(&label, nx, pill.y, nw, pill.h, &t);
            }
            Show::Note(it) => {
                // In the middle of the pill's full height (it grows from the top).
                let side = super::notif::ICON;
                let tile = R::new(pill.x + 12.0, pill.y + (64.0 - side) / 2.0, side, side);
                super::notif::tile(c, it, tile);
                let tx = tile.right() + 12.0;
                let tw = pill.right() - tx - 16.0;
                let head = if it.title.is_empty() { it.app.as_str() } else { it.title.as_str() };
                c.text(head, tx, pill.y + 12.0, tw, 20.0, &Text::new(13.0, theme::text()).w(600));
                let body = if it.body.is_empty() { it.app.as_str() } else { it.body.as_str() };
                c.text(body, tx, pill.y + 30.0, tw, 22.0, &Text::new(12.0, theme::muted()));
            }
            Show::Hint(ic, text) => {
                let t = Text::new(12.5, theme::text()).w(500);
                let tw = draw::measure(text, &t);
                let x = pill.cx() - (16.0 + 10.0 + tw) / 2.0;
                c.icon(ic, x + 8.0, pill.cy(), 16.0, theme::text(), 1.8);
                c.text(text, x + 26.0, pill.y, tw + 2.0, pill.h, &t);
            }
    }
}

/// The speaker icon with as many waves as the level calls for (a cross when muted).
pub fn speaker(c: &mut draw::Canvas, cx: f32, cy: f32, size: f32, value: Option<f32>, col: draw::Color) {
    c.icon(icon::SPEAKER, cx, cy, size, col, 1.8);
    match value {
        None => c.icon(icon::MUTE_X, cx, cy, size, col, 1.8),
        Some(v) => {
            if v > 0.01 {
                c.icon(icon::WAVE1, cx, cy, size, col, 1.8);
            }
            if v > 0.5 {
                c.icon(icon::WAVE2, cx, cy, size, col, 1.8);
            }
        }
    }
}

fn origin(s: &Surface) -> (i32, i32) {
    let scr = gdi::screen();
    (scr.left + (scr.right - scr.left - s.px(WIN_W)) / 2, scr.top)
}

fn on_click(x: i32, y: i32, right: bool) {
    // None: beside it. What is live beside the clock, when that was clicked.
    let what = with_app(|a| {
        let (dx, dy) = a.island.surf.dip(x, y);
        a.island.pill.contains(dx, dy).then(|| a.island.hits.iter().find(|h| h.0.contains(dx, dy)).map(|h| h.1).filter(|id| *id != "clock"))
    })
    .flatten();
    let Some(live) = what else { return };
    if right {
        let at = with_app(|a| (a.topbar.hwnd, gdi::window_rect(a.island.hwnd)));
        if let Some((h, r)) = at {
            super::item_menu::for_item("island", super::screens::anchor_of(h, r, false));
        }
        return;
    }
    // As the bar's own item: the same place as a click on a clock, or a key.
    let at = with_app(|a| {
        let s = a.island.surf.scale;
        let w = gdi::window_rect(a.island.hwnd);
        let p = a.island.pill;
        (a.topbar.hwnd, gdi::rect(w.left + (p.x * s) as i32, w.top + (p.y * s) as i32, w.left + (p.right() * s) as i32, w.top + (p.bottom() * s) as i32))
    });
    if let Some((h, r)) = at {
        super::screens::anchor_at(h, r, false);
    }
    match live {
        Some(id) => part_click(id),
        // The clock: the calendar, under it.
        None => super::calendar::toggle(),
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        super::WM_HULL_REDRAW => {
            gdi::redraw_taken(hwnd);
            with_app(render);
            LRESULT(0)
        }
        // It can be dragged along the bar, to the dock, or away, as any other item.
        WM_LBUTTONDOWN => {
            super::itemdrag::press(super::itemdrag::Source::Item("island".into()));
            unsafe {
                windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            super::itemdrag::on_move();
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let (x, y) = util::lparam_point(lparam);
            if msg == WM_LBUTTONUP {
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                }
                if super::itemdrag::release() {
                    return LRESULT(0);
                }
            }
            on_click(x, y, msg == WM_RBUTTONUP);
            LRESULT(0)
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|a| a.island.away = false);
            gdi::invalidate(hwnd);
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => {
            super::request_quit();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
