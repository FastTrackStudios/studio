//! The switches — old Studio's tablet `switches.rs` (the prototype's
//! `dock/Switches.tsx`): the footswitch grid, flush, two rows of five, its
//! tiles' markup and colours kept as they were. What differs: the grid is
//! the profile's switch bank (row A the hold row, 6–10; row B the main row,
//! 1–5) and the presses go to [`Rig`] (a main tile: tap, or held 500 ms its
//! hold), not the old rig client.

use dioxus::prelude::*;
use signal_performance::{Profile, Switch};

use super::menu;
use super::tokens::*;
use crate::adapter::Rig;

/// The switches' light text.
/// The switches' light text.
const WHITE: &str = "#fafafa";
/// The switches' dark text, for the light colours.
const BLACK: &str = "#0a0a0a";
/// A Gig tile's words while it isn't playing (6.6:1 and up on a dimmed
/// tile).
const IDLE_INK: &str = "#d4d4d8";

/// How big the switches are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitchSize {
    /// As tall as the FX row it swaps with.
    #[default]
    Full,
    /// Cut down under a chart (38 + 58).
    Compact,
    /// The performer screen's dock: 60 + 60, 8 px gaps.
    Gig,
}

/// A Gig row's height and the gap between tiles, px.
pub const GIG_ROW: f64 = 60.0;
pub const GIG_GAP: f64 = 8.0;

/// The ten switches' lit colours: (switch, tile, its words).
pub const SWITCH_COLOURS: [(&str, &str); 10] = [
    ("Clean", "#38bdf8"),
    ("Crunch", "#2563eb"),
    ("Drive", "#f97316"),
    ("Lead", "#ef4444"),
    ("Ambient", "#06b6d4"),
    ("FX Toggle", FX_BG),
    ("Song", SONG_BG),
    ("Boost", BOOST_BG),
    ("Tuner", TUNER_BG),
    ("Tap Tempo", TAP_BG),
];
const FX_BG: &str = "#ec4899";
const SONG_BG: &str = "#a78bfa";
const BOOST_BG: &str = "#fafafa";
const TUNER_BG: &str = "#141418";
/// The tuner's tile when the string is in tune, and its words.
const TUNED_BG: &str = "#14532d";
const TUNED_INK: &str = "#4ade80";

/// A colour's channels, 0..255, from `#rrggbb` or `rgb(r,g,b)`.
fn channels(colour: &str) -> [f64; 3] {
    let c = colour.trim();
    if let Some(body) = c.strip_prefix("rgb(").and_then(|b| b.strip_suffix(')')) {
        let mut out = [0.0; 3];
        for (slot, v) in out.iter_mut().zip(body.split(',')) {
            *slot = v.trim().parse().unwrap_or(0.0);
        }
        return out;
    }
    let ch = |i: usize| f64::from(u8::from_str_radix(c.get(1 + i..3 + i).unwrap_or("00"), 16).unwrap_or(0));
    [ch(0), ch(2), ch(4)]
}

