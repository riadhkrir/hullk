//! The shelf: a tile beside the dock's apps where dragged files, pictures and folders wait until they are needed. They can
//! come one by one from different places and leave together: the tile itself drags all of them out, its panel any of them.
//!
//! The tile is an island of its own, so it can come and go without moving the apps. It shows while something is dragged
//! over the dock and while it holds anything; or always, or never, as the settings say (`[dock] shelf`). It can also be moved
//! among the items of the bar or the dock's ends, as any of them (`Hit::Shelf` there): then it always shows.
//!
//! What waits here stays where it is on the disk; the shelf only remembers it. What has no place of its own (a picture out
//! of a browser) is in Hull's folder (`sys::files`). The list is kept there too, for when Hull restarts.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::anim::{self, Curve, Tween};
use super::config::{self, Config};
use super::draw::{self, Canvas, R, Surface, Text, icon, round, theme};
use super::menu::{self, Entry, Mark};
use super::{App, gdi, with_app};
use crate::sys::files::{self, Ended, Taken};
use crate::sys::image::{self, Image};
use crate::util;

const COLS: usize = 4;
const CELL: (f32, f32) = (92.0, 104.0);
const THUMB: f32 = 60.0;
const PAD: f32 = 14.0;
/// Half the space between two files.
const BETWEEN: f32 = 2.0;
const W: f32 = CELL.0 * COLS as f32 + (PAD - BETWEEN) * 2.0;
const HEAD: f32 = 56.0;
const FOOT: f32 = 8.0 + 34.0 + PAD;
const EMPTY: f32 = 112.0;
/// Rows that show before the panel scrolls (half of one more, to say so).
const ROWS: f32 = 3.5;
const M: f32 = 26.0;
const TIMER_OFFER: usize = 1;
const TIMER_GONE: usize = 2;
/// Pictures are read this big, in pixels: sharp at twice the size.
const PICTURE: u32 = 128;

thread_local! {
    static SHELF_IMG: RefCell<Option<(String, Arc<Image>)>> = const { RefCell::new(None) };
}

/// Loads the user's custom shelf icon asynchronously when `dock_shelf_style == "image"`.
pub fn load_image(c: &Config) {
    let path = c.dock_shelf_image.clone();
    let have = SHELF_IMG.with(|x| x.borrow().as_ref().map(|(p, _)| p.clone()));
    if c.dock_shelf_style != "image" || path.is_empty() || have.as_deref() == Some(path.as_str()) {
        return;
    }
    super::spawn("hull-shelf-image", move || {
        let img = image::from_file(&path, 128);
        super::ui_call(move || {
            SHELF_IMG.with(|x| *x.borrow_mut() = img.map(|i| (path, i)));
            super::redraw_all();
        });
    });
}

