//! The editor drawn: a tool bar, then the keys, the ruler, the roll and the
//! lanes, every pointer event turned into document units and handed to
//! [`crate::model::gesture`], every action it asks for to `execute`.
//!
//! What the editor keeps itself (view state, this window's only): the
//! camera, the selection, the grid and snap, which controller lane shows,
//! and the gesture under way. The item is drawn from its props each
//! render, so someone else's edit arrives as a new item and is drawn.

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use dioxus::prelude::*;
use item::{Item, ItemId};
use midi_item::{MidiItem, MidiItemAction, NoteId};
use tempo_map::TempoMap;

use crate::model::{
    camera::Camera,
    gesture::{self, At, Done, Editing, Grab, Mods},
    grid,
    index::NoteIndex,
    lanes,
    layout::{BAR_H, KEYS_W, LANE_H, Layout, RULER_H, Spot, UNMEASURED, VELOCITY_H},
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

/// What an item's fields were read as: its content, how each note is
/// written, and where the notes are; made again only when the fields
/// change (`KindData::shares`), so a frame costs what's on screen, not
/// what's in the item.
#[derive(Clone)]
struct Read {
    item: ItemId,
    data: item::KindData,
    content: Rc<MidiItem>,
    spelt: Rc<std::collections::BTreeMap<NoteId, spelling::Spelling>>,
    index: Rc<NoteIndex>,
    /// Where the content ends, ticks ([`MidiItem::end`], which reads every note).
    end: i64,
}

impl Read {
    /// `item` read, or what was kept of it while its fields are the same.
    /// None when it isn't a MIDI item.
    fn of(item: &Item, kept: &RefCell<Option<Read>>) -> Option<Read> {
        if let Some(read) = kept
            .borrow()
            .as_ref()
            .filter(|read| read.item == item.id && read.data.shares(&item.data))
        {
            return Some(read.clone());
        }
        // The same item, changed: only its changed fields read again.
        let was = kept
            .borrow()
            .clone()
            .filter(|read| read.item == item.id && item.kind == midi_item::KIND);
        let content = match was {
            Some(was) => was.content.reread(&was.data, &item.data)?.0,
            None => MidiItem::of(item)?,
        };
        let read = Read {
            item: item.id,
            data: item.data.clone(),
            spelt: Rc::new(roll::spellings(&content)),
            index: Rc::new(NoteIndex::of(&content)),
            end: content.end(),
            content: Rc::new(content),
        };
        *kept.borrow_mut() = Some(read.clone());
        Some(read)
    }
}

/// Whether a size is far enough from the one a camera was fitted to that
/// it's fitted again: a tenth either way.
fn far_from(fitted: (f64, f64), now: (f64, f64)) -> bool {
    let far = |a: f64, b: f64| (a - b).abs() > 0.1 * a.max(1.0);
    far(fitted.0, now.0) || far(fitted.1, now.1)
}

/// Pointer events' modifiers, as the gestures read them.
fn mods_of(held: Modifiers) -> Mods {
    Mods {
        shift: held.shift(),
        ctrl: held.ctrl() || held.meta(),
        alt: held.alt(),
    }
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
    /// Told what the editor draws, each render: what a script's words and
    /// the tests find.
    #[props(default)]
    on_geometry: Option<EventHandler<std::sync::Arc<tool::Geometry>>>,
    /// What the editor costs, measured for whoever reports for the window.
    #[props(default)]
    meter: Option<midi_editor_canvas::Meter>,
) -> Element {
    // What draws it: the look's pages, and the canvas they're painted on.
    let look = ::theme::current::use_look();
    let aim = use_hook(midi_editor_canvas::Aim::new);
    let shown_sheet = use_hook(midi_editor_canvas::Shown::new);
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
    // What the item's fields were read as, kept while they're shared (#899).
    let read_cache = use_hook(|| Rc::new(RefCell::new(None::<Read>)));

    let Some(read) = Read::of(&item, &read_cache) else {
        // Not a MIDI item: the look's `editor.empty` page says so.
        let says = "Select a MIDI item to edit it here.";
        shown_sheet.set(std::rc::Rc::new(midi_editor_canvas::Sheet::saying(
            look.pages.clone(),
            ::theme::pages::paint_of(look.chrome.text),
            says,
        )));
        aim.set(midi_editor_canvas::Camera {
            zoom: 1.0,
            row: 1.0,
            left: 0.0,
            top: 0.0,
        });
        return rsx! {
            div { "data-midi-editor": "none", "data-says": says, style: "position:relative; flex:1 1 0; align-self:stretch; min-width:0; min-height:0; overflow:hidden;",
                midi_editor_canvas::Canvas { sheet: shown_sheet.clone(), aim: aim.clone(), style: "position:absolute; left:0; top:0; right:0; bottom:0;" }
            }
        };
    };
    let content = read.content.clone();
    let measure = Measure::of(&item, &tempo);
    let all_lanes = lanes::lanes(&content);
    let lane = all_lanes.get(lane_choice() % all_lanes.len().max(1)).copied();
    let guess = window.map_or(UNMEASURED, |(w, h)| (f64::from(w), f64::from(h)));
    let (width, height) = size().unwrap_or(guess);
    let body = Layout {
        width,
        height: (height - BAR_H).max(0.0),
        lane: lane.is_some(),
    };
    let (_, _, roll_w, roll_h) = body.roll();
    let cam = match camera() {
        // Fitted to a size far from this one (measured at last), and
        // nobody has moved it since: fitted again.
        Some((id, cam, fitted)) if id == item.id && !fitted.is_some_and(|fitted| far_from(fitted, (width, height))) => cam.held(roll_h),
        _ => {
            let (start, end) = content
                .notes
                .values()
                .fold((i64::MAX, 0i64), |(s, e), note| (s.min(note.start), e.max(note.end())));
            let (low, high) = content
                .notes
                .values()
                .fold((127u8, 0u8), |(l, h), note| (l.min(note.pitch), h.max(note.pitch)));
            let (start, end, low, high) = if content.notes.is_empty() {
                (0, content.end().max(4 * 3840), 48, 72)
            } else {
                (start, end.max(content.end()), low, high)
            };
            let fitted = Camera::fitting(start, end, low, high, roll_w, roll_h);
            camera.set(Some((item.id, fitted, Some((width, height)))));
            fitted
        }
    };
    let chosen = roll::kept(&selection.read(), &content);
    let ed = Editing {
        item: item.id,
        content: &content,
        selection: &chosen,
        grid: grid_ticks(),
        snap: snap(),
        ids,
        index: Some(&read.index),
    };

    // While a drag moves: what letting go would leave, drawn instead.
    let grab_now = grabbed();
    let drag_now = dragged();
    let previewed = match (&grab_now, &drag_now) {
        (Some((grab, _, _)), Some((at, value, mods))) => gesture::preview(&ed, grab, *at, *value, *mods),
        _ => None,
    };
    let drawn: &MidiItem = previewed.as_ref().unwrap_or(&content);
    let drawn_end = if previewed.is_some() { drawn.end() } else { read.end };
    // A drag's preview is a new content: spelt and indexed afresh (a batch
    // transform instead is #899's next step); else what was kept.
    let (spelt, index) = match &previewed {
        Some(preview) => (Rc::new(roll::spellings(preview)), Rc::new(NoteIndex::of(preview))),
        None => (read.spelt.clone(), read.index.clone()),
    };
    // The notes near the screen: a screen either side across, every row
    // a screen up and down, so a scroll's frames before the next render
    // still have them.
    let near = {
        let (left, right) = (cam.ticks_at(-roll_w).floor() as i64, cam.ticks_at(2.0 * roll_w).ceil() as i64);
        let rows = (roll_h / cam.row.max(1.0)).ceil();
        let low = (cam.top - 2.0 * rows - 1.0).clamp(0.0, 127.0) as u8;
        let high = (cam.top + rows).clamp(0.0, 127.0) as u8;
        index.within((left, right), (low, high)).0
    };
    let shown_selection: BTreeSet<NoteId> = match (&grab_now, &drag_now) {
        (Some((grab, _, _)), Some((at, value, mods))) => gesture::release(&ed, grab, *at, *value, *mods)
            .selection
            .unwrap_or_else(|| chosen.clone()),
        _ => chosen.clone(),
    };
    let key = roll::key_at(drawn, cam.ticks_at(0.0).round() as i64);
    let marquee = match (&grab_now, &drag_now) {
        (Some((Grab::Marquee { from, .. }, _, _)), Some((at, _, _))) if from != at => Some((*from, *at)),
        _ => None,
    };

    // ── what's drawn: one painted widget ────────────────────────────────
    aim.set(canvas_camera(&cam));
    // How wide a note's start and end are where a press takes hold of
    // them: the look's `editor.note` page's `@start` and `@end`, for a note
    // drawn `w` by `h` (as the canvas draws it), worked out once a size.
    let edges = Edges::of(&look.pages);
    let sizes = Sized::of(&look.pages);
    let lane_h = if lane.is_some() { LANE_H } else { 0.0 };
    let lane_points = match lane {
        Some((channel, lane)) => lanes::points(drawn, channel, lane),
        None => Vec::new(),
    };
    let lane_label = lane.map(|(channel, lane)| lanes::lane_name(channel, lane)).unwrap_or_default();
    let key_text = key.map_or_else(|| "C major".to_owned(), |key| key.name());
    let count = content.notes.len();
    let picked = chosen.len();
    let bar = toolbar(grid_ticks(), snap(), &key_text, (count, picked), refused().as_deref());
    // The ruler's marks near the screen (a screen either side), not every
    // bar of a long item.
    let all_marks = measure.marks(
        cam.ticks_at(-roll_w).max(0.0),
        cam.ticks_at(2.0 * roll_w)
            .min((drawn_end.max(read.end) as f64) + 8.0 * crate::model::TPQ * 4.0),
    );
    let named = roll::named_among(drawn, &near, &spelt, &shown_selection, |at| measure.bar_at(at as f64).bar);
    let sheet = {
        let hues = look.hues.pitch;
        let notes = named
            .iter()
            .filter_map(|(id, name, selected, _)| {
                let note = drawn.notes.get(id)?;
                let values = ::theme::pages::Values::new()
                    .color("note.color", hues[usize::from(note.pitch % 12)])
                    .num("note.velocity", f64::from(note.velocity) / 127.0)
                    .flag("note.selected", *selected)
                    .flag("note.muted", note.muted)
                    .text("note.label", name);
                Some(midi_editor_canvas::Note {
                    start: note.start as f64,
                    end: note.end() as f64,
                    pitch: note.pitch,
                    key: hash_of((id.0, note.pitch, note.velocity, *selected, note.muted, name, look_id(&look))),
                    values,
                    stem: lanes::y_of(None, i32::from(note.velocity), VELOCITY_H) / VELOCITY_H,
                })
            })
            .collect();
        let keys = (0u8..=127)
            .map(|pitch| {
                let name = roll::key_name(pitch, key);
                let values = ::theme::pages::Values::new()
                    .flag("key.black", roll::is_black(pitch))
                    .flag("key.piano", true)
                    .text("key.label", &name);
                (values, hash_of((pitch, &name, look_id(&look))))
            })
            .collect();
        let pointers = others
            .iter()
            .map(|other| {
                let row = other.pitch.map_or(-1.0, |pitch| cam.y_of(pitch));
                let values = ::theme::pages::Values::new()
                    .text("person.name", &other.name)
                    .color("person.color", ::theme::pages::person_color(other.hue))
                    .text("person.initials", &other.initials)
                    .flag("person.is_me", false)
                    .flag("person.active", other.active)
                    .num("pointer.row", row);
                (other.ticks, values)
            })
            .collect();
        std::rc::Rc::new(midi_editor_canvas::Sheet {
            pages: look.pages.clone(),
            ink: ::theme::pages::paint_of(look.chrome.text),
            tpq: crate::model::TPQ,
            sizes: midi_editor_canvas::Sizes {
                keys: KEYS_W,
                bar: BAR_H,
                ruler: RULER_H,
                velocity: VELOCITY_H,
                lane: lane_h,
            },
            bar: bar.iter().map(|(_, button)| button.clone()).collect(),
            keys,
            notes,
            marks: all_marks
                .iter()
                .map(|mark| midi_editor_canvas::Mark {
                    ticks: mark.ticks,
                    bar: mark.beat == 1,
                    label: mark.bar.to_string(),
                })
                .collect(),
            grid: grid_ticks() as f64,
            end: drawn_end as f64,
            lane: lane.map(|(_, which)| midi_editor_canvas::Lane {
                label: lane_label.clone(),
                points: lane_points
                    .iter()
                    .map(|(_, at, value)| (*at as f64, lanes::y_of(Some(which), *value, LANE_H) / LANE_H))
                    .collect(),
            }),
            marquee: marquee.map(|(from, to)| {
                (
                    from.ticks as f64,
                    to.ticks as f64,
                    from.pitch.max(to.pitch),
                    from.pitch.min(to.pitch),
                )
            }),
            pointers,
            empty: None,
        })
    };
    shown_sheet.set(sheet);

    // What it draws, published: what a script's words and the tests find
    // (`headless_window::with_anchors`), the editor's own `data-` names.
    if let Some(on_geometry) = on_geometry {
        let shown_notes = roll::shown_among(drawn, &near, &spelt, &cam, (roll_w, roll_h), &shown_selection, |at| {
            measure.bar_at(at as f64).bar
        });
        let marks_on = measure.marks(cam.ticks_at(0.0), cam.ticks_at(roll_w));
        let at = Placing {
            cam,
            roll: (roll_w, roll_h),
            lane: lane_h,
            sizes,
            edges: edges.clone(),
        };
        on_geometry.call(std::sync::Arc::new(geometry(
            &at,
            (&shown_notes, &marks_on, &lane_points),
            (item.id, key, &lane_label, lane.map(|(_, lane)| lane)),
            (&bar, grid_ticks(), snap()),
            marquee,
            &others,
        )));
    }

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
    // A point in the roll as a tick and a pitch (a pitch past the keyboard
    // is its end), and as a value in the lane a grab is in.
    let roll_at = move |(x, y): (f64, f64)| -> At {
        let pitch = cam.pitch_at(y).unwrap_or(if y < 0.0 { 127 } else { 0 });
        At {
            ticks: cam.ticks_at(x).round() as i64,
            pitch,
        }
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
    // Where a pointer event is: the editor's surface takes every one (the
    // canvas under it takes none), so its element coordinates are the
    // editor's; the part it's in, and where in that part; and that part's
    // place in the window (the pointer's less its place in the part), so a
    // drag follows the pointer anywhere.
    let spot_of = move |evt: &MouseEvent| -> (Option<Spot>, (f64, f64)) {
        let (on, client) = (evt.element_coordinates(), evt.client_coordinates());
        let (x, y) = (on.x, on.y - BAR_H);
        let spot = if on.y < BAR_H { None } else { body.locate(x, y) };
        let local = match spot {
            Some(Spot::Roll { x, y } | Spot::Velocity { x, y } | Spot::Lane { x, y }) => (x, y),
            Some(Spot::Keys { y }) => (0.0, y),
            Some(Spot::Ruler { x }) => (x, 0.0),
            Some(Spot::Gutter) | None => (x, y),
        };
        (spot, (client.x - local.0, client.y - local.1))
    };

    let pressed = {
        let (content, chosen, bar, edges) = (content.clone(), chosen.clone(), bar.clone(), edges.clone());
        let found = read.index.clone();
        move |evt: MouseEvent| {
            let mods = mods_of(evt.modifiers());
            let on = evt.element_coordinates();
            // The tool bar: its buttons.
            if on.y < BAR_H {
                if let Some((what, _)) = bar.iter().find(|(_, button)| (button.x..button.x + button.width).contains(&on.x)) {
                    match what {
                        Tool::Grid(ticks) => grid_ticks.set(*ticks),
                        Tool::Snap => snap.set(!snap()),
                        Tool::Readout(_) => {}
                    }
                }
                return;
            }
            let (spot, origin) = spot_of(&evt);
            let ed = Editing {
                item: item.id,
                content: &content,
                selection: &chosen,
                grid: grid_ticks(),
                snap: snap(),
                ids,
                index: Some(&found),
            };
            match spot {
                Some(Spot::Roll { x, y }) => begin(
                    gesture::press(
                        &ed,
                        gesture::hit_with(&content, &cam, x, y, &|w, h| edges.at(w, h)),
                        roll_at((x, y)),
                        mods,
                    ),
                    mods,
                    origin,
                    (x, y),
                ),
                Some(Spot::Velocity { x, y }) => {
                    let grab = lanes::stem_at(&content, &cam, x, &chosen).and_then(|note| lanes::press_stem(&content, note, &chosen));
                    begin(grab, mods, origin, (x, y));
                }
                Some(Spot::Lane { x, y }) => {
                    let grab = lane.map(|(channel, lane)| lanes::press_lane(&content, channel, lane, &cam, x, y, LANE_H));
                    begin(grab, mods, origin, (x, y));
                }
                Some(Spot::Keys { y }) => {
                    if let Some(pitch) = cam.pitch_at(y) {
                        run(gesture::select_row(&ed, pitch, mods));
                    }
                }
                // The controller lane's name, in the gutter under the keys:
                // the next lane.
                Some(Spot::Gutter) if lane.is_some() && on.y - BAR_H >= body.height - LANE_H => lane_choice.set(lane_choice() + 1),
                Some(Spot::Ruler { .. } | Spot::Gutter) | None => {}
            }
        }
    };
    // Anywhere over the editor: a gesture under way follows the pointer in
    // the part it began in; else where the pointer is, for presence.
    let moved = move |evt: MouseEvent| {
        if let Some((grab, _, (left, top))) = grabbed.peek().clone() {
            let client = evt.client_coordinates();
            let at = (client.x - left, client.y - top);
            let next = Some((roll_at(at), value_in(&grab, at.1), mods_of(evt.modifiers())));
            if *dragged.peek() != next {
                dragged.set(next);
            }
            return;
        }
        if let Some(handler) = on_pointer {
            match spot_of(&evt).0 {
                Some(Spot::Roll { x, y }) => handler.call(Some(Pointing {
                    ticks: cam.ticks_at(x),
                    pitch: cam.pitch_at(y),
                })),
                Some(Spot::Velocity { x, .. } | Spot::Lane { x, .. }) => handler.call(Some(Pointing {
                    ticks: cam.ticks_at(x),
                    pitch: None,
                })),
                _ => {}
            }
        }
    };
    let let_go = {
        let (content, chosen) = (content.clone(), chosen.clone());
        let found = read.index.clone();
        move |evt: MouseEvent| {
            let Some((grab, _, (left, top))) = grabbed.take() else { return };
            dragged.set(None);
            let client = evt.client_coordinates();
            let at = (client.x - left, client.y - top);
            let mods = mods_of(evt.modifiers());
            let ed = Editing {
                item: item.id,
                content: &content,
                selection: &chosen,
                grid: grid_ticks(),
                snap: snap(),
                ids,
                index: Some(&found),
            };
            run(gesture::release(&ed, &grab, roll_at(at), value_in(&grab, at.1), mods));
        }
    };
    let doubled = {
        let (content, chosen, edges) = (content.clone(), chosen.clone(), edges.clone());
        let found = read.index.clone();
        move |evt: MouseEvent| {
            let mods = mods_of(evt.modifiers());
            let ed = Editing {
                item: item.id,
                content: &content,
                selection: &chosen,
                grid: grid_ticks(),
                snap: snap(),
                ids,
                index: Some(&found),
            };
            match spot_of(&evt).0 {
                Some(Spot::Roll { x, y }) => run(gesture::double_click(
                    &ed,
                    gesture::hit_with(&content, &cam, x, y, &|w, h| edges.at(w, h)),
                    roll_at((x, y)),
                    mods,
                )),
                Some(Spot::Lane { x, y }) => {
                    if let Some((channel, lane)) = lane
                        && let Some(event) = lanes::point_at(&content, channel, lane, &cam, x, y, LANE_H)
                    {
                        run(Done {
                            action: Some(gesture::remove_point(item.id, event)),
                            selection: None,
                        });
                    }
                }
                _ => {}
            }
        }
    };
    let keyed = {
        let (content, chosen) = (content.clone(), chosen.clone());
        let found = read.index.clone();
        move |evt: KeyboardEvent| {
            let mods = mods_of(evt.modifiers());
            let ed = Editing {
                item: item.id,
                content: &content,
                selection: &chosen,
                grid: grid_ticks(),
                snap: snap(),
                ids,
                index: Some(&found),
            };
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
    // The wheel: zoom or scroll about the pointer. The canvas is moved at
    // once (its camera), so the frame doesn't wait for the render that
    // follows to say where everything is now.
    let wheel = {
        let aim = aim.clone();
        move |evt: WheelEvent| {
            let held = evt.modifiers();
            let dy = evt.delta().strip_units().y;
            let on = evt.element_coordinates();
            let (x, y) = (on.x - KEYS_W, on.y - BAR_H - RULER_H);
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
            aim.set(canvas_camera(&next));
            camera.set(Some((item.id, next, None)));
        }
    };

    rsx! {
        div {
            "data-midi-editor": "{item.id.0}",
            tabindex: "0",
            // Sized as a flex item that stretches (its host is a flex box):
            // all it holds is placed absolutely, so it has no height of its own.
            style: "position:relative; flex:1 1 0; align-self:stretch; min-width:0; min-height:0; overflow:hidden; outline:none; user-select:none;",
            onkeydown: keyed,
            onmouseleave: move |_| {
                if let Some(handler) = on_pointer {
                    handler.call(None);
                }
            },
            midi_editor_canvas::Canvas {
                sheet: shown_sheet.clone(),
                aim: aim.clone(),
                meter: meter.clone(),
                // Its laid-out size is the editor's: what the camera is
                // fitted to and the parts are laid out in.
                onsize: move |now: (f64, f64)| {
                    if *size.peek() != Some(now) {
                        size.set(Some(now));
                    }
                },
                style: "position:absolute; left:0; top:0; right:0; bottom:0;",
            }
            // The one surface every press, move and wheel lands on, and the
            // box the published geometry is laid out in.
            div {
                "data-geometry": "midi-editor",
                style: "position:absolute; left:0; top:0; right:0; bottom:0;",
                onmousedown: pressed,
                onmousemove: moved,
                onmouseup: let_go,
                ondoubleclick: doubled,
                onwheel: wheel,
            }
        }
    }
}

/// The editor's camera as its canvas takes it.
fn canvas_camera(cam: &Camera) -> midi_editor_canvas::Camera {
    midi_editor_canvas::Camera {
        zoom: cam.zoom,
        row: cam.row,
        left: cam.left,
        top: cam.top,
    }
}

fn hash_of(parts: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// A number for the look, so a page drawn in one look isn't kept for another.
fn look_id(look: &std::sync::Arc<::theme::Look>) -> usize {
    std::sync::Arc::as_ptr(look) as usize
}

/// What a tool bar button does.
#[derive(Clone, Debug, PartialEq)]
enum Tool {
    Grid(i64),
    Snap,
    /// Says something: the key, what's selected, a refusal.
    Readout(String),
}

/// The tool bar, laid out: the grid's divisions, snap, the key, what's
/// selected, a refusal; each a button page (`editor.button`), a readout a
/// button that only says.
fn toolbar(
    grid: i64,
    snap: bool,
    key: &str,
    (count, picked): (usize, usize),
    refused: Option<&str>,
) -> Vec<(Tool, midi_editor_canvas::Button)> {
    let mut x = 8.0;
    let mut out = Vec::new();
    let mut put = |what: Tool, label: &str, on: bool, gap: f64| {
        x += gap;
        let width = label.chars().count() as f64 * 6.2 + 14.0;
        let readout = matches!(what, Tool::Readout(_));
        let values = ::theme::pages::Values::new()
            .text("button.label", label)
            .flag("button.on", on)
            .flag("button.readout", readout)
            .flag("button.enabled", true)
            .flag("button.hover", false);
        out.push((
            what,
            midi_editor_canvas::Button {
                x,
                width,
                key: hash_of((label, on, readout)),
                values,
            },
        ));
        x += width + 4.0;
    };
    for (division, ticks) in grid::DIVISIONS {
        put(Tool::Grid(ticks), division, grid == ticks, 0.0);
    }
    put(Tool::Snap, "Snap", snap, 6.0);
    let mut say = |text: String, gap: f64| put(Tool::Readout(text.clone()), &text, false, gap);
    say(format!("Key: {key}"), 10.0);
    say(format!("{count} notes, {picked} selected"), 6.0);
    if let Some(why) = refused {
        say(format!("Refused: {why}"), 6.0);
    }
    out
}

/// What the editor draws that it publishes: the notes on screen, the
/// ruler's marks, the lane's points (`(event, ticks, value)`).
type Drawn<'a> = (
    &'a [roll::Shown],
    &'a [crate::model::measure::Mark],
    &'a [(midi_item::EventId, i64, i32)],
);

/// Where the editor's parts are at a camera: what the geometry is laid
/// out at.
struct Placing {
    cam: Camera,
    roll: (f64, f64),
    lane: f64,
    sizes: Sized,
    edges: Edges,
}

/// The sizes of the parts the look draws at their own size: a tool bar
/// button's height, a stem's width, a controller point.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sized {
    button_h: f64,
    stem_w: f64,
    point: (f64, f64),
}

impl Sized {
    fn of(pages: &::theme::pages::Pages) -> Sized {
        Sized {
            button_h: midi_editor_canvas::authored(pages, "editor.button").1,
            stem_w: midi_editor_canvas::authored(pages, "editor.stem").0,
            point: midi_editor_canvas::authored(pages, "editor.point"),
        }
    }
}

/// A note's `@start` and `@end` in the look, by the size it's drawn at:
/// asked of the page once a size, kept for the render.
#[derive(Clone)]
struct Edges {
    pages: ::theme::pages::Pages,
    known: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<(u32, u32), (f64, f64)>>>,
}

impl Edges {
    fn of(pages: &::theme::pages::Pages) -> Edges {
        Edges {
            pages: pages.clone(),
            known: std::rc::Rc::default(),
        }
    }

    /// The start's and the end's widths for a note `w` by `h` as the roll
    /// measures it (the canvas draws it rounded, a pixel short of its row).
    fn at(&self, w: f64, row: f64) -> (f64, f64) {
        let drawn = (w.max(2.0).round(), (row - 1.0).max(1.0));
        let key = (drawn.0 as u32, (drawn.1 * 4.0) as u32);
        *self.known.borrow_mut().entry(key).or_insert_with(|| {
            let places = self.pages.places("editor.note", drawn, &::theme::pages::Values::new());
            (
                places.target("start").map_or(0.0, |at| at.x1),
                places.target("end").map_or(0.0, |at| drawn.0 - at.x0),
            )
        })
    }
}

/// What the editor publishes of what it draws, in its own pixels, under
/// the `data-` names a script's words and the tests find: the keys and
/// rows, the ruler's beats, the notes on screen and their stems, the
/// controller lane and its points, the tool bar's buttons, the marquee,
/// everyone else's pointer.
#[allow(clippy::too_many_lines)]
fn geometry(
    at: &Placing,
    (notes, marks, points): Drawn<'_>,
    (item, key, lane_label, lane): (ItemId, Option<spelling::KeySignature>, &str, Option<midi_item::Lane>),
    (bar, chosen_grid, snapping): (&[(Tool, midi_editor_canvas::Button)], i64, bool),
    marquee: Option<(At, At)>,
    others: &[Other],
) -> tool::Geometry {
    use tool::{Anchor, Rect, Value};
    let rect = |x: f64, y: f64, w: f64, h: f64| Rect { x, y, w, h };
    let text = |text: &str| Value::Text(text.into());
    let num = |n: f64| Value::Num(n);
    let (cam, (roll_w, roll_h)) = (at.cam, at.roll);
    let (roll_x, roll_y) = (KEYS_W, BAR_H + RULER_H);
    let velocity_y = roll_y + roll_h;
    let lane_y = velocity_y + VELOCITY_H;
    let mut anchors = Vec::new();
    // The tool bar.
    for (n, (what, button)) in bar.iter().enumerate() {
        let button_h = at.sizes.button_h;
        let place = rect(button.x, (BAR_H - button_h) / 2.0, button.width, button_h);
        let anchor = match what {
            Tool::Grid(ticks) => Anchor::new(format!("grid:{ticks}"), "grid", place)
                .with("grid", text(&grid::name(*ticks)))
                .with("selected", Value::Flag(*ticks == chosen_grid)),
            Tool::Snap => Anchor::new("control:snap", "control", place)
                .with("control", text("snap"))
                .with("on", Value::Flag(snapping)),
            Tool::Readout(says) => {
                // What it says, as text a test or a script can read.
                let anchor = Anchor::new(format!("readout:{n}"), "readout", place).with("says", text(says));
                if says.starts_with("Refused: ") {
                    anchor.with("refused", text("true"))
                } else {
                    anchor
                }
            }
        };
        anchors.push(anchor);
    }
    // The ruler and its beats.
    anchors.push(Anchor::new("ruler", "ruler", rect(roll_x, BAR_H, roll_w, RULER_H)).with("roll_ruler", text("true")));
    for mark in marks {
        let x = roll_x + cam.x_of(mark.ticks);
        let mut anchor = Anchor::new(format!("beat:{}.{}", mark.bar, mark.beat), "beat", rect(x, BAR_H, 1.0, RULER_H))
            .inside("ruler")
            .with("roll_beat", text(&format!("{}.{}", mark.bar, mark.beat)));
        if mark.beat == 1 {
            anchor = anchor.with("roll_bar", text(&mark.bar.to_string()));
        }
        anchors.push(anchor);
    }
    // The keys and the rows.
    anchors.push(Anchor::new("keys", "keys", rect(0.0, roll_y, KEYS_W, roll_h)).with("keys", text("true")));
    anchors.push(Anchor::new("roll", "roll", rect(roll_x, roll_y, roll_w, roll_h)).with("roll", text(&item.0.to_string())));
    for pitch in (0u8..=127).rev() {
        let y = cam.y_of(pitch);
        if y + cam.row < 0.0 || y > roll_h {
            continue;
        }
        let name = roll::key_name(pitch, key);
        anchors.push(
            Anchor::new(format!("key:{pitch}"), "key", rect(0.0, roll_y + y, KEYS_W, cam.row))
                .inside("keys")
                .with("key", num(f64::from(pitch)))
                .with("key_name", text(&name)),
        );
        anchors.push(
            Anchor::new(format!("row:{pitch}"), "roll-row", rect(roll_x, roll_y + y, roll_w, cam.row))
                .inside("roll")
                .with("roll_row", num(f64::from(pitch)))
                .with("key_name", text(&name)),
        );
    }
    // The notes on screen, and their stems.
    anchors
        .push(Anchor::new("velocity", "velocity-lane", rect(roll_x, velocity_y, roll_w, VELOCITY_H)).with("velocity_lane", text("true")));
    for note in notes {
        anchors.push(
            Anchor::new(
                format!("note:{}", note.id.0),
                "note",
                rect(roll_x + note.x, roll_y + note.y, note.w, note.h),
            )
            .with("note", num(note.id.0 as f64))
            .with("note_name", text(&note.name))
            .with("note_bar", num(f64::from(note.bar)))
            .with("selected", Value::Flag(note.selected))
            .with("velocity", num(f64::from(note.velocity)))
            .with("spelt", Value::Flag(note.spelt)),
        );
        // Its start and end, where the look takes hold of them.
        let (start, end) = at.edges.at(note.w, cam.row);
        let inside = format!("note:{}", note.id.0);
        if start > 0.0 {
            anchors.push(
                Anchor::new(
                    format!("{inside}@start"),
                    "note@start",
                    rect(roll_x + note.x, roll_y + note.y, start, note.h),
                )
                .inside(inside.clone()),
            );
        }
        if end > 0.0 {
            anchors.push(
                Anchor::new(
                    format!("{inside}@end"),
                    "note@end",
                    rect(roll_x + note.x + note.w - end, roll_y + note.y, end, note.h),
                )
                .inside(inside.clone()),
            );
        }
        let top = lanes::y_of(None, i32::from(note.velocity), VELOCITY_H);
        let stem_w = at.sizes.stem_w;
        anchors.push(
            Anchor::new(
                format!("stem:{}", note.id.0),
                "stem",
                rect(roll_x + note.x - (stem_w / 2.0).floor(), velocity_y + top, stem_w, VELOCITY_H - top),
            )
            .inside("velocity")
            .with("stem", num(note.id.0 as f64))
            .with("note_name", text(&note.name))
            .with("note_bar", num(f64::from(note.bar))),
        );
    }
    // The controller lane, its points, and its name (the next lane).
    if at.lane > 0.0 {
        anchors.push(Anchor::new("cc", "cc-lane", rect(roll_x, lane_y, roll_w, at.lane)).with("cc_lane", text(lane_label)));
        anchors.push(Anchor::new("control:lane", "control", rect(0.0, lane_y, KEYS_W, at.lane)).with("control", text("lane")));
        for (n, (id, ticks, value)) in points.iter().enumerate() {
            let (x, y) = (roll_x + cam.x_of(*ticks as f64), lane_y + lanes::y_of(lane, *value, LANE_H));
            anchors.push(
                Anchor::new(
                    format!("point:{}", id.0),
                    "point",
                    rect(
                        x - (at.sizes.point.0 / 2.0).floor(),
                        y - (at.sizes.point.1 / 2.0).floor(),
                        at.sizes.point.0,
                        at.sizes.point.1,
                    ),
                )
                .inside("cc")
                .with("point", num(id.0 as f64))
                .with("point_index", num((n + 1) as f64))
                .with("value", num(f64::from(*value))),
            );
        }
    }
    if let Some((from, to)) = marquee {
        let (x0, x1) = (cam.x_of(from.ticks.min(to.ticks) as f64), cam.x_of(from.ticks.max(to.ticks) as f64));
        let (y0, y1) = (cam.y_of(from.pitch.max(to.pitch)), cam.y_of(from.pitch.min(to.pitch)) + cam.row);
        anchors.push(Anchor::new("marquee", "marquee", rect(roll_x + x0, roll_y + y0, x1 - x0, y1 - y0)).with("marquee", text("true")));
    }
    for other in others {
        let x = roll_x + cam.x_of(other.ticks);
        anchors.push(
            Anchor::new(format!("pointer:{}", other.name), "pointer", rect(x, roll_y, 1.0, roll_h))
                .with("pointer", text(&other.name))
                .with("presence", text("pointer"))
                .with("person", text(&other.name)),
        );
    }
    let width = roll_x + roll_w;
    tool::Geometry {
        view: "midi-editor".into(),
        revision: 0,
        size: (width, lane_y + at.lane),
        visible: rect(0.0, 0.0, width, lane_y + at.lane),
        anchors,
        axes: Vec::new(),
    }
}