/// WCAG relative luminance.
#[must_use]
pub fn luminance(colour: &str) -> f64 {
    let lin = |v: f64| {
        let v = v / 255.0;
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b] = channels(colour);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// The WCAG contrast ratio of two colours (1..21).
#[must_use]
pub fn contrast(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// The words for a tile of this colour: white or near-black, whichever
/// reads better.
#[must_use]
pub fn ink_on(bg: &str) -> &'static str {
    if contrast(WHITE, bg) >= contrast(BLACK, bg) { WHITE } else { BLACK }
}

/// switches::dim — a colour darkened toward the grid's ground.
fn dim(hex: &str, amount: f64) -> String {
    let ch = |i: usize| f64::from(u8::from_str_radix(hex.get(1 + i..3 + i).unwrap_or("00"), 16).unwrap_or(0));
    let base = [10.0, 10.0, 12.0];
    let c: Vec<String> = [0usize, 2, 4]
        .iter()
        .enumerate()
        .map(|(k, &i)| format!("{}", (base[k] + (ch(i) - base[k]) * amount).round() as i32))
        .collect();
    format!("rgb({})", c.join(","))
}

const ROW: &str = "row";
const TRANSPARENT: &str = "transparent";
const DOCK_BG: &str = "#0a0a0c";
/// A Gig tile's padding: room on top for the number and the caption.
const GIG_PAD: &str = "14px 8px 0";
const GIG_PAD_WIDE: &str = "14px 10px 0";
const FLUSH_PAD: &str = "0 8px";
const FLUSH_PAD_WIDE: &str = "0 10px";
/// A flush Tap Tempo tile's: its words below its number's corner, so a
/// narrow tile never draws them over it.
const TAP_PAD: &str = "14px 6px 0";
/// A one-line Tap Tempo tile's: its number first, then its words.
const TAP_PAD_TIGHT: &str = "0 5px";
/// A compact tile's dots: along its foot.
const FOOT: &str = "position: absolute; left: 0; right: 0; bottom: 7px;";
const COLUMN: &str = "column";
const TAP_FLASH: &str = "#52525b";
const TAP_BG: &str = "#3f3f46";

/// The lit switch's ring, inside the tile (flush tiles have no room
/// outside) — an overlay with a border: Blitz draws no inset shadow.
#[component]
fn LitRing(#[props(default)] radius: u32) -> Element {
    rsx! { span { style: "position: absolute; left: 0; top: 0; right: 0; bottom: 0; border: 2px solid rgba(255,255,255,0.85); border-radius: {radius}px; box-sizing: border-box; pointer-events: none;" } }
}

/// The dock's two rows: the hold layer a third of it, the switches under
/// the feet two thirds — of the FX row's height, less the hairline between
/// and the border on top.
const HOLD_H: f64 = (super::fx_row::FX_H - 2.0) / 3.0;
const MAIN_H: f64 = (super::fx_row::FX_H - 2.0) * 2.0 / 3.0;
/// Compact: both rows cut down (the hold layer over the switches under
/// the feet), well under the FX row's height.
const COMPACT_HOLD_H: f64 = 38.0;
const COMPACT_H: f64 = 58.0;

/// A switch's number: in the tile's top-left corner, or (`inline`, a row
/// too short for a corner of its own) first in the tile's line.
#[component]
fn SwitchNo(no: u32, ink: String, #[props(default)] inline: bool) -> Element {
    let place = if inline {
        "flex-shrink: 0;"
    } else {
        "position: absolute; top: 5px; left: 9px;"
    };
    rsx! {
        span { style: "{place} font-size: 12px; font-weight: 650; font-variant-numeric: tabular-nums; opacity: 0.6; color: {ink};", "{no}" }
    }
}

/// A one-line tile's words in the room they have: shrinking, clipped, never
/// over the next.
const LINE_WORDS: &str = "min-width: 0; flex-shrink: 1; white-space: nowrap; overflow: hidden;";

/// Where a performer tile's label starts, px: clear of its switch's
/// number, which takes a digit more from 10 on.
fn label_left(no: u32) -> u32 {
    if no >= 10 { 33 } else { 26 }
}

/// A tile's preset line: the Core preset and its variation, without the
/// picks added on top ("Deluxe + AC30 · Clean + Amp EQ" → "Deluxe + AC30 ·
/// Clean") — the tile has room for the one thing it loads.
fn core_line(preset: &str) -> &str {
    match preset.find(" · ") {
        Some(dot) => preset[dot..].find(" + ").map_or(preset, |plus| &preset[..dot + plus]),
        None => preset,
    }
}

/// The part name's size on a tile: 25 pt, down to 15 for a long name, so
/// the whole name fits the tile's ~154 pt (Inter bold runs ~0.58 em a
/// letter).
fn name_px(name: &str, compact: bool) -> f64 {
    if compact {
        return 15.0;
    }
    let letters = name.chars().count().max(1) as f64;
    (154.0 / (letters * 0.58)).clamp(15.0, 25.0).floor()
}

/// One stack as its tile shows it (the old `PerfStack`'s fields it read).
#[derive(Clone, Debug, PartialEq)]
pub struct TileStack {
    pub name: String,
    /// `#rrggbb`: the profile's colour for it (the old tiles took it from
    /// the stack's name, `perform::folder_color`).
    pub colour: String,
    pub is_active: bool,
    /// Its patches' names, and the one a press plays.
    pub patches: Vec<String>,
    pub position: usize,
}

impl TileStack {
    fn of(profile: &Profile, id: &signal_performance::StackId) -> Option<Self> {
        let stack = profile.stacks.iter().find(|stack| &stack.id == id)?;
        let is_active = profile.playing.stack == stack.id;
        let position = if is_active {
            stack
                .patches
                .iter()
                .position(|patch| patch.id == profile.playing.patch)
                .unwrap_or(stack.playing_patch)
        } else {
            stack.playing_patch
        };
        Some(TileStack {
            name: stack.name.clone(),
            colour: stack.colour.clone(),
            is_active,
            patches: stack.patches.iter().map(|patch| patch.name.clone()).collect(),
            position,
        })
    }
}

/// Where a tile's press goes: a main-row switch (tap, or held its hold) or
/// a hold-row one (a tap is its hold).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub switch: usize,
    pub hold: bool,
}

/// The pointer handlers every tile wears: down / up / leave on the main
/// row, a click on the hold row. A hold-row tile held by a finger [`MENU_HOLD`] opens
/// the dock's layout menu ([`LayoutMenu`], where the dock lends one) and
/// its click is then not the switch: a hold-row tap is the switch, so a
/// long press there is free. The main row's hold is its switch's hold, so
/// it never opens a menu.
fn pressing(
    rig: &Rig,
    place: Place,
) -> (
    EventHandler<PointerEvent>,
    EventHandler<PointerEvent>,
    EventHandler<PointerEvent>,
    EventHandler<MouseEvent>,
) {
    let (down, up, leave, click) = (rig.clone(), rig.clone(), rig.clone(), rig.clone());
    let n = place.switch;
    let menu = try_consume_context::<LayoutMenu>().filter(|_| place.hold);
    (
        EventHandler::new(move |e: PointerEvent| {
            // A finger's hold (a mouse has its right click).
            if let Some(menu) = menu.filter(|_| e.pointer_type() != "mouse") {
                let at = e.client_coordinates();
                menu.arm(at.x, at.y);
            }
            if !place.hold {
                down.switch_down(n);
            }
        }),
        EventHandler::new(move |_| {
            if let Some(menu) = menu {
                menu.release();
            }
            if !place.hold {
                up.switch_up(n);
            }
        }),
        EventHandler::new(move |_| {
            if let Some(menu) = menu {
                menu.disarm();
            }
            if !place.hold {
                leave.switch_left(n);
            }
        }),
        EventHandler::new(move |_| {
            if menu.is_some_and(|mut menu| menu.took_press()) {
                return;
            }
            if place.hold {
                click.hold(n);
            }
        }),
    )
}