fn draw_empty_glyph(c: &mut Canvas, b: R, size: f32, offered: bool, hover: bool) {
    let cfg = config::get();
    let col = if offered { theme::accent() } else { theme::text_2() };
    match cfg.dock_shelf_style.as_str() {
        "transparent" => {
            if offered || hover {
                c.icon(icon::SHELF, b.cx(), b.cy(), size, col.alpha(if offered { 1.0 } else { 0.45 }), 1.7);
            }
        }
        "dot" => {
            let r = if offered { 3.5 } else if hover { 2.8 } else { 2.2 };
            c.circle(b.cx(), b.cy(), r, if offered { theme::accent() } else if hover { theme::text_2() } else { theme::muted().alpha(0.55) });
        }
        "folder" => c.icon(icon::FOLDER, b.cx(), b.cy(), size, col, 1.7),
        "plus" => c.icon(icon::PLUS, b.cx(), b.cy(), size * 0.9, col, 1.8),
        "image" => {
            let img = SHELF_IMG.with(|x| x.borrow().as_ref().filter(|(p, _)| *p == cfg.dock_shelf_image).map(|(_, i)| i.clone()));
            if let Some(img) = img {
                let s = (b.w.min(b.h) * 0.72).round();
                let ir = R::new(b.cx() - s / 2.0, b.cy() - s / 2.0, s, s);
                c.image(&img, ir, if img.shaped() { 0.0 } else { 4.0 }, if offered || hover { 1.0 } else { 0.92 });
            } else {
                c.icon(icon::SHELF, b.cx(), b.cy(), size, col, 1.7);
            }
        }
        _ => c.icon(icon::SHELF, b.cx(), b.cy(), size, col, 1.7),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Item(u64),
    Remove(u64),
    Copy,
    Clear,
    /// Takes everything along.
    All,
    Panel,
}

struct Item {
    id: u64,
    path: String,
    /// Its picture, and whether it is of what is in the file (else its program's icon).
    pic: Option<(Arc<Image>, bool)>,
}

pub struct Shelf {
    pub hwnd: HWND,
    pub open: bool,
    surf: Surface,
    t: Tween,
    items: Vec<Item>,
    /// What was saved is here: from now on the saved list follows this one.
    loaded: bool,
    selected: Vec<u64>,
    hits: Vec<(R, Hit)>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    scroll: Tween,
    origin: (i32, i32),
    anchor: super::screens::Anchor,
    /// Something is being dragged over the dock: the tile is out, to take it.
    offered: bool,
    /// The tile on the dock, coming in.
    tile: Tween,
}

impl Shelf {
    pub fn create() -> Shelf {
        let class = gdi::register_class("HullShelf", Some(proc_));
        let hwnd = draw::layered_popup(class, WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
        Shelf {
            hwnd,
            open: false,
            surf: Surface::new(hwnd),
            t: Tween::new(0.0),
            items: Vec::new(),
            loaded: false,
            selected: Vec::new(),
            hits: Vec::new(),
            hover: None,
            pressed: None,
            scroll: Tween::new(0.0),
            origin: (0, 0),
            anchor: Default::default(),
            offered: false,
            tile: Tween::new(0.0),
        }
    }

    fn rows(&self) -> usize {
        self.items.len().div_ceil(COLS)
    }

    /// The room the files have, and how far they can be scrolled.
    fn room(&self) -> f32 {
        if self.items.is_empty() { EMPTY } else { (self.rows() as f32).min(ROWS) * CELL.1 }
    }
    fn most(&self) -> f32 {
        (self.rows() as f32 * CELL.1 - self.room()).max(0.0)
    }
    fn height(&self) -> f32 {
        HEAD + self.room() + if self.items.is_empty() { PAD } else { FOOT }
    }

    fn all(&self) -> Vec<u64> {
        self.items.iter().map(|i| i.id).collect()
    }

    /// What an action on `id` is for: all that is selected when it is one of them, else it alone.
    fn with(&self, id: u64) -> Vec<u64> {
        if self.selected.contains(&id) { self.selected.clone() } else { vec![id] }
    }

    /// The selected ones, else all of them.
    fn chosen(&self) -> Vec<u64> {
        if self.selected.is_empty() { self.all() } else { self.selected.clone() }
    }

    /// In the order they show.
    fn paths(&self, ids: &[u64]) -> Vec<String> {
        self.items.iter().filter(|i| ids.contains(&i.id)).map(|i| i.path.clone()).collect()
    }
}

// ------------------------------------------------------------------------------------------------------- what it holds

/// The paths that are not in `have` yet, each once, however they are written. Pure.
fn fresh(have: &[String], new: Vec<String>) -> Vec<String> {
    let mut known: Vec<String> = have.iter().map(|p| p.to_lowercase()).collect();
    new.into_iter()
        .filter(|p| {
            let low = p.to_lowercase();
            let is_new = !p.is_empty() && !known.contains(&low);
            if is_new {
                known.push(low);
            }
            is_new
        })
        .collect()
}

fn list_file() -> std::path::PathBuf {
    files::folder().join("held.txt")
}

/// Hull starts: what waited here when it stopped is back, as far as it is still there (`on_disk`; a self-test and pictures
/// of Hull leave it alone).
pub fn start(on_disk: bool) {
    if !on_disk {
        return;
    }
    files::use_real_folder();
    super::spawn("hull-shelf", || {
        let saved: Vec<String> = std::fs::read_to_string(list_file()).unwrap_or_default().lines().map(str::to_string).collect();
        files::sweep(&saved);
        let there: Vec<String> = saved.into_iter().filter(|p| !missing(p)).collect();
        super::ui_call(move || {
            with_app(|a| a.shelf.loaded = true);
            add(there);
        });
    });
}

/// Whether a file is gone for sure. One that cannot be asked about now (a drive that is not plugged in) is not.
fn missing(p: &str) -> bool {
    let p = std::path::Path::new(p);
    matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound) && p.ancestors().last().is_some_and(|root| root.exists())
}

fn save(s: &Shelf) {
    if s.loaded {
        let text: String = s.items.iter().map(|i| format!("{}\n", i.path)).collect();
        let _ = std::fs::create_dir_all(files::folder());
        if let Err(e) = std::fs::write(list_file(), text) {
            crate::log!("shelf: its list could not be saved: {e}");
        }
    }
}

/// Files come to wait here.
pub fn add(paths: Vec<String>) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let new = with_app(|a| {
        let s = &mut a.shelf;
        let have: Vec<String> = s.items.iter().map(|i| i.path.clone()).collect();
        let new: Vec<(u64, String)> = fresh(&have, paths).into_iter().map(|p| (NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), p)).collect();
        s.items.extend(new.iter().map(|(id, path)| Item { id: *id, path: path.clone(), pic: None }));
        save(s);
        new
    })
    .unwrap_or_default();
    if new.is_empty() {
        return;
    }
    crate::log!("shelf: {} more", new.len());
    changed();
    super::spawn("hull-shelf-pictures", move || {
        for (id, path) in new {
            let pic = image::thumbnail(&path, PICTURE);
            super::ui_call(move || {
                with_app(|a| {
                    if let Some(i) = a.shelf.items.iter_mut().find(|i| i.id == id) {
                        i.pic = pic;
                    }
                });
                redraw();
            });
        }
    });
}

/// Something was dropped (or pasted) here. Says so when some of it was too big. Returns whether anything came of it.
pub fn take(t: Taken) -> bool {
    if t.too_big {
        super::island::hint(icon::WARN, "Trop volumineux. Enregistrez-le d'abord, puis glissez le fichier");
    }
    let any = !t.paths.is_empty();
    add(t.paths);
    any
}

/// Takes things off the shelf. The files themselves stay where they are.
fn remove(ids: &[u64]) {
    if ids.is_empty() {
        return;
    }
    with_app(|a| {
        let s = &mut a.shelf;
        let (gone, stay): (Vec<Item>, Vec<Item>) = std::mem::take(&mut s.items).into_iter().partition(|i| ids.contains(&i.id));
        s.items = stay;
        s.selected.retain(|i| !ids.contains(i));
        for (img, _) in gone.iter().filter_map(|i| i.pic.as_ref()) {
            s.surf.forget_image(img);
            for v in &mut a.taskbar.views {
                v.surf.forget_image(img);
            }
            for v in &mut a.topbar.views {
                v.surf.forget_image(img);
            }
        }
        save(s);
    });
    changed();
}

