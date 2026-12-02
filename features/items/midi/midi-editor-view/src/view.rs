//! The editor drawn: a tool bar, then the keys, the ruler, the roll and the
//! lanes, every pointer event turned into document units and handed to
//! [`crate::model::gesture`], every action it asks for to `execute`.
//!
//! What the editor keeps itself (view state, this window's only): the
//! camera, the selection, the grid and snap, which controller lane shows,
//! and the gesture under way. The item is drawn from its props each
//! render, so someone else's edit arrives as a new item and is drawn.

use std::{cell::Cell, collections::BTreeSet, rc::Rc};

use dioxus::prelude::*;
use item::{Item, ItemId};
use midi_item::{MidiItem, MidiItemAction, NoteId};
use strip_art::theme::{Color, Theme, defaults};
use tempo_map::TempoMap;

use crate::model::{
    camera::Camera,
    gesture::{self, At, Done, Editing, Grab, Mods},
    grid, lanes,
    layout::{BAR_H, KEYS_W, LANE_H, Layout, RULER_H, UNMEASURED, VELOCITY_H},
    measure::Measure,
    roll,
};

/// Where this person's pointer is over the roll, in the item's units: what
/// the host turns into presence (`model::measure::seconds_of`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointing {
    pub ticks: f64,
    pub pitch: Option<u8>,
}

/// Someone else's pointer over this item: who, their hue, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Other {
    pub name: String,
    /// Their initials, for a page that tags them.
    pub initials: String,
    /// 0 to 359.
    pub hue: u16,
    /// Whether they've done anything lately.
    pub active: bool,
    pub ticks: f64,
    pub pitch: Option<u8>,
}

/// Every colour the editor draws, each the kit's: the theme spec's
/// `editor.*` tokens, read from the kit's palette. The one place a theme
/// pack is read when the packs land.
#[derive(Debug, Clone, PartialEq)]
pub struct Ink {
    pub bg: String,
    pub row_a: String,
    pub row_b: String,
    pub grid_beat: String,
    pub grid_sub: String,
    pub octave_line: String,
    pub gutter_bg: String,
    pub key_white: String,
    pub key_black: String,
    pub key_label: String,
    pub surface_bar: String,
    pub panel_border: String,
    pub control: String,
    pub control_active: String,
    pub text: String,
    pub text_dim: String,
    pub text_bright: String,
    pub accent: String,
    pub selected: String,
    pub refused: String,
    /// Twelve pitch-class colours, C first, as [`Color`]s to shade.
    pub pitch: Vec<Color>,
    /// What a quiet note fades toward.
    pub ground: Color,
}

impl Ink {
    /// The editor's colours from the kit's palette.
    pub fn of(theme: &Theme) -> Ink {
        let hex = |text: &str| Color::hex(text).map_or_else(|| text.to_owned(), Color::css);
        let editor = &theme.editor;
        Ink {
            bg: editor.row_white.css(),
            row_a: editor.row_white.css(),
            row_b: editor.row_black.css(),
            grid_beat: editor.grid_beat.css(),
            grid_sub: editor.grid_sub.css(),
            octave_line: editor.octave_line.css(),
            gutter_bg: editor.gutter.css(),
            key_white: editor.key_white.css(),
            key_black: editor.key_black.css(),
            key_label: hex(defaults::KEY_LABEL),
            surface_bar: hex(defaults::SURFACE_BAR),
            panel_border: theme.chrome.border.css(),
            control: hex(defaults::CONTROL),
            control_active: hex(defaults::CONTROL_ACTIVE),
            text: theme.chrome.text.css(),
            text_dim: theme.chrome.text_dim.css(),
            text_bright: hex(defaults::TEXT_BRIGHT),
            accent: theme.chrome.accent.css(),
            selected: theme.chrome.selected.css(),
            refused: theme.signal.meter_danger.css(),
            pitch: (0..12).map(|class| theme.pitch_class(class)).collect(),
            ground: editor.row_white,
        }
    }

    /// A note's fill: its pitch class's colour, faded toward the ground the
    /// quieter it is (velocity shown as brightness).
    pub fn note(&self, pitch: u8, velocity: u8) -> String {
        let hue = self.pitch.get(usize::from(pitch % 12)).copied().unwrap_or(self.ground);
        hue.mix(self.ground, 0.6 * (1.0 - f32::from(velocity) / 127.0)).css()
    }
}

/// How many frames the editor asks for its size before giving up on it.
const MEASURE_TRIES: u32 = 30;

/// Ready the second time it's polled: the rest of this task waits for
/// whoever polls it next (the next frame).
struct NextFrame(bool);