/// How long a hold-row tile is held to open the layout menu.
pub const MENU_HOLD: std::time::Duration = std::time::Duration::from_millis(600);

/// The switches' layouts, as the menu names them.
const COLLAPSED: &str = "collapsed";
const NORMAL: &str = "normal";

/// The dock's layout menu: its items, and the press that opens it. A
/// press held [`MENU_HOLD`] opens it as it's let go (measured from the
/// press, no timer running meanwhile).
#[derive(Clone, Copy)]
struct LayoutMenu {
    /// The press under way: when and where it went down.
    down: Signal<Option<(web_time::Instant, f64, f64)>>,
    /// The last press opened the menu: its click is not the switch's.
    opened: Signal<bool>,
    /// The layout in use, which the menu checks.
    collapsed: Signal<bool>,
    on_pick: EventHandler<menu::Picked>,
    host: Option<signal_widgets::PopupHost>,
}

impl LayoutMenu {
    fn arm(mut self, x: f64, y: f64) {
        self.down.set(Some((web_time::Instant::now(), x, y)));
        self.opened.set(false);
    }

    /// The press let go: held long enough, the menu, and its click spent.
    fn release(mut self) {
        let Some((at, x, y)) = self.down.take() else { return };
        if held_long(at.elapsed()) {
            self.opened.set(true);
            self.open(x, y);
        }
    }

    fn disarm(mut self) {
        self.down.set(None);
    }

    /// Whether the press just ended opened the menu (and so is spent).
    fn took_press(&mut self) -> bool {
        let took = *self.opened.peek();
        self.opened.set(false);
        took
    }

    fn open(self, x: f64, y: f64) {
        menu::open_menu(self.host, x, y, layout_items(*self.collapsed.peek()), self.on_pick);
    }
}

/// Whether a press held this long is a hold (the layout menu), not a tap.
fn held_long(held: std::time::Duration) -> bool {
    held >= MENU_HOLD
}

/// The layout menu's items, the one in use checked.
fn layout_items(collapsed: bool) -> Vec<menu::Item> {
    vec![
        menu::Item::head("Switches"),
        menu::Item::run(COLLAPSED, "Collapsed").checked(collapsed),
        menu::Item::run(NORMAL, "Normal").checked(!collapsed),
    ]
}

/// The layout a menu pick chooses (collapsed or not); none for anything else.
fn picked_layout(id: &str) -> Option<bool> {
    match id {
        COLLAPSED => Some(true),
        NORMAL => Some(false),
        _ => None,
    }
}

/// The switches docked under the main area, `collapsed` or full. A right
/// click on them, or a hold-row tile held, opens the menu that chooses
/// ([`on_collapsed`] says which).
#[component]
pub fn SwitchesDock(collapsed: bool, on_collapsed: EventHandler<bool>) -> Element {
    let mut now = use_signal(|| collapsed);
    if *now.peek() != collapsed {
        now.set(collapsed);
    }
    let host = signal_widgets::PopupHost::try_use();
    let layout = use_context_provider(|| LayoutMenu {
        down: Signal::new(None),
        opened: Signal::new(false),
        host,
        collapsed: now,
        on_pick: EventHandler::new(move |picked: menu::Picked| {
            if let Some(collapsed) = picked_layout(&picked.id) {
                on_collapsed.call(collapsed);
            }
        }),
    });
    rsx! {
        div {
            "data-signal-switches": if collapsed { "collapsed" } else { "normal" },
            oncontextmenu: signal_widgets::right_click(move |e: MouseEvent| {
                e.prevent_default();
                let at = e.client_coordinates();
                layout.open(at.x, at.y);
            }),
            TouchSwitches { compact: collapsed }
        }
    }
}