/// Files that were moved or deleted meanwhile leave the shelf. Asked on a thread of its own: a drive can be slow to answer.
fn look() {
    let all: Vec<(u64, String)> = with_app(|a| a.shelf.items.iter().map(|i| (i.id, i.path.clone())).collect()).unwrap_or_default();
    if all.is_empty() {
        return;
    }
    super::spawn("hull-shelf-look", move || {
        let gone: Vec<u64> = all.into_iter().filter(|(_, p)| missing(p)).map(|(id, _)| id).collect();
        if !gone.is_empty() {
            super::ui_call(move || remove(&gone));
        }
    });
}

/// What it holds changed: the panel fits it again, and the dock has its tile or not.
fn changed() {
    with_app(|a| {
        if a.shelf.open {
            place(&mut a.shelf);
        }
    });
    super::check_empty();
    redraw();
}

/// Whichever has its tile is drawn again.
fn redraw_tile(a: &App) {
    gdi::invalidate(if on_bar() { a.topbar.hwnd } else { a.taskbar.hwnd });
}

/// Whether its tile is an item of the top bar.
pub fn on_bar() -> bool {
    config::get().zone_of("shelf").is_some_and(|z| z < 3)
}

fn redraw() {
    with_app(|a| {
        redraw_tile(a);
        if a.shelf.open {
            gdi::invalidate(a.shelf.hwnd);
        }
    });
}

fn all() -> Vec<u64> {
    with_app(|a| a.shelf.all()).unwrap_or_default()
}

// -------------------------------------------------------------------------------------------------- its tile on the dock

fn is_off(c: &Config) -> bool {
    c.dock_shelf == "off" && c.zone_of("shelf").is_none()
}

/// Whether dropped files can wait here.
pub fn on() -> bool {
    !is_off(&config::get())
}

/// Whether it keeps the dock from being empty: it holds something, or is always there. (As an item it counts as one.)
pub fn stays(a: &App) -> bool {
    let c = config::get();
    !is_off(&c) && c.zone_of("shelf").is_none() && (c.dock_shelf == "always" || !a.shelf.items.is_empty())
}

/// What the dock needs to draw the tile.
pub struct Tile {
    /// The newest one's picture.
    pic: Option<(Arc<Image>, bool)>,
    count: usize,
    offered: bool,
    open: bool,
    t: f32,
}

/// The tile as an item of the bar or the dock.
pub fn item(a: &App) -> Tile {
    let s = &a.shelf;
    Tile { pic: s.items.last().and_then(|i| i.pic.clone()), count: s.items.len(), offered: s.offered, open: s.open, t: 1.0 }
}