impl std::future::Future for NextFrame {
    type Output = ();

    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        if self.0 {
            return std::task::Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    }
}

/// Whether a size is far enough from the one a camera was fitted to that
/// it's fitted again: a tenth either way.
fn far_from(fitted: (f64, f64), now: (f64, f64)) -> bool {
    let far = |a: f64, b: f64| (a - b).abs() > 0.1 * a.max(1.0);
    far(fitted.0, now.0) || far(fitted.1, now.1)
}

/// `a` when `cond`, else `b`: for a style.
fn pick(cond: bool, a: impl std::fmt::Display, b: impl std::fmt::Display) -> String {
    if cond { a.to_string() } else { b.to_string() }
}

/// Pointer events' modifiers, as the gestures read them.
fn mods_of(held: Modifiers) -> Mods {
    Mods { shift: held.shift(), ctrl: held.ctrl() || held.meta(), alt: held.alt() }
}

/// The item the camera was last set for, its camera, and where the
/// pointer was when it was (to zoom about).
type Viewed = (ItemId, Camera, Option<(f64, f64)>);

/// The gesture under way, its modifiers, and where its part is in the window.
type Grabbed = (Grab, Mods, (f64, f64));

/// The MIDI editor on `item` (a MIDI item; anything else is said so).
/// `tempo` is the project's tempo map; `execute` takes each action and
/// says why one was refused; `ids` is this person's id base for new notes
/// (`model::gesture::ID_SPAN` apart for each person).
#[component]
pub fn MidiEditor(
    item: Item,
    tempo: TempoMap,
    execute: Callback<MidiItemAction, Result<(), String>>,
    #[props(default)] on_pointer: Option<EventHandler<Option<Pointing>>>,
    #[props(default)] others: Vec<Other>,
    #[props(default)] ids: u64,
) -> Element {
    let theme = try_use_context::<Theme>();
    let ink = use_hook(move || Ink::of(&theme.unwrap_or_default()));
    // None until measured; the camera remembers whether it was fitted to a
    // measured size, so the first real size refits it once.
    let mut size: Signal<Option<(f64, f64)>> = use_signal(|| None);
    // The camera, and the size it was fitted to while nobody has moved it
    // (none once they have).
    let mut camera: Signal<Option<Viewed>> = use_signal(|| None);
    // Until it's measured: the window's size, when the host says (a test,
    // a gallery shot), else a typical one.
    let window: Option<(u32, u32)> = try_use_context();
    let selection: Signal<BTreeSet<NoteId>> = use_signal(BTreeSet::new);
    let mut grid_ticks = use_signal(|| grid::DEFAULT);
    let mut snap = use_signal(|| true);
    let mut lane_choice = use_signal(|| 0usize);
    // The gesture under way, its modifiers, and where its part is in the window.
    let mut grabbed: Signal<Option<Grabbed>> = use_signal(|| None);
    let mut dragged: Signal<Option<(At, i32, Mods)>> = use_signal(|| None);
    let refused: Signal<Option<String>> = use_signal(|| None);
    // Where the roll is in the window, as the pointer last found it.
    let roll_origin: Rc<Cell<Option<(f64, f64)>>> = use_hook(|| Rc::new(Cell::new(None)));
    let surface: Rc<std::cell::RefCell<Option<Rc<MountedData>>>> = use_hook(|| Rc::new(std::cell::RefCell::new(None)));

    let Some(content) = MidiItem::of(&item) else {
        return rsx! {
            div { "data-midi-editor": "none", style: "padding:12px; color:{ink.text_dim}; background:{ink.gutter_bg}; width:100%; height:100%;",
                "Select a MIDI item to edit it here."
            }
        };
    };
    let measure = Measure::of(&item, &tempo);
    let all_lanes = lanes::lanes(&content);
    let lane = all_lanes.get(lane_choice() % all_lanes.len().max(1)).copied();
    let guess = window.map_or(UNMEASURED, |(w, h)| (f64::from(w), f64::from(h)));
    let (width, height) = size().unwrap_or(guess);
    let body = Layout { width, height: (height - BAR_H).max(0.0), lane: lane.is_some() };
    let (_, _, roll_w, roll_h) = body.roll();
    let cam = match camera() {
        // Fitted to a size far from this one (measured at last), and
        // nobody has moved it since: fitted again.
        Some((id, cam, fitted)) if id == item.id && !fitted.is_some_and(|fitted| far_from(fitted, (width, height))) => cam.held(roll_h),
        _ => {
            let (start, end) = content.notes.values().fold((i64::MAX, 0i64), |(s, e), note| (s.min(note.start), e.max(note.end())));
            let (low, high) = content.notes.values().fold((127u8, 0u8), |(l, h), note| (l.min(note.pitch), h.max(note.pitch)));
            let (start, end, low, high) = if content.notes.is_empty() { (0, content.end().max(4 * 3840), 48, 72) } else { (start, end.max(content.end()), low, high) };
            let fitted = Camera::fitting(start, end, low, high, roll_w, roll_h);
            camera.set(Some((item.id, fitted, Some((width, height)))));
            fitted
        }
    };
    let chosen = roll::kept(&selection.read(), &content);
    let ed = Editing { item: item.id, content: &content, selection: &chosen, grid: grid_ticks(), snap: snap(), ids };

    // While a drag moves: what letting go would leave, drawn instead.
    let grab_now = grabbed();
    let drag_now = dragged();
    let previewed = match (&grab_now, &drag_now) {
        (Some((grab, _, _)), Some((at, value, mods))) => gesture::preview(&ed, grab, *at, *value, *mods),
        _ => None,
    };
    let drawn = previewed.as_ref().unwrap_or(&content);
    let spelt = roll::spellings(drawn);
    let shown_selection: BTreeSet<NoteId> = match (&grab_now, &drag_now) {
        (Some((grab, _, _)), Some((at, value, mods))) => gesture::release(&ed, grab, *at, *value, *mods).selection.unwrap_or_else(|| chosen.clone()),
        _ => chosen.clone(),
    };
    // Drawn a little past the size it's thought to be, so a guess a little
    // short still fills the panel until it's measured.
    let seen = (roll_w + 240.0, roll_h + 4.0 * cam.row);
    // The look's pages: what draws other people here.
    let look = ::theme::current::use_look();
    let notes = roll::shown(drawn, &spelt, &cam, seen, &shown_selection, |at| measure.bar_at(at as f64).bar);
    let key = roll::key_at(drawn, cam.ticks_at(0.0).round() as i64);
    let marks = measure.marks(cam.ticks_at(0.0), cam.ticks_at(seen.0));
    let marquee = match (&grab_now, &drag_now) {
        (Some((Grab::Marquee { from, .. }, _, _)), Some((at, _, _))) if from != at => Some((*from, *at)),
        _ => None,
    };

    // The rows on screen, top to bottom.
    let rows: Vec<u8> = (0u8..=127).rev().filter(|pitch| {
        let y = cam.y_of(*pitch);
        y + cam.row >= 0.0 && y <= seen.1
    }).collect();
    // Grid lines finer than a beat, when they're far enough apart to see.
    let grid_px = cam.zoom * grid_ticks() as f64 / crate::model::TPQ;
    let fine: Vec<f64> = if grid_px >= 8.0 {
        let first = grid::floor(cam.ticks_at(0.0) as i64, grid_ticks());
        (0..).map(|n| (first + n * grid_ticks()) as f64).take_while(|at| cam.x_of(*at) <= seen.0).filter(|at| cam.x_of(*at) >= 0.0).collect()
    } else {
        Vec::new()
    };
    let content_end = cam.x_of(drawn.end() as f64);

    // ── what each event does ────────────────────────────────────────────
    // Run one gesture's outcome: its action to `execute`, the selection
    // after only if the action was taken (or there was none).
    let run = move |done: Done| {
        let (mut refused, mut selection) = (refused, selection);
        let taken = match done.action {
            Some(action) => match execute.call(action) {
                Ok(()) => {
                    refused.set(None);
                    true
                }
                Err(why) => {
                    refused.set(Some(why));
                    false
                }
            },
            None => true,
        };
        if let (true, Some(next)) = (taken, done.selection)
            && *selection.peek() != next
        {
            selection.set(next);
        }
    };
    // Each part takes its own presses, in its own pixels (what's drawn in
    // it takes no pointer, so it's always the element hit: Blitz's
    // element coordinates are the part's). A drag remembers where its part
    // is in the window (the pointer's place less its place in the part),
    // so it follows the pointer anywhere over the editor. Nothing needs the
    // editor's own position, which Blitz can only say after a frame.
    let local = |evt: &MouseEvent| {
        let at = evt.element_coordinates();
        (at.x, at.y)
    };
    let origin_of = |evt: &MouseEvent| {
        let (client, element) = (evt.client_coordinates(), evt.element_coordinates());
        (client.x - element.x, client.y - element.y)
    };
    // A point in the roll as a tick and a pitch (a pitch past the keyboard
    // is its end), and as a value in the lane a grab is in.
    let roll_at = move |(x, y): (f64, f64)| -> At {
        let pitch = cam.pitch_at(y).unwrap_or(if y < 0.0 { 127 } else { 0 });
        At { ticks: cam.ticks_at(x).round() as i64, pitch }
    };
    let value_in = move |grab: &Grab, y: f64| -> i32 {
        match grab {
            Grab::Velocity { .. } => lanes::value_at(None, y, VELOCITY_H),
            Grab::Point { .. } | Grab::NewPoint { .. } => lanes::value_at(lane.map(|(_, lane)| lane), y, LANE_H),
            _ => 0,
        }
    };
    // Begin a gesture pressed in a part at `origin` (in the window), the
    // pointer at `at` (in the part).
    let begin = move |grab: Option<Grab>, mods: Mods, origin: (f64, f64), at: (f64, f64)| {
        let (mut grabbed, mut dragged) = (grabbed, dragged);
        if let Some(grab) = grab {
            dragged.set(Some((roll_at(at), value_in(&grab, at.1), mods)));
            grabbed.set(Some((grab, mods, origin)));
        }
    };

    let press_roll = {
        let (content, chosen) = (content.clone(), chosen.clone());
        let roll_origin = roll_origin.clone();
        move |evt: MouseEvent| {
            let (at, origin, mods) = (local(&evt), origin_of(&evt), mods_of(evt.modifiers()));
            roll_origin.set(Some(origin));
            let ed = Editing { item: item.id, content: &content, selection: &chosen, grid: grid_ticks(), snap: snap(), ids };
            begin(gesture::press(&ed, gesture::hit(&content, &cam, at.0, at.1), roll_at(at), mods), mods, origin, at);
        }
    };
    let press_stem = {
        let (content, chosen) = (content.clone(), chosen.clone());
        move |evt: MouseEvent| {
            let (at, origin, mods) = (local(&evt), origin_of(&evt), mods_of(evt.modifiers()));
            let grab = lanes::stem_at(&content, &cam, at.0, &chosen).and_then(|note| lanes::press_stem(&content, note, &chosen));
            begin(grab, mods, origin, at);
        }
    };
    let press_lane = {
        let content = content.clone();
        move |evt: MouseEvent| {
            let (at, origin, mods) = (local(&evt), origin_of(&evt), mods_of(evt.modifiers()));
            let grab = lane.map(|(channel, lane)| lanes::press_lane(&content, channel, lane, &cam, at.0, at.1, LANE_H));
            begin(grab, mods, origin, at);
        }
    };
    let press_key = {
        let (content, chosen) = (content.clone(), chosen.clone());
        move |evt: MouseEvent| {
            let ((_, y), mods) = (local(&evt), mods_of(evt.modifiers()));
            let ed = Editing { item: item.id, content: &content, selection: &chosen, grid: grid_ticks(), snap: snap(), ids };
            if let Some(pitch) = cam.pitch_at(y) {
                run(gesture::select_row(&ed, pitch, mods));
            }
        }
    };
    // Over the roll with nothing held: where the pointer is, for presence.
    let over_roll = {
        let roll_origin = roll_origin.clone();
        move |evt: MouseEvent| {
            roll_origin.set(Some(origin_of(&evt)));
            if grabbed.peek().is_some() {
                return;
            }
            if let Some(handler) = on_pointer {
                let (x, y) = local(&evt);
                handler.call(Some(Pointing { ticks: cam.ticks_at(x), pitch: cam.pitch_at(y) }));
            }
        }
    };
    let over_lane = move |evt: MouseEvent| {
        if grabbed.peek().is_some() {
            return;
        }
        if let Some(handler) = on_pointer {
            handler.call(Some(Pointing { ticks: cam.ticks_at(local(&evt).0), pitch: None }));
        }
    };
    // Anywhere over the editor while a gesture is under way: the pointer
    // in the part it began in.
    let moved = move |evt: MouseEvent| {
        let Some((grab, _, (left, top))) = grabbed.peek().clone() else { return };
        let client = evt.client_coordinates();
        let at = (client.x - left, client.y - top);
        let next = Some((roll_at(at), value_in(&grab, at.1), mods_of(evt.modifiers())));
        if *dragged.peek() != next {
            dragged.set(next);
        }
    };
    let let_go = {
        let (content, chosen) = (content.clone(), chosen.clone());
        move |evt: MouseEvent| {
            let Some((grab, _, (left, top))) = grabbed.take() else { return };
            dragged.set(None);
            let client = evt.client_coordinates();
            let at = (client.x - left, client.y - top);
            let mods = mods_of(evt.modifiers());
            let ed = Editing { item: item.id, content: &content, selection: &chosen, grid: grid_ticks(), snap: snap(), ids };
            run(gesture::release(&ed, &grab, roll_at(at), value_in(&grab, at.1), mods));
        }
    };
    let double_roll = {
        let (content, chosen) = (content.clone(), chosen.clone());
        move |evt: MouseEvent| {
            let (at, mods) = (local(&evt), mods_of(evt.modifiers()));
            let ed = Editing { item: item.id, content: &content, selection: &chosen, grid: grid_ticks(), snap: snap(), ids };
            run(gesture::double_click(&ed, gesture::hit(&content, &cam, at.0, at.1), roll_at(at), mods));
        }
    };
    let double_lane = {
        let content = content.clone();
        move |evt: MouseEvent| {
            let (x, y) = local(&evt);
            if let Some((channel, lane)) = lane
                && let Some(event) = lanes::point_at(&content, channel, lane, &cam, x, y, LANE_H)
            {
                run(Done { action: Some(gesture::remove_point(item.id, event)), selection: None });
            }
        }
    };
    let keyed = {
        let (content, chosen) = (content.clone(), chosen.clone());
        move |evt: KeyboardEvent| {
            let mods = mods_of(evt.modifiers());
            let ed = Editing { item: item.id, content: &content, selection: &chosen, grid: grid_ticks(), snap: snap(), ids };
            let done = gesture::key(&ed, &evt.key().to_string(), mods);
            if done != Done::default() {
                // The editor's key: the window's keys don't take it too (a
                // Delete here deletes notes, not the item in the arrangement).
                evt.prevent_default();
                evt.stop_propagation();
                run(done);
            }
        }
    };
    // The wheel over the roll: zoom or scroll about the pointer, in the
    // roll's pixels from where the roll last saw it (a wheel's event says
    // only the window's).
    let wheel = {
        let roll_origin = roll_origin.clone();
        move |evt: WheelEvent| {
            let held = evt.modifiers();
            // The window's wheel is winit's (positive is up): turned to the
            // DOM's (positive is down), which the steps below read.
            let dy = -evt.delta().strip_units().y;
            let client = evt.client_coordinates();
            let (left, top) = roll_origin.get().unwrap_or((client.x, client.y));
            let (x, y) = (client.x - left, client.y - top);
            let step = if dy < 0.0 { 1.25 } else { 0.8 };
            let next = if held.ctrl() || held.meta() {
                cam.zoom_around(step, x)
            } else if held.alt() {
                cam.rows_around(step, y, roll_h)
            } else if held.shift() {
                cam.scrolled(dy.signum() * roll_w / 8.0, 0.0, roll_h)
            } else {
                cam.scrolled(0.0, dy.signum() * cam.row * 3.0, roll_h)
            };
            evt.prevent_default();
            camera.set(Some((item.id, next, None)));
        }
    };
    let measure_at = {
        let surface = surface.clone();
        move || {
            let Some(data) = surface.borrow().clone() else { return };
            // Blitz reads the layout when asked: ask a frame after, and
            // again each frame until it has a size (a few at most).
            spawn(async move {
                for _ in 0..MEASURE_TRIES {
                    NextFrame(false).await;
                    if let Ok(rect) = data.get_client_rect().await
                        && rect.size.width > 0.0
                        && rect.size.height > 0.0
                    {
                        let next = Some((rect.size.width, rect.size.height));
                        if *size.peek() != next {
                            size.set(next);
                        }
                        return;
                    }
                }
            });
        }
    };

    // Blitz sends no resize events: what this render drew is measured a
    // frame later, and a size that changed draws again (once: the same
    // size sets nothing).
    measure_at();

    // ── drawing ─────────────────────────────────────────────────────────
    let lane_h = if lane.is_some() { LANE_H } else { 0.0 };
    let lanes_h = VELOCITY_H + lane_h;
    let lane_box = body.lane_area();
    let lane_points = match lane {
        Some((channel, lane)) => lanes::points(drawn, channel, lane),
        None => Vec::new(),
    };
    let lane_label = lane.map(|(channel, lane)| lanes::lane_name(channel, lane)).unwrap_or_default();
    let key_text = key.map_or_else(|| "C major".to_owned(), |key| key.name());
    let ink_bar = ink.clone();
    let count = content.notes.len();
    let picked = chosen.len();
    rsx! {
        div {
            "data-midi-editor": "{item.id.0}",
            tabindex: "0",
            // Sized as a flex item that stretches (its host is a flex box):
            // all it holds is placed absolutely, so it has no height of its own.
            style: "position:relative; flex:1 1 0; align-self:stretch; min-width:0; min-height:0; overflow:hidden; outline:none; \
                    background:{ink.gutter_bg}; color:{ink.text}; font-family:system-ui, sans-serif; font-size:11px; user-select:none;",
            onkeydown: keyed,
            onmounted: {
                let (surface, measure_at) = (surface.clone(), measure_at.clone());
                move |evt: MountedEvent| {
                    *surface.borrow_mut() = Some(evt.data());
                    measure_at();
                }
            },
            onmouseenter: { let measure_at = measure_at.clone(); move |_| measure_at() },
            onmousemove: moved,
            onmouseup: let_go,
            onmouseleave: move |_| {
                if let Some(handler) = on_pointer {
                    handler.call(None);
                }
            },
            // The tool bar: the grid, snap, the key, what's selected, a refusal.
            div {
                "data-toolbar": "midi",
                style: "position:absolute; left:0; top:0; right:0; height:{BAR_H}px; display:flex; align-items:center; gap:4px; \
                        padding:0 8px; box-sizing:border-box; background:{ink_bar.surface_bar}; border-bottom:1px solid {ink_bar.panel_border};",
                for (division, ticks) in grid::DIVISIONS {
                    button {
                        key: "{division}",
                        "data-grid": "{division}",
                        "data-selected": "{grid_ticks() == ticks}",
                        style: "height:20px; padding:0 6px; border:1px solid {ink_bar.panel_border}; border-radius:3px; font-size:11px; \
                                background:{pick(grid_ticks() == ticks, &ink_bar.control_active, &ink_bar.control)}; color:{ink_bar.text};",
                        onmousedown: move |evt| evt.stop_propagation(),
                        onclick: move |_| grid_ticks.set(ticks),
                        "{division}"
                    }
                }
                button {
                    "data-control": "snap",
                    "data-on": "{snap()}",
                    style: "height:20px; padding:0 8px; margin-left:6px; border:1px solid {ink_bar.panel_border}; border-radius:3px; font-size:11px; \
                            background:{pick(snap(), &ink_bar.control_active, &ink_bar.control)}; color:{ink_bar.text};",
                    onmousedown: move |evt| evt.stop_propagation(),
                    onclick: move |_| snap.set(!snap()),
                    "Snap"
                }
                span { style: "margin-left:10px; color:{ink_bar.text_dim};", "Key: {key_text}" }
                span { "data-notes": "{count}", style: "margin-left:10px; color:{ink_bar.text_dim};", "{count} notes, {picked} selected" }
                if let Some(why) = refused() {
                    span { "data-refused": "true", style: "margin-left:10px; color:{ink_bar.refused};", "Refused: {why}" }
                }
            }
            // The body: everything under the tool bar.
            div {
                style: "position:absolute; left:0; top:{BAR_H}px; right:0; bottom:0; overflow:hidden;",
                // The ruler: bars and beats.
                div {
                    "data-roll-ruler": "true",
                    style: "position:absolute; left:{KEYS_W}px; top:0; right:0; height:{RULER_H}px; overflow:hidden; \
                            background:{ink.surface_bar}; border-bottom:1px solid {ink.panel_border};",
                    for mark in marks.iter() {
                        div {
                            key: "{mark.bar}.{mark.beat}",
                            "data-roll-beat": "{mark.bar}.{mark.beat}",
                            "data-roll-bar": if mark.beat == 1 { "{mark.bar}" },
                            style: "pointer-events:none; position:absolute; left:{cam.x_of(mark.ticks)}px; bottom:0; width:1px; \
                                    height:{pick(mark.beat == 1, RULER_H, RULER_H / 3.0)}px; \
                                    background:{pick(mark.beat == 1, &ink.text_dim, &ink.grid_beat)};",
                            if mark.beat == 1 {
                                span { style: "position:absolute; left:3px; top:2px; color:{ink.text}; white-space:nowrap;", "{mark.bar}" }
                            }
                        }
                    }
                }
                // The keys.
                div {
                    "data-keys": "true",
                    onmousedown: press_key,
                    onwheel: wheel.clone(),
                    style: "position:absolute; left:0; top:{RULER_H}px; width:{KEYS_W}px; bottom:{lanes_h}px; overflow:hidden; background:{ink.gutter_bg};",
                    for pitch in rows.iter().copied() {
                        {
                            let black = roll::is_black(pitch);
                            let name = roll::key_name(pitch, key);
                            let labelled = pitch % 12 == 0 || cam.row >= 14.0;
                            rsx! {
                                div {
                                    key: "{pitch}",
                                    "data-key": "{pitch}",
                                    "data-key-name": "{name}",
                                    style: "pointer-events:none; position:absolute; left:0; top:{cam.y_of(pitch)}px; height:{cam.row - 0.5}px; \
                                            width:{pick(black, KEYS_W * 0.62, KEYS_W - 1.0)}px; \
                                            background:{pick(black, &ink.key_black, &ink.key_white)}; \
                                            border-bottom:0.5px solid {ink.panel_border}; font-size:9px; line-height:{cam.row}px; \
                                            text-align:right; padding-right:3px; box-sizing:border-box; overflow:hidden; \
                                            color:{pick(black, &ink.text, &ink.key_label)};",
                                    if labelled { "{name}" }
                                }
                            }
                        }
                    }
                }
                // The roll.
                div {
                    "data-roll": "{item.id.0}",
                    onmousedown: press_roll,
                    onmousemove: over_roll,
                    ondoubleclick: double_roll,
                    onwheel: wheel,
                    style: "position:absolute; left:{KEYS_W}px; top:{RULER_H}px; right:0; bottom:{lanes_h}px; overflow:hidden; background:{ink.bg};",
                    for pitch in rows.iter().copied() {
                        div {
                            key: "row-{pitch}",
                            "data-roll-row": "{pitch}",
                            "data-key-name": "{roll::key_name(pitch, key)}",
                            style: "pointer-events:none; position:absolute; left:0; right:0; top:{cam.y_of(pitch)}px; height:{cam.row}px; \
                                    background:{pick(roll::is_black(pitch), &ink.row_b, &ink.row_a)}; \
                                    border-bottom:1px solid {pick(pitch % 12 == 0, &ink.octave_line, &ink.grid_sub)};",
                        }
                    }
                    for at in fine.iter() {
                        div {
                            key: "g{at}",
                            style: "pointer-events:none; position:absolute; top:0; bottom:0; left:{cam.x_of(*at)}px; width:1px; background:{ink.grid_sub};",
                        }
                    }
                    for mark in marks.iter() {
                        div {
                            key: "m{mark.bar}.{mark.beat}",
                            style: "pointer-events:none; position:absolute; top:0; bottom:0; left:{cam.x_of(mark.ticks)}px; width:1px; \
                                    background:{pick(mark.beat == 1, &ink.octave_line, &ink.grid_beat)};",
                        }
                    }
                    // Past the content's end: dimmed.
                    if content_end < roll_w {
                        div { style: "pointer-events:none; position:absolute; top:0; left:{content_end.max(0.0)}px; right:0; bottom:0; background:rgba(0,0,0,0.25);" }
                    }
                    for note in notes.iter() {
                        div {
                            key: "{note.id.0}",
                            "data-note": "{note.id.0}",
                            "data-note-name": "{note.name}",
                            "data-note-bar": "{note.bar}",
                            "data-selected": "{note.selected}",
                            "data-velocity": "{note.velocity}",
                            "data-spelt": "{note.spelt}",
                            style: "pointer-events:none; position:absolute; left:{note.x}px; top:{note.y}px; width:{note.w}px; height:{note.h}px; box-sizing:border-box; \
                                    background:{ink.note(note.pitch, note.velocity)}; border-radius:2px; overflow:hidden; \
                                    border:{pick(note.selected, 2.0, 1.0)}px solid {pick(note.selected, &ink.selected, &ink.grid_beat)}; \
                                    opacity:{pick(note.muted, 0.35, 1.0)}; font-size:9px; line-height:{note.h - 2.0}px; \
                                    padding-left:2px; white-space:nowrap; color:{ink.gutter_bg};",
                            if note.w >= 22.0 && note.h >= 9.0 { "{note.name}" }
                        }
                    }
                    if let Some((from, to)) = marquee {
                        {
                            let (x0, x1) = (cam.x_of(from.ticks.min(to.ticks) as f64), cam.x_of(from.ticks.max(to.ticks) as f64));
                            let (y0, y1) = (cam.y_of(from.pitch.max(to.pitch)), cam.y_of(from.pitch.min(to.pitch)) + cam.row);
                            rsx! {
                                div {
                                    "data-marquee": "true",
                                    style: "position:absolute; left:{x0}px; top:{y0}px; width:{x1 - x0}px; height:{y1 - y0}px; \
                                            border:1px solid {ink.accent}; background:rgba(127,127,127,0.12); pointer-events:none;",
                                }
                            }
                        }
                    }
                    // Everyone else's pointer: the look's `editor.pointer`
                    // page, carrying the person (#1137).
                    for other in others.iter() {
                        {
                            let x = cam.x_of(other.ticks);
                            let row = other.pitch.map_or(-1.0, |pitch| f64::from(cam.y_of(pitch)));
                            let display = pick((0.0..=seen.0).contains(&x), "block", "none");
                            let values = ::theme::pages::Values::new()
                                .text("person.name", &other.name)
                                .color("person.color", ::theme::pages::person_color(other.hue))
                                .text("person.initials", &other.initials)
                                .flag("person.is_me", false)
                                .flag("person.active", other.active)
                                .num("pointer.row", row);
                            let width = look.pages.theme_of("editor.pointer").and_then(|theme| theme.authored_size("editor.pointer")).map_or(120.0, |(w, _)| w);
                            let height = f64::from(seen.1);
                            let svg = look
                                .pages
                                .draw("editor.pointer", (width, height), &values, &format!("pointer-{}", other.name), look.chrome.text, &mut |_, _| {})
                                .map(|drawn| drawn.svg)
                                .unwrap_or_default();
                            rsx! {
                                div {
                                    key: "{other.name}",
                                    "data-pointer": "{other.name}",
                                    "data-presence": "pointer",
                                    "data-person": "{other.name}",
                                    style: "position:absolute; top:0; left:{x}px; width:{width}px; height:{height}px; line-height:0; pointer-events:none; display:{display};",
                                    dangerous_inner_html: "{svg}",
                                }
                            }
                        }
                    }
                }
                // The velocity lane: a stem a note, as tall as it's loud.
                div {
                    "data-velocity-lane": "true",
                    onmousedown: press_stem,
                    onmousemove: over_lane,
                    style: "position:absolute; left:{KEYS_W}px; right:0; bottom:{lane_h}px; height:{VELOCITY_H}px; overflow:hidden; \
                            background:{ink.gutter_bg}; border-top:1px solid {ink.panel_border};",
                    for note in notes.iter() {
                        {
                            let top = lanes::y_of(None, i32::from(note.velocity), VELOCITY_H);
                            rsx! {
                                div {
                                    key: "v{note.id.0}",
                                    "data-stem": "{note.id.0}",
                                    "data-note-name": "{note.name}",
                                    "data-note-bar": "{note.bar}",
                                    style: "pointer-events:none; position:absolute; left:{note.x - 3.0}px; top:{top}px; width:7px; height:{VELOCITY_H - top}px;",
                                    div { style: "position:absolute; left:3px; top:0; width:1px; height:100%; background:{ink.note(note.pitch, note.velocity)};" }
                                    div {
                                        style: "position:absolute; left:0; top:0; width:7px; height:3px; \
                                                background:{pick(note.selected, &ink.selected, ink.note(note.pitch, note.velocity))};",
                                    }
                                }
                            }
                        }
                    }
                }
                div {
                    style: "position:absolute; left:0; bottom:{lane_h}px; width:{KEYS_W}px; height:{VELOCITY_H}px; padding:4px; box-sizing:border-box; \
                            color:{ink.text_dim}; border-top:1px solid {ink.panel_border};",
                    "Velocity"
                }
                // A controller lane, when the item has one.
                if let Some((_, _, lw, lh)) = lane_box {
                    div {
                        "data-cc-lane": "{lane_label}",
                        onmousedown: press_lane,
                        onmousemove: over_lane,
                        ondoubleclick: double_lane,
                        style: "position:absolute; left:{KEYS_W}px; right:0; bottom:0; height:{lh}px; overflow:hidden; \
                                background:{ink.gutter_bg}; border-top:1px solid {ink.panel_border};",
                        for (n, (id, at, value)) in lane_points.iter().enumerate() {
                            {
                                let x = cam.x_of(*at as f64);
                                let y = lanes::y_of(lane.map(|(_, lane)| lane), *value, LANE_H);
                                // Held until the next point (the shape a square lane draws).
                                let until = lane_points.get(n + 1).map_or(lw, |(_, next, _)| cam.x_of(*next as f64));
                                rsx! {
                                    div {
                                        key: "h{id.0}",
                                        style: "pointer-events:none; position:absolute; left:{x}px; top:{y}px; width:{(until - x).max(0.0)}px; height:1px; background:{ink.accent};",
                                    }
                                    div {
                                        "data-point": "{id.0}",
                                        "data-point-index": "{n + 1}",
                                        "data-value": "{value}",
                                        style: "pointer-events:none; position:absolute; left:{x - 3.0}px; top:{y - 3.0}px; width:7px; height:7px; background:{ink.accent}; border-radius:1px;",
                                    }
                                }
                            }
                        }
                    }
                    button {
                        "data-control": "lane",
                        style: "position:absolute; left:0; bottom:0; width:{KEYS_W}px; height:{lh}px; padding:4px; box-sizing:border-box; \
                                text-align:left; vertical-align:top; color:{ink.text}; background:{ink.gutter_bg}; \
                                border:none; border-top:1px solid {ink.panel_border}; font-size:10px;",
                        onmousedown: move |evt| evt.stop_propagation(),
                        onclick: move |_| lane_choice.set(lane_choice() + 1),
                        "{lane_label}"
                    }
                }
            }
        }
    }
}