#[component]
pub fn TouchSwitches(
    /// Both rows, cut down.
    #[props(default)]
    compact: bool,
    #[props(default)] size: SwitchSize,
    #[props(default)] fill: bool,
) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let held: Vec<usize> = rig.pressed.read().iter().map(|press| press.switch).collect();
    let size = if compact && size == SwitchSize::Full {
        SwitchSize::Compact
    } else {
        size
    };
    let gig = size == SwitchSize::Gig;
    let compact = size == SwitchSize::Compact;
    let (hold_h, main_h) = match size {
        SwitchSize::Full => (HOLD_H, MAIN_H),
        SwitchSize::Compact => (COMPACT_HOLD_H, COMPACT_H),
        SwitchSize::Gig => (GIG_ROW, GIG_ROW),
    };
    let (gap, grid_h, ground, top) = if gig {
        (GIG_GAP, hold_h + main_h + GIG_GAP, "transparent", "none")
    } else {
        (1.0, hold_h + main_h + 2.0, "#000", "1px solid #000")
    };
    let (outer, rows, grid_h) = if fill {
        (
            "flex: 1; min-width: 0; min-height: 0;",
            "minmax(0, 1fr) minmax(0, 2fr)".to_string(),
            "auto; flex: 1; min-height: 0".to_string(),
        )
    } else {
        ("", format!("{hold_h}px {main_h}px"), format!("{grid_h}px"))
    };
    rsx! {
        div { style: "{outer} display: flex; flex-direction: column; background: {pick(gig, TRANSPARENT, DOCK_BG)};",
            div { style: "display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); grid-template-rows: {rows}; gap: {gap}px; background: {ground}; border-top: {top}; box-sizing: border-box; height: {grid_h};",
                for (n, switch) in profile.switches.hold.iter().enumerate() {
                    Tile { key: "h{n}", no: n as u32 + 6, switch: switch.clone(), place: Place { switch: n, hold: true }, compact: !gig, tight: compact, gig, down: false }
                }
                for (n, switch) in profile.switches.main.iter().enumerate() {
                    Tile { key: "m{n}", no: n as u32 + 1, switch: switch.clone(), place: Place { switch: n, hold: false }, compact, gig, down: held.contains(&n) }
                }
            }
        }
    }
}

/// The switches on a phone held upright: five rows, top to bottom the
/// board's switches 1 to 5 left to right; in each, the switch (wide, where
/// the toe lands) beside its hold layer (narrow: the foot's hold, "up" from
/// the toe), as the board's two rows turned on their side. Drawn as the
/// performer screen's tiles (rounded, 8 px apart), they fill the height
/// they're given.
#[component]
#[allow(deprecated, reason = "dioxus warns of a key on the second tile of a block; both carry one")]
pub fn PhoneSwitches() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let held: Vec<usize> = rig.pressed.read().iter().map(|press| press.switch).collect();
    let at = |row: &[Switch], n: usize| row.get(n).cloned().unwrap_or(Switch::Empty);
    rsx! {
        div { "data-signal-switches": "phone",
            style: "flex: 1; min-width: 0; min-height: 0; height: 100%; box-sizing: border-box; display: grid; \
                    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr); grid-template-rows: repeat(5, minmax(0, 1fr)); gap: {GIG_GAP}px;",
            for n in 0..5usize {
                Tile { key: "m{n}", no: n as u32 + 1, switch: at(&profile.switches.main, n), place: Place { switch: n, hold: false }, compact: false, gig: true, down: held.contains(&n) }
                Tile { key: "h{n}", no: n as u32 + 6, switch: at(&profile.switches.hold, n), place: Place { switch: n, hold: true }, compact: false, gig: true, down: false }
            }
        }
    }
}

/// The ten switches small, under something else on a phone (the macros):
/// both rows of five, each a rounded tile with one word (the part a stack
/// plays, a toggle's name, the tempo), lit in its colour when it plays.
/// Pressed as the full switches are.
#[component]
pub fn MiniSwitches() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let held: Vec<usize> = rig.pressed.read().iter().map(|press| press.switch).collect();
    let at = |row: &[Switch], n: usize| row.get(n).cloned().unwrap_or(Switch::Empty);
    rsx! {
        div { "data-signal-switches": "mini",
            style: "display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); grid-template-rows: 36px 48px; gap: 6px;",
            for n in 0..5usize {
                MiniTile { key: "h{n}", no: n as u32 + 6, switch: at(&profile.switches.hold, n), place: Place { switch: n, hold: true }, down: false }
            }
            for n in 0..5usize {
                MiniTile { key: "m{n}", no: n as u32 + 1, switch: at(&profile.switches.main, n), place: Place { switch: n, hold: false }, down: held.contains(&n) }
            }
        }
    }
}

