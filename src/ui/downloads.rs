//! Floating macOS-style Downloads stack anchored above the dock's Downloads tile.
//! First click opens the panel with recent files; clicking the tile again while open
//! closes the panel and opens the Downloads folder in Explorer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::anim::{self, Curve, Tween};
use super::draw::{self, R, Surface, Text, icon, round, theme};
use super::{App, gdi, with_app};
use crate::sys::files;
use crate::sys::image::{self, Image};
use crate::util;

const W: f32 = 340.0;
const M: f32 = 24.0;
const PAD: f32 = 12.0;
const HEAD: f32 = 46.0;
const ROW: f32 = 48.0;
const FOOT: f32 = 48.0;
const MAX_ROWS: f32 = 7.0;
const EMPTY_H: f32 = 96.0;
const ICON_PX: u32 = 64;
const LIMIT: usize = 35;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Item(usize),
    OpenFolder,
}

struct Entry {
    path: String,
    name: String,
    size: String,
    is_dir: bool,
    pic: Option<Arc<Image>>,
}

pub struct Downloads {
    pub hwnd: HWND,
    pub open: bool,
    surf: Surface,
    t: Tween,
    scroll: Tween,
    items: Vec<Entry>,
    hits: Vec<(R, Hit)>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    origin: (i32, i32),
    anchor: super::screens::Anchor,
    generation: u64,
}