impl Tile {
    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// Draws that in `slot`, over the ground an item has; `round`: how round that is.
pub fn draw_item(c: &mut Canvas, slot: R, t: &Tile, round_: f32, hover: bool) {
    if t.offered {
        // Here, let go.
        c.rrect(slot.x, slot.y, slot.w, slot.h, round_, theme::accent().alpha(if hover { 0.32 } else { 0.16 }));
    }
    let side = slot.w.min(slot.h);
    if t.count == 0 {
        return draw_empty_glyph(c, slot, 16.0, t.offered, hover);
    }
    let s = (side * 0.62).round();
    let b = R::new(slot.cx() - s / 2.0, slot.cy() - s / 2.0, s, s);
    if t.count > 1 {
        c.with_rotation(9.0, b.cx(), b.cy(), |c| c.rrect(b.x, b.y, b.w, b.h, 4.0, theme::solid_sel()));
    }
    picture(c, b, t.pic.as_ref(), 4.0);
    if t.count > 1 {
        let n = if t.count > 99 { "99+".to_string() } else { t.count.to_string() };
        let nt = Text::new(8.5, theme::on_accent()).w(700).num().center();
        let w = (draw::measure(&n, &nt) + 5.0).max(11.0);
        let q = R::new(b.right() - w * 0.6, b.bottom() - 7.0, w, 11.0);
        c.rrect(q.x - 1.0, q.y - 1.0, q.w + 2.0, q.h + 2.0, 6.5, theme::solid());
        c.rrect(q.x, q.y, q.w, q.h, 5.5, theme::accent());
        c.text(&n, q.x - 2.0, q.y, q.w + 4.0, q.h, &nt);
    }
}

/// The tile beside the dock's apps, while it shows there.
pub fn tile(a: &mut App) -> Option<Tile> {
    let show = stays(a) || on() && config::get().zone_of("shelf").is_none() && (a.shelf.offered || a.shelf.open);
    let s = &mut a.shelf;
    if !show {
        s.tile.set(0.0);
        return None;
    }
    if s.tile.target() < 1.0 {
        s.tile.to(1.0, 320, Curve::Settle);
    }
    if !s.tile.done() {
        anim::frame(a.taskbar.hwnd);
    }
    Some(Tile { pic: s.items.last().and_then(|i| i.pic.clone()), count: s.items.len(), offered: s.offered, open: s.open, t: s.tile.value() })
}

/// Draws it: `p` its island (its ground is drawn by the dock), `r` the tile in it.
pub fn draw_tile(c: &mut Canvas, p: R, r: R, t: &Tile, hover: bool, pressed: bool) {
    let grown = if pressed { 0.97 } else if t.offered && hover { 1.06 } else { 0.9 + 0.1 * t.t };
    if t.offered {
        // Here, let go.
        c.rrect(p.x, p.y, p.w, p.h, draw::dock_island(p.w, p.h), theme::accent().alpha(if hover { 0.28 } else { 0.12 }));
        c.rrect_line(p.x + 0.5, p.y + 0.5, p.w - 1.0, p.h - 1.0, draw::dock_island(p.w, p.h), theme::accent().alpha(if hover { 1.0 } else { 0.6 }), if hover { 1.6 } else { 1.0 });
    }
    c.with_transform(grown, r.cx(), r.cy(), 0.0, 0.0, |c| {
        if t.open || (hover && !t.offered) {
            c.rrect(r.x, r.y, r.w, r.h, draw::dock_round(r.w), if t.open { theme::fill_sel() } else { theme::fill_hover() });
        }
        if t.count == 0 {
            draw_empty_glyph(c, r, r.w * 0.5, t.offered, hover);
            return;
        }
        let s = (r.w * 0.64).round();
        let b = R::new(r.cx() - s / 2.0, r.cy() - s / 2.0, s, s);
        if t.count > 1 {
            // One more behind it.
            c.with_rotation(9.0, b.cx(), b.cy(), |c| {
                c.rrect(b.x, b.y, b.w, b.h, round::CHIP, theme::solid_sel());
            });
        }
        picture(c, b, t.pic.as_ref(), round::CHIP);
        // How many.
        let n = if t.count > 99 { "99+".to_string() } else { t.count.to_string() };
        let nt = Text::new(10.0, theme::on_accent()).w(700).num().center();
        let w = (draw::measure(&n, &nt) + 8.0).max(15.0);
        let q = R::new(r.right() - w - 1.0, r.bottom() - 16.0, w, 15.0);
        c.rrect(q.x - 1.5, q.y - 1.5, q.w + 3.0, q.h + 3.0, 9.0, theme::solid());
        c.rrect(q.x, q.y, q.w, q.h, 7.5, theme::accent());
        c.text(&n, q.x - 2.0, q.y, q.w + 4.0, q.h, &nt);
    });
}

/// A file's picture in `b`: a photo fills it, an icon sits in it whole.
fn picture(c: &mut Canvas, b: R, pic: Option<&(Arc<Image>, bool)>, radius: f32) {
    match pic {
        Some((img, true)) => {
            c.rrect(b.x, b.y, b.w, b.h, radius, theme::solid());
            c.image(img, b, radius, 1.0);
        }
        Some((img, false)) => c.image(img, b, 0.0, 1.0),
        None => {
            c.rrect(b.x, b.y, b.w, b.h, radius, theme::solid_sel());
            c.icon(icon::PAGE, b.cx(), b.cy(), b.w * 0.5, theme::muted(), 1.6);
        }
    }
}

thread_local! {
    /// How many times in a row the pointer was found away from the dock.
    static AWAY: Cell<u32> = const { Cell::new(0) };
    /// A press on something that can be dragged out: where, and what.
    static PRESS: RefCell<Option<((i32, i32), Vec<u64>)>> = const { RefCell::new(None) };
    static OUT: Cell<bool> = const { Cell::new(false) };
    /// How often files that were dragged out are still to be looked for.
    static LOOKS: Cell<u32> = const { Cell::new(0) };
}

/// Something the shelf can take is being dragged over the dock: its tile comes out, until the button comes up or the
/// pointer has gone.
pub fn offer() {
    AWAY.with(|n| n.set(0));
    with_app(|a| {
        if !std::mem::replace(&mut a.shelf.offered, true) {
            redraw_tile(a);
        }
        unsafe {
            let _ = SetTimer(Some(a.shelf.hwnd), TIMER_OFFER, 100, None);
        }
    });
}

pub fn offer_ends() {
    with_app(|a| {
        unsafe {
            let _ = KillTimer(Some(a.shelf.hwnd), TIMER_OFFER);
        }
        if std::mem::replace(&mut a.shelf.offered, false) {
            redraw_tile(a);
        }
    });
}

/// Between the dock's islands there is nothing that hears of a drag, so leaving one of them does not say it is over.
fn offer_tick() {
    let held = [1, 2].iter().any(|b| unsafe { GetAsyncKeyState(*b) } < 0);
    let pt = cursor();
    let near = with_app(|a| {
        let m = a.shelf.surf.px(24.0);
        a.taskbar.views.iter().any(|v| super::topbar::over(&v.rest, pt, m)) || on_bar() && a.topbar.views.iter().any(|v| super::topbar::over(&v.rest, pt, m))
    })
    .unwrap_or(true);
    let away = if near { 0 } else { AWAY.with(|n| n.get()) + 1 };
    AWAY.with(|n| n.set(away));
    if !held || away > 4 {
        offer_ends();
    }
}

// ---------------------------------------------------------------------------------------------------------- dragging out

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Whether what is being dragged comes from here.
pub fn dragging_out() -> bool {
    OUT.with(|o| o.get())
}

/// A press on its tile: moved, it takes everything along. An empty one is moved itself.
pub fn press_tile() {
    let all = all();
    if all.is_empty() {
        super::itemdrag::press(super::itemdrag::Source::Item("shelf".into()));
    }
    press(all);
}

fn press(ids: Vec<u64>) {
    PRESS.with(|p| *p.borrow_mut() = (!ids.is_empty()).then(|| (cursor(), ids)));
}

/// The button came up: it was a click.
pub fn release() {
    PRESS.with(|p| p.borrow_mut().take());
}

/// The pointer moved over `hwnd`. Far enough from a press, what was pressed is dragged; returns true when that is over.
pub fn on_move(hwnd: HWND) -> bool {
    let pt = cursor();
    let need = gdi::px(hwnd, 6);
    let ids = PRESS.with(|p| {
        let mut p = p.borrow_mut();
        let far = p.as_ref().is_some_and(|(s, _)| (pt.0 - s.0).abs().max((pt.1 - s.1).abs()) >= need);
        if far { p.take().map(|x| x.1) } else { None }
    });
    let Some(ids) = ids else { return false };
    let paths = with_app(|a| {
        a.shelf.pressed = None;
        a.shelf.paths(&ids)
    })
    .unwrap_or_default();
    unsafe {
        let _ = ReleaseCapture();
    }
    super::peek::close();
    OUT.with(|o| o.set(true));
    let ended = files::drag(hwnd, &paths);
    OUT.with(|o| o.set(false));
    crate::log!("shelf: {} dragged out: {ended:?}", paths.len());
    if ended == Ended::Dropped {
        if config::get().dock_shelf_keep { look_soon() } else { remove(&ids) }
    }
    true
}

/// Files that stay on the shelf may be on their way elsewhere: looked for a few times, as a big one takes a while.
fn look_soon() {
    LOOKS.with(|l| l.set(4));
    if let Some(h) = with_app(|a| a.shelf.hwnd) {
        unsafe {
            let _ = SetTimer(Some(h), TIMER_GONE, 2000, None);
        }
    }
}

// --------------------------------------------------------------------------------------------------- what can be done

fn copy(ids: &[u64]) {
    let paths = with_app(|a| a.shelf.paths(ids)).unwrap_or_default();
    if paths.is_empty() {
        return;
    }
    if files::copy(&paths) {
        super::island::hint(icon::CLIPBOARD, if paths.len() == 1 { "Copié. Collez-le où vous voulez".into() } else { format!("{} fichiers copiés. Collez-les où vous voulez", paths.len()) });
    } else {
        super::island::hint(icon::WARN, "Impossible de copier. Réessayez");
    }
}

fn open_file(id: u64) {
    let Some(p) = with_app(|a| a.shelf.paths(&[id]).pop()).flatten() else { return };
    close();
    super::opening::uri(p);
}

/// A right click on its tile.
pub fn tile_menu(at: super::screens::Anchor) {
    let n = all().len();
    let mut e = vec![Entry::item(1, icon::SHELF, "Ouvrir")];
    if n > 0 {
        e.push(Entry::item(2, icon::CLIPBOARD, "Tout copier"));
        e.push(Entry::item(3, icon::TRASH, "Vider l'étagère"));
    }
    e.push(Entry::Sep);
    // With files on it a drag takes them out, so it is moved from here.
    let zone = config::get().zone_of("shelf");
    let on_bar = zone.is_some_and(|z| z < 3);
    e.push(Entry::item(5, if on_bar { icon::DOCK } else { icon::BAR }, if on_bar { "Déplacer vers le dock" } else { "Déplacer vers la barre supérieure" }));
    if zone.is_some() {
        e.push(Entry::item(6, icon::GRID, "Placer à côté des applis"));
        e.push(Entry::item(7, icon::PENCIL, "Organiser les éléments"));
    }
    e.push(Entry::item(4, icon::SLIDERS, "Paramètres Hull"));
    let pick = move |id| match id {
        5 | 6 => {
            config::update(|c| c.set_zone("shelf", (id == 5).then(|| super::item_menu::across(zone))));
            super::apply_layout_change();
        }
        7 => super::settings::open_item("shelf"),
        1 => open(),
        2 => copy(&all()),
        3 => remove(&all()),
        4 => super::settings::open_at("dock"),
        _ => {}
    };
    menu::open(("Étagère".into(), holds(n), Some(Mark::Icon(icon::SHELF))), e, menu::At::Bar(at), pick, || {});
}

fn item_menu(id: u64) {
    let Some((ids, path)) = with_app(|a| Some((a.shelf.with(id), a.shelf.paths(&[id]).pop()?))).flatten() else { return };
    let n = ids.len();
    let mut e = Vec::new();
    if n == 1 {
        e.push(Entry::item(1, icon::EYE, "Ouvrir"));
        e.push(Entry::item(2, icon::FOLDER, "Afficher dans le dossier"));
    }
    e.push(Entry::item(3, icon::CLIPBOARD, "Copier"));
    e.push(Entry::Sep);
    e.push(Entry::item(4, icon::MINUS, "Retirer de l'étagère"));
    let name = if n == 1 { util::file_name(&path).to_string() } else { format!("{n} selected") };
    let (x, y) = cursor();
    let pick = move |what| match what {
        1 => open_file(id),
        2 => {
            close();
            super::pins::show_in_folder(&path);
        }
        3 => copy(&ids),
        4 => remove(&ids),
        _ => {}
    };
    // Closed, the panel has the keyboard again, unless something else took it.
    let closed = || {
        let back = with_app(|a| (a.shelf.open && unsafe { GetForegroundWindow() } == a.menu.hwnd).then_some(a.shelf.hwnd)).flatten();
        if let Some(h) = back {
            crate::sys::tasks::activate(h);
        }
    };
    menu::open((name, "On the shelf".into(), Some(Mark::Icon(icon::PAGE))), e, menu::At::Point(x, y), pick, closed);
}

fn holds(n: usize) -> String {
    match n {
        0 => "Vide".into(),
        1 => "1 élément".into(),
        n => format!("{n} éléments"),
    }
}

// ------------------------------------------------------------------------------------------------------- open and close

pub fn toggle() {
    if with_app(|a| a.shelf.open).unwrap_or(false) { close() } else { open() }
}

pub fn open() {
    if !on() {
        super::island::hint(icon::SHELF, "L'étagère est désactivée (Paramètres, Disposition)");
        return;
    }
    super::autohide::wake();
    let Some(hwnd) = with_app(|a| a.shelf.hwnd) else { return };
    super::close_popups_except(hwnd);
    // Its tile is there before the panel looks for it.
    with_app(|a| {
        a.shelf.open = true;
        redraw_tile(a);
    });
    super::taskbar::draw_now();
    let at = super::screens::panel_anchor(&["shelf"]);
    look();
    with_app(|a| {
        let s = &mut a.shelf;
        s.selected.clear();
        (s.hover, s.pressed) = (None, None);
        s.anchor = at;
        // The newest are at the end.
        s.scroll.set(s.most());
        place(s);
        s.t.set(0.0);
        s.t.to(1.0, if anim::reduced() { 120 } else { 340 }, Curve::Settle);
        render(a);
    });
    draw::show(hwnd, true, true);
    crate::sys::tasks::activate(hwnd);
}

/// Where the panel goes, for what it holds now.
fn place(s: &mut Shelf) {
    let (w, h) = (s.surf.px(W), s.surf.px(s.height()));
    let (x, y) = s.anchor.place(w, h, s.surf.px(super::screens::GAP));
    s.origin = (x - s.surf.px(M), y - s.surf.px(M));
    let most = s.most();
    if s.scroll.target() > most {
        s.scroll.set(most);
    }
}

pub fn close() {
    with_app(|a| {
        let s = &mut a.shelf;
        if !s.open {
            return;
        }
        s.open = false;
        s.t.to(0.0, 110, Curve::Out);
        gdi::invalidate(s.hwnd);
        redraw_tile(a);
    });
}

/// Draws it once, unseen (see `warm`).
pub fn warm(a: &mut App) {
    if a.shelf.open || !a.shelf.t.done() {
        return;
    }
    a.shelf.open = true;
    a.shelf.t.set(1.0);
    render(a);
    a.shelf.open = false;
    a.shelf.t.set(0.0);
    render(a);
}

fn render(a: &mut App) {
    let s = &mut a.shelf;
    let t = s.t.value();
    if !s.open && s.t.done() {
        gdi::hide(s.hwnd);
        if s.surf.w > 0 {
            s.surf.rest();
        }
        return;
    }
    let (h, room, sc, rows) = (s.height(), s.room(), s.scroll.value(), s.rows());
    let reduced = anim::reduced();
    let from = s.anchor.origin(W, h, M);
    let (hover, pressed, n) = (s.hover, s.pressed, s.items.len());
    let mut hits = vec![(R::new(M, M, W, h), Hit::Panel)];
    let Shelf { surf, items, selected, .. } = &mut *s;
    surf.draw(W + M * 2.0, h + M * 2.0, |c| {
        let k = if reduced { 1.0 } else { anim::grow(t) };
        c.with_transform(k, from.0, from.1, 0.0, 0.0, |c| {
            c.panel(M, M, W, h, draw::round::PANEL);
            c.text("Étagère", M + 18.0, M + 11.0, 160.0, 20.0, &Text::new(13.5, theme::text()).w(600));
            let line = if selected.is_empty() { holds(n) } else { format!("{} sur {n} sélectionné(s)", selected.len()) };
            c.text(&line, M + 18.0, M + 27.0, 200.0, 22.0, &Text::new(11.5, theme::muted()).num());
            if n == 0 {
                let y = M + HEAD;
                c.icon(icon::SHELF, M + W / 2.0, y + 22.0, 26.0, theme::muted(), 1.6);
                for (i, l) in ["Glissez des fichiers ou des images sur le dock et déposez-les ici.", "Vous pourrez ensuite les faire glisser où vous voulez."].iter().enumerate() {
                    let col = if i == 0 { theme::text() } else { theme::muted() };
                    c.text(l, M + 4.0, y + 53.0 + i as f32 * 20.0, W - 8.0, 22.0, &Text::new(12.5, col).center());
                }
                return;
            }
            for (i, (hit, ic)) in [(Hit::Copy, icon::CLIPBOARD), (Hit::Clear, icon::TRASH)].into_iter().enumerate() {
                let r = R::new(M + W - PAD - 62.0 + i as f32 * 32.0, M + 14.0, 30.0, 28.0);
                small_button(c, r, ic, hover == Some(hit), pressed == Some(hit));
                hits.push((r, hit));
            }
            // The files, scrolled by pixels.
            let list = R::new(M, M + HEAD, W, room);
            let all = rows as f32 * CELL.1;
            c.scrolled(list, sc, all - room - sc, |c| {
                for (i, it) in items.iter().enumerate() {
                    let r = R::new(M + PAD - BETWEEN + (i % COLS) as f32 * CELL.0, list.y + (i / COLS) as f32 * CELL.1 - sc, CELL.0, CELL.1);
                    if r.bottom() > list.y && r.y < list.bottom() {
                        let look = Look { selected: selected.contains(&it.id), hover, down: pressed == Some(Hit::Item(it.id)) };
                        cell(c, r, list, it, look, &mut hits);
                    }
                }
            });
            if all > room + 1.0 {
                let bar = (room * room / all).max(24.0);
                c.rrect(list.right() - 6.0, list.y + (room - bar) * (sc / (all - room)).clamp(0.0, 1.0), 3.0, bar, 1.5, theme::fill_hover().alpha(2.0));
            }
            // Everything in one go.
            let r = R::new(M + PAD, list.bottom() + 8.0, W - PAD * 2.0, 34.0);
            let hot = hover == Some(Hit::All);
            c.card(r, round::ROW, hot, 0.0);
            let label = match (selected.len(), n) {
                (0, 1) => "Glissez-le depuis ici".to_string(),
                (0, n) => format!("Glissez les {n} éléments depuis ici"),
                (k, _) => format!("Glissez les {k} sélectionnés depuis ici"),
            };
            c.text(&label, r.x, r.y, r.w, r.h, &Text::new(12.5, theme::text()).w(500).center());
            hits.push((r, Hit::All));
        });
    });
    s.hits = hits;
    let d = if reduced { (0.0, 0.0) } else { s.anchor.toward(anim::SLIDE * (1.0 - t)) };
    s.surf.present(s.origin.0 + s.surf.px(d.0), s.origin.1 + s.surf.px(d.1), t);
    if !s.t.done() || !s.scroll.done() {
        anim::frame(s.hwnd);
    }
}

fn small_button(c: &mut Canvas, r: R, ic: &'static str, hot: bool, down: bool) {
    c.with_transform(if down { 0.92 } else { 1.0 }, r.cx(), r.cy(), 0.0, 0.0, |c| {
        if hot {
            c.rrect(r.x, r.y, r.w, r.h, round::ROW, theme::fill_hover());
        }
        c.icon(ic, r.cx(), r.cy(), 15.0, if hot { theme::text() } else { theme::muted() }, 1.7);
    });
}

struct Look {
    selected: bool,
    hover: Option<Hit>,
    down: bool,
}

/// One file: its picture, its name, and a cross while the pointer is on it. `list` is what shows of the list.
fn cell(c: &mut Canvas, r: R, list: R, it: &Item, look: Look, hits: &mut Vec<(R, Hit)>) {
    let on = matches!(look.hover, Some(Hit::Item(i) | Hit::Remove(i)) if i == it.id);
    let b = r.inset(BETWEEN);
    if look.selected {
        // Picked to go along: that is switched on, not only pointed at.
        c.card(b, round::CARD, on, 1.0);
    } else if on {
        c.rrect(b.x, b.y, b.w, b.h, round::CARD, theme::fill_hover());
    }
    let p = R::new(r.cx() - THUMB / 2.0, r.y + 10.0, THUMB, THUMB);
    c.with_transform(if look.down { 0.96 } else { 1.0 }, p.cx(), p.cy(), 0.0, 0.0, |c| {
        let whole = it.pic.as_ref().is_some_and(|p| p.1);
        picture(c, if whole { p } else { p.inset(6.0) }, it.pic.as_ref(), round::ROW);
    });
    c.text(util::file_name(&it.path), r.x + 7.0, p.bottom() + 4.0, r.w - 14.0, 22.0, &Text::new(11.0, theme::text()).center());
    let shown = |r: R| {
        let y = r.y.max(list.y);
        R::new(r.x, y, r.w, (r.bottom().min(list.bottom()) - y).max(0.0))
    };
    hits.push((shown(r), Hit::Item(it.id)));
    if on {
        let x = R::new(b.right() - 22.0, b.y + 3.0, 19.0, 19.0);
        let hot = look.hover == Some(Hit::Remove(it.id));
        c.knob(x.cx(), x.cy(), 9.5, theme::solid_sel(), None);
        c.icon(icon::CLOSE, x.cx(), x.cy(), 11.0, if hot { theme::text() } else { theme::muted() }, 2.2);
        hits.push((shown(x), Hit::Remove(it.id)));
    }
}

// --------------------------------------------------------------------------------------------------------------- input

/// What is drawn later is on top.
fn hit_at(x: i32, y: i32) -> Option<Hit> {
    with_app(|a| {
        let (dx, dy) = a.shelf.surf.dip(x, y);
        a.shelf.hits.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|(_, h)| *h)
    })
    .flatten()
}