/// One small switch: its colour, lit or dimmed, and one word.
#[component]
fn MiniTile(no: u32, switch: Switch, place: Place, down: bool) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let (word, colour, lit): (String, String, bool) = match &switch {
        Switch::Empty => (String::new(), "#1a1a1f".to_owned(), false),
        Switch::Stack(id) => match TileStack::of(&profile, id) {
            Some(stack) => {
                let part = stack
                    .patches
                    .get(stack.position)
                    .cloned()
                    .filter(|part| !part.is_empty())
                    .unwrap_or_else(|| stack.name.clone());
                (part, stack.colour.clone(), stack.is_active)
            }
            None => (String::new(), "#1a1a1f".to_owned(), false),
        },
        Switch::TapTempo => (format!("{} bpm", profile.tempo_bpm.round() as u32), "#3f3f46".to_owned(), true),
        Switch::Toggle { name, patch_block } => {
            // As it's heard: the song on may have its own say.
            let _song = rig.song.read();
            let on = profile
                .playing_patch()
                .chain
                .lanes
                .iter()
                .flat_map(|lane| &lane.blocks)
                .any(|block| &block.id == patch_block && !rig.shown(block).bypass);
            let bg = if name.eq_ignore_ascii_case("boost") { BOOST_BG } else { FX_BG };
            (name.clone(), bg.to_owned(), on)
        }
        Switch::Tuner => ("Tuner".to_owned(), "#facc15".to_owned(), rig.tuner.read().shown),
        Switch::Song => ("Song".to_owned(), SONG_BG.to_owned(), super::song_now().is_some()),
    };
    let bg = if lit { colour.clone() } else { dim(&colour, 0.22) };
    let ink = if lit { ink_on(&colour).to_owned() } else { IDLE_INK.to_owned() };
    let ring = if lit || down {
        "box-shadow: inset 0 0 0 2px rgba(255,255,255,.85);"
    } else {
        ""
    };
    let (on_down, on_up, on_leave, on_click) = pressing(&rig, place);
    rsx! {
        button {
            "aria-pressed": "{lit}",
            "aria-label": "Switch {no}: {word}",
            style: "position: relative; min-width: 0; overflow: hidden; border: none; border-radius: 9px; padding: 0 4px; display: flex; align-items: center; justify-content: center; background: {bg}; color: {ink}; font-family: {FONT}; font-size: 12px; font-weight: 750; white-space: nowrap; cursor: pointer; {ring}",
            onclick: move |e| on_click.call(e),
            onpointerdown: move |e| on_down.call(e),
            onpointerup: move |e| on_up.call(e),
            onpointerleave: move |e| on_leave.call(e),
            span { style: "position: absolute; top: 2px; left: 5px; font-size: 9px; font-weight: 650; opacity: 0.55;", "{no}" }
            span { style: "overflow: hidden; max-width: 100%;", "{word}" }
        }
    }
}

/// One switch, drawn as the old tablet drew its kind.
#[component]
fn Tile(no: u32, switch: Switch, place: Place, compact: bool, #[props(default)] tight: bool, gig: bool, down: bool) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    match switch {
        Switch::Empty => rsx! { Empty { no, gig } },
        Switch::Stack(id) => match TileStack::of(&profile, &id) {
            Some(stack) => rsx! { StackTile { no, stack, place, compact, tight, gig, down } },
            None => rsx! { Empty { no, gig } },
        },
        Switch::TapTempo => rsx! { TapTempo { no, bpm: profile.tempo_bpm.round() as u32, place, compact, tight, gig } },
        Switch::Toggle { name, patch_block } => {
            // As it's heard: the song on may have its own say.
            let _song = rig.song.read();
            let on = profile
                .playing_patch()
                .chain
                .lanes
                .iter()
                .flat_map(|lane| &lane.blocks)
                .any(|block| block.id == patch_block && !rig.shown(block).bypass);
            let bg = if name.eq_ignore_ascii_case("boost") { BOOST_BG } else { FX_BG };
            let subtitle = if on { format!("{name} on") } else { format!("{name} off") };
            rsx! { FnTile { no, title: name, subtitle, bg, lit: on, gig, tight, place } }
        }
        Switch::Tuner => rsx! { TunerTile { no, muted: rig.tuner.read().shown, gig, tight, place } },
        // Old Signal's Song switch: the song on, lit while a set is open; a
        // press is the set's next song (the app's).
        Switch::Song => {
            let song = super::song_now();
            let subtitle = song.as_ref().and_then(|song| song.title.clone()).unwrap_or_else(|| "—".to_owned());
            rsx! { FnTile { no, title: "Song".to_owned(), subtitle, bg: SONG_BG, lit: song.is_some(), gig, tight, place } }
        }
    }
}

