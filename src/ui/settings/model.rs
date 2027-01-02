//! What Settings shows: its pages, every row with its name, its longer explanation and the words it is found by, how each
//! setting is read, changed and put back, and the search across all of them.

use super::State;
use crate::ui::commands::{self, COMMANDS};
use crate::ui::config::{self, BAR_ITEMS, Config, EDGES};
use crate::ui::picker::FORMATS;
use crate::ui::draw::icon;
use crate::ui::looks::{CORNERS, LOOKS};
use crate::sys::limits::{self, Account, Link, Place, Tool};
use crate::util;

/// The pages: id (for `hull settings <page>` and the search palette), name, icon.
pub const PAGES: [(&str, &str, &str); 11] = [
    ("layout", "Disposition", icon::DOCK),
    ("look", "Apparence", icon::CONTRAST),
    ("island", "Îlot", icon::ISLAND),
    ("control", "Centre de contrôle", icon::CONTROLS),
    ("notifications", "Notifications", icon::BELL),
    ("day", "Météo et calendrier", icon::CLOUD_SUN),
    ("limits", "Limites IA", icon::GAUGE),
    ("tools", "Recherche et outils", icon::SEARCH),
    ("shortcuts", "Raccourcis", icon::KEYBOARD),
    ("system", "Système", icon::SETTINGS),
    ("about", "Mises à jour", icon::INFO),
];
pub const P_LAYOUT: usize = 0;
pub const P_LOOK: usize = 1;
pub const P_ISLAND: usize = 2;
pub const P_CONTROL: usize = 3;
pub const P_NOTES: usize = 4;
pub const P_DAY: usize = 5;
pub const P_LIMITS: usize = 6;
pub const P_TOOLS: usize = 7;
pub const P_KEYS: usize = 8;
pub const P_SYSTEM: usize = 9;
pub const P_ABOUT: usize = 10;
/// Pages that begin a group in the list of them: what is seen, what helps through the day, how it works.
pub const GROUPS: [usize; 2] = [P_DAY, P_KEYS];

/// Other names for them, among them those they had before: (id, page, the dock's settings there or the top bar's).
pub const OLD_PAGES: [(&str, usize, Option<bool>); 12] = [
    ("appearance", P_LOOK, None),
    ("dock", P_LAYOUT, Some(true)),
    ("topbar", P_LAYOUT, Some(false)),
    ("items", P_LAYOUT, None),
    ("general", P_SYSTEM, None),
    ("extras", P_DAY, None),
    ("weather", P_DAY, None),
    ("calendar", P_DAY, None),
    ("search", P_TOOLS, None),
    ("clipboard", P_TOOLS, None),
    ("picker", P_TOOLS, None),
    ("updates", P_ABOUT, None),
];

/// What can be added to the bar and the dock, sorted for whoever looks through it: what is asked for most is first.
pub const ADDS: [(&str, &[&str]); 4] = [
    ("Votre journée", &["clock", "weather", "event", "timer", "todo", "media"]),
    ("Ce PC", &["cpu", "memory", "network", "disk", "in-use", "limits"]),
    ("Interrupteurs", &["wifi", "bluetooth", "volume", "brightness", "dnd", "dark", "nightlight", "awake", "airplane", "mic", "mixer", "keyboard", "hotspot", "project", "cast", "screenshot", "record", "color-picker", "lock"]),
    ("Éléments Hull", &["logo", "search", "status", "bell", "tray", "shelf", "desktops", "app", "island"]),
];

/// A page by its id, or by the one it had.
pub fn page_of(id: &str) -> Option<(usize, Option<bool>)> {
    PAGES.iter().position(|p| p.0 == id).map(|i| (i, None)).or_else(|| OLD_PAGES.iter().find(|p| p.0 == id).map(|p| (p.1, p.2)))
}

/// Where an item can be: nowhere, the bar or the dock; then where on it. The island belongs to the bar.
pub const HOSTS: [&str; 3] = ["Masqué", "Barre", "Dock"];
const BAR_SPOTS: [&str; 3] = ["Gauche", "Centre", "Droite"];
const DOCK_SPOTS: [&str; 4] = ["Tout à gauche", "Gauche", "Droite", "Tout à droite"];
/// The zones of `DOCK_SPOTS` (see `Config::zone_of`).
const DOCK_ZONES: [usize; 4] = [5, 3, 4, 6];
/// Where an item first goes on the top bar, and on the dock.
const FIRST_ZONE: [usize; 2] = [2, 4];

/// Which of `HOSTS` an item in zone `z` is on.
pub fn host_of(z: Option<usize>) -> usize {
    match z {
        None => 0,
        Some(0..=2) => 1,
        Some(_) => 2,
    }
}

/// The zone a host puts an item in.
pub fn host_zone(item: &str, host: usize) -> Option<usize> {
    match host {
        0 => None,
        1 if item == "island" => Some(1),
        h => Some(FIRST_ZONE[(h - 1).min(1)]),
    }
}

/// The second choice for an item in zone `z` (none when it is nowhere), and the zone each stands for.
pub fn spots_for(z: Option<usize>) -> (&'static [&'static str], &'static [usize]) {
    match z {
        Some(0..=2) => (&BAR_SPOTS, &[0, 1, 2]),
        Some(_) => (&DOCK_SPOTS, &DOCK_ZONES),
        None => (&[], &[]),
    }
}

/// The names of the sizes an item comes in.
pub fn size_names(c: &Config, id: &str) -> Vec<&'static str> {
    config::sizes_offered(id).into_iter().map(|s| config::size_word(c, id, s)).collect()
}

pub fn item_label(id: &str) -> &'static str {
    BAR_ITEMS.iter().find(|b| b.0 == id).map(|b| b.1).unwrap_or("")
}

pub const TRAY_OPTS: [&str; 3] = ["Windows' choice", "On the bar", "Behind arrow"];
/// After "Instant", which is a setting of its own in the file.
const DELAYS: [u32; 4] = [200, 500, 1000, 2000];
const SIZES: [u32; 4] = [90, 100, 110, 120];
const CLIP_ITEMS: [u32; 5] = [50, 100, 200, 500, 1000];
/// Minutes before an appointment; 0: never.
const REMIND: [u32; 5] = [0, 5, 10, 15, 30];
/// What the island shows, each a switch: "island_" and its id among `config::ISLAND_SHOWS`.
const ISLAND: [&str; 7] = ["island_timer", "island_event", "island_in-use", "island_media", "island_codes", "island_shots", "island_agents"];
/// In days; 0: always.
const CLIP_DAYS: [u32; 5] = [1, 7, 30, 365, 0];

/// What a row is about, for its explanation, its mark and putting it back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Setting(&'static str),
    /// An item of the bar or the dock.
    Item(&'static str),
    /// A command's shortcut.
    Key(usize),
}