fn ctrl() -> bool {
    unsafe { GetKeyState(0x11) < 0 }
}

fn chosen() -> Vec<u64> {
    with_app(|a| a.shelf.chosen()).unwrap_or_default()
}

fn click(hit: Hit) {
    match hit {
        Hit::Item(id) => {
            let more = ctrl();
            with_app(|a| {
                let sel = &mut a.shelf.selected;
                if more && sel.contains(&id) {
                    sel.retain(|i| *i != id);
                } else {
                    if !more {
                        sel.clear();
                    }
                    sel.push(id);
                }
            });
        }
        Hit::Remove(id) => remove(&[id]),
        Hit::Copy => copy(&chosen()),
        Hit::Clear => remove(&chosen()),
        Hit::Panel => _ = with_app(|a| a.shelf.selected.clear()),
        Hit::All => {}
    }
    redraw();
}

fn on_key(vk: u32) {
    let selected = || with_app(|a| a.shelf.selected.clone()).unwrap_or_default();
    match vk {
        0x1B => close(),
        0x41 if ctrl() => _ = with_app(|a| a.shelf.selected = a.shelf.all()),
        0x43 if ctrl() => copy(&chosen()),
        0x56 if ctrl() => {
            if !take(files::paste()) {
                super::island::hint(icon::SHELF, "Aucun fichier dans le presse-papiers");
            }
        }
        // Only what was chosen: not everything by one key.
        0x2E => remove(&selected()),
        0x0D => {
            if let [id] = selected()[..] {
                open_file(id);
            }
        }
        _ => return,
    }
    redraw();
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hit = || {
        let (x, y) = util::lparam_point(lparam);
        hit_at(x, y)
    };
    match msg {
        super::WM_HULL_REDRAW => {
            gdi::redraw_taken(hwnd);
            with_app(render);
        }
        WM_TIMER if wparam.0 == TIMER_OFFER => offer_tick(),
        WM_TIMER if wparam.0 == TIMER_GONE => {
            look();
            let left = LOOKS.with(|l| l.get()).saturating_sub(1);
            LOOKS.with(|l| l.set(left));
            if left == 0 {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_GONE);
                }
            }
        }
        WM_NCHITTEST => return draw::panel_hit(hwnd, lparam, M),
        WM_MOUSEMOVE => {
            if on_move(hwnd) {
                return LRESULT(0);
            }
            let h = hit();
            if with_app(|a| std::mem::replace(&mut a.shelf.hover, h) != h).unwrap_or(false) {
                gdi::invalidate(hwnd);
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                unsafe {
                    let _ = TrackMouseEvent(&mut t);
                }
            }
        }
        // WM_MOUSELEAVE
        0x02A3 => {
            with_app(|a| a.shelf.hover = None);
            gdi::invalidate(hwnd);
        }
        WM_LBUTTONDOWN => {
            let h = hit();
            with_app(|a| a.shelf.pressed = h);
            match h {
                Some(Hit::Item(id)) => press(with_app(|a| a.shelf.with(id)).unwrap_or_default()),
                Some(Hit::All) => press(chosen()),
                _ => release(),
            }
            unsafe {
                SetCapture(hwnd);
            }
            gdi::invalidate(hwnd);
        }
        WM_LBUTTONUP => {
            release();
            unsafe {
                let _ = ReleaseCapture();
            }
            let pressed = with_app(|a| a.shelf.pressed.take()).flatten();
            if let Some(h) = hit().filter(|h| Some(*h) == pressed) {
                click(h);
            }
            gdi::invalidate(hwnd);
        }
        WM_LBUTTONDBLCLK => match hit() {
            Some(Hit::Item(id)) => open_file(id),
            // The second press of a quick two is a press like any other.
            h => _ = with_app(|a| a.shelf.pressed = h),
        },
        WM_RBUTTONUP => {
            if let Some(Hit::Item(id) | Hit::Remove(id)) = hit() {
                item_menu(id);
            }
        }
        WM_MOUSEWHEEL => {
            let up = (util::hiword(wparam.0) as i16) as f32 / 120.0;
            with_app(|a| {
                let s = &mut a.shelf;
                let to = (s.scroll.target() - up * CELL.1).clamp(0.0, s.most());
                s.scroll.to(to, 140, Curve::Out);
            });
            gdi::invalidate(hwnd);
        }
        WM_KEYDOWN => on_key(wparam.0 as u32),
        WM_ACTIVATE => {
            // Not for a menu opened from here.
            let to = HWND(lparam.0 as *mut _);
            if util::loword(wparam.0) as u32 == WA_INACTIVE && with_app(|a| a.menu.hwnd != to).unwrap_or(true) {
                close();
            }
        }
        WM_CLOSE => {}
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