/// A stack's switch: lit in its colour when it plays, dark when not.
/// The part it plays is the big name; the stack's name small at the top;
/// dots say where the next press lands.
#[component]
fn StackTile(
    no: u32,
    stack: TileStack,
    place: Place,
    compact: bool,
    /// One line, number first (a row too short for corners).
    #[props(default)]
    tight: bool,
    #[props(default)] gig: bool,
    #[props(default)] down: bool,
) -> Element {
    let rig = use_context::<Rig>();
    let bg = stack.colour.as_str();
    let lit = stack.is_active;
    let showing = stack.patches.get(stack.position).cloned().unwrap_or_default();
    let part = if showing.is_empty() { stack.name.clone() } else { showing };
    let count = stack.patches.len();
    let pos = stack.position;
    let tile_bg = if lit { bg.to_string() } else { dim(bg, 0.24) };
    let ink = match (lit, gig) {
        (true, _) => ink_on(bg).to_string(),
        (false, true) => IDLE_INK.to_string(),
        (false, false) => dim(WHITE, 0.5),
    };
    let dot = if compact || gig { 5 } else { 6 };
    let radius = if gig { 8 } else { 0 };
    let direction = pick(compact && !gig, ROW, COLUMN);
    let foot = if compact && !gig { FOOT } else { "" };
    let name_size = if gig { 18.0 } else { name_px(&part, compact) };
    let stack_at = if gig {
        format!("left: {}px;", label_left(no))
    } else {
        "left: 24px;".to_owned()
    };
    let (on_down, on_up, on_leave, on_click) = pressing(&rig, place);
    if tight {
        // The stack's name only where it says more than the part.
        let named = !stack.name.eq_ignore_ascii_case(&part);
        return rsx! {
            button {
                "aria-pressed": "{lit}",
                "aria-label": "Switch {no}, {stack.name}: {part}",
                "data-switch-tight": "",
                style: "position: relative; min-width: 0; overflow: hidden; border: none; border-radius: 0; padding: 0 8px; box-sizing: border-box; display: flex; align-items: center; justify-content: center; gap: 7px; background: {tile_bg}; color: {ink}; font-family: {FONT}; cursor: pointer;",
                onclick: move |e| on_click.call(e),
                onpointerdown: move |e| on_down.call(e),
                onpointerup: move |e| on_up.call(e),
                onpointerleave: move |e| on_leave.call(e),
                if lit || down { LitRing {} }
                SwitchNo { no, ink: ink.clone(), inline: true }
                if named {
                    span { style: "{LINE_WORDS} flex-shrink: 2; font-size: 11px; font-weight: 800; letter-spacing: 0.06em; text-transform: uppercase; opacity: 0.8;", "{stack.name}" }
                }
                span { style: "{LINE_WORDS} font-size: 15px; font-weight: 750;", "{part}" }
                if count > 1 {
                    span { style: "flex-shrink: 0; display: flex; gap: 3px;",
                        for k in 0..count.min(4) {
                            span { key: "{k}", style: "width: 5px; height: 5px; border-radius: 999px; background: {ink}; opacity: {pick(k == pos.min(3), 0.95, 0.35)};" }
                        }
                    }
                }
            }
        };
    }
    rsx! {
        button {
            "aria-pressed": "{lit}",
            "aria-label": "Switch {no}, {stack.name}: {part}",
            style: "position: relative; min-width: 0; overflow: hidden; border: none; border-radius: {radius}px; padding: {pick(gig, GIG_PAD, FLUSH_PAD)}; box-sizing: border-box; display: flex; flex-direction: {direction}; align-items: center; justify-content: center; gap: {pick(compact && !gig, 8, pick(gig, 2, 4))}px; background: {tile_bg}; color: {ink}; font-family: {FONT}; cursor: pointer;",
            onclick: move |e| on_click.call(e),
            onpointerdown: move |e| on_down.call(e),
            onpointerup: move |e| on_up.call(e),
            onpointerleave: move |e| on_leave.call(e),
            if lit || down { LitRing { radius } }
            SwitchNo { no, ink: ink.clone() }
            span { style: "position: absolute; top: 5px; {stack_at} font-size: 12px; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; color: {ink}; opacity: 0.85;", "{stack.name}" }
            span { style: "font-size: {name_size}px; font-weight: 750; letter-spacing: 0.01em; white-space: nowrap; overflow: hidden; max-width: 100%; color: {ink};", "{part}" }
            if count > 1 {
                // Compact: along the tile's foot, so a narrow one keeps its whole name.
                span { style: "{foot} display: flex; align-items: center; justify-content: center; gap: {pick(compact || gig, 4, 6)}px; margin-top: {pick(compact || gig, 0, 4)}px;",
                    for k in 0..count {
                        span { key: "{k}", style: "width: {dot}px; height: {dot}px; border-radius: 999px; background: {ink}; opacity: {pick(k == pos, 0.95, 0.35)};" }
                    }
                }
            }
        }
    }
}