pub enum Kind {
    Toggle,
    Seg,
    /// 0 to 100, dragged.
    Slider,
    Colour,
    Font,
    /// A choice from a menu.
    Pick,
    Button(&'static str),
    /// Where an item is.
    Place,
    /// A program's tray icon.
    Tray(usize),
    /// A pinned app.
    Pin(usize),
    /// How much of an item shows.
    Size,
    /// Words that are typed, and what the empty field says.
    Text(&'static str),
    /// A calendar that is read.
    Calendar(usize),
}

pub struct Set {
    /// Its own name among the rows (a setting's, an item's or a button's).
    pub key: &'static str,
    pub title: String,
    /// The longer explanation, shown while the pointer is on its "i".
    pub info: String,
    /// Other words it is found by.
    pub words: &'static str,
    pub kind: Kind,
}

impl Set {
    /// What its explanation and its mark go by.
    pub fn what(&self) -> Option<What> {
        match self.kind {
            Kind::Place => Some(What::Item(self.key)),
            Kind::Tray(_) | Kind::Pin(_) | Kind::Size | Kind::Calendar(_) => None,
            // It is empty again once it is taken.
            Kind::Text(_) if self.key == "calendar_add" => None,
            _ => Some(What::Setting(self.key)),
        }
    }
}

pub enum Row {
    Head(&'static str),
    /// Where the rows below it are from (search): the page, and the dock's part of Layout or the top bar's.
    From(String, usize, Option<bool>),
    /// Something that needs attention, with a button that helps: its label and its key.
    Warn(&'static str, &'static str, &'static str),
    Note(&'static str),
    /// Every theme, a card each.
    Looks,
    /// The picture of the screen.
    Screen,
    /// What is not on the bar or the dock yet.
    Adder,
    /// The dock's settings or the top bar's.
    Tabs,
    /// The control centre's controls.
    Controls,
    Set(Set),
    /// A command and its shortcut.
    Key(usize),
    /// An account with an AI plan; a program that could say its limits, or is about to; an account that was taken away.
    Account(usize),
    Found(usize),
    Gone(usize),
}

/// Connected, but nothing was heard of it yet. Pure.
pub fn waits(p: &Place, accounts: &[Account]) -> bool {
    p.link == Link::Ours
        && match p.tool {
            Tool::Claude => !accounts.iter().any(|a| limits::is_claude(&a.id) && a.email.eq_ignore_ascii_case(&p.email)),
            Tool::Codex => !accounts.iter().any(|a| a.id == p.id()),
        }
}

fn set(kind: Kind, key: &'static str, title: &str, info: impl Into<String>, words: &'static str) -> Row {
    Row::Set(Set { key, title: title.into(), info: info.into(), words, kind })
}
fn toggle(key: &'static str, title: &str, info: &str, words: &'static str) -> Row {
    set(Kind::Toggle, key, title, info, words)
}
fn seg(key: &'static str, title: &str, info: &str, words: &'static str) -> Row {
    set(Kind::Seg, key, title, info, words)
}

// -------------------------------------------------------------------------------------------------------------- settings

pub fn toggle_value(c: &Config, key: &str, sign_in: bool) -> bool {
    match key {
        "clock_24h" => c.clock_24h,
        "limit_emails" => c.limit_emails,
        "dock_auto_hide" => c.dock_auto_hide,
        "dock_dodge" => c.dock_dodge,
        "dock_extras" => c.dock_extras,
        "bar_auto_hide" => c.bar_auto_hide,
        "bar_dodge" => c.bar_dodge,
        "dock_reserve" => c.dock_reserve,
        "dock_previews" => c.dock_previews,
        "dock_preview_minimized" => c.dock_preview_minimized,
        "dock_apps" => c.dock_apps,
        "dock_hide_minimized" => c.dock_hide_minimized,
        "dock_shelf_keep" => c.dock_shelf_keep,
        "dock_all_monitors" => c.dock_all_monitors,
        "bar_all_monitors" => c.bar_all_monitors,
        "bar_reserve" => c.bar_reserve,
        "bar_desktop_space" => c.bar_desktop_space,
        "bar_logo" => c.zone_of("logo").is_some(),
        "reduce_motion" => c.reduce_motion,
        "takeover" => c.takeover,
        "sign_in" => sign_in,
        "cli_path" => crate::cli::on_path(),
        "dnd" => c.dnd,
        "clipboard_history" => c.clipboard_history,
        "auto_update" => c.auto_update,
        "take_alt_tab" => c.take_alt_tab,
        "take_overview" => c.take_overview,
        "take_launcher" => c.take_launcher,
        "take_control" => c.take_control,
        "take_notif_panel" => c.take_notif_panel,
        "take_power_menu" => c.take_power_menu,
        "take_win_keys" => c.take_win_keys,
        "take_banners" => c.take_banners,
        "take_osd" => c.take_osd,
        "dock_attention" => c.dock_attention,
        "wallpaper_colours" => c.wallpaper_colours,
        "search_everywhere" => c.search_everywhere,
        k => k.strip_prefix("island_").is_some_and(|i| c.island_shows(i)),
    }
}

pub fn flip(c: &mut Config, key: &str) {
    let v = match key {
        "clock_24h" => &mut c.clock_24h,
        "limit_emails" => &mut c.limit_emails,
        "dock_auto_hide" => &mut c.dock_auto_hide,
        "dock_dodge" => &mut c.dock_dodge,
        "dock_extras" => &mut c.dock_extras,
        "bar_auto_hide" => &mut c.bar_auto_hide,
        "bar_dodge" => &mut c.bar_dodge,
        "dock_reserve" => &mut c.dock_reserve,
        "dock_previews" => &mut c.dock_previews,
        "dock_preview_minimized" => &mut c.dock_preview_minimized,
        "dock_apps" => &mut c.dock_apps,
        "dock_hide_minimized" => &mut c.dock_hide_minimized,
        "dock_shelf_keep" => &mut c.dock_shelf_keep,
        "dock_all_monitors" => &mut c.dock_all_monitors,
        "bar_all_monitors" => &mut c.bar_all_monitors,
        "bar_reserve" => &mut c.bar_reserve,
        "bar_desktop_space" => &mut c.bar_desktop_space,
        "reduce_motion" => &mut c.reduce_motion,
        "takeover" => &mut c.takeover,
        "dnd" => &mut c.dnd,
        "clipboard_history" => &mut c.clipboard_history,
        "auto_update" => &mut c.auto_update,
        "take_alt_tab" => &mut c.take_alt_tab,
        "take_overview" => &mut c.take_overview,
        "take_launcher" => &mut c.take_launcher,
        "take_control" => &mut c.take_control,
        "take_notif_panel" => &mut c.take_notif_panel,
        "take_power_menu" => &mut c.take_power_menu,
        "take_win_keys" => &mut c.take_win_keys,
        "take_banners" => &mut c.take_banners,
        "take_osd" => &mut c.take_osd,
        "dock_attention" => &mut c.dock_attention,
        "wallpaper_colours" => &mut c.wallpaper_colours,
        "search_everywhere" => &mut c.search_everywhere,
        k => {
            let Some(id) = k.strip_prefix("island_") else { return };
            // Always in the same order: a switch turned twice changes nothing.
            c.island = config::ISLAND_SHOWS.iter().map(|s| s.0).filter(|s| (*s == id) != c.island_shows(s)).map(String::from).collect();
            return;
        }
    };
    *v = !*v;
}

/// The switches that only a new start applies.
pub fn at_start(c: &Config) -> [bool; 5] {
    // With take-over off its parts do nothing.
    let t = c.takeover;
    [t, t && c.take_alt_tab, t && c.take_win_keys, t && c.take_banners, t && c.take_osd]
}

pub fn seg_options(key: &str) -> &'static [&'static str] {
    match key {
        "bar_style" => &["Îlots", "Flottante", "Suspendue", "Barre", "Transparente"],
        "dock_style" => &["Îlots", "Barre"],
        "bar_edge" | "dock_edge" => &["Haut", "Bas", "Gauche", "Droite"],
        "dock_align" => &["Début", "Centre", "Fin"],
        "corners" => &["Vifs", "Doux", "Ronds"],
        "dock_windows" => &["Toutes", "Cet écran"],
        "osd_pos" => &["Sous la barre", "Au-dessus du dock"],
        "note_pos" => &["Haut centre", "Haut droite", "Bas droite"],
        "dock_delay" | "bar_delay" => &["Instantané", "0,2 s", "0,5 s", "1 s", "2 s"],
        "dock_push" | "bar_push" => &["Immédiat", "Léger", "Moyen", "Fort"],
        "dock_extras_style" => &["Natives", "Minimalistes"],
        "dock_corners" | "bar_corners" => &["Global", "Vifs", "Doux", "Ronds"],
        "dock_glass" | "bar_glass" => &["Global", "0 %", "25 %", "50 %", "75 %", "100 %"],
        "start_action" => &["Recherche", "Vue tâches", "Centre", "Réglages", "Presse-p.", "Appli…"],
        "dock_size" | "bar_size" => &["Petit", "Moyen", "Grand"],
        "dock_shelf" => &["Si besoin", "Toujours", "Non"],
        "dock_shelf_style" => &["Bac", "Point", "Dossier", "Plus", "Transp.", "Image"],
        "start_button" => &["Windows", "Loupe", "Hull", "Image", "Aucun"],
        "tray" => &["Choix Windows", "Toutes"],
        "text_size" => &["90%", "100%", "110%", "120%"],
        "clipboard_items" => &["50", "100", "200", "500", "1000"],
        "picker_format" => &["Hex", "RGBA", "OKLCH", "HSL"],
        "picker_left" => &["Copier", "Copier + tout", "Tout afficher"],
        "picker_right" => &["Tout afficher", "Copier", "Annuler"],
        "search_web" => &["Désactivé", "Google", "DuckDuckGo", "Bing", "Brave"],
        "fahrenheit" => &["°C", "°F"],
        "remind" => &["Jamais", "5 min", "10 min", "15 min", "30 min"],
        "clipboard_days" => &["1 jour", "1 semaine", "1 mois", "1 an", "Toujours"],
        _ => &[],
    }
}

fn nearest(v: u32, opts: &[u32]) -> usize {
    opts.iter().enumerate().min_by_key(|(_, o)| o.abs_diff(v)).map(|(i, _)| i).unwrap_or(0)
}

fn delay_value(instant: bool, ms: u32) -> usize {
    if instant { 0 } else { nearest(ms, &DELAYS) + 1 }
}

/// "Instant" leaves the wait as it was.
fn set_delay(instant: &mut bool, ms: &mut u32, i: usize) {
    *instant = i == 0;
    if i > 0 {
        *ms = DELAYS[(i - 1).min(3)];
    }
}

const NOTE_POS: [&str; 3] = ["top", "top-right", "bottom-right"];
const ALIGN: [&str; 3] = ["start", "center", "end"];
const SHELF: [&str; 3] = ["auto", "always", "off"];
const SHELF_STYLE: [&str; 6] = ["tray", "dot", "folder", "plus", "transparent", "image"];
const PICK_LEFT: [&str; 3] = ["copy", "both", "values"];
const PICK_RIGHT: [&str; 3] = ["values", "copy", "cancel"];
const DOCK_SIZE: [&str; 3] = ["small", "medium", "large"];
const START: [&str; 5] = ["windows", "search", "hull", "image", "none"];
const PUSH: [u32; 4] = [0, 60, 120, 240];
const BAR_GLASS: [Option<u32>; 6] = [None, Some(0), Some(25), Some(50), Some(75), Some(100)];
const START_ACTIONS: [&str; 5] = ["", "cmd:overview", "cmd:control", "cmd:settings", "cmd:clipboard"];

fn opt_corners_val(v: &Option<String>) -> usize {
    match v.as_deref() {
        Some("sharp") => 1,
        Some("soft") => 2,
        Some("round") => 3,
        _ => 0,
    }
}

fn opt_corners_set(i: usize) -> Option<String> {
    match i {
        1 => Some("sharp".into()),
        2 => Some("soft".into()),
        3 => Some("round".into()),
        _ => None,
    }
}

fn opt_glass_val(v: Option<u32>) -> usize {
    match v {
        None => 0,
        Some(n) => BAR_GLASS[1..].iter().enumerate().min_by_key(|(_, g)| g.unwrap_or(0).abs_diff(n)).map(|(i, _)| i + 1).unwrap_or(1),
    }
}

fn start_action_val(act: &str) -> usize {
    let a = act.trim();
    if a.is_empty() || a == "search" {
        0
    } else if let Some(i) = START_ACTIONS[1..].iter().position(|x| *x == a) {
        i + 1
    } else {
        5
    }
}

pub fn seg_value(c: &Config, key: &str) -> usize {
    let of = |v: &str, all: &[&str], d: usize| all.iter().position(|a| *a == v).unwrap_or(d);
    match key {
        "bar_style" => config::BAR_FORMS.iter().position(|f| f.1 == c.bar_form()).unwrap_or(0),
        "bar_size" => of(&c.bar_size, &DOCK_SIZE, 1),
        "dock_style" => c.dock_is_bar() as usize,
        "bar_edge" => EDGES.iter().position(|e| e.0 == c.bar_edge).unwrap_or(0),
        "dock_edge" => EDGES.iter().position(|e| e.0 == c.dock_edge).unwrap_or(0),
        "dock_align" => of(&c.dock_align, &ALIGN, 1),
        "corners" => CORNERS.iter().position(|x| x.0 == c.corners).unwrap_or(1),
        "dock_windows" => (c.dock_windows == "here") as usize,
        "osd_pos" => (c.osd_pos == "bottom") as usize,
        "note_pos" => of(&c.note_pos, &NOTE_POS, 0),
        "dock_delay" => delay_value(c.dock_instant, c.dock_hide_delay),
        "dock_push" => nearest(c.dock_push, &PUSH),
        "bar_push" => nearest(c.bar_push, &PUSH),
        "dock_extras_style" => (c.dock_extras_style == "minimal") as usize,
        "dock_corners" => opt_corners_val(&c.dock_corners),
        "bar_corners" => opt_corners_val(&c.bar_corners),
        "dock_glass" => opt_glass_val(c.dock_glass),
        "bar_glass" => opt_glass_val(c.bar_glass),
        "start_action" => start_action_val(&c.start_action),
        "bar_delay" => delay_value(c.bar_instant, c.bar_hide_delay),
        "dock_size" => of(&c.dock_size, &DOCK_SIZE, 1),
        "dock_shelf" => of(&c.dock_shelf, &SHELF, 0),
        "dock_shelf_style" => of(&c.dock_shelf_style, &SHELF_STYLE, 0),
        "picker_format" => of(&c.picker_format, &FORMATS, 0),
        "picker_left" => of(&c.picker_left, &PICK_LEFT, 0),
        "picker_right" => of(&c.picker_right, &PICK_RIGHT, 0),
        "start_button" => of(&c.start_button, &START, 0),
        "tray" => (c.tray == "all") as usize,
        "text_size" => nearest(c.text_size, &SIZES),
        "search_web" => config::ENGINES.iter().position(|e| e.0 == c.search_web).map(|i| i + 1).unwrap_or(0),
        "fahrenheit" => c.fahrenheit as usize,
        "remind" => nearest(c.remind, &REMIND),
        "clipboard_items" => nearest(c.clipboard_items, &CLIP_ITEMS),
        // "Always" is not near to a day.
        "clipboard_days" if c.clipboard_days == 0 => 4,
        "clipboard_days" => nearest(c.clipboard_days, &CLIP_DAYS[..4]),
        _ => 0,
    }
}

pub fn set_seg(c: &mut Config, key: &str, i: usize) {
    match key {
        "bar_style" => c.bar_style = config::BAR_FORMS[i.min(4)].0.into(),
        "bar_size" => c.bar_size = DOCK_SIZE[i.min(2)].into(),
        "dock_style" => c.dock_style = if i == 1 { "bar" } else { "islands" }.into(),
        "bar_edge" => c.set_edge(false, EDGES[i.min(3)].0),
        "dock_edge" => c.set_edge(true, EDGES[i.min(3)].0),
        "dock_align" => c.dock_align = ALIGN[i.min(2)].into(),
        "corners" => c.corners = CORNERS[i.min(2)].0.into(),
        "dock_windows" => c.dock_windows = if i == 1 { "here" } else { "all" }.into(),
        "osd_pos" => c.osd_pos = if i == 1 { "bottom" } else { "top" }.into(),
        "note_pos" => c.note_pos = NOTE_POS[i.min(2)].into(),
        "dock_delay" => set_delay(&mut c.dock_instant, &mut c.dock_hide_delay, i),
        "dock_push" => c.dock_push = PUSH[i.min(3)],
        "bar_push" => c.bar_push = PUSH[i.min(3)],
        "dock_extras_style" => c.dock_extras_style = if i == 1 { "minimal" } else { "native" }.into(),
        "dock_corners" => c.dock_corners = opt_corners_set(i),
        "bar_corners" => c.bar_corners = opt_corners_set(i),
        "dock_glass" => c.dock_glass = BAR_GLASS[i.min(5)],
        "bar_glass" => c.bar_glass = BAR_GLASS[i.min(5)],
        "start_action" => {
            if i < 5 {
                c.start_action = START_ACTIONS[i].into();
            } else if start_action_val(&c.start_action) != 5 {
                c.start_action = "C:\\Windows\\explorer.exe".into();
            }
        }
        "bar_delay" => set_delay(&mut c.bar_instant, &mut c.bar_hide_delay, i),
        "dock_size" => c.dock_size = DOCK_SIZE[i.min(2)].into(),
        "dock_shelf" => c.dock_shelf = SHELF[i.min(2)].into(),
        "dock_shelf_style" => c.dock_shelf_style = SHELF_STYLE[i.min(5)].into(),
        "picker_format" => c.picker_format = FORMATS[i.min(3)].into(),
        "picker_left" => c.picker_left = PICK_LEFT[i.min(2)].into(),
        "picker_right" => c.picker_right = PICK_RIGHT[i.min(2)].into(),
        "start_button" => c.start_button = START[i.min(4)].into(),
        "tray" => c.tray = if i == 1 { "all" } else { "windows" }.into(),
        "text_size" => c.text_size = SIZES[i.min(3)],
        "search_web" => c.search_web = if i == 0 { "off" } else { config::ENGINES[(i - 1).min(3)].0 }.into(),
        "fahrenheit" => c.fahrenheit = i == 1,
        "remind" => c.remind = REMIND[i.min(4)],
        "clipboard_items" => c.clipboard_items = CLIP_ITEMS[i.min(4)],
        "clipboard_days" => c.clipboard_days = CLIP_DAYS[i.min(4)],
        _ => {}
    }
}

/// A colour setting (the logo's is the accent when it has none of its own).
pub fn colour_value(c: &Config, key: &str) -> u32 {
    match key {
        "accent" => c.accent,
        "background" => c.background,
        "foreground" => c.foreground,
        "dock_bg" => c.dock_bg.unwrap_or(c.background),
        "dock_fg" => c.dock_fg.unwrap_or(c.foreground),
        "dock_accent" => c.dock_accent.unwrap_or(c.accent),
        "bar_bg" => c.bar_bg.unwrap_or(c.background),
        "bar_fg" => c.bar_fg.unwrap_or(c.foreground),
        "bar_accent" => c.bar_accent.unwrap_or(c.accent),
        _ => c.icon_color.unwrap_or(c.accent),
    }
}

pub fn set_colour(c: &mut Config, key: &str, v: u32) {
    match key {
        "accent" => c.accent = v,
        "background" => c.background = v,
        "foreground" => c.foreground = v,
        "dock_bg" => c.dock_bg = Some(v),
        "dock_fg" => c.dock_fg = Some(v),
        "dock_accent" => c.dock_accent = Some(v),
        "bar_bg" => c.bar_bg = Some(v),
        "bar_fg" => c.bar_fg = Some(v),
        "bar_accent" => c.bar_accent = Some(v),
        _ => c.icon_color = Some(v),
    }
}

pub fn clear_colour(c: &mut Config, key: &str) {
    match key {
        "icon_color" => c.icon_color = None,
        "dock_bg" => c.dock_bg = None,
        "dock_fg" => c.dock_fg = None,
        "dock_accent" => c.dock_accent = None,
        "bar_bg" => c.bar_bg = None,
        "bar_fg" => c.bar_fg = None,
        "bar_accent" => c.bar_accent = None,
        _ => {}
    }
}

pub fn is_opt_colour_none(c: &Config, key: &str) -> bool {
    match key {
        "dock_bg" => c.dock_bg.is_none(),
        "dock_fg" => c.dock_fg.is_none(),
        "dock_accent" => c.dock_accent.is_none(),
        "bar_bg" => c.bar_bg.is_none(),
        "bar_fg" => c.bar_fg.is_none(),
        "bar_accent" => c.bar_accent.is_none(),
        _ => false,
    }
}

pub fn field_value(c: &Config, key: &str) -> String {
    match key {
        "accent" | "background" | "foreground" | "icon_color" | "dock_bg" | "dock_fg" | "dock_accent" | "bar_bg" | "bar_fg" | "bar_accent" => format!("#{:06x}", colour_value(c, key)),
        "font" => c.font.clone(),
        "mono_font" => c.mono_font.clone(),
        "weather_place" => c.weather_place.clone(),
        _ => String::new(),
    }
}

/// Applies a typed value; false when it is not valid (a colour needs six hex digits).
pub fn set_field(c: &mut Config, key: &str, v: &str) -> bool {
    let v = v.trim();
    match key {
        "font" => c.font = v.to_string(),
        "mono_font" => c.mono_font = v.to_string(),
        k @ ("icon_color" | "dock_bg" | "dock_fg" | "dock_accent" | "bar_bg" | "bar_fg" | "bar_accent") if v.is_empty() => clear_colour(c, k),
        "accent" | "background" | "foreground" | "icon_color" | "dock_bg" | "dock_fg" | "dock_accent" | "bar_bg" | "bar_fg" | "bar_accent" => {
            let h = v.trim_start_matches('#');
            let Some(n) = (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten() else { return false };
            set_colour(c, key, n);
        }
        _ => return false,
    }
    true
}

pub fn slider_value(c: &Config, key: &str) -> u32 {
    match key {
        "dock_magnify" => c.dock_magnify,
        "glass" => c.glass,
        _ => 0,
    }
}

pub fn set_slider(c: &mut Config, key: &str, v: u32) {
    match key {
        "dock_magnify" => c.dock_magnify = v,
        "glass" => c.glass = v,
        _ => {}
    }
}

/// Where what a gesture does is kept.
pub fn pick_mut<'a>(c: &'a mut Config, key: &str) -> &'a mut String {
    match config::SWIPES.iter().position(|s| s.key == key) {
        Some(i) => &mut c.swipes[i],
        None if key == "three_click" => &mut c.three_click,
        None => &mut c.four_click,
    }
}

pub fn pick_value(c: &Config, key: &str) -> String {
    pick_mut(&mut c.clone(), key).clone()
}

/// Puts one thing back as it came. Pure.
pub fn reset(c: &mut Config, what: What) {
    let d = Config::default();
    let key = match what {
        What::Item(i) => return c.set_zone(i, d.zone_of(i)),
        What::Key(i) => return c.keys.retain(|k| k.0 != COMMANDS[i].id),
        What::Setting(k) => k,
    };
    match key {
        "accent" => c.accent = d.accent,
        "background" => c.background = d.background,
        "foreground" => c.foreground = d.foreground,
        "icon_color" => c.icon_color = d.icon_color,
        "dock_bg" => c.dock_bg = d.dock_bg,
        "dock_fg" => c.dock_fg = d.dock_fg,
        "dock_accent" => c.dock_accent = d.dock_accent,
        "bar_bg" => c.bar_bg = d.bar_bg,
        "bar_fg" => c.bar_fg = d.bar_fg,
        "bar_accent" => c.bar_accent = d.bar_accent,
        "font" => c.font = d.font,
        "mono_font" => c.mono_font = d.mono_font,
        "dock_edge" => c.set_edge(true, d.dock_edge),
        "bar_edge" => c.set_edge(false, d.bar_edge),
        "dock_magnify" => c.dock_magnify = d.dock_magnify,
        "glass" => c.glass = d.glass,
        "weather_place" => (c.weather_place, c.weather_at) = (d.weather_place, d.weather_at),
        "remind" => c.remind = d.remind,
        k if k == "three_click" || k == "four_click" || config::SWIPES.iter().any(|s| s.key == k) => *pick_mut(c, k) = pick_value(&d, k),
        "dock_delay" => (c.dock_instant, c.dock_hide_delay) = (d.dock_instant, d.dock_hide_delay),
        "dock_push" => c.dock_push = d.dock_push,
        "bar_push" => c.bar_push = d.bar_push,
        "bar_delay" => (c.bar_instant, c.bar_hide_delay) = (d.bar_instant, d.bar_hide_delay),
        "text_size" => c.text_size = d.text_size,
        "clipboard_items" => c.clipboard_items = d.clipboard_items,
        "clipboard_days" => c.clipboard_days = d.clipboard_days,
        k if !seg_options(k).is_empty() => set_seg(c, k, seg_value(&d, k)),
        // The two that are not in the file are never "changed".
        "sign_in" | "cli_path" => {}
        "bar_logo" => c.place_item("logo", d.zone_of("logo").map(|z| (z, 0))),
        k if toggle_value(c, k, false) != toggle_value(&d, k, false) => flip(c, k),
        _ => {}
    }
}

/// Whether it differs from how it came. Pure.
pub fn changed(c: &Config, what: What) -> bool {
    match what {
        What::Item(i) => c.zone_of(i) != Config::default().zone_of(i),
        What::Key(i) => c.keys.iter().any(|k| k.0 == COMMANDS[i].id),
        What::Setting(_) => {
            let mut x = c.clone();
            reset(&mut x, what);
            x != *c
        }
    }
}

/// Whether anything on a page differs from how it came (pinned apps do not count). Pure.
pub fn page_changed(c: &Config, page: usize) -> bool {
    let mut x = c.clone();
    config::reset_page(&mut x, PAGES[page].0);
    x != *c
}

// ------------------------------------------------------------------------------------------------------------------ rows

fn font_info(fonts: &[String], name: &str, default: &str) -> String {
    if name.is_empty() {
        format!("{default}, until you choose another.")
    } else if fonts.is_empty() || fonts.iter().any(|f| f.eq_ignore_ascii_case(name)) {
        "Any font that is installed.".into()
    } else {
        format!("{name} is not installed, so {default} is used instead.")
    }
}

/// A calendar as its row calls it: a file's name, or whose address it is. The address itself is a secret. Pure.
fn calendar_name(p: &str) -> String {
    match p.split_once("://") {
        Some((_, rest)) => format!("From {}", rest.split('/').next().unwrap_or(rest)),
        None => util::file_name(p).to_string(),
    }
}

/// The dock's settings on the Layout page. A row that does nothing with the current choices is left out (how long an
/// auto-hidden dock waits shows only with auto-hide).
fn dock_rows(c: &Config, st: &State, pins: &[String]) -> Vec<Row> {
    let mut v = vec![
        seg("dock_edge", "Position", "Côté de l'écran où se trouve le dock.", "edge position placement side"),
        toggle("dock_auto_hide", "Masquer automatiquement", "Le dock se replie hors du bord. Appuyez la souris contre le bord pour l'afficher.", "auto-hide autohide always show behaviour delay"),
        toggle("dock_dodge", "Masquer sous les fenêtres", "Le dock se masque uniquement lorsqu'une fenêtre le touche ou est maximisée.", "dodge smart hide window maximized"),
    ];
    if c.dock_auto_hide {
        v.push(seg("dock_delay", "Délai de masquage", "Temps avant que le dock ne se replie.", "instant instantly at once animation speed fast delay auto-hide show"));
        v.push(seg("dock_push", "Pression au bord", "Force à exercer avec la souris sur le bord pour réafficher le dock (évite les ouvertures accidentelles).", "push pressure edge reveal mac gnome"));
    } else {
        if c.dock_dodge {
            v.push(seg("dock_push", "Pression au bord", "Force à exercer avec la souris sur le bord pour réafficher le dock.", "push pressure edge reveal mac gnome"));
        }
        v.push(toggle("dock_reserve", "Réserver l'espace", "Les fenêtres s'arrêtent avant le dock. Désactivé : il flotte au-dessus.", "take up space reserve float maximised"));
    }
    v.push(seg("dock_style", "Forme", "Îlots flottants ou barre continue le long du bord.", "style islands bar"));
    v.push(seg("dock_align", "Alignement des applis", "Position des icônes le long du dock.", "align centre middle"));
    v.push(toggle("dock_extras", "Corbeille et Téléchargements", "Affiche le dossier Téléchargements et la Corbeille à droite du dock.", "trash recycle bin downloads right dock"));
    if c.dock_extras {
        v.push(seg("dock_extras_style", "Style des icônes", "Icônes natives Windows (Téléchargements et Corbeille) ou icônes minimalistes.", "icons native minimal trash downloads style"));
    }
    v.push(toggle("dock_all_monitors", "Sur tous les écrans", "Affiche un dock sur chaque écran.", "monitor display multiple"));
    if c.dock_all_monitors {
        v.push(seg("dock_windows", "Fenêtres affichées", "Toutes les fenêtres ou uniquement celles de cet écran.", "monitor display"));
    }
    v.push(Row::Head("Applications"));
    v.push(toggle("dock_apps", "Afficher les applications", "Applis épinglées et fenêtres ouvertes.", "tiles taskbar"));
    if c.dock_apps {
        v.push(toggle("dock_hide_minimized", "Masquer les fenêtres réduites", "Affiche uniquement les fenêtres visibles dans le dock.", "minimised minimize taskbar windows shown"));
    }
    v.push(seg("dock_size", "Taille des icônes", "Taille des tuiles du dock.", "icons small large"));
    v.push(set(Kind::Slider, "dock_magnify", "Grossissement au survol", "Effet loupe façon macOS au passage du curseur.", "magnification magnify zoom"));
    v.push(toggle("dock_attention", "Mettre en évidence les alertes", "Illumine la tuile lorsqu'une appli demande votre attention.", "flash attention blink notification orange highlight"));
    v.push(toggle("dock_previews", "Aperçus des fenêtres", "Affiche un aperçu en direct au survol d'une icône.", "hover thumbnail peek"));
    v.push(toggle("dock_preview_minimized", "Aperçu des fenêtres réduites", "Conserve la dernière image des fenêtres réduites.", "minimised minimize thumbnail peek switcher alt+tab"));
    v.push(Row::Head("Étagère"));
    // Placed as an item, it is always there.
    let placed = c.zone_of("shelf").is_some();
    if !placed {
        v.push(seg("dock_shelf", "Zone de dépôt temporaire", "Permet de glisser des fichiers à côté des applis pour les récupérer plus tard.", "shelf drop zone drag and drop stash tray temporary files images videos"));
    }
    v.push(set(Kind::Place, "shelf", "Déplacer l'étagère vers", "Affiche l'étagère en permanence dans la barre ou le dock.", "shelf item add button place move"));
    if placed || c.dock_shelf != "off" {
        v.push(seg("dock_shelf_style", "Icône à vide", "Choisit l'apparence de l'étagère lorsqu'elle est vide (ou Transparente pour la masquer au repos).", "shelf icon transparent hidden dot folder plus image"));
        if c.dock_shelf_style == "image" {
            let name = if c.dock_shelf_image.is_empty() { "PNG, JPEG, ICO ou BMP.".to_string() } else { util::file_name(&c.dock_shelf_image).to_string() };
            v.push(set(Kind::Button("Choisir…"), "choose_shelf_image", "Image de l'étagère", name, "shelf image logo custom"));
        }
        v.push(toggle("dock_shelf_keep", "Conserver après glisser-déposer", "Laisse les fichiers sur l'étagère quand vous les faites glisser ailleurs.", "shelf drop zone files copy stay"));
    }
    v.push(Row::Head("Applis épinglées"));
    if c.dock_pinned.is_empty() {
        v.push(Row::Note("Aucune appli épinglée. Faites un clic droit sur une appli du dock pour l'épingler."));
    }
    for (i, p) in c.dock_pinned.iter().enumerate() {
        let name = pins.get(i).cloned().unwrap_or_else(|| crate::ui::pins::fallback_name(p));
        v.push(set(Kind::Pin(i), "", &name, "", "pinned app unpin"));
    }
    v.push(Row::Head("Bouton Démarrer"));
    v.push(seg("start_button", "Bouton Démarrer", "Icône de la première tuile du dock.", "logo windows picture image"));
    if c.start_button == "image" {
        let name = if c.start_image.is_empty() { "PNG, JPEG, ICO ou BMP.".to_string() } else { util::file_name(&c.start_image).to_string() };
        v.push(set(Kind::Button("Choisir…"), "choose_image", "Image personnalisée", name, "image logo start"));
    }
    v.push(seg("start_action", "Action au clic", "Fonction Hull ou application personnalisée lancée par le bouton Démarrer.", "start button action command app launch custom"));
    if start_action_val(&c.start_action) == 5 {
        let name = if c.start_action.is_empty() { "Aucun programme choisi.".to_string() } else { util::file_name(&c.start_action).to_string() };
        v.push(set(Kind::Button("Choisir…"), "choose_start_app", "Application personnalisée", name, "start app exe lnk custom"));
    }
    v.push(Row::Head("Apparence du dock"));
    v.push(seg("dock_corners", "Coins", "Arrondi des coins propre au dock (indépendant du thème global).", "corners round sharp soft dock look"));
    v.push(seg("dock_glass", "Transparence", "Effet verre propre au dock (indépendant du thème global).", "glass transparency opacity dock look"));
    v.push(set(Kind::Colour, "dock_bg", "Couleur de fond", "Fond propre au dock (laisser sur Global pour suivre le thème).", "background color colour dock look"));
    v.push(set(Kind::Colour, "dock_fg", "Couleur du texte", "Texte et icônes propres au dock.", "foreground text color colour dock look"));
    v.push(set(Kind::Colour, "dock_accent", "Couleur d'accent", "Accent propre au dock.", "accent color colour dock look"));
    if c.zone_of("tray").is_some_and(|z| z > 2) {
        v.extend(tray_rows(st));
    }
    v
}

fn bar_rows(c: &Config, st: &State) -> Vec<Row> {
    let mut v = vec![
        seg("bar_edge", "Position", "Côté de l'écran où se trouve la barre. L'îlot nécessite le haut.", "edge position placement side"),
        toggle("bar_auto_hide", "Masquer automatiquement", "La barre se replie hors du bord. Appuyez la souris contre le bord pour l'afficher.", "auto-hide autohide always show behaviour delay"),
        toggle("bar_dodge", "Masquer sous les fenêtres", "La barre reste visible par défaut et se masque uniquement lorsqu'une fenêtre la touche ou est maximisée.", "dodge smart hide window maximized"),
    ];
    if c.bar_auto_hide {
        v.push(seg("bar_delay", "Délai de masquage", "Temps avant que la barre ne se replie.", "instant instantly at once animation speed fast delay auto-hide show"));
        v.push(seg("bar_push", "Pression au bord", "Force à exercer avec la souris sur le bord pour réafficher la barre.", "push pressure edge reveal mac gnome"));
    } else {
        if c.bar_dodge {
            v.push(seg("bar_push", "Pression au bord", "Force à exercer avec la souris sur le bord pour réafficher la barre.", "push pressure edge reveal mac gnome"));
        }
        v.push(toggle("bar_reserve", "Réserver l'espace", "Les fenêtres s'arrêtent sous la barre. Désactivé : elle flotte au-dessus.", "take up space reserve float maximised"));
        if c.bar_edge == config::Edge::Top {
            v.push(toggle("bar_desktop_space", "Marge icônes du bureau", "Empêche les icônes du bureau de passer sous la barre supérieure (suit sa taille).", "desktop icons margin top space"));
        }
    }
    v.push(seg("bar_style", "Forme", "Style visuel de la barre supérieure.", "style islands bar floating hanging notch clear transparent look"));
    v.push(seg("bar_size", "Taille", "Hauteur et échelle de la barre supérieure.", "height thick small large text icons"));
    v.push(toggle("bar_all_monitors", "Sur tous les écrans", "Affiche la barre sur chaque écran.", "monitor display multiple"));
    v.push(toggle("bar_logo", "Logo à gauche (menu Pomme)", "Affiche le logo du bouton Démarrer à gauche de la barre ; le clic gauche ouvre le menu d'alimentation.", "logo apple menu topbar start power"));
    v.push(Row::Head("Apparence de la barre"));
    v.push(seg("bar_corners", "Coins", "Arrondi des coins propre à la barre supérieure.", "corners round sharp soft topbar look"));
    v.push(seg("bar_glass", "Transparence", "Effet verre propre à la barre supérieure.", "glass transparency opacity topbar look"));
    v.push(set(Kind::Colour, "bar_bg", "Couleur de fond", "Fond propre à la barre supérieure (Global pour suivre le thème).", "background color colour topbar look"));
    v.push(set(Kind::Colour, "bar_fg", "Couleur du texte", "Texte et icônes propres à la barre supérieure.", "foreground text color colour topbar look"));
    v.push(set(Kind::Colour, "bar_accent", "Couleur d'accent", "Accent propre à la barre supérieure.", "accent color colour topbar look"));
    if c.zone_of("tray").is_some_and(|z| z <= 2) {
        v.extend(tray_rows(st));
    }
    v
}

fn tray_rows(st: &State) -> Vec<Row> {
    let mut v = vec![Row::Head("Icônes système"), seg("tray", "Icônes affichées", "Choisit quelles icônes restent visibles dans la barre.", "tray notification area hidden overflow")];
    for (i, p) in st.tray_programs.iter().enumerate() {
        v.push(set(Kind::Tray(i), "", &pretty_program(p), "", "tray icon program"));
    }
    v
}

/// A page's rows. `dock`: the dock's settings on the Layout page, else the top bar's.
pub fn rows(page: usize, dock: bool, c: &Config, st: &State, pins: &[String]) -> Vec<Row> {
    match page {
        P_LAYOUT => {
            let mut v = Vec::new();
            if config::empty() == (true, true) {
                v.push(Row::Warn("Le dock et la barre sont vides, donc masqués.", "Afficher les applis", "show_apps"));
            }
            v.push(Row::Screen);
            if let Some(id) = st.selected.filter(|i| c.zone_of(i).is_some()) {
                v.push(set(Kind::Place, id, item_label(id), "Faites glisser dans l'aperçu pour changer l'ordre.", ""));
                if config::sizes_of(id).len() > 1 {
                    v.push(set(Kind::Size, id, if id == "clock" { "Format d'affichage" } else { "Taille" }, "", ""));
                }
            }
            v.push(Row::Adder);
            v.push(Row::Tabs);
            v.extend(if dock { dock_rows(c, st, pins) } else { bar_rows(c, st) });
            v
        }
        P_LOOK => {
            let mut v = vec![
            Row::Looks,
            Row::Head("Couleurs"),
            set(Kind::Colour, "accent", "Accentuation", "Utilisée pour les éléments actifs ou sélectionnés.", "colour color highlight hex"),
            set(Kind::Colour, "background", "Arrière-plan", "Couleur des panneaux et barres.", "colour color dark light backdrop hex"),
            set(Kind::Colour, "foreground", "Texte et icônes", "Couleur principale du texte et des icônes.", "colour color foreground hex"),
            set(Kind::Colour, "icon_color", "Logo Hull", "Couleur du logo dans le dock et la recherche.", "colour color icon app start hex"),
            toggle("wallpaper_colours", "Couleurs du fond d'écran", "Adapte automatiquement les couleurs au fond d'écran.", "colour color dynamic adaptive desktop background picture"),
            set(Kind::Slider, "glass", "Transparence", "Effet verre dépoli des panneaux et barres.", "transparent transparency blur acrylic mica see-through opacity"),
            Row::Head("Texte"),
            set(Kind::Font, "font", "Police", font_info(&st.fonts, &c.font, crate::ui::draw::own_font(false)), "typeface family"),
            set(Kind::Font, "mono_font", "Police monospace", font_info(&st.fonts, &c.mono_font, crate::ui::draw::own_font(true)), "typeface monospace"),
            seg("text_size", "Taille du texte", "Échelle globale du texte.", "bigger smaller scale zoom"),
            toggle("clock_24h", "Format 24 heures", "14:30 au lieu de 2:30 PM.", "time am pm"),
            Row::Head("Formes et animations"),
            seg("corners", "Coins", "Arrondi des panneaux, tuiles et boutons.", "radius round square sharp"),
            toggle("reduce_motion", "Réduire les animations", "Remplace les glissements par des fondus doux.", "animation animations"),
            ];
            // Glass without Windows' blur: what is missing, right under it.
            if c.glass > 0 && !crate::sys::status::transparency() {
                if let Some(i) = v.iter().position(|r| matches!(r, Row::Set(s) if s.key == "glass")) {
                    v.insert(i + 1, set(Kind::Button("Paramètres Windows"), "transparency", "Activer le flou d'arrière-plan", "Activez « Effets de transparence » dans Windows pour obtenir le flou.", "glass blur frosted acrylic"));
                }
            }
            v
        }
        P_CONTROL => vec![
            Row::Note("Cliquez un contrôle pour changer sa taille ou le masquer, et glissez pour déplacer."),
            Row::Controls,
            set(Kind::Button("Ouvrir"), "edit_controls", "Organiser en direct", "Ouvre le centre de contrôle en mode édition.", "controls edit resize move quick settings"),
            set(Kind::Place, "status", "Bouton", "Position du bouton du centre de contrôle.", "control centre quick settings"),
        ],
        P_ISLAND => {
            let mut v = vec![Row::Note("L'îlot affiche les activités en cours (minuteur, code, micro/caméra) ainsi que la date et l'heure.")];
            v.push(set(Kind::Place, "island", "Emplacement", "Pilule sur la barre supérieure ou élément du dock.", "island dynamic clock date time pill"));
            v.push(Row::Head("Contenu affiché"));
            v.extend(config::ISLAND_SHOWS.iter().zip(ISLAND).map(|(s, key)| toggle(key, s.1, s.2, "island dynamic live activity")));
            v
        }
        P_NOTES => vec![
            toggle("dnd", "Ne pas déranger", "Masque les bannières. Les notifications restent dans le panneau.", "quiet silence focus mute"),
            seg("note_pos", "Position des notifications", "Toujours placées hors de la barre et de l'îlot.", "position corner banner toast"),
            seg("osd_pos", "Indicateur volume et luminosité", "Position des petits bandeaux d'information.", "osd position pill popup pop-up"),
        ],
        P_DAY => {
            let mut v = vec![
                Row::Head("Météo"),
                set(Kind::Text("Une ville"), "weather_place", "Ville", "Saisissez une ville puis Entrée (données via open-meteo.com).", "weather town city location forecast temperature"),
                seg("fahrenheit", "Unités", "", "weather celsius fahrenheit temperature units"),
                set(Kind::Place, "weather", "Afficher sur", "Disponible aussi dans le centre de contrôle.", "weather item add button place"),
                Row::Head("Calendrier"),
                seg("remind", "Rappel avant", "Délai de notification avant un événement.", "calendar event appointment notification alert"),
                set(Kind::Place, "event", "Prochain événement sur", "Affiche le prochain rendez-vous de la semaine.", "calendar event appointment item add button place"),
                set(Kind::Text("Lien .ics ou fichier"), "calendar_add", "Ajouter un calendrier", "Adresse secrète iCal (Google, Outlook, iCloud) ou fichier .ics local.", "calendar google outlook icloud ical ics subscribe"),
            ];
            for (i, p) in c.calendars.iter().enumerate() {
                v.push(set(Kind::Calendar(i), "", &calendar_name(p), "", "calendar ics remove"));
            }
            v.push(Row::Head("Minuteur et tâches"));
            v.push(Row::Note("Tapez « timer 10 min » ou « + appeler Ana demain 15:00 » dans la recherche."));
            v.push(set(Kind::Place, "timer", "Minuteur sur", "L'îlot affiche automatiquement le minuteur actif.", "timer countdown alarm item add button place"));
            v.push(set(Kind::Place, "todo", "Tâches sur", "Affiche le nombre de tâches restantes.", "to-do todo tasks reminders item add button place"));
            v
        }
        P_LIMITS => {
            let mut v = vec![Row::Head("Vos comptes")];
            v.extend((0..st.accounts.len()).map(Row::Account));
            let (waiting, others): (Vec<usize>, Vec<usize>) = (0..st.places.len()).filter(|i| st.places[*i].link != Link::Ours || waits(&st.places[*i], &st.accounts)).partition(|i| st.places[*i].link == Link::Ours);
            v.extend(waiting.into_iter().map(Row::Found));
            if v.len() == 1 {
                v.push(Row::Note("Aucun compte ajouté."));
            }
            v.push(toggle("limit_emails", "Afficher les adresses complètes", "Masque une partie des adresses e-mail lorsqu'il est désactivé.", "ai limits email address privacy hide mask account"));
            v.push(Row::Head("Ajouter un compte"));
            v.extend(others.into_iter().map(Row::Found));
            v.extend((0..c.limits_off.len()).filter(|i| c.limits_off[*i] != limits::CODEX).map(Row::Gone));
            v.push(set(Kind::Button("Choisir dossier"), "limit_folder", "Depuis un autre dossier", "Claude Code and Codex keep a second account apart in a folder of its own (CLAUDE_CONFIG_DIR, CODEX_HOME). Those beside the first one are found by themselves; choose any other here. If you change accounts by signing in again, nothing is needed: Hull keeps each one's limits.", "ai limits claude codex second account folder add"));
            v.push(set(Kind::Button("Créer fichier"), "limit_own", "Fichier personnalisé", "Hull shows whatever is in the files of its limits folder. This makes one with an example in it, for you or a script to fill in.", "ai limits custom budget tokens json file add"));
            v.push(Row::Head("Affichage"));
            v.push(set(Kind::Place, "limits", "Afficher sur", "They can be in the control centre too: Control centre in this window.", "ai limits item add button place"));
            v
        }
        P_TOOLS => {
            let mut v = vec![
                Row::Head("Recherche"),
                toggle("search_everywhere", "Fichiers sur tous les disques", "Inclut tous les dossiers indexés par Windows.", "search find files drives index"),
                seg("search_web", "Moteur de recherche web", "Ouvre votre navigateur avec la requête sélectionnée.", "search engine google duckduckgo bing brave internet"),
                Row::Head("Presse-papiers"),
                toggle("clipboard_history", "Historique du presse-papiers", "Conserve vos textes et images copiés localement (chiffrés).", "copy paste save"),
            ];
            if c.clipboard_history {
                v.push(seg("clipboard_items", "Nombre maximal", "Les éléments épinglés ne sont pas comptés.", "clipboard history entries limit number copies"));
                v.push(seg("clipboard_days", "Durée de conservation", "Les éléments épinglés sont toujours conservés.", "clipboard history time days limit delete expire"));
            }
            let (kept, pinned) = st.copies;
            if kept > 0 {
                let label = if st.ask_delete { "Confirmer ?" } else { "Tout effacer" };
                let info = format!("{kept} élément(s) enregistré(s), dont {pinned} épinglé(s). Suppression définitive.");
                v.push(set(Kind::Button(label), "delete_copies", "Copies enregistrées", info, "clipboard history clear delete remove forget"));
            }
            v.push(Row::Head("Pipette couleur"));
            v.push(seg("picker_format", "Format préféré", "Format copié au clic (Win+Shift+C).", "color picker dropper eyedropper hex rgb rgba oklch hsl copy"));
            v.push(seg("picker_left", "Clic gauche", "Action lors de la sélection d'une couleur.", "color picker dropper click copy window format"));
            v.push(seg("picker_right", "Clic droit", "Action secondaire (Échap annule toujours).", "color picker dropper click window format"));
            v
        }
        P_KEYS => {
            let mut v = vec![
                Row::Head("Pavé tactile"),
                set(Kind::Pick, "three_click", "Tap à 3 doigts", "Appui ou tap léger à trois doigts.", "trackpad touchpad gesture tap click"),
                set(Kind::Pick, "four_click", "Tap à 4 doigts", "Appui ou tap léger à quatre doigts.", "trackpad touchpad gesture tap click"),
            ];
            v.extend(config::SWIPES.iter().map(|s| {
                let info = match s.key {
                    "three_left" => "Balayage à 3 doigts.",
                    "three_down" => "Balayage vers le bas à 3 doigts.",
                    "four_left" => "Balayage à 4 doigts.",
                    _ => "Balayage.",
                };
                set(Kind::Pick, s.key, s.label, info, "trackpad touchpad gesture swipe slide")
            }));
            let mut group = "";
            for (i, cmd) in COMMANDS.iter().enumerate() {
                if cmd.group != group {
                    group = cmd.group;
                    v.push(Row::Head(group));
                    if i == 0 {
                        if c.takeover && !c.take_win_keys {
                            v.push(Row::Warn("La touche Windows est gérée par Windows : les raccourcis Win sont désactivés.", "Activer pour Hull", "win_keys_on"));
                        }
                        v.push(Row::Note("Cliquez un raccourci puis appuyez sur les nouvelles touches. Échap annule, Retour arrière supprime."));
                    }
                }
                v.push(Row::Key(i));
            }
            v
        }
        P_SYSTEM => {
            let mut v = vec![toggle(
                "takeover",
                "Utiliser Hull comme interface",
                "Remplace la barre des tâches, la zone de notification et les fonctions ci-dessous.",
                "take over takeover explorer taskbar replace",
            )];
            if c.takeover {
                v.push(Row::Head("Fonctionnalités remplacées (décocher = Windows natif)"));
                v.push(toggle("take_alt_tab", "Alt+Tab", "Sélecteur de fenêtres Hull avec aperçus en direct.", "switcher windows"));
                v.push(toggle("take_overview", "Vue des tâches (Win+Tab)", "Aperçus en direct et glisser-déposer. Décoché : Task View natif Windows.", "task view overview win+tab native"));
                v.push(toggle("take_launcher", "Recherche / Démarrer (Win)", "Ouvre la recherche unifiée Hull. Décoché : menu Démarrer Windows.", "search launcher start win native"));
                v.push(toggle("take_control", "Centre de contrôle (Win+A)", "Panneau rapide Hull. Décoché : centre de contrôle Windows.", "control centre quick actions native"));
                v.push(toggle("take_notif_panel", "Panneau notifications (Win+N)", "Historique des notifications Hull. Décoché : centre de notifications Windows.", "notifications panel native"));
                v.push(toggle("take_power_menu", "Menu d'alimentation (Win+X)", "Menu système Hull. Décoché : menu Win+X Windows.", "power menu win+x native"));
                v.push(toggle("take_win_keys", "Raccourcis touche Windows", "Gère Win et les raccourcis assignés à Hull.", "keyboard start"));
                v.push(toggle("take_banners", "Bannières de notification", "Affiche les notifications avec le style de Hull.", "toast"));
                v.push(toggle("take_osd", "Bandeaux volume et luminosité", "Remplace les indicateurs Windows par ceux de Hull.", "osd"));
            }
            v.push(Row::Head("Application Hull"));
            v.push(toggle("sign_in", "Lancer au démarrage", "Démarre Hull automatiquement à l'ouverture de session.", "startup boot login autostart"));
            v.push(toggle("cli_path", "Commande hull dans le terminal", "Ajoute Hull au PATH Windows.", "command line cli path"));
            v.push(set(Kind::Button("Redémarrer"), "restart", "Redémarrer Hull", "Relance Hull avec ces réglages.", "relaunch"));
            v.push(set(Kind::Button("Quitter"), "quit", "Quitter Hull", "Restaure la barre des tâches Windows.", "exit stop close leave"));
            v
        }
        _ => {
            let mut v = vec![Row::Head("Mises à jour")];
            if crate::sys::update::installed() {
                v.push(toggle("auto_update", "Mises à jour automatiques", "Désactivez pour garder votre version personnalisée.", "automatic updates upgrade new version download"));
                let (title, info, label) = crate::ui::update::row();
                v.push(set(Kind::Button(label), "update", &title, info, "check for updates upgrade new version download"));
            } else {
                v.push(Row::Note("Les mises à jour automatiques fonctionnent uniquement depuis la version installée."));
            }
            v.push(Row::Head("Fichier de configuration"));
            v.push(set(Kind::Button("Ouvrir"), "open_config", "hull.toml", "Tous les réglages sont stockés dans ce fichier texte.", "toml settings file config"));
            v.push(set(Kind::Button("Afficher"), "open_folder", "Dossier des fichiers", "Emplacement des fichiers de configuration Hull.", "settings folder files"));
            v
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- search

/// Every word of `q` is somewhere in `text`. Pure.
fn has(text: &str, q: &str) -> bool {
    let t = text.to_lowercase();
    q.split_whitespace().all(|w| t.contains(w))
}

/// Every setting, item, shortcut and theme that `q` finds, under the page it is on. Names and their other words come
/// first; the explanations are looked through only when those find nothing.
pub fn find(q: &str, c: &Config, st: &State, pins: &[String]) -> Vec<Row> {
    let q = q.to_lowercase();
    let v = find_in(&q, false, c, st, pins);
    if v.is_empty() { find_in(&q, true, c, st, pins) } else { v }
}

fn find_in(q: &str, deep: bool, c: &Config, st: &State, pins: &[String]) -> Vec<Row> {
    let places = BAR_ITEMS.iter().filter(|b| !matches!(b.0, "status" | "island" | "weather" | "event" | "timer" | "todo" | "limits" | "shelf")).map(|(id, label)| set(Kind::Place, id, label, "Where it is: on the top bar, on the dock, or on neither.", "item add button")).collect::<Vec<_>>();
    let mut sources: Vec<(String, usize, Option<bool>, Vec<Row>)> =
        vec![("Layout, dock".into(), P_LAYOUT, Some(true), dock_rows(c, st, pins)), ("Layout, top bar".into(), P_LAYOUT, Some(false), bar_rows(c, st)), ("Layout, items".into(), P_LAYOUT, None, places)];
    for (p, (_, name, _)) in PAGES.iter().enumerate().skip(1) {
        sources.push((name.to_string(), p, None, rows(p, true, c, st, pins)));
    }
    let mut out = Vec::new();
    for (name, page, dock, list) in sources {
        let mut head = "";
        let mut found = Vec::new();
        for r in list {
            let hit = match &r {
                Row::Head(h) => {
                    head = h;
                    false
                }
                Row::Looks => has(&format!("theme themes look {}", LOOKS.iter().map(|l| l.name).collect::<Vec<_>>().join(" ")), q),
                Row::Account(_) | Row::Found(_) | Row::Gone(_) => has("ai limits plan accounts claude codex openai anthropic usage add remove", q),
                Row::Controls => has("controls control centre quick settings add remove", q),
                Row::Set(s) => has(&format!("{} {head} {name} {} {}", s.title, s.words, if deep { s.info.as_str() } else { "" }), q),
                Row::Key(i) => {
                    let cmd = &COMMANDS[*i];
                    let keys = commands::keys_of(c, cmd).into_iter().map(commands::chord_name).collect::<Vec<_>>().join(" ");
                    has(&format!("{} {name} {keys}", cmd.label), q)
                }
                _ => false,
            };
            if hit {
                found.push(r);
            }
        }
        if !found.is_empty() {
            out.push(Row::From(name, page, dock));
            out.extend(found);
        }
    }
    out
}

/// Human-readable label for a trackpad gesture value (built-in id or `"keys:<chord>"`).
pub fn gesture_label(id: &str) -> String {
    if let Some(k) = id.strip_prefix("keys:") {
        format!("Raccourci : {k}")
    } else {
        config::GESTURES.iter().find(|g| g.0 == id).map(|g| g.1).unwrap_or("Rien").to_string()
    }
}

/// "discord.exe" → "Discord".
pub fn pretty_program(p: &str) -> String {
    let stem = p.trim_end_matches(".exe");
    let mut ch = stem.chars();
    ch.next().map(|f| f.to_uppercase().collect::<String>() + ch.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: [&str; 101] = [
        "limit_emails", "dock_attention", "wallpaper_colours", "glass", "search_everywhere", "search_web", "fahrenheit", "remind", "island_timer", "island_event", "island_in-use", "island_media", "island_codes", "island_shots", "island_agents",
        "accent", "background", "foreground", "icon_color", "font", "mono_font", "text_size", "clock_24h", "corners", "reduce_motion", "dock_edge", "dock_auto_hide", "dock_dodge", "dock_extras", "dock_extras_style", "dock_push", "bar_push", "dock_delay", "dock_reserve", "dock_style", "dock_align",
        "dock_bg", "dock_fg", "dock_accent", "dock_glass", "dock_corners", "start_action",
        "dock_all_monitors", "dock_windows", "dock_apps", "dock_hide_minimized", "dock_shelf", "dock_shelf_style", "dock_shelf_keep", "dock_size", "dock_magnify", "dock_previews", "dock_preview_minimized", "start_button", "tray", "bar_edge", "bar_auto_hide", "bar_dodge", "bar_delay", "bar_reserve", "bar_desktop_space", "bar_style", "bar_size", "bar_all_monitors", "dnd", "note_pos",
        "bar_bg", "bar_fg", "bar_accent", "bar_glass", "bar_corners",
        "osd_pos", "three_click", "four_click", "three_left", "three_right", "three_up", "three_down", "four_left", "four_right", "four_up", "four_down", "takeover", "take_alt_tab", "take_overview", "take_launcher", "take_control", "take_notif_panel", "take_power_menu", "take_win_keys", "take_banners", "take_osd", "clipboard_history", "clipboard_items", "clipboard_days", "picker_format", "picker_left", "picker_right", "auto_update", "sign_in", "cli_path",
    ];

    /// Every setting as it is not when it comes.
    fn other() -> Config {
        let mut c = Config::default();
        for k in SETTINGS {
            let n = seg_options(k).len();
            if n > 0 {
                let i = (seg_value(&c, k) + 1) % n;
                set_seg(&mut c, k, i);
            } else {
                flip(&mut c, k);
            }
        }
        for k in ["accent", "background", "foreground", "icon_color", "dock_bg", "dock_fg", "dock_accent", "bar_bg", "bar_fg", "bar_accent"] {
            set_colour(&mut c, k, 0x123456);
        }
        (c.font, c.mono_font) = ("Inter".into(), "Iosevka".into());
        (c.three_click, c.four_click) = ("play".into(), "desktop".into());
        c.swipes = c.swipes.map(|_| "play".into());
        (c.dock_magnify, c.glass) = (40, 35);
        c
    }

    #[test]
    fn each_setting_goes_back_on_its_own() {
        let d = Config::default();
        let mut c = other();
        for k in SETTINGS {
            assert!(!changed(&d, What::Setting(k)), "{k} as it comes");
            if matches!(k, "sign_in" | "cli_path") {
                continue; // Not in the file.
            }
            // One edge can take the other one's bar back with it.
            assert!(changed(&c, What::Setting(k)) || k == "bar_edge", "{k} changed");
            reset(&mut c, What::Setting(k));
            assert!(!changed(&c, What::Setting(k)), "{k} put back");
        }
        assert_eq!(c, d, "nothing is left over");
    }

    #[test]
    fn instant_is_one_of_the_delays() {
        for k in ["dock_delay", "bar_delay"] {
            let mut c = Config::default();
            for i in 0..seg_options(k).len() {
                set_seg(&mut c, k, i);
                assert_eq!(seg_value(&c, k), i, "{k}");
                assert_eq!(c.dock_instant || c.bar_instant, i == 0, "{k} {i}");
            }
            set_seg(&mut c, k, 0);
            assert!(changed(&c, What::Setting(k)));
            reset(&mut c, What::Setting(k));
            assert_eq!(c, Config::default());
        }
    }

    #[test]
    fn items_and_shortcuts_go_back_too() {
        let mut c = Config::default();
        c.set_zone("bell", Some(6));
        c.set_zone("wifi", Some(4));
        c.keys = vec![(COMMANDS[0].id.into(), vec![])];
        for w in [What::Item("bell"), What::Item("wifi"), What::Key(0)] {
            assert!(changed(&c, w));
            reset(&mut c, w);
        }
        assert_eq!(c, Config::default());
    }

    #[test]
    fn a_restart_is_asked_for_only_when_it_matters() {
        let a = Config::default();
        let mut b = a.clone();
        flip(&mut b, "take_osd");
        assert_ne!(at_start(&a), at_start(&b));
        (b.takeover, b.take_alt_tab) = (false, false);
        let mut off = b.clone();
        flip(&mut off, "take_banners");
        assert_eq!(at_start(&b), at_start(&off), "a part with take-over off");
    }

    #[test]
    fn old_names_still_open() {
        assert_eq!(page_of("look"), Some((P_LOOK, None)));
        assert_eq!(page_of("topbar"), Some((P_LAYOUT, Some(false))));
        assert_eq!(page_of("general"), Some((P_SYSTEM, None)));
        assert_eq!(page_of("extras"), Some((P_DAY, None)));
        assert_eq!(page_of("nowhere"), None);
        for (id, ..) in OLD_PAGES {
            assert!(config::reset_page(&mut other(), id), "{id}");
        }
    }

    #[test]
    fn every_page_is_where_its_number_says() {
        for (p, id) in [(P_LAYOUT, "layout"), (P_LOOK, "look"), (P_ISLAND, "island"), (P_CONTROL, "control"), (P_NOTES, "notifications"), (P_DAY, "day"), (P_LIMITS, "limits"), (P_TOOLS, "tools"), (P_KEYS, "shortcuts"), (P_SYSTEM, "system"), (P_ABOUT, "about")] {
            assert_eq!(PAGES[p].0, id);
        }
        // Another name for a page is not the name of one.
        assert!(OLD_PAGES.iter().all(|o| PAGES.iter().all(|p| p.0 != o.0)));
    }

    #[test]
    fn every_item_can_be_added_from_one_place() {
        for (id, _) in BAR_ITEMS {
            assert_eq!(ADDS.iter().flat_map(|g| g.1).filter(|i| **i == id).count(), 1, "{id}");
        }
        assert_eq!(ADDS.iter().map(|g| g.1.len()).sum::<usize>(), BAR_ITEMS.len());
    }

    #[test]
    fn one_that_said_nothing_yet_waits() {
        let p = |tool, usual, email: &str, link| Place { tool, folder: "x".into(), usual, email: email.into(), link };
        let a = |id: &str, email: &str| Account { id: id.into(), email: email.into(), ..Default::default() };
        let claude = p(Tool::Claude, true, "ana@b.example", Link::Ours);
        assert!(waits(&claude, &[a("codex", ""), a("claude-0123abcd.json", "bea@b.example"), a("budget.json", "ana@b.example")]));
        assert!(!waits(&claude, &[a("claude-0123abcd.json", "Ana@b.example")]));
        assert!(!waits(&p(Tool::Codex, true, "", Link::Ours), &[a("codex", "")]) && waits(&p(Tool::Codex, false, "", Link::Ours), &[a("codex", "")]));
        assert!(!waits(&p(Tool::Claude, true, "", Link::Can), &[]), "not connected");
    }

    #[test]
    fn words_in_any_order() {
        assert!(has("Hide after dock auto-hide", "dock hide"));
        assert!(!has("Hide after dock", "hide bar"));
        assert!(has("anything", ""));
    }
}