// -------------------------------------------------------------------------------------------------- tests and pictures

/// Screenshot mode: only these files wait here; `offered`: something is being dragged over the dock.
pub fn shot(paths: &[&str], offered: bool) {
    remove(&all());
    with_app(|a| a.shelf.offered = offered);
    add(paths.iter().map(|p| p.to_string()).collect());
    redraw();
}

/// Screenshot mode: the first two are selected, and the pointer is on the third.
pub fn shot_select() {
    with_app(|a| {
        let ids = a.shelf.all();
        a.shelf.hover = ids.get(2).map(|i| Hit::Item(*i));
        a.shelf.selected = ids.into_iter().take(2).collect();
    });
    redraw();
}

/// What waits here (`selftest shelf`).
pub fn held() -> Vec<String> {
    with_app(|a| a.shelf.items.iter().map(|i| i.path.clone()).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_waits_here_once() {
        let v = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(fresh(&v(&[r"C:\a.txt"]), v(&[r"c:\A.TXT", r"C:\b.txt", r"C:\B.txt", "", r"D:\a.txt"])), v(&[r"C:\b.txt", r"D:\a.txt"]));
    }

    #[test]
    fn only_what_is_surely_gone_is_missing() {
        let here = std::env::current_exe().unwrap();
        assert!(!missing(&here.to_string_lossy()));
        assert!(missing(&here.with_file_name("no such file").to_string_lossy()));
        assert!(!missing(r"\\?\Volume{00000000-0000-0000-0000-000000000000}\a.txt"), "a drive that is not there");
    }
}