/// A function switch: a title and what it is doing, lit in its colour.
#[component]
fn FnTile(
    no: u32,
    title: String,
    subtitle: String,
    bg: &'static str,
    lit: bool,
    #[props(default)] gig: bool,
    /// One line, number first (a row too short for corners).
    #[props(default)]
    tight: bool,
    place: Place,
) -> Element {
    let rig = use_context::<Rig>();
    let (on_down, on_up, on_leave, on_click) = pressing(&rig, place);
    let tile_bg = if lit { bg.to_string() } else { dim(bg, 0.3) };
    let text = ink_on(bg);
    let ink = match (lit, gig) {
        (true, _) => text.to_string(),
        (false, true) => IDLE_INK.to_string(),
        (false, false) => dim(text, 0.45),
    };
    let justify = if tight { "flex-start" } else { "center" };
    let gap = if tight { 6 } else { 8 };
    if gig {
        return rsx! {
            button {
                "aria-pressed": "{lit}",
                "aria-label": "Switch {no}, {title}: {subtitle}",
                style: "position: relative; min-width: 0; overflow: hidden; border: none; border-radius: 8px; padding: 14px 8px 0; box-sizing: border-box; display: flex; flex-direction: column; align-items: center; justify-content: center; background: {tile_bg}; color: {ink}; font-family: {FONT}; cursor: pointer;",
                onclick: move |e| on_click.call(e),
                onpointerdown: move |e| on_down.call(e),
                onpointerup: move |e| on_up.call(e),
                onpointerleave: move |e| on_leave.call(e),
                if lit { LitRing { radius: 8 } }
                SwitchNo { no, ink: ink.clone() }
                span { style: "position: absolute; top: 5px; left: {label_left(no)}px; font-size: 12px; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; white-space: nowrap; color: {ink}; opacity: 0.85;", "{title}" }
                span { style: "font-size: 18px; font-weight: 750; white-space: nowrap; overflow: hidden; max-width: 100%; color: {ink};", "{subtitle}" }
            }
        };
    }
    rsx! {
        button {
            "aria-pressed": "{lit}",
            "aria-label": "Switch {no}, {title}: {subtitle}",
            "data-switch-title": "{title}",
            "data-switch-lit": "{lit}",
            style: "position: relative; min-width: 0; overflow: hidden; border: none; border-radius: 0; padding: 0 {gap}px 0 {pick(tight, gap, 24)}px; box-sizing: border-box; display: flex; flex-direction: row; align-items: center; justify-content: {justify}; gap: {gap}px; background: {tile_bg}; color: {ink}; font-family: {FONT}; cursor: pointer;",
            onclick: move |e| on_click.call(e),
            onpointerdown: move |e| on_down.call(e),
            onpointerup: move |e| on_up.call(e),
            onpointerleave: move |e| on_leave.call(e),
            if lit { LitRing {} }
            SwitchNo { no, ink: ink.clone(), inline: tight }
            // One line of words: the second goes whole when it has no room.
            span { style: "min-width: 0; height: 18px; line-height: 18px; overflow: hidden; display: flex; flex-wrap: wrap; column-gap: {gap}px;",
                span { style: "{LINE_WORDS} max-width: 100%; font-size: 14px; font-weight: 700; letter-spacing: 0.02em; color: {ink};", "{title}" }
                span { style: "white-space: nowrap; font-size: 13px; opacity: 0.85; color: {ink};", "{after_title(&title, &subtitle)}" }
            }
        }
    }
}

/// A one-line tile's second words: `subtitle` less the `title` it repeats
/// ("Boost off" beside "Boost" is "off"), else all of it.
fn after_title<'a>(title: &str, subtitle: &'a str) -> &'a str {
    subtitle
        .get(..title.len())
        .filter(|head| head.eq_ignore_ascii_case(title))
        .map_or(subtitle, |_| subtitle[title.len()..].trim_start())
}

#[component]
fn Empty(no: u32, #[props(default)] gig: bool) -> Element {
    rsx! {
        div { style: "position: relative; background: #0e0e11; border-radius: {pick(gig, 8, 0)}px;",
            SwitchNo { no, ink: INK.to_string() }
        }
    }
}

#[component]
fn TapTempo(
    no: u32,
    bpm: u32,
    place: Place,
    #[props(default)] compact: bool,
    #[props(default)] tight: bool,
    #[props(default)] gig: bool,
) -> Element {
    let rig = use_context::<Rig>();
    let (on_down, on_up, on_leave, on_click) = pressing(&rig, place);
    let mut flash = use_signal(|| false);
    let tempo = if bpm == 0 { 120 } else { bpm };
    // The ring: lit on every beat at the tempo, out a short while after.
    let mut beat = use_signal(|| false);
    let mut period = use_signal(|| 500u64);
    let ms = 60_000 / u64::from(tempo.max(1));
    if *period.peek() != ms {
        period.set(ms);
    }
    use_future(move || async move {
        loop {
            beat.set(true);
            futures_timer::Delay::new(std::time::Duration::from_millis(90)).await;
            beat.set(false);
            let rest = period.peek().saturating_sub(90).max(10);
            futures_timer::Delay::new(std::time::Duration::from_millis(rest)).await;
        }
    });
    rsx! {
        button {
            "aria-label": "Tap tempo, {tempo} BPM",
            style: "position: relative; border: none; border-radius: {pick(gig, 8, 0)}px; padding: {pick(gig, GIG_PAD, pick(tight, TAP_PAD_TIGHT, TAP_PAD))}; box-sizing: border-box; display: flex; flex-direction: {pick(tight, ROW, COLUMN)}; align-items: center; justify-content: center; gap: {pick(tight, 5, 2)}px; min-width: 0; overflow: hidden; background: {pick(flash(), TAP_FLASH, TAP_BG)}; color: #e4e4e7; font-family: {FONT}; cursor: pointer;",
            onclick: move |e| on_click.call(e),
            onpointerdown: move |e| {
                flash.set(true);
                spawn(async move {
                    futures_timer::Delay::new(std::time::Duration::from_millis(90)).await;
                    flash.set(false);
                });
                on_down.call(e);
            },
            onpointerup: move |e| on_up.call(e),
            onpointerleave: move |e| on_leave.call(e),
            if beat() { LitRing { radius: pick(gig, 8, 0) } }
            SwitchNo { no, ink: INK.to_string(), inline: tight }
            if tight {
                // One line: a row too short for two.
                span { style: "{LINE_WORDS} font-size: 14px; font-weight: 700; font-variant-numeric: tabular-nums;", "Tap {tempo}" }
            } else if gig {
                span { style: "position: absolute; top: 5px; left: {label_left(no)}px; font-size: 12px; font-weight: 800; letter-spacing: 0.08em; opacity: 0.85;", "TAP" }
                span { style: "font-size: 18px; font-weight: 750; font-variant-numeric: tabular-nums;", "{tempo} bpm" }
            } else {
                span { style: "font-size: {pick(compact, 16, 20)}px; font-weight: 700;", "Tap Tempo" }
                span { style: "font-size: {pick(compact, 12, 14)}px; font-weight: 600; opacity: 0.8; font-variant-numeric: tabular-nums;", "{tempo} BPM" }
            }
        }
    }
}