thread_local! {
    static NEXT_GEN: Cell<u64> = const { Cell::new(1) };
    static THUMB_CACHE: RefCell<HashMap<String, Arc<Image>>> = RefCell::new(HashMap::new());
    static LAST_TILE_RECT: Cell<Option<RECT>> = const { Cell::new(None) };
    static CLOSED_ON_TILE: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn cached_thumb(path: &str) -> Option<Arc<Image>> {
    THUMB_CACHE.with(|c| c.borrow().get(path).cloned())
}

fn store_thumb(path: String, img: Arc<Image>) {
    THUMB_CACHE.with(|c| {
        let mut m = c.borrow_mut();
        if m.len() > 80 {
            m.clear();
        }
        m.insert(path, img);
    });
}

impl Downloads {
    pub fn create() -> Downloads {
        let class = gdi::register_class("HullDownloads", Some(proc_));
        let hwnd = draw::layered_popup(class, WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
        Downloads {
            hwnd,
            open: false,
            surf: Surface::new(hwnd),
            t: Tween::new(0.0),
            scroll: Tween::new(0.0),
            items: Vec::new(),
            hits: Vec::new(),
            hover: None,
            pressed: None,
            origin: (0, 0),
            anchor: Default::default(),
            generation: 0,
        }
    }

    fn room(&self) -> f32 {
        if self.items.is_empty() {
            EMPTY_H
        } else {
            (self.items.len() as f32).min(MAX_ROWS) * ROW
        }
    }

    fn most(&self) -> f32 {
        (self.items.len() as f32 * ROW - self.room()).max(0.0)
    }

    fn height(&self) -> f32 {
        HEAD + self.room() + FOOT
    }
}

fn format_size(bytes: u64, is_dir: bool) -> String {
    if is_dir {
        return "Dossier".into();
    }
    if bytes < 1024 {
        format!("{bytes} o")
    } else if bytes < 1024 * 1024 {
        format!("{} Ko", bytes / 1024)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} Mo", bytes as f64 / (1024.0 * 1024.0)).replace('.', ",")
    } else {
        format!("{:.2} Go", bytes as f64 / (1024.0 * 1024.0 * 1024.0)).replace('.', ",")
    }
}

fn scan_downloads() -> Vec<(String, String, String, bool)> {
    let Some(dir): Option<PathBuf> = files::downloads_dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut found: Vec<(SystemTime, String, String, String, bool)> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let is_dir = meta.is_dir();
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let path = e.path().to_string_lossy().into_owned();
            let size = format_size(meta.len(), is_dir);
            Some((modified, path, name, size, is_dir))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.truncate(LIMIT);
    found.into_iter().map(|(_, p, n, s, d)| (p, n, s, d)).collect()
}

fn refresh_thumbs(seq: u64, paths: Vec<(usize, String)>) {
    if paths.is_empty() {
        return;
    }
    super::spawn("hull-downloads", move || {
        for (idx, path) in paths {
            let pic = image::thumbnail(&path, ICON_PX).map(|(img, _)| img);
            let Some(pic) = pic else { continue };
            let cache_key = path.clone();
            super::ui_call(move || {
                store_thumb(cache_key, pic.clone());
                with_app(|a| {
                    if a.downloads.generation != seq {
                        return;
                    }
                    if let Some(it) = a.downloads.items.get_mut(idx) {
                        it.pic = Some(pic);
                    }
                    if a.downloads.open {
                        gdi::invalidate(a.downloads.hwnd);
                    }
                });
            });
        }
    });
}

/// First click opens the floating Downloads stack; clicking again while open opens the folder in Explorer.
pub fn click_tile() {
    let just_closed_on_tile = CLOSED_ON_TILE.with(|c| c.take().is_some_and(|t| t.elapsed().as_millis() < 450));
    let is_open = with_app(|a| a.downloads.open).unwrap_or(false);
    if is_open || just_closed_on_tile {
        close();
        files::open_downloads();
    } else {
        open();
    }
}

pub fn open() {
    super::autohide::wake();
    let Some(hwnd) = with_app(|a| a.downloads.hwnd) else { return };
    super::close_popups_except(hwnd);
    CLOSED_ON_TILE.with(|c| c.set(None));
    let seq = NEXT_GEN.with(|g| {
        let n = g.get().wrapping_add(1).max(1);
        g.set(n);
        n
    });
    let at = super::screens::panel_anchor(&[]);
    LAST_TILE_RECT.with(|r| r.set(Some(at.item)));
    // Populate items synchronously (fast metadata scan) so the window never flashes empty.
    let rows = scan_downloads();
    let mut missing = Vec::new();
    let entries: Vec<Entry> = rows
        .into_iter()
        .enumerate()
        .map(|(i, (path, name, size, is_dir))| {
            let pic = cached_thumb(&path);
            if pic.is_none() {
                missing.push((i, path.clone()));
            }
            Entry { path, name, size, is_dir, pic }
        })
        .collect();
    with_app(|a| {
        let d = &mut a.downloads;
        d.items = entries;
        d.open = true;
        d.generation = seq;
        d.hover = None;
        d.pressed = None;
        d.anchor = at;
        d.scroll.set(0.0);
        place(d);
        d.t.set(0.0);
        d.t.to(1.0, if anim::reduced() { 120 } else { 260 }, Curve::Settle);
        render(a);
    });
    draw::show(hwnd, true, true);
    crate::sys::tasks::activate(hwnd);
    refresh_thumbs(seq, missing);
}

pub fn close() {
    with_app(|a| {
        let d = &mut a.downloads;
        if !d.open {
            return;
        }
        d.open = false;
        d.t.to(0.0, 120, Curve::Out);
        gdi::invalidate(d.hwnd);
    });
}

fn place(d: &mut Downloads) {
    let (w, h) = (d.surf.px(W), d.surf.px(d.height()));
    let (x, y) = d.anchor.place(w, h, d.surf.px(super::screens::GAP));
    d.origin = (x - d.surf.px(M), y - d.surf.px(M));
    let most = d.most();
    if d.scroll.target() > most {
        d.scroll.set(most);
    }
}

fn render(a: &mut App) {
    let d = &mut a.downloads;
    let t = d.t.value();
    if !d.open && d.t.done() {
        draw::show(d.hwnd, false, false);
        return;
    }
    let reduced = anim::reduced();
    let room = d.room();
    let h = d.height();
    let sc = d.scroll.value();
    let most = d.most();
    let hover = d.hover;
    let pressed = d.pressed;
    let mut hits = Vec::new();
    let Downloads { surf, items, .. } = &mut *d;
    surf.draw(W + M * 2.0, h + M * 2.0, |c| {
        c.panel(M, M, W, h, round::PANEL);
        // Header
        c.text("Téléchargements", M + PAD + 2.0, M, 220.0, HEAD, &Text::new(13.5, theme::text()).w(600));
        let count_txt = if items.is_empty() { String::new() } else { format!("{}", items.len()) };
        if !count_txt.is_empty() {
            c.text(&count_txt, M + W - PAD - 60.0, M, 56.0, HEAD, &Text::new(12.0, theme::muted()).right().num());
        }
        // Items
        let list = R::new(M, M + HEAD, W, room);
        if items.is_empty() {
            c.icon(icon::FOLDER, M + W / 2.0, list.y + 30.0, 22.0, theme::muted(), 1.6);
            c.text("Aucun fichier récent", M, list.y + 52.0, W, 22.0, &Text::new(12.5, theme::muted()).center());
        } else {
            let all = items.len() as f32 * ROW;
            c.scrolled(list, sc, all - room - sc, |c| {
                for (i, it) in items.iter().enumerate() {
                    let y = list.y + i as f32 * ROW - sc;
                    if y + ROW < list.y || y > list.bottom() {
                        continue;
                    }
                    let r = R::new(M + PAD - 2.0, y + 2.0, W - PAD * 2.0 + 4.0, ROW - 4.0);
                    let hot = hover == Some(Hit::Item(i));
                    let down = pressed == Some(Hit::Item(i));
                    c.with_transform(if down { 0.985 } else { 1.0 }, r.cx(), r.cy(), 0.0, 0.0, |c| {
                        if hot {
                            c.rrect(r.x, r.y, r.w, r.h, round::ROW, theme::fill_hover());
                        }
                        let ir = R::new(r.x + 8.0, r.cy() - 14.0, 28.0, 28.0);
                        match &it.pic {
                            Some(img) => c.image(img, ir, if img.shaped() { 0.0 } else { 5.0 }, 1.0),
                            None => c.icon(if it.is_dir { icon::FOLDER } else { icon::PAGE }, ir.cx(), ir.cy(), 18.0, theme::muted(), 1.6),
                        }
                        c.text(&it.name, ir.right() + 10.0, r.y + 5.0, r.w - 118.0, 19.0, &Text::new(12.5, theme::text()).w(500));
                        c.text(&it.size, ir.right() + 10.0, r.y + 23.0, r.w - 118.0, 16.0, &Text::new(11.0, theme::muted()));
                    });
                    hits.push((r, Hit::Item(i)));
                }
            });
            if all > room + 1.0 {
                let bar = (room * room / all).max(24.0);
                c.rrect(list.right() - 6.0, list.y + (room - bar) * (sc / most.max(1.0)).clamp(0.0, 1.0), 3.0, bar, 1.5, theme::fill_hover().alpha(2.0));
            }
        }
        // Footer
        let foot = R::new(M + PAD, list.bottom() + 6.0, W - PAD * 2.0, 34.0);
        let hot = hover == Some(Hit::OpenFolder);
        c.card(foot, round::ROW, hot, 0.0);
        c.text("Ouvrir le dossier", foot.x, foot.y, foot.w, foot.h, &Text::new(12.5, theme::text()).w(500).center());
        hits.push((foot, Hit::OpenFolder));
    });
    d.hits = hits;
    let delta = if reduced { (0.0, 0.0) } else { d.anchor.toward(anim::SLIDE * (1.0 - t)) };
    d.surf.present(d.origin.0 + d.surf.px(delta.0), d.origin.1 + d.surf.px(delta.1), t);
    if !d.t.done() || !d.scroll.done() {
        anim::frame(d.hwnd);
    }
}

fn hit_at(x: i32, y: i32) -> Option<Hit> {
    with_app(|a| {
        let (dx, dy) = a.downloads.surf.dip(x, y);
        a.downloads.hits.iter().rev().find(|(r, _)| r.contains(dx, dy)).map(|(_, h)| *h)
    })
    .flatten()
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        super::WM_HULL_REDRAW => {
            gdi::redraw_taken(hwnd);
            with_app(render);
        }
        WM_NCHITTEST => return draw::panel_hit(hwnd, lparam, M),
        WM_MOUSEMOVE => {
            let (x, y) = util::lparam_point(lparam);
            let h = hit_at(x, y);
            let changed = with_app(|a| {
                if a.downloads.hover != h {
                    a.downloads.hover = h;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if changed {
                gdi::invalidate(hwnd);
            }
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
        }
        0x02A3 => { // WM_MOUSELEAVE
            with_app(|a| {
                a.downloads.hover = None;
                a.downloads.pressed = None;
            });
            gdi::invalidate(hwnd);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32;
            with_app(|a| {
                let d = &mut a.downloads;
                let most = d.most();
                if most > 0.0 {
                    let target = (d.scroll.target() - delta * 0.65).clamp(0.0, most);
                    d.scroll.to(target, 160, Curve::Out);
                    gdi::invalidate(hwnd);
                }
            });
        }
        WM_LBUTTONDOWN => {
            let (x, y) = util::lparam_point(lparam);
            let h = hit_at(x, y);
            with_app(|a| a.downloads.pressed = h);
            gdi::invalidate(hwnd);
        }
        WM_LBUTTONUP => {
            let (x, y) = util::lparam_point(lparam);
            let h = hit_at(x, y);
            let was = with_app(|a| a.downloads.pressed.take()).flatten();
            gdi::invalidate(hwnd);
            if h.is_some() && h == was {
                match h.unwrap() {
                    Hit::OpenFolder => {
                        close();
                        files::open_downloads();
                    }
                    Hit::Item(i) => {
                        let path = with_app(|a| a.downloads.items.get(i).map(|e| e.path.clone())).flatten();
                        close();
                        if let Some(p) = path {
                            files::open_path(&p);
                        }
                    }
                }
            }
        }
        WM_KEYDOWN if wparam.0 as u32 == 0x1B => {
            close();
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) == 0 => {
            // If losing focus because the user clicked the dock Downloads tile again, remember it
            // so WM_LBUTTONUP on the tile opens the Downloads folder instead of reopening the popup.
            let mut pt = POINT::default();
            let on_tile = unsafe { GetCursorPos(&mut pt) }.is_ok()
                && LAST_TILE_RECT.with(|r| r.get()).is_some_and(|rc| {
                    pt.x >= rc.left - 8 && pt.x <= rc.right + 8 && pt.y >= rc.top - 8 && pt.y <= rc.bottom + 8
                });
            if on_tile {
                CLOSED_ON_TILE.with(|c| c.set(Some(Instant::now())));
            }
            close();
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}