/// The tuner switch: while the tuner is up, lit ("MUTE": the instrument
/// is muted into the chain) with the note and how far off, the needle
/// about the middle, green when in tune (old tablet `TunerTile`, its
/// reading now the adapter's).
#[component]
fn TunerTile(no: u32, muted: bool, #[props(default)] gig: bool, #[props(default)] tight: bool, place: Place) -> Element {
    let rig = use_context::<Rig>();
    let (on_down, on_up, on_leave, on_click) = pressing(&rig, place);
    let r = rig.tuner.read().reading.clone();
    let in_tune = r.active && r.cents.abs() <= super::tuner::IN_TUNE_CENTS;
    let (bg, ink, needle) = if in_tune {
        (TUNED_BG, TUNED_INK, TUNED_INK)
    } else {
        (TUNER_BG, INK, "#facc15")
    };
    let at = 50.0 + r.cents.clamp(-50.0, 50.0);
    let note = if r.active { r.note.clone() } else { "—".to_string() };
    let cents = if r.active { format!("{:+.0}", r.cents) } else { String::new() };
    rsx! {
        button {
            "aria-label": if muted { "Tuner, muted" } else { "Tuner" },
            "aria-pressed": "{muted}",
            style: "position: relative; min-width: 0; overflow: hidden; border: none; border-radius: {pick(gig, 8, 0)}px; padding: {pick(gig, GIG_PAD_WIDE, FLUSH_PAD_WIDE)}; box-sizing: border-box; display: flex; flex-direction: row; align-items: center; gap: 10px; background: {bg}; color: {ink}; font-family: {FONT}; cursor: pointer;",
            onclick: move |e| on_click.call(e),
            onpointerdown: move |e| on_down.call(e),
            onpointerup: move |e| on_up.call(e),
            onpointerleave: move |e| on_leave.call(e),
            if muted { LitRing { radius: pick(gig, 8, 0) } }
            SwitchNo { no, ink: ink.to_string(), inline: tight }
            if muted && !tight {
                span { style: "position: absolute; top: 5px; right: 9px; font-size: 12px; font-weight: 800; letter-spacing: 0.08em; color: {ink}; opacity: 0.85;", "MUTE" }
            }
            span { style: "font-size: 17px; font-weight: 800; min-width: 34px; color: {ink};", "{note}" }
            div { style: "position: relative; flex: 1; height: 16px;",
                div { style: "position: absolute; left: 0; right: 0; top: 7px; height: 2px; background: rgba(255,255,255,0.18);" }
                div { style: "position: absolute; left: 50%; top: 0; bottom: 0; width: 2px; margin-left: -1px; background: rgba(255,255,255,0.5);" }
                if r.active {
                    div { style: "position: absolute; left: {at}%; top: 0; bottom: 0; width: 4px; margin-left: -2px; border-radius: 2px; background: {needle};" }
                }
            }
            span { style: "font-size: 12px; font-weight: 700; min-width: 24px; text-align: right; font-variant-numeric: tabular-nums; opacity: 0.8;", "{cents}" }
        }
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn a_one_line_tile_says_its_state_without_its_name_again() {
        assert_eq!(after_title("Boost", "Boost off"), "off");
        assert_eq!(after_title("Delay", "delay on"), "on");
        assert_eq!(after_title("Song", "Amazing Grace"), "Amazing Grace");
        assert_eq!(after_title("Octave", "Oct"), "Oct");
    }

    #[test]
    fn the_menu_offers_both_layouts_and_checks_the_one_in_use() {
        let checked = |collapsed| {
            layout_items(collapsed)
                .into_iter()
                .filter_map(|item| match item {
                    menu::Item::Run { id, checked: true, .. } => Some(id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(checked(true), [COLLAPSED]);
        assert_eq!(checked(false), [NORMAL]);
    }

    #[test]
    fn a_press_held_the_hold_is_the_menu_and_a_shorter_one_a_tap() {
        assert!(held_long(MENU_HOLD));
        assert!(held_long(MENU_HOLD * 2));
        assert!(!held_long(MENU_HOLD / 2), "a tap");
    }

    #[test]
    fn a_pick_chooses_its_layout() {
        assert_eq!(picked_layout(COLLAPSED), Some(true));
        assert_eq!(picked_layout(NORMAL), Some(false));
        assert_eq!(picked_layout("anything"), None);
    }
}
