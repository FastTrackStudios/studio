//! The editor drawn: a tool bar, then the keys, the ruler, the roll and the
//! lanes, every pointer event turned into document units and handed to
//! [`crate::model::gesture`], every action it asks for to `execute`.
//!
//! What it shows comes in as props and goes out as actions: the selection
//! (this person's `midi_selection`, their presence) and the view (the
//! window's `midi_editor`: grid, snap, lane, camera). The editor keeps only
//! the gesture under way. It decides no key: keys are the keymap's
//! (`command.midi_*` in the `Midi` context, [`crate::model::gesture::key`]).
//! The item is drawn from its props each render, so someone else's edit
//! arrives as a new item and is drawn.

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use dioxus::prelude::*;
use item::{Item, ItemId};
use midi_editor::{Asks, Dial, MidiEditorAction, MidiView};
use midi_item::{MidiItem, NoteId};
use tempo_map::TempoMap;

use crate::model::{
    bar::{self, Button, Placed},
    beside::{self, Beside, Ghost, Opened},
    camera::Camera,
    cursor, dense,
    gesture::{self, At, Editing, Grab},
    grid, heard,
    index::NoteIndex,
    inline::{self, Inline},
    lanes,
    layout::{BAND_H, KEYS_W, Layout, NAMES_W, RULER_H, Spot, UNMEASURED, VELOCITY_H},
    measure::Measure,
    mouse::MidiMap,
    others::{self, Doing, Draft, Shows},
    pointer::{self, Act, Dragging, Edit, Selected},
    roll,
    rows::{Laid, Line, Lines, Names},
    staff::{self, Agrees},
};

use crate::open_items::{self, Behind};
use crate::sounding::Sounding;

/// Where this person's pointer is over the roll, in the item's units: what
/// the host turns into presence (`model::measure::seconds_of`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointing {
    pub ticks: f64,
    pub pitch: Option<u8>,
}

/// Someone else in this item: who, their hue, where they point and which
/// notes they have selected.
#[derive(Debug, Clone, PartialEq)]
pub struct Other {
    pub name: String,
    /// Their initials, for a page that tags them.
    pub initials: String,
    /// 0 to 359.
    pub hue: u16,
    /// Whether they've done anything lately.
    pub active: bool,
    /// Their pointer, a tick of the item; none: it's elsewhere.
    pub ticks: Option<f64>,
    pub pitch: Option<u8>,
    /// The notes of this item they have selected.
    pub notes: std::collections::BTreeSet<midi_item::NoteId>,
    /// The tool in their hand, said by their name; none: the pointer.
    pub tool: Option<String>,
    /// The notes they're drawing or moving, not written yet.
    pub drafts: Vec<Draft>,
}

/// As many of a gesture's notes as the others are shown.
const DRAFTS: usize = 64;

/// A note being recorded, project seconds: held, it ends where playback is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Incoming {
    pub start: f64,
    pub end: f64,
    pub pitch: u8,
    pub velocity: u8,
}

impl Incoming {
    /// Where it is on `item`: its ticks, and its row. None on a ruler with
    /// no beats, or on rows with none for its pitch.
    pub(crate) fn on(&self, item: &Item, tempo: &TempoMap, lines: Option<&Lines>) -> Option<(f64, f64, u8)> {
        let placed = item.placed(timebase::Timebase::Time);
        let tick = |seconds: f64| {
            let beats = placed.content_beats_at(tempo, time::Seconds(seconds))?;
            Some(beats.0 * crate::model::TPQ)
        };
        let row = line_of(lines, self.pitch)?;
        let start = tick(self.start)?;
        Some((start, tick(self.end)?.max(start + 1.0), row))
    }
}

/// The row a pitch is on: a note map's line, if it has one for it.
fn line_of(lines: Option<&Lines>, pitch: u8) -> Option<u8> {
    match lines {
        Some(lines) => (0..lines.len() as u8).find(|line| lines.pitch(*line) == Some(pitch)),
        None => Some(pitch),
    }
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

/// The items edited together, read as one.
type ReadTogether = (Rc<midi_item::Together>, Read);

impl Read {
    /// This, or all that's edited with it as one; what was kept while it's
    /// the same.
    fn with(self, beside: &Beside, kept: &RefCell<Option<ReadTogether>>) -> Read {
        let Some(all) = beside.together() else { return self };
        if let Some((_, read)) = kept.borrow().as_ref().filter(|(was, _)| Rc::ptr_eq(was, all)) {
            return read.clone();
        }
        let content = Rc::new(all.content.clone());
        let read = Read {
            spelt: Rc::new(roll::spellings(&content)),
            index: Rc::new(NoteIndex::of(&content)),
            end: content.end(),
            content,
            ..self
        };
        *kept.borrow_mut() = Some((all.clone(), read.clone()));
        read
    }
}

/// An item on the rows shown: from which content, and where its notes are.
#[derive(Clone)]
struct OnRows {
    from: Rc<MidiItem>,
    laid: Option<Laid>,
    index: Rc<NoteIndex>,
}

impl OnRows {
    /// `read` on the rows `view` shows, named by `map`; what was kept while
    /// they're the same.
    fn of(read: &Read, view: &MidiView, map: Option<&note_map::NoteMap>, kept: &RefCell<Option<OnRows>>) -> OnRows {
        let was = kept.borrow().clone().filter(|was| Rc::ptr_eq(&was.from, &read.content));
        let laid = Laid::of(view, &read.content, map, was.as_ref().and_then(|was| was.laid.as_ref()));
        if let Some(was) = was.filter(|was| was.laid == laid) {
            return was;
        }
        let index = match &laid {
            Some(laid) => Rc::new(NoteIndex::of(&laid.content)),
            None => read.index.clone(),
        };
        let now = OnRows {
            from: read.content.clone(),
            laid,
            index,
        };
        *kept.borrow_mut() = Some(now.clone());
        now
    }
}

/// Whether a size is far enough from the one a camera was fitted to that
/// it's fitted again: a tenth either way.
fn far_from(fitted: (f64, f64), now: (f64, f64)) -> bool {
    let far = |a: f64, b: f64| (a - b).abs() > 0.1 * a.max(1.0);
    far(fitted.0, now.0) || far(fitted.1, now.1)
}

/// The camera fitted to an item's notes and those behind it, how many
/// were behind, and the size it was fitted to: fitted again for another
/// item, others behind, or a size far from it.
type Fitted = ((ItemId, usize), Camera, (f64, f64));

/// The MIDI editor on `item` (a MIDI item; anything else is said so).
/// `tempo` is the project's tempo map; `selection` what this person has
/// selected in it, `view` what the window's editor shows; `execute`
/// takes each edit and says why one was refused; `ids` is this person's id
/// base for new notes (`model::gesture::ID_SPAN` apart for each person).
#[component]
pub fn MidiEditor(
    item: Item,
    tempo: TempoMap,
    selection: Selected,
    view: MidiView,
    execute: Callback<Edit, Result<(), String>>,
    #[props(default)] on_pointer: Option<EventHandler<Option<Pointing>>>,
    #[props(default)] others: Vec<Other>,
    /// Told each render what this person is doing: their tool, the notes in
    /// their hand and what the roll shows, for the others.
    #[props(default)]
    on_doing: Option<EventHandler<Doing>>,
    /// What the roll of whoever this person follows shows: this one shows
    /// the same.
    #[props(default)]
    follows: Option<Shows>,
    /// Notes being recorded on the item's track, drawn as they're played.
    #[props(default)]
    incoming: Vec<Incoming>,
    #[props(default)] ids: u64,
    /// What its notes are called and whose map says so (none: the
    /// instrument's own).
    #[props(default)]
    named: Option<(Option<note_map::MapOwner>, note_map::NoteMap)>,
    /// What the item's track is called: the instrument its staff is for.
    #[props(default)]
    track: String,
    /// What its track's programs are called: they stay when the track takes
    /// another map.
    #[props(default)]
    programs: Vec<note_map::ProgramName>,
    /// Every item open here, `item` the one in front (none: `item` alone).
    #[props(default)]
    open: Vec<Opened>,
    /// The song's chords and its markers.
    #[props(default)]
    bands: midi_editor::Bands,
    /// Told what the editor draws, each render: what a script's words and
    /// the tests find.
    #[props(default)]
    on_geometry: Option<EventHandler<std::sync::Arc<tool::Geometry>>>,
    /// What the editor costs, measured for whoever reports for the window.
    #[props(default)]
    meter: Option<midi_editor_canvas::Meter>,
    /// A host's hold on the editor shown: an agent's pointer, and where
    /// the editor is in the window ([`crate::MidiRemote`]).
    #[props(default)]
    remote: Option<crate::MidiRemote>,
    /// In an item of the arrangement: only the roll and its keys, where the
    /// arrangement has them, the rows those `view` says.
    #[props(default)]
    inline: Option<Inline>,
    /// The multi-tool on: its zones over the velocity lane for the notes
    /// selected.
    #[props(default)]
    multi_tool: bool,
) -> Element {
    // What draws it: the look's pages, and the canvas they're painted on.
    let look = ::theme::current::use_look();
    let aim = use_hook(midi_editor_canvas::Aim::new);
    let shown_sheet = use_hook(midi_editor_canvas::Shown::new);
    // None until measured; the camera remembers whether it was fitted to a
    // measured size, so the first real size refits it once.
    let mut size: Signal<Option<(f64, f64)>> = use_signal(|| None);
    // The camera fitted while nobody has moved it (view state holds none).
    let fitted = use_hook(|| Rc::new(RefCell::new(None::<Fitted>)));
    // Until it's measured: the window's size, when the host says (a test,
    // a gallery shot), else a typical one.
    let window: Option<(u32, u32)> = try_use_context();
    // A dial being turned: the view as letting go of it would leave it.
    let turning: Signal<Option<(Dial, f64)>> = use_signal(|| None);
    let view = {
        let mut view = view;
        if let Some((dial, value)) = turning() {
            view.turn(dial, value);
        }
        if inline.is_some() {
            view.panel = None;
        }
        view
    };
    let grid_ticks = view.grid;
    // The drag under way, as the tool says letting go now would be.
    let dragging: Signal<Option<Dragging>> = use_signal(|| None);
    // The multi-tool's drag, as the edit letting go now would be.
    let shaping: Signal<Option<midi_item::MidiItemAction>> = use_signal(|| None);
    // The pointer: the editor's tool, run by the tool host, over what it
    // reads (shared) and the geometry it aims by; and the editor's top left
    // in the window, as the last event found it (a drag goes anywhere).
    let mouse_map: MidiMap = try_use_context().unwrap_or_default();
    let scene = use_hook(|| Rc::new(RefCell::new(pointer::Scene::default())));
    let host = use_hook(|| {
        let tool: Box<dyn tool::Tool<Action = Act>> = Box::new(pointer::MidiTool::new(scene.clone()));
        Rc::new(RefCell::new(tool_host::host::Host::new(vec![tool], pointer::profile())))
    });
    let aimed = use_hook(|| Rc::new(RefCell::new(tool::Geometry::default())));
    let corner = use_hook(|| Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    let refused: Signal<Option<String>> = use_signal(|| None);
    // The editor's box in the window, found after each render: what an
    // agent's window points are placed against.
    let mut surface_box: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    // The agent's feed served last, taken back when the editor goes; where
    // the agent's pointer last was, in the window.
    let serving = use_hook(|| Rc::new(RefCell::new(None::<crate::remote::Feed>)));
    let last_point = use_hook(|| Rc::new(std::cell::Cell::new(None::<(f64, f64)>)));
    {
        let (remote, serving) = (remote.clone(), serving.clone());
        use_drop(move || {
            if let (Some(remote), Some(feed)) = (&remote, serving.borrow().as_ref()) {
                remote.leave(feed);
            }
        });
    }
    // What it has sounding, silenced when the editor goes.
    let sounding = use_hook(|| Rc::new(RefCell::new(Sounding::default())));
    {
        let sounding = sounding.clone();
        use_drop(move || sounding.borrow_mut().now(Default::default(), Vec::new(), &execute));
    }
    // What the item's fields were read as, kept while they're shared (#899).
    let read_cache = use_hook(|| Rc::new(RefCell::new(None::<Read>)));
    let rows_cache = use_hook(|| Rc::new(RefCell::new(None::<OnRows>)));
    // The items open beside it, on its ticks (#842).
    let beside_cache = use_hook(|| Rc::new(RefCell::new(None::<Beside>)));
    let together_cache = use_hook(|| Rc::new(RefCell::new(None::<ReadTogether>)));
    let behind_cache = use_hook(|| Rc::new(RefCell::new(None::<Behind>)));
    let followed = use_hook(|| Rc::new(RefCell::new(None::<Followed>)));
    let library = use_hook(|| Rc::new(note_map_library::all()));
    let engraver = use_hook(|| Rc::new(RefCell::new(staff::Engraver::default())));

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
    let beside = {
        let items: Vec<&Item> = open.iter().map(|open| &open.item).collect();
        Beside::of(&items, &item, &view, &tempo, beside_cache.borrow().as_ref())
    };
    *beside_cache.borrow_mut() = Some(beside.clone());
    let ahead = beside.ahead();
    let own_content = read.content.clone();
    let read = read.with(&beside, &together_cache);
    let content = read.content.clone();
    let names = Names {
        item: item.id,
        track: item.track,
        owner: named.as_ref().and_then(|(owner, _)| *owner),
        map: named.map(|(_, map)| Rc::new(map)),
        programs,
        library,
    };
    // The rows, and each note on its own: what every gesture works on.
    let on_rows = OnRows::of(&read, &view, names.map.as_deref(), &rows_cache);
    let lines: Option<&Lines> = on_rows.laid.as_ref().map(Laid::lines);
    let lined = on_rows.laid.as_ref().map_or_else(|| content.clone(), |laid| laid.content.clone());
    let behind = Behind::of(&beside, lines, &lined, &behind_cache);
    let bounds = beside::bounds(&open, &item, &tempo, &view, ahead);
    // Where the earliest of them starts: how far back the roll scrolls.
    let first = bounds.iter().map(|(_, from, _)| *from).fold(ahead as f64, f64::min).min(0.0);
    let song = open_items::song_bands(&bands, &view, (&item, &tempo, ahead));
    let measure = Measure::of(&item, &tempo).ahead(ahead);
    let guess = window.map_or(UNMEASURED, |(w, h)| (f64::from(w), f64::from(h)));
    let measured = size();
    let (width, height) = inline.map_or_else(|| measured.unwrap_or(guess), |inline| inline.size);
    let Selected {
        notes: chosen,
        points: points_chosen,
        ..
    } = beside.selected(selection).kept(&content);
    // The lanes under the roll, one being resized as tall as it's dragged.
    let shown_lanes = {
        let mut shown = match inline {
            Some(_) => Vec::new(),
            None => view.shown_lanes(&lanes::lanes(&content)),
        };
        if let Some(Dragging {
            grab: Grab::LaneSize { lane, height },
            value,
            ..
        }) = &*dragging.read()
            && let Some(shown) = shown.get_mut(*lane)
        {
            shown.height = (height - value).clamp(midi_editor::LANE_HEIGHTS.0, midi_editor::LANE_HEIGHTS.1);
        }
        shown
    };
    let offers = if view.panel == Some(midi_editor::Panel::Lanes) {
        lanes::offered(&content, &chosen, &shown_lanes, view.dial(Dial::LaneController) as u8)
    } else {
        Vec::new()
    };
    // What the panel open asks for: drawn as if it were done, sent when
    // Apply is pressed.
    let chosen_ids: Vec<NoteId> = chosen.iter().copied().collect();
    let asks = view.asks(item.id, &content, &chosen_ids);
    let asked = match &asks {
        Asks::Edit(action) => Some(content.apply(action)),
        Asks::Nothing | Asks::Select(_) => None,
    };
    // The notes the filter finds: the others are drawn dim.
    let found: Option<BTreeSet<NoteId>> =
        (view.panel == Some(midi_editor::Panel::Filter)).then(|| content.matching(&view.filter(&content)).into_iter().collect());
    // The staff over the roll: which it is by the notes there are, not
    // those a drag has moved for now.
    let instrument = (view.staff && inline.is_none()).then(|| engraver.borrow_mut().instrument(&content, &track));
    let written = (view.panel == Some(midi_editor::Panel::Marks))
        .then(|| Agrees::of(&content, &chosen, instrument.is_some_and(|instrument| instrument.staves() > 1)));
    let refusal = refused().or_else(|| match &asked {
        Some(Err(why)) => Some(why.to_string()),
        _ => None,
    });
    let key = roll::key_at(
        &content,
        view.camera_on(item.id).map_or(0, |camera| camera.left.round() as i64) + ahead,
    );
    let key_text = key.map_or_else(|| "C major".to_owned(), |key| key.name());
    let bar = match inline {
        Some(_) => bar::inline(item.id, width, refusal.as_deref()),
        None => bar::lay(
            &view,
            &asks,
            &bar::Says {
                key: &key_text,
                notes: content.notes.len(),
                selected: chosen.len(),
                played: view.panel == Some(midi_editor::Panel::Quantize) && content.notation.keys().any(|id| content.played(*id).is_some()),
                written: written.as_ref(),
                refused: refusal.as_deref(),
                found: found.as_ref().map(BTreeSet::len),
                lanes: &shown_lanes,
                offers: &offers,
                names: Some(&names),
                open: &open,
                front: Some(item.id),
            },
            width,
        ),
    };
    let staff_h = instrument.map_or(0.0, staff::height_of);
    let body = Layout {
        width,
        height: (height - bar.height).max(0.0),
        keys: match inline {
            Some(inline) => inline.keys,
            None if lines.is_some() => NAMES_W,
            None => KEYS_W,
        },
        bar: bar.height,
        ruler: if inline.is_some() { 0.0 } else { RULER_H },
        velocity: if inline.is_some() { 0.0 } else { VELOCITY_H },
        bands: BAND_H * song.len() as f64,
        staff: staff_h,
        lanes: Layout::fitted(
            height - bar.height - BAND_H * song.len() as f64 - staff_h,
            shown_lanes.iter().map(|shown| shown.height),
        ),
    };
    // As tall as there's room for: what a press in one is worked out by.
    let shown_lanes: Vec<midi_editor::ShownLane> = shown_lanes
        .into_iter()
        .zip(&body.lanes)
        .map(|(shown, height)| midi_editor::ShownLane { height: *height, ..shown })
        .collect();
    let (_, _, roll_w, roll_h) = body.roll();
    // The pitches an item shows, as its keys' wheel last left them.
    let inline_rows = inline.map(|_| {
        view.inline
            .and_then(|inline| inline.rows)
            .unwrap_or_else(|| inline::rows_of(&own_content))
    });
    let cam = match (inline.zip(inline_rows), view.camera_on(item.id)) {
        (Some((inline, rows)), _) => inline.camera(rows, lines.map(Lines::len), roll_h),
        (None, Some(kept)) => Camera {
            zoom: kept.zoom,
            row: kept.row,
            left: (kept.left + ahead as f64).max(first),
            top: kept.top,
            first,
            lines: lines.map_or(crate::model::camera::PITCHES, |lines| lines.len() as f64),
        }
        .held(roll_h),
        (None, None) => {
            let cam = fit(
                &fitted,
                (item.id, bounds.len()),
                (&own_content, &behind.ghosts, ahead),
                (width, height),
                (roll_w, roll_h),
            );
            let cam = Camera {
                left: cam.left + ahead as f64,
                first,
                ..cam
            };
            lines.map_or(cam, |lines| cam.over(lines.len(), roll_h))
        }
    };
    let follows = follows.filter(|_| inline.is_none());
    let cam = follows.map_or(cam, |shows| shows.on(cam, (roll_w, roll_h), ahead as f64));
    // (In an item it looks where the arrangement does, whatever the cursor;
    // following someone, where they do.)
    let cam = if inline.is_some() || follows.is_some() {
        cam
    } else {
        let cursor = view.cursor_on(item.id);
        let mut kept = followed.borrow_mut();
        let shown = Followed::now(kept.as_ref(), cam, (cursor, view.camera), |cam| {
            let here = cursor::here(&Editing {
                item: item.id,
                content: &lined,
                rows: on_rows.laid.as_ref().map(|laid| laid.beside(&content)),
                selection: &chosen,
                points: &points_chosen,
                lanes: &shown_lanes,
                view: &view,
                ids,
                index: None,
                mouse: &crate::model::mouse::MidiBindings::default(),
                measure: Some(&measure),
            });
            cam.showing((here.at as f64, here.row), (roll_w, roll_h))
        });
        let cam = shown.cam;
        *kept = Some(shown);
        cam
    };
    let mouse_now = mouse_map.0.borrow().1.clone();
    let ed = Editing {
        item: item.id,
        content: &lined,
        rows: on_rows.laid.as_ref().map(|laid| laid.beside(&content)),
        selection: &chosen,
        points: &points_chosen,
        lanes: &shown_lanes,
        view: &view,
        ids,
        index: Some(&on_rows.index),
        mouse: &mouse_now,
        measure: Some(&measure),
    };
    // Where a key would write next, once the keys have been used for it.
    let cursor_at = view.cursor_on(item.id).map(|_| cursor::here(&ed));

    // While a drag moves: what letting go would leave, drawn instead.
    let drag_now = dragging();
    // The notes near the screen: a screen either side across, every row a
    // screen up and down, so a scroll's frames before the next render still
    // have them.
    let near_in = |index: &NoteIndex| {
        let (left, right) = (cam.ticks_at(-roll_w).floor() as i64, cam.ticks_at(2.0 * roll_w).ceil() as i64);
        let rows = (roll_h / cam.row.max(1.0)).ceil();
        let low = (cam.top - 2.0 * rows - 1.0).clamp(0.0, 127.0) as u8;
        let high = (cam.top + rows).clamp(0.0, 127.0) as u8;
        index.within((left, right), (low, high)).0
    };
    let near_now = near_in(&on_rows.index);
    let previewed = drag_now
        .as_ref()
        .and_then(|drag| gesture::preview(&ed, &drag.grab, drag.at, drag.value, drag.snap, &near_now))
        .or_else(|| gesture::shown(&content, shaping.read().as_ref()?, &near_now));
    if let Some(on_doing) = on_doing {
        on_doing.call(Doing {
            tool: view.tool_now(),
            shows: inline.is_none().then(|| Shows::of(&cam, (roll_w, roll_h), ahead as f64)),
            drafts: previewed
                .as_ref()
                .map(|preview| others::drafts(preview, &content, ahead, DRAFTS))
                .unwrap_or_default(),
        });
    }
    let previewed = previewed.or_else(|| asked.and_then(Result::ok));
    // It's heard as it's drawn, and the items open alone if they're soloed.
    let hears = drag_now
        .as_ref()
        .filter(|drag| view.hears || matches!(drag.grab, Grab::Scrub))
        .map(|drag| heard::dragged(&ed, &beside, drag, previewed.as_ref()));
    let alone = view
        .solo
        .then(|| open.iter().map(|open| open.item.id).collect())
        .unwrap_or_default();
    sounding.borrow_mut().now(hears.unwrap_or_default(), alone, &execute);
    let drawn: &MidiItem = previewed.as_ref().unwrap_or(&content);
    let drawn_end = if previewed.is_some() { drawn.end() } else { read.end };
    // A preview is a new content (a drag's, only what's near and held); else
    // what was kept.
    let (spelt, index, drawn_lined) = match &previewed {
        Some(preview) => {
            let lined = lines.map(|lines| Rc::new(lines.lined(preview)));
            let index = NoteIndex::of(lined.as_deref().unwrap_or(preview));
            (Rc::new(roll::respelt(preview, &content, &read.spelt)), Rc::new(index), lined)
        }
        None => (read.spelt.clone(), on_rows.index.clone(), lines.map(|_| lined.clone())),
    };
    // Each note on the row it's drawn on.
    let on_lines: &MidiItem = drawn_lined.as_deref().unwrap_or(drawn);
    let near = if previewed.is_some() { near_in(&index) } else { near_now };
    let after = drag_now
        .as_ref()
        .map(|drag| gesture::release(&ed, &drag.grab, drag.at, drag.value, drag.snap))
        .unwrap_or_default();
    let shown_selection: BTreeSet<NoteId> = after.selection.unwrap_or_else(|| chosen.clone());
    let shown_points = after.points.unwrap_or_else(|| points_chosen.clone());
    let marquee = match &drag_now {
        Some(Dragging {
            grab: Grab::Marquee { from, .. },
            at,
            ..
        }) if from != at => Some((*from, *at)),
        // A time across every row, or rows across every time shown.
        Some(Dragging {
            grab: Grab::Time { from, .. },
            at,
            ..
        }) if *from != at.ticks => {
            let line = |ticks: i64, pitch: u8| At {
                ticks: grid::snap(ticks, grid_ticks, view.snap),
                pitch,
            };
            Some((line(*from, (cam.lines - 1.0) as u8), line(at.ticks, 0)))
        }
        Some(Dragging {
            grab: Grab::Rows { from, .. } | Grab::NameRow { from },
            at,
            ..
        }) if *from != at.pitch => Some((
            At {
                ticks: cam.ticks_at(0.0) as i64,
                pitch: *from,
            },
            At {
                ticks: cam.ticks_at(roll_w) as i64,
                pitch: at.pitch,
            },
        )),
        _ => None,
    };

    // ── what's drawn: one painted widget ────────────────────────────────
    aim.set(canvas_camera(&cam));
    // How wide a note's start and end are where a press takes hold of
    // them: the look's `editor.note` page's `@start` and `@end`, for a note
    // drawn `w` by `h` (as the canvas draws it), worked out once a size.
    let edges = Edges::of(&look.pages);
    let sizes = Sized::of(&look.pages);
    // Each lane's points near the screen (a screen either side, and the one
    // before, whose line comes in).
    let (lanes_from, lanes_to) = (cam.ticks_at(-roll_w) as i64, cam.ticks_at(2.0 * roll_w) as i64);
    let lane_points: Vec<(midi_editor::ShownLane, usize, Vec<lanes::Point>)> = shown_lanes
        .iter()
        .map(|shown| {
            let all = lanes::points(drawn, shown.lane, &shown_selection);
            let first = all.partition_point(|point| point.at < lanes_from).saturating_sub(1);
            let last = all.partition_point(|point| point.at <= lanes_to);
            let last = (last + 1).min(all.len()).max(first);
            (*shown, first, all[first..last].to_vec())
        })
        .collect();
    let box_drawn = match &drag_now {
        Some(Dragging {
            grab: Grab::LaneBox { shown, from },
            at,
            value,
            ..
        }) => {
            let top: f64 = shown_lanes
                .iter()
                .take_while(|lane| lane.lane != shown.lane)
                .map(|lane| lane.height)
                .sum();
            let y = |value: f64| top + lanes::y_of(Some(shown.lane), value, shown.height);
            Some(((from.0 as f64, y(from.1)), (at.ticks as f64, y(*value))))
        }
        _ => None,
    };
    // Where the tool in hand has been.
    let trail = match &drag_now {
        Some(Dragging {
            grab: Grab::Stroke { path, .. },
            ..
        }) => path.clone(),
        _ => Vec::new(),
    };
    // The staff, with what letting go would leave.
    let inks = score_items::Inks {
        notes: ::theme::pages::paint_of(look.items.score_ink),
        staff: ::theme::pages::paint_of(look.items.score_staff),
    };
    let paper = ::theme::pages::paint_of(look.items.score_paper);
    let engraved = instrument.and_then(|_| {
        let drawn = staff::Drawn {
            content: &content,
            preview: previewed.as_ref().map(|preview| (preview, near.as_slice())),
            index: &read.index,
        };
        engraver.borrow_mut().strip(&drawn, &measure, (&cam, roll_w), inks)
    });
    let (strip, music) = engraved.map_or((None, Vec::new()), |(strip, music)| (Some(Rc::new(strip)), music));
    let staff_sheet = instrument.map(|_| midi_editor_canvas::Staff {
        height: staff_h,
        values: ::theme::pages::Values::new()
            .text("staff.name", if track.is_empty() { "Staff" } else { &track })
            .flag("staff.far", strip.is_none()),
        bars: music
            .into_iter()
            .map(|piece| {
                let (paint, begin) = (piece.music.clone(), piece.music);
                midi_editor_canvas::Bars {
                    whole: piece.engraved,
                    shown: piece.shown,
                    music: Rc::new(move |canvas, (whole, shown), at| paint.paint(canvas, whole, shown, at)),
                    start: Rc::new(move |canvas, spans, at| begin.paint_start(canvas, spans, at, paper)),
                }
            })
            .collect(),
        drawn_at: canvas_camera(&cam),
        heads: strip
            .iter()
            .flat_map(|strip| &strip.heads)
            .filter(|head| shown_selection.contains(&head.note))
            .map(|head| {
                let (left, top, right, bottom) = head.area;
                (left, top, right - left, bottom - top)
            })
            .collect(),
    });
    // The rows off the scale, dimmed when asked.
    let outside: [bool; 12] = (view.dial(Dial::ScaleRows) as u8 == 1)
        .then(|| view.scale(&content))
        .map_or([false; 12], |scale| std::array::from_fn(|class| !scale.contains(60 + class as i32)));
    let rows_are = RowsAre {
        lines,
        content: on_lines,
        key,
        outside,
        chosen: view.named.chosen,
        look: look_id(&look),
    };
    let row_names = lines.map(|lines| lines.named(drawn, &near)).unwrap_or_default();
    // The ruler's marks near the screen (a screen either side), not every
    // bar of a long item.
    let all_marks = measure.marks(
        cam.ticks_at(-roll_w).max(cam.first),
        cam.ticks_at(2.0 * roll_w)
            .min((drawn_end.max(read.end) as f64) + 8.0 * crate::model::TPQ * 4.0),
    );
    // Far out, neighbours too narrow to tell apart are drawn as one.
    let (alone, runs) = dense::runs(on_lines, &near, cam.zoom / crate::model::TPQ, |id| {
        let note = on_lines
            .notes
            .get(&id)
            .filter(|note| !lines.is_some_and(|lines| lines.hits(note.pitch)))?;
        Some(dense::Looks {
            selected: shown_selection.contains(&id),
            muted: note.muted,
            dimmed: found.as_ref().is_some_and(|found| !found.contains(&id)),
        })
    });
    let named = roll::named_among(drawn, &alone, &spelt, &shown_selection, |at| measure.bar_at(at as f64).bar);
    let sheet = {
        let hues = look.hues.pitch;
        let own = look.chrome.text;
        let ghosts = behind.within(cam.ticks_at(-roll_w), cam.ticks_at(2.0 * roll_w));
        let ghosts = open_items::painted_ghosts(ghosts, &open, (lines, own), look_id(&look));
        let own_notes = named.iter().filter_map(|(id, name, selected, _)| {
            let note = drawn.notes.get(id)?;
            let on = on_lines.notes.get(id)?.pitch;
            let dimmed = found.as_ref().is_some_and(|found| !found.contains(id));
            let called = row_names.get(id);
            let name = called.map_or(name, |(name, _)| name);
            let own = called.and_then(|(_, colour)| *colour);
            let values = ::theme::pages::Values::new()
                .color(
                    "note.color",
                    own.map_or(hues[usize::from(note.pitch % 12)], |[r, g, b]| ::theme::Color::rgb(r, g, b)),
                )
                .num("note.velocity", f64::from(note.velocity) / 127.0)
                .flag("note.selected", *selected)
                .flag("note.muted", note.muted)
                .flag("note.dimmed", dimmed)
                .text("note.label", name);
            Some(midi_editor_canvas::Note {
                start: note.start as f64,
                end: note.end() as f64,
                pitch: on,
                kind: note_kind(lines.is_some_and(|lines| lines.hits(on))),
                ghost: false,
                name: called.map(|(name, _)| name.clone()),
                key: hash_of((
                    id.0,
                    note.pitch,
                    note.velocity,
                    *selected,
                    (note.muted, dimmed),
                    name,
                    own,
                    look_id(&look),
                )),
                values,
                stem: lanes::y_of(None, f64::from(note.velocity), VELOCITY_H) / VELOCITY_H,
            })
        });
        let own_runs = runs.iter().filter_map(|run| {
            let (pitch, on) = (drawn.notes.get(&run.first)?.pitch, on_lines.notes.get(&run.first)?.pitch);
            // In steps, so runs alike are drawn from one picture.
            let filled = (run.filled() * 8.0).ceil() / 8.0;
            let values = ::theme::pages::Values::new()
                .color("note.color", hues[usize::from(pitch % 12)])
                .num("note.velocity", f64::from(run.velocity / 8 * 8) / 127.0)
                .num("note.density", filled)
                .flag("note.selected", run.looks.selected)
                .flag("note.muted", run.looks.muted)
                .flag("note.dimmed", run.looks.dimmed);
            let looks = (run.looks.selected, run.looks.muted, run.looks.dimmed);
            Some(midi_editor_canvas::Note {
                start: run.start as f64,
                end: run.end as f64,
                pitch: on,
                kind: midi_editor_canvas::NoteKind::Run,
                ghost: false,
                name: None,
                key: hash_of(("run", pitch % 12, run.velocity / 8, filled.to_bits(), looks, look_id(&look))),
                values,
                stem: lanes::y_of(None, f64::from(run.velocity), VELOCITY_H) / VELOCITY_H,
            })
        });
        let coming_in = incoming.iter().filter_map(|note| {
            let (start, end, on) = note.on(&item, &tempo, lines)?;
            Some(midi_editor_canvas::Note {
                start: start + ahead as f64,
                end: end + ahead as f64,
                pitch: on,
                kind: note_kind(lines.is_some_and(|lines| lines.hits(on))),
                ghost: false,
                key: hash_of(("incoming", note.pitch, note.velocity, look_id(&look))),
                values: ::theme::pages::Values::new()
                    .color("note.color", hues[usize::from(note.pitch % 12)])
                    .num("note.velocity", f64::from(note.velocity) / 127.0)
                    .flag("note.selected", false)
                    .flag("note.muted", false)
                    .flag("note.dimmed", false)
                    .text("note.label", ""),
                name: None,
                stem: lanes::y_of(None, f64::from(note.velocity), VELOCITY_H) / VELOCITY_H,
            })
        });
        // The others' first, under the front one's; what's coming in on top.
        let notes = ghosts.into_iter().chain(own_runs).chain(own_notes).chain(coming_in).collect();
        let person = |other: &Other| {
            ::theme::pages::Values::new()
                .text("person.name", &other.name)
                .color("person.color", ::theme::pages::person_color(other.hue))
                .text("person.initials", &other.initials)
                .flag("person.is_me", false)
                .flag("person.active", other.active)
        };
        let pointers = others
            .iter()
            .filter_map(|other| {
                let row = other.pitch.map_or(-1.0, |pitch| cam.y_of(pitch));
                let called = other.tool.as_ref().map(|tool| format!("{} · {tool}", other.name));
                let values = person(other).text("person.name", called.as_deref().unwrap_or(&other.name));
                Some((other.ticks? + ahead as f64, values.num("pointer.row", row)))
            })
            .collect();
        let held = others
            .iter()
            .flat_map(|other| {
                let values = person(other);
                other.notes.iter().filter_map(move |id| {
                    let note = on_lines.notes.get(id)?;
                    Some(midi_editor_canvas::Held {
                        start: note.start as f64,
                        end: note.end() as f64,
                        pitch: note.pitch,
                        hit: lines.is_some_and(|lines| lines.hits(note.pitch)),
                        values: values.clone(),
                    })
                })
            })
            .chain(others.iter().flat_map(|other| {
                let values = person(other);
                other.drafts.iter().filter_map(move |draft| {
                    let line = line_of(lines, draft.pitch)?;
                    let start = (draft.start + ahead) as f64;
                    Some(midi_editor_canvas::Held {
                        start,
                        end: start + draft.length as f64,
                        pitch: line,
                        hit: lines.is_some_and(|lines| lines.hits(line)),
                        values: values.clone(),
                    })
                })
            }))
            .collect();
        std::rc::Rc::new(midi_editor_canvas::Sheet {
            pages: look.pages.clone(),
            ink: ::theme::pages::paint_of(look.chrome.text),
            tpq: crate::model::TPQ,
            sizes: midi_editor_canvas::Sizes {
                keys: body.keys,
                bar: bar.height,
                ruler: body.ruler,
                band: BAND_H,
                velocity: body.velocity,
            },
            bar: bar.buttons.iter().map(|placed| painted(placed, &open, &view, own)).collect(),
            trail,
            rows: rows_are.painted(),
            notes,
            marks: all_marks
                .iter()
                .map(|mark| midi_editor_canvas::Mark {
                    ticks: mark.ticks,
                    bar: mark.beat == 1,
                    label: mark.bar.to_string(),
                })
                .collect(),
            bands: open_items::painted_bands(&song, own),
            staff: staff_sheet,
            shades: if view.dial(Dial::ScaleRows) as u8 == 2 && lines.is_none() {
                open_items::off_chord(&bands, (&item, &tempo, ahead))
            } else {
                Vec::new()
            },
            bounds: open_items::painted_bounds(&bounds, &open, item.id, own),
            grid: grid_ticks as f64,
            end: drawn_end as f64,
            lanes: lane_points
                .iter()
                .map(|(shown, _, points)| {
                    let down = |value: f64| lanes::y_of(Some(shown.lane), value, 1.0);
                    midi_editor_canvas::Lane {
                        label: lanes::lane_name(shown.lane),
                        height: shown.height,
                        points: points
                            .iter()
                            .map(|point| (point.at as f64, down(point.value), shown_points.contains(&point.id)))
                            .collect(),
                        pieces: lanes::pieces(drawn, points)
                            .into_iter()
                            .map(|(from, to, a, b)| (from, to, down(a), down(b)))
                            .collect(),
                    }
                })
                .collect(),
            lane_box: box_drawn,
            marquee: marquee.map(|(from, to)| {
                (
                    from.ticks as f64,
                    to.ticks as f64,
                    from.pitch.max(to.pitch),
                    from.pitch.min(to.pitch),
                )
            }),
            held,
            pointers,
            cursor: cursor_at.map(|here| (here.at as f64, here.row)),
            empty: None,
        })
    };
    shown_sheet.set(sheet);

    // What it draws, published: what the tool aims by, and what a
    // script's words and the tests find (`headless_window::with_anchors`),
    // the editor's own `data-` names.
    let drawn_geometry = {
        let mut shown_notes = roll::shown_among(on_lines, &near, &spelt, &cam, (roll_w, roll_h), &shown_selection, |at| {
            measure.bar_at(at as f64).bar
        });
        if let Some(lines) = lines {
            lines.dress(&mut shown_notes, drawn, &spelt);
        }
        let marks_on = measure.marks(cam.ticks_at(0.0), cam.ticks_at(roll_w));
        let at = Placing {
            cam,
            keys: body.keys,
            roll_y: body.bar + body.over_roll(),
            roll: (roll_w, roll_h),
            inline: inline.is_some(),
            sizes,
            edges: edges.clone(),
        };
        let mut parts = open_items::band_anchors(&song, &cam, (body.keys, body.bar, roll_w));
        let ghosts = behind.within(cam.ticks_at(0.0), cam.ticks_at(roll_w));
        let roll = (body.keys, at.roll_y, roll_w, roll_h);
        parts.extend(open_items::ghost_anchors(ghosts, &open, &cam, roll));
        for placed in &bar.buttons {
            if let Button::Item(id) = placed.button {
                parts.extend(open_items::chip_anchors(
                    id,
                    placed,
                    open_items::chip_parts(&look.pages, placed.w),
                    &view,
                ));
            }
        }
        let mut drawn = geometry(
            &at,
            (&shown_notes, &marks_on, &lane_points),
            (item.id, &rows_are, &shown_points),
            &bar,
            marquee,
            (&others, ahead as f64, lines),
        );
        drawn.anchors.extend(parts);
        if let Some(strip) = &strip {
            drawn.anchors.extend(staff_anchors(strip, &body, &content));
        }
        if let Some(here) = cursor_at {
            drawn.anchors.push(cursor_anchor(here, &cam, &measure, (body.keys, at.roll_y)));
        }
        std::sync::Arc::new(drawn)
    };
    aimed.borrow_mut().clone_from(&drawn_geometry);
    if let Some(on_geometry) = on_geometry {
        on_geometry.call(drawn_geometry);
    }
    // A row's name being typed: over its button, else over the row.
    let typing = view.named.chosen.zip(view.named.typing).map(|(key, text)| {
        let button = bar.buttons.iter().find(|placed| placed.button == Button::Text(text));
        let line = lines.and_then(|lines| (0..lines.len()).find(|line| lines.key(*line as u8) == Some(key)));
        let place = match (button, line) {
            (Some(placed), _) => (placed.x, placed.y, placed.w.max(TYPED_W)),
            (None, Some(line)) => (
                0.0,
                body.bar + body.over_roll() + cam.y_of(line as u8) + (cam.row - crate::model::layout::BAR_H) / 2.0,
                TYPED_W,
            ),
            (None, None) => (0.0, 0.0, TYPED_W),
        };
        (key, text, place, text.of(&names.row(key)).to_owned())
    });
    let typed_names = names.clone();
    // What the tool reads, as drawn now.
    *scene.borrow_mut() = pointer::Scene {
        item: item.id,
        content: lined.clone(),
        real: content.clone(),
        laid: on_rows.laid.clone(),
        names: names.clone(),
        index: Some(on_rows.index.clone()),
        selection: Selected {
            notes: chosen.clone(),
            points: points_chosen.clone(),
            ..Selected::default()
        },
        view: view.clone(),
        ids,
        mouse: mouse_map.clone(),
        body: body.clone(),
        cam,
        lanes: shown_lanes,
        multi_tool,
        bar: bar.buttons,
        edges: {
            let edges = edges.clone();
            Rc::new(move |w, h| edges.at(w, h))
        },
        row_parts: {
            let pages = look.pages.clone();
            Rc::new(move |row| {
                let places = pages.places("editor.row.named", (NAMES_W, row), &::theme::pages::Values::new());
                ["mute", "solo"].map(|part| places.target(part).map_or((0.0, 0.0), |at| (at.x0, at.x1)))
            })
        },
        item_parts: {
            let pages = look.pages.clone();
            Rc::new(move |width| open_items::chip_parts(&pages, width))
        },
        inline: inline_rows,
        staff: strip.clone(),
        beside: beside.clone(),
        ghosts: behind.ghosts.clone(),
    };

    // Drawn only: the surface over them takes every press.
    let zones = {
        let mut zones = host.borrow().marks(&aimed.borrow());
        zones.iter_mut().for_each(|(_, mark)| mark.hit = None);
        zones
    };

    // ── what each event does ────────────────────────────────────────────
    // One edit to `execute`; a refusal said on the tool bar.
    let send = move |edit: Edit| -> bool {
        let mut refused = refused;
        match execute.call(edit) {
            Ok(()) => {
                if refused.peek().is_some() {
                    refused.set(None);
                }
                true
            }
            Err(why) => {
                refused.set(Some(why));
                false
            }
        }
    };
    // What the tool host says, done: a drag drawn as letting go would
    // leave it; each edit run in order, the first refused stopping the
    // rest; a camera moved on the canvas at once (its frame doesn't wait
    // for the render that follows).
    let apply = {
        let aim = aim.clone();
        move |effects: tool_host::host::Effects<Act>| {
            let (mut dragging, mut turning, mut shaping) = (dragging, turning, shaping);
            let shown = match effects.preview {
                tool_host::host::Preview::Show { actions, .. } => Some(actions),
                tool_host::host::Preview::Clear => Some(Vec::new()),
                tool_host::host::Preview::Keep => None,
            };
            if let Some(shown) = shown {
                let (mut drag, mut turn, mut shape) = (None, None, None);
                for act in shown {
                    match act {
                        Act::Drag(next) => drag = Some(next),
                        Act::Turn(dial, value) => turn = Some((dial, value)),
                        Act::Shape(next) => shape = Some(next),
                        Act::Edit(_) => {}
                    }
                }
                if *dragging.peek() != drag {
                    dragging.set(drag);
                }
                if *turning.peek() != turn {
                    turning.set(turn);
                }
                if *shaping.peek() != shape {
                    shaping.set(shape);
                }
            }
            for act in effects.commit {
                let Act::Edit(edit) = act else { continue };
                if let Edit::View(MidiEditorAction::SetMidiCamera { camera: Some(kept) }) = &edit {
                    aim.set(midi_editor_canvas::Camera {
                        zoom: kept.zoom,
                        row: kept.row,
                        left: kept.left + ahead as f64,
                        top: kept.top,
                    });
                }
                if !send(edit) {
                    break;
                }
            }
        }
    };
    // One input to the tool host, at `at` in the editor.
    let feed = {
        let (host, aimed, apply) = (host.clone(), aimed.clone(), apply.clone());
        move |raw: tool_host::host::Raw| -> Option<String> {
            let effects = host.borrow_mut().input(&aimed.borrow(), &raw);
            let holding = effects.holding.clone();
            apply.clone()(effects);
            holding
        }
    };
    // Where an event is in the editor: its surface takes every one (the
    // canvas under it takes none), so a press's element coordinates are the
    // editor's, and its corner in the window is kept for a move or a
    // release anywhere.
    let placed = {
        let corner = corner.clone();
        move |evt: &MouseEvent, found: bool| -> tool::Point {
            let (on, client) = (evt.element_coordinates(), evt.client_coordinates());
            if found {
                corner.set((client.x - on.x, client.y - on.y));
            }
            let (left, top) = corner.get();
            tool::Point {
                x: client.x - left,
                y: client.y - top,
            }
        }
    };
    let pressed = {
        let (feed, placed) = (feed.clone(), placed.clone());
        move |evt: MouseEvent, clicks: u8| {
            let Some(button) = button_of(evt.trigger_button()) else { return };
            let at = placed(&evt, true);
            feed(tool_host::host::Raw::Down {
                at,
                held: held_of(evt.modifiers()),
                button,
                clicks,
            });
        }
    };
    let (pressed_once, pressed_twice) = (pressed.clone(), pressed);
    // An agent's pointer: placed on the geometry, then given to the tool
    // host as the mouse's events are.
    if let Some(remote) = &remote {
        let agent = Agent {
            host: host.clone(),
            aimed: aimed.clone(),
            corner: corner.clone(),
            last: last_point.clone(),
        };
        let apply = apply.clone();
        let feed: crate::remote::Feed = Rc::new(move |input| agent.feed(input, &apply));
        remote.serve(feed.clone());
        *serving.borrow_mut() = Some(feed);
        if let Some(mounted) = surface_box.peek().clone() {
            let (remote, corner) = (remote.clone(), corner.clone());
            spawn(async move {
                if let Ok(rect) = mounted.get_client_rect().await {
                    corner.set((rect.origin.x, rect.origin.y));
                    remote.place_surface((rect.origin.x, rect.origin.y, rect.size.width, rect.size.height));
                }
            });
        }
    }
    // Anywhere over the editor: a gesture under way follows the pointer;
    // else where the pointer is, for presence.
    let moved = {
        let (feed, placed) = (feed.clone(), placed.clone());
        move |evt: MouseEvent| {
            let at = placed(&evt, true);
            if feed(tool_host::host::Raw::Move {
                at,
                held: held_of(evt.modifiers()),
            })
            .is_some()
            {
                return;
            }
            let Some(handler) = on_pointer else { return };
            match body.locate(at.x, at.y - body.bar) {
                Some(Spot::Roll { x, y }) if at.y >= body.bar => handler.call(Some(Pointing {
                    ticks: cam.ticks_at(x) - ahead as f64,
                    pitch: cam.pitch_at(y),
                })),
                Some(Spot::Staff { x, y }) if at.y >= body.bar => {
                    let on = strip.as_ref().and_then(|strip| strip.at((x, y)));
                    handler.call(on.map(|on| Pointing {
                        ticks: (on.ticks - ahead) as f64,
                        pitch: Some(on.pitch),
                    }));
                }
                Some(Spot::Velocity { x, .. } | Spot::Lane { x, .. }) if at.y >= body.bar => handler.call(Some(Pointing {
                    ticks: cam.ticks_at(x) - ahead as f64,
                    pitch: None,
                })),
                _ => {}
            }
        }
    };
    let let_go = {
        let (feed, placed) = (feed.clone(), placed.clone());
        move |evt: MouseEvent| {
            let at = placed(&evt, false);
            feed(tool_host::host::Raw::Up {
                at,
                held: held_of(evt.modifiers()),
            });
        }
    };
    // The wheel: what it does with which keys held is the mouse map's.
    let wheel = {
        let feed = feed.clone();
        move |evt: WheelEvent| {
            let on = evt.element_coordinates();
            let dy = evt.delta().strip_units().y;
            // Over an item's roll it's the arrangement's: only its keys take it.
            if inline.is_some_and(|inline| on.x >= inline.keys) {
                return;
            }
            evt.stop_propagation();
            evt.prevent_default();
            feed(tool_host::host::Raw::Wheel {
                at: tool::Point { x: on.x, y: on.y },
                lines: dy.signum(),
                across: 0.0,
                held: held_of(evt.modifiers()),
            });
        }
    };

    // Escape while something is held lets go of it, nothing done; else the
    // key is the keymap's.
    let escaped = {
        let feed = feed.clone();
        move |evt: KeyboardEvent| {
            if evt.key() == Key::Named(NamedKey::Escape) && (dragging.peek().is_some() || turning.peek().is_some()) {
                evt.stop_propagation();
                feed(tool_host::host::Raw::Key {
                    name: "Escape".into(),
                    held: held_of(evt.modifiers()),
                });
            }
        }
    };

    rsx! {
        div {
            "data-midi-editor": "{item.id.0}",
            tabindex: "0",
            // In an item it has the keys as it opens, with no click first.
            onmounted: move |evt: MountedEvent| async move {
                if inline.is_some() {
                    let _ = evt.set_focus(true).await; // Where nothing can, a press gives it.
                }
            },
            onkeydown: escaped,
            // Sized as a flex item that stretches (its host is a flex box):
            // all it holds is placed absolutely, so it has no height of its own.
            style: "position:relative; flex:1 1 0; align-self:stretch; min-width:0; min-height:0; overflow:hidden; outline:none; user-select:none;",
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
            tool_host::Marks { marks: zones }
            // The one surface every press, move and wheel lands on, and the
            // box the published geometry is laid out in.
            div {
                "data-geometry": "midi-editor",
                style: "position:absolute; left:0; top:0; right:0; bottom:0;",
                onmounted: move |evt: MountedEvent| surface_box.set(Some(evt.data())),
                onmousedown: move |evt| pressed_once(evt, 1),
                onmousemove: moved,
                onmouseup: let_go,
                ondoubleclick: move |evt| pressed_twice(evt, 2),
                onwheel: wheel,
            }
            if let Some((key, text, (left, top, width), now)) = typing {
                TypedName {
                    key: "{key:?} {text:?}",
                    now,
                    style: "left:{left}px; top:{top}px; width:{width}px;",
                    done: move |typed: Option<String>| {
                        if let Some(typed) = typed
                            && let Some(action) = typed_names.changed(key, |row| text.set(row, typed))
                        {
                            send(Edit::Names(action));
                        }
                        send(Edit::View(MidiEditorAction::TypeMidiRow { text: None }));
                    },
                }
            }
        }
    }
}

/// How wide a name's field is at least, pixels.
const TYPED_W: f64 = 140.0;

/// A name being typed: what it was is replaced by the first key. Enter, Tab
/// or a press elsewhere keeps what's typed, Escape doesn't.
#[component]
fn TypedName(now: String, style: String, done: Callback<Option<String>>) -> Element {
    // The words, and whether they're still those there were.
    let mut draft = use_signal(|| (now, true));
    let closed = use_hook(|| Rc::new(std::cell::Cell::new(false)));
    let close = Callback::new(move |keep: bool| {
        if closed.replace(true) {
            return;
        }
        let (typed, same) = draft.peek().clone();
        done.call((keep && !same).then(|| typed.trim().to_owned()));
    });
    // The keys are taken here, not by the element, as a value's readout
    // does: it types the same in every host, and in a test.
    let key = move |evt: KeyboardEvent| {
        evt.stop_propagation();
        evt.prevent_default();
        let kept = |draft: &(String, bool)| if draft.1 { String::new() } else { draft.0.clone() };
        match evt.key() {
            Key::Named(NamedKey::Enter | NamedKey::Tab) => close.call(true),
            Key::Named(NamedKey::Escape) => close.call(false),
            Key::Named(NamedKey::Backspace) => {
                let mut typed = kept(&draft.peek());
                typed.pop();
                draft.set((typed, false));
            }
            Key::Character(more) => {
                let typed = kept(&draft.peek()) + &more;
                draft.set((typed, false));
            }
            _ => {}
        }
    };
    rsx! {
        input {
            "data-control": "row-typed",
            r#type: "text",
            style: "position:absolute; box-sizing:border-box; height:22px; margin-top:2px; padding:0 6px; font-size:11px; color:var(--foreground); background:var(--card, var(--background)); border:1px solid var(--ring, var(--primary)); border-radius:3px; outline:none; {style}",
            value: "{draft.read().0}",
            autofocus: true,
            onmounted: move |evt: MountedEvent| {
                spawn(async move {
                    let _ = evt.set_focus(true).await; // Without focus a press gives it.
                });
            },
            onkeydown: key,
            // A phone's keyboard types into the element itself.
            oninput: move |evt: FormEvent| draft.set((evt.value(), false)),
            onfocusout: move |_| close.call(true),
        }
    }
}

/// What an agent's pointer reaches: the editor's tool host, the geometry
/// it aims by, the editor's top left in the window, and where the agent's
/// pointer last was there.
struct Agent {
    host: Rc<RefCell<tool_host::host::Host<Act>>>,
    aimed: Rc<RefCell<tool::Geometry>>,
    corner: Rc<std::cell::Cell<(f64, f64)>>,
    last: Rc<std::cell::Cell<Option<(f64, f64)>>>,
}

impl Agent {
    /// `input` placed on what the editor draws and given to its tool host
    /// as the mouse's would be (a double click pressed and let go), each
    /// effect done by `apply`.
    fn feed(
        &self,
        input: crate::remote::PointerInput,
        apply: &impl Fn(tool_host::host::Effects<Act>),
    ) -> Result<crate::remote::Pointed, String> {
        use crate::remote::{Pointed, PointerInput};
        use tool_host::host::Raw;
        let from = self.last.get();
        let at = match &input {
            PointerInput::Press { at, .. } | PointerInput::Place { at } => self.point(Some(at), from)?,
            PointerInput::Move { to, .. } => self.point(Some(to), from)?,
            PointerInput::Release { at, .. } | PointerInput::Wheel { at, .. } => self.point(at.as_ref(), from)?,
        };
        let raws = match input {
            PointerInput::Press { held, clicks, .. } if clicks >= 2 => vec![
                Raw::Down {
                    at,
                    held,
                    button: tool::Button::Left,
                    clicks,
                },
                Raw::Up { at, held },
            ],
            PointerInput::Press { held, .. } => vec![Raw::Down {
                at,
                held,
                button: tool::Button::Left,
                clicks: 1,
            }],
            PointerInput::Move { held, .. } => vec![Raw::Move { at, held }],
            PointerInput::Release { held, .. } => vec![Raw::Up { at, held }],
            PointerInput::Wheel { lines, held, .. } => vec![Raw::Wheel {
                at,
                lines,
                across: 0.0,
                held,
            }],
            PointerInput::Place { .. } => Vec::new(),
        };
        let (mut committed, mut dragging) = (Vec::new(), false);
        for raw in raws {
            let effects = self.host.borrow_mut().input(&self.aimed.borrow(), &raw);
            committed.extend(effects.commit.iter().filter_map(|act| match act {
                Act::Edit(edit) => Some(edit.clone()),
                Act::Drag(_) | Act::Turn(..) | Act::Shape(_) => None,
            }));
            dragging = effects.holding.is_some();
            apply(effects);
        }
        let now = crate::remote::in_window(at, self.corner.get());
        self.last.set(Some(now));
        Ok(Pointed {
            from,
            at: now,
            committed,
            dragging,
        })
    }

    /// Where `aim` is in the editor (none: where the pointer last was).
    fn point(&self, aim: Option<&crate::remote::Aim>, from: Option<(f64, f64)>) -> Result<tool::Point, String> {
        let window;
        let aim = match aim {
            Some(aim) => aim,
            None => {
                let (x, y) = from.ok_or("the pointer isn't anywhere yet: say where")?;
                window = crate::remote::Aim::Window { x, y };
                &window
            }
        };
        crate::remote::place(&self.aimed.borrow(), aim, self.corner.get())
    }
}

/// What each row is, for the canvas and for the words that find it.
struct RowsAre<'a> {
    lines: Option<&'a Lines>,
    /// Each note on its row.
    content: &'a MidiItem,
    key: Option<spelling::KeySignature>,
    outside: [bool; 12],
    chosen: Option<note_map::RowKey>,
    look: usize,
}

impl RowsAre<'_> {
    fn len(&self) -> usize {
        self.lines.map_or(128, Lines::len)
    }

    /// The pitch of the row at `line`; none for a group's header.
    fn pitch(&self, line: u8) -> Option<u8> {
        self.lines.map_or(Some(line), |lines| lines.pitch(line))
    }

    /// What the row at `line` is called.
    fn name(&self, line: u8) -> String {
        match self.lines.map(|lines| (lines.get(line), lines.row(line))) {
            Some((Some(Line::Group { name, .. }), _)) => name.clone(),
            Some((_, Some(row))) => row.name.clone(),
            _ => roll::key_name(self.pitch(line).unwrap_or(0), self.key),
        }
    }

    /// Each row as the canvas draws it, the lowest first.
    fn painted(&self) -> Vec<midi_editor_canvas::Row> {
        use midi_editor_canvas::KeyKind;
        // Which rows have notes, and whether any of them plays.
        let mut on = [(0u32, false); 256];
        if self.lines.is_some() {
            for note in self.content.notes.values() {
                let (count, plays) = &mut on[usize::from(note.pitch)];
                *count += 1;
                *plays |= !note.muted;
            }
        }
        let others_play = |line: u8| on.iter().enumerate().any(|(at, (_, plays))| at != usize::from(line) && *plays);
        let last = u8::try_from(self.len().saturating_sub(1)).unwrap_or(u8::MAX);
        let row = |line: u8| {
            let (pitch, name) = (self.pitch(line), self.name(line));
            let class = usize::from(pitch.unwrap_or(0) % 12);
            let of = self.lines.and_then(|lines| lines.row(line));
            let (count, plays) = on[usize::from(line)];
            let folded = self.lines.and_then(|lines| match lines.get(line)? {
                Line::Group { folded, .. } => Some(*folded),
                Line::Row(_) | Line::Pitch(_) => None,
            });
            let (kind, values) = match (self.lines, folded) {
                (None, _) => (
                    KeyKind::Key,
                    ::theme::pages::Values::new()
                        .flag("key.black", roll::is_black(line))
                        .flag("key.piano", true)
                        .text("key.label", &name),
                ),
                (Some(_), Some(folded)) => (
                    KeyKind::Group,
                    ::theme::pages::Values::new()
                        .text("group.label", &name)
                        .flag("group.folded", folded)
                        .flag("group.sounds", count > 0),
                ),
                (Some(lines), None) => {
                    let colour = of.and_then(|row| row.colour);
                    let chosen = self.chosen.is_some() && self.chosen == lines.key(line);
                    let values = ::theme::pages::Values::new()
                        .text("row.name", &name)
                        .flag("row.tinted", colour.is_some())
                        .color(
                            "row.tint",
                            colour.map_or(::theme::Color::rgb(0, 0, 0), |[r, g, b]| ::theme::Color::rgb(r, g, b)),
                        )
                        .flag("row.chosen", chosen)
                        .flag("row.sounds", count > 0)
                        .flag("row.muted", count > 0 && !plays)
                        .flag(
                            "row.soloed",
                            count > 0 && plays && !others_play(line) && on.iter().any(|(count, plays)| *count > 0 && !plays),
                        );
                    (KeyKind::Named, values)
                }
            };
            let black = self.lines.is_none() && roll::is_black(line);
            // The foot of an octave, or of a group's rows.
            let foot = match self.lines {
                None => class == 0,
                Some(_) => folded.is_some() || line == 0,
            };
            let dim = self.lines.is_none() && self.outside[class];
            let ground = ::theme::pages::Values::new()
                .flag("roll.black", black || folded.is_some())
                .flag("roll.octave", foot)
                .flag("roll.outside", dim);
            midi_editor_canvas::Row {
                kind,
                key: (values.clone(), hash_of((values.key(), self.look))),
                always: self.lines.is_some() || line.is_multiple_of(12),
                ground: (ground, hash_of((black || folded.is_some(), foot, dim))),
            }
        };
        (0..=last).map(row).collect()
    }
}

/// The camera fitted to `content`'s notes, and `ghosts` (`ahead` ticks
/// later than its own), in a roll `roll` big, in an editor `size` big: the
/// one kept in `fitted` while it's for this item with as many open beside
/// it, and a size near this one, so a frame doesn't read every note.
fn fit(
    fitted: &RefCell<Option<Fitted>>,
    item: (ItemId, usize),
    (content, ghosts, ahead): (&MidiItem, &[Ghost], i64),
    size: (f64, f64),
    (roll_w, roll_h): (f64, f64),
) -> Camera {
    if let Some((_, cam, _)) = fitted.borrow().as_ref().filter(|(id, _, at)| *id == item && !far_from(*at, size)) {
        return cam.held(roll_h);
    }
    let own = content.notes.values().map(|note| (note.start, note.end(), note.pitch));
    let behind = ghosts
        .iter()
        .map(|Ghost { note, .. }| (note.start - ahead, note.end() - ahead, note.pitch));
    let all = own.chain(behind);
    let (start, end, low, high) = all.fold((i64::MAX, 0, 127, 0), |(start, end, low, high), (from, to, pitch)| {
        (start.min(from), end.max(to), low.min(pitch), high.max(pitch))
    });
    let (start, end, low, high) = if start == i64::MAX {
        (0, content.end().max(4 * 3840), 48, 72)
    } else {
        (start.max(0), end.max(content.end()), low, high)
    };
    let cam = Camera::fitting(start, end, low, high, roll_w, roll_h);
    *fitted.borrow_mut() = Some((item, cam, size));
    cam
}

/// A pointer event's keys, as the tool host takes them.
fn held_of(held: Modifiers) -> tool::Held {
    tool::Held {
        shift: held.shift(),
        ctrl: held.ctrl(),
        alt: held.alt(),
        meta: held.meta(),
    }
}

/// The button a press is, as the tool host takes it (the left when the
/// event doesn't say).
fn button_of(button: Option<dioxus::html::input_data::MouseButton>) -> Option<tool::Button> {
    use dioxus::html::input_data::MouseButton as B;
    Some(match button {
        Some(B::Primary) | None => tool::Button::Left,
        Some(B::Auxiliary) => tool::Button::Middle,
        Some(B::Secondary) => tool::Button::Right,
        Some(B::Fourth) => tool::Button::Back,
        Some(B::Fifth) => tool::Button::Forward,
        Some(B::Unknown) => return None,
    })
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

pub(crate) fn hash_of(parts: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// How a note is drawn on its row: a mark where its row's are.
pub(crate) fn note_kind(hit: bool) -> midi_editor_canvas::NoteKind {
    if hit {
        midi_editor_canvas::NoteKind::Mark
    } else {
        midi_editor_canvas::NoteKind::Bar
    }
}

/// A number for the look, so a page drawn in one look isn't kept for another.
fn look_id(look: &std::sync::Arc<::theme::Look>) -> usize {
    std::sync::Arc::as_ptr(look) as usize
}

/// A tool bar button as the canvas draws it.
fn painted(placed: &Placed, open: &[Opened], view: &MidiView, own: ::theme::Color) -> midi_editor_canvas::Button {
    let readout = placed.button == Button::Readout;
    let dial = placed.value.as_ref();
    if let Button::Item(item) = placed.button {
        let values = open_items::chip(item, placed, open, view, own);
        return midi_editor_canvas::Button {
            x: placed.x,
            row: placed.y,
            width: placed.w,
            kind: midi_editor_canvas::ButtonKind::Item,
            key: hash_of(values.key()),
            values,
        };
    }
    if let Button::Colour(colour) = &placed.button {
        let [r, g, b] = colour.unwrap_or_default();
        return midi_editor_canvas::Button {
            x: placed.x,
            row: placed.y,
            width: placed.w,
            kind: midi_editor_canvas::ButtonKind::Swatch,
            key: hash_of((colour, placed.on)),
            values: ::theme::pages::Values::new()
                .color("swatch.color", ::theme::Color::rgb(r, g, b))
                .flag("swatch.none", colour.is_none())
                .flag("swatch.on", placed.on),
        };
    }
    let mut values = ::theme::pages::Values::new()
        .text("button.label", &placed.label)
        .flag("button.on", placed.on)
        .flag("button.readout", readout)
        .flag("button.enabled", placed.enabled)
        .flag("button.hover", false);
    if let Some(value) = dial {
        values = ::theme::pages::Values::new()
            .text("dial.label", &placed.label)
            .text("dial.value", value)
            .num("dial.fill", placed.fill)
            .flag("dial.set", placed.on);
    }
    midi_editor_canvas::Button {
        x: placed.x,
        row: placed.y,
        width: placed.w,
        kind: if dial.is_some() {
            midi_editor_canvas::ButtonKind::Dial
        } else {
            midi_editor_canvas::ButtonKind::Button
        },
        key: hash_of((&placed.label, dial, placed.on, readout, placed.enabled, placed.fill.to_bits())),
        values,
    }
}

/// Where the roll looks for the edit cursor's sake: the camera kept is each
/// person's choice, and this one is only moved from it when the cursor goes
/// out of sight.
#[derive(Clone, Copy)]
struct Followed {
    cursor: Option<midi_editor::EditCursor>,
    kept: Option<midi_editor::Camera>,
    cam: Camera,
}

impl Followed {
    /// What's shown now that `cam` is asked for, `was` last time: the cursor
    /// brought in sight by `showing` when it moved, else as it was left.
    fn now(
        was: Option<&Followed>,
        cam: Camera,
        (cursor, kept): (Option<midi_editor::EditCursor>, Option<midi_editor::Camera>),
        showing: impl Fn(Camera) -> Camera,
    ) -> Followed {
        let cam = match was {
            None => cam,
            Some(_) if cursor.is_none() => cam,
            // Fitted to the notes each time: from there, always.
            Some(_) if kept.is_none() => showing(cam),
            Some(was) => {
                let (left, top) = if was.kept == kept {
                    (was.cam.left, was.cam.top)
                } else {
                    (cam.left, cam.top)
                };
                let from = Camera { left, top, ..cam };
                if was.cursor == cursor { from } else { showing(from) }
            }
        };
        Followed { cursor, kept, cam }
    }
}

/// The edit cursor, on its row: by its bar and beat.
fn cursor_anchor(here: cursor::Here, cam: &Camera, measure: &Measure, (keys, roll_y): (f64, f64)) -> tool::Anchor {
    let at = measure.bar_at(here.at as f64);
    let rect = tool::Rect {
        x: keys + cam.x_of(here.at as f64),
        y: roll_y + cam.y_of(here.row),
        w: 2.0,
        h: cam.row,
    };
    let text = |text: String| tool::Value::Text(text.into());
    tool::Anchor::new("edit-cursor", "edit-cursor", rect)
        .with("edit_cursor", text(format!("{}.{}", at.bar, at.beat)))
        .with("cursor_tick", tool::Value::Num(here.at as f64))
        .with("cursor_row", tool::Value::Num(f64::from(here.row)))
}

/// The staff's noteheads, each the note it is, and the bar it's written in.
fn staff_anchors(strip: &staff::Strip, body: &Layout, content: &MidiItem) -> Vec<tool::Anchor> {
    let (keys, top, width, _) = body.staff_area();
    let of = |head: &staff::Head| {
        let (left, up, right, down) = head.area;
        let note = content.notes.get(&head.note)?;
        let bar = strip.staff.bars.iter().rfind(|bar| bar.start <= note.start)?;
        let rect = tool::Rect {
            x: keys + left,
            y: body.bar + top + up,
            w: right - left,
            h: down - up,
        };
        (right > 0.0 && left < width).then(|| {
            tool::Anchor::new(format!("staff-note:{}", head.note.0), "staff-note", rect)
                .with("staff_note", tool::Value::Num(head.note.0 as f64))
                .with("staff_pitch", tool::Value::Num(f64::from(note.pitch)))
                .with("staff_bar", tool::Value::Num(f64::from(bar.number)))
        })
    };
    let mut seen = BTreeSet::new();
    // A note tied over is one note: its first head.
    let first = strip.heads.iter().filter(|head| seen.insert(head.note));
    let mut anchors: Vec<tool::Anchor> = first.filter_map(of).collect();
    let rect = tool::Rect {
        x: keys,
        y: body.bar + top,
        w: width,
        h: body.staff,
    };
    anchors.push(tool::Anchor::new("staff", "staff", rect).with("staff", tool::Value::Flag(true)));
    anchors
}

/// Where a tool bar button is, under the name a script or a test finds it by.
fn bar_anchor(n: usize, placed: &Placed, button_h: f64) -> tool::Anchor {
    use tool::{Anchor, Value};
    let text = |text: &str| Value::Text(text.into());
    let place = tool::Rect {
        x: placed.x,
        y: placed.y + (crate::model::layout::BAR_H - button_h) / 2.0,
        w: placed.w,
        h: button_h,
    };
    let control = |id: String, name: &str| Anchor::new(id, "control", place).with("control", text(name));
    let anchor = match &placed.button {
        Button::Grid(ticks) => Anchor::new(format!("grid:{ticks}"), "grid", place)
            .with("grid", text(&grid::name(*ticks)))
            .with("selected", Value::Flag(placed.on)),
        Button::Snap => control("control:snap".into(), "snap").with("on", Value::Flag(placed.on)),
        Button::Hear => control("control:hear".into(), "hear").with("on", Value::Flag(placed.on)),
        Button::Solo => control("control:solo".into(), "solo").with("on", Value::Flag(placed.on)),
        Button::Step => control("control:step".into(), "step").with("on", Value::Flag(placed.on)),
        Button::Staff => control("control:staff".into(), "staff").with("on", Value::Flag(placed.on)),
        Button::Voice(_) | Button::OnStaff(_) | Button::Written(_) | Button::Mark(_) => {
            control(format!("control:written:{}", placed.label), &placed.label).with("on", Value::Flag(placed.on))
        }
        Button::Rest => control("control:rest".into(), "rest"),
        Button::Tie => control("control:tie".into(), "tie"),
        Button::StepBack => control("control:step-back".into(), "step back"),
        Button::AsPlayed => control("control:as-played".into(), "as played"),
        Button::Lane(lane) => Anchor::new(format!("lane:{}", lanes::lane_name(*lane)), "lane", place)
            .with("midi_lane", text(&lanes::lane_name(*lane)))
            .with("on", Value::Flag(placed.on)),
        Button::Tool(tool) => Anchor::new(format!("tool:{}", tool.name()), "tool", place)
            .with("midi_tool", text(tool.name()))
            .with("on", Value::Flag(placed.on)),
        Button::Open(panel) => Anchor::new(format!("panel:{}:{n}", panel.name()), "panel", place)
            .with("midi_panel", text(panel.name()))
            .with("on", Value::Flag(placed.on)),
        Button::Dial(dial) => Anchor::new(format!("dial:{dial:?}"), "dial", place)
            .with("dial", text(&placed.label))
            .with("value", text(placed.value.as_deref().unwrap_or_default())),
        Button::Full(_) => control("control:full".into(), "full"),
        Button::Leave => control("control:leave".into(), "leave"),
        Button::Apply => control("control:apply".into(), "apply").with("says", text(&placed.label)),
        Button::Groove => control("control:groove".into(), "groove").with("on", Value::Flag(placed.on)),
        Button::Keep => control("control:keep".into(), "keep"),
        Button::Text(text) => control(
            format!("control:row-{}", text.name()),
            &format!("row {}", text.name().to_lowercase()),
        )
        .with("says", Value::Text(placed.label.clone().into())),
        Button::Colour(colour) => {
            let hex = colour.map_or_else(|| "none".to_owned(), |[r, g, b]| format!("{r:02X}{g:02X}{b:02X}"));
            Anchor::new(format!("colour:{hex}"), "colour", place)
                .with("row_colour", text(&hex))
                .with("on", Value::Flag(placed.on))
        }
        Button::Hit => control("control:mark".into(), "mark").with("on", Value::Flag(placed.on)),
        Button::Starts => control("control:starts".into(), "starts").with("on", Value::Flag(placed.on)),
        Button::RemoveRow => control("control:remove-row".into(), "remove row"),
        Button::NoMap => control("control:no-names".into(), "no names"),
        Button::Map(name) => Anchor::new(format!("map:{name}"), "map", place)
            .with("note_map", text(name))
            .with("on", Value::Flag(placed.on)),
        Button::Item(item) => Anchor::new(format!("item:{}", item.0), "open-item", place)
            .with("open_item", text(&placed.label))
            .with("on", Value::Flag(placed.on)),
        Button::Forget(_) => control("control:forget".into(), "forget"),
        Button::Recall(name) => Anchor::new(format!("preset:{n}"), "preset", place)
            .with("preset", text(name))
            .with("on", Value::Flag(placed.on)),
        // What it says, as text a test or a script can read.
        Button::Readout => {
            let anchor = Anchor::new(format!("readout:{n}"), "readout", place).with("says", text(&placed.label));
            if placed.label.starts_with("Refused: ") {
                return anchor.with("refused", text("true"));
            }
            anchor
        }
    };
    anchor.with("enabled", Value::Flag(placed.enabled))
}

/// What the editor draws that it publishes: the notes on screen, the
/// ruler's marks, each lane's points (counted from how many are before them).
type Drawn<'a> = (
    &'a [roll::Shown],
    &'a [crate::model::measure::Mark],
    &'a [(midi_editor::ShownLane, usize, Vec<lanes::Point>)],
);

/// Where the editor's parts are at a camera: what the geometry is laid
/// out at.
struct Placing {
    cam: Camera,
    keys: f64,
    /// The roll's top.
    roll_y: f64,
    roll: (f64, f64),
    /// In an item of the arrangement: no ruler and no velocities.
    inline: bool,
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

/// The edges found so far, by the page's size.
type Known = std::rc::Rc<std::cell::RefCell<std::collections::HashMap<(u32, u32), (f64, f64)>>>;

/// A note's `@start` and `@end` in the look, by the size it's drawn at:
/// asked of the page once a size, kept for the render.
#[derive(Clone)]
struct Edges {
    pages: ::theme::pages::Pages,
    known: Known,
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
    (notes, marks, lanes_on): Drawn<'_>,
    (item, rows, points_chosen): (ItemId, &RowsAre<'_>, &BTreeSet<midi_item::EventId>),
    bar: &bar::Bar,
    marquee: Option<(At, At)>,
    (others, ahead, lines): (&[Other], f64, Option<&Lines>),
) -> tool::Geometry {
    use tool::{Anchor, Rect, Value};
    let rect = |x: f64, y: f64, w: f64, h: f64| Rect { x, y, w, h };
    let text = |text: &str| Value::Text(text.into());
    let num = |n: f64| Value::Num(n);
    let (cam, (roll_w, roll_h)) = (at.cam, at.roll);
    let keys_w = at.keys;
    let (roll_x, roll_y) = (keys_w, at.roll_y);
    let velocity_y = roll_y + roll_h;
    let lane_y = velocity_y + if at.inline { 0.0 } else { VELOCITY_H };
    // The whole editor, under everything: what the pointer's tool is
    // picked over.
    let mut anchors = vec![Anchor::new(
        "midi-editor",
        pointer::SURFACE,
        rect(
            0.0,
            0.0,
            roll_x + roll_w,
            lane_y + lanes_on.iter().map(|(shown, ..)| shown.height).sum::<f64>(),
        ),
    )];
    // The tool bar.
    for (n, placed) in bar.buttons.iter().enumerate() {
        anchors.push(bar_anchor(n, placed, at.sizes.button_h));
    }
    // The ruler and its beats.
    if !at.inline {
        anchors.push(Anchor::new("ruler", "ruler", rect(roll_x, bar.height, roll_w, RULER_H)).with("roll_ruler", text("true")));
    }
    for mark in marks.iter().filter(|_| !at.inline) {
        let x = roll_x + cam.x_of(mark.ticks);
        let mut anchor = Anchor::new(
            format!("beat:{}.{}", mark.bar, mark.beat),
            "beat",
            rect(x, bar.height, 1.0, RULER_H),
        )
        .inside("ruler")
        .with("roll_beat", text(&format!("{}.{}", mark.bar, mark.beat)));
        if mark.beat == 1 {
            anchor = anchor.with("roll_bar", text(&mark.bar.to_string()));
        }
        anchors.push(anchor);
    }
    // The keys and the rows.
    anchors.push(Anchor::new("keys", "keys", rect(0.0, roll_y, keys_w, roll_h)).with("keys", text("true")));
    anchors.push(Anchor::new("roll", "roll", rect(roll_x, roll_y, roll_w, roll_h)).with("roll", text(&item.0.to_string())));
    for line in (0..rows.len()).rev().map(|line| line as u8) {
        let y = cam.y_of(line);
        if y + cam.row < 0.0 || y > roll_h {
            continue;
        }
        let name = rows.name(line);
        let Some(pitch) = rows.pitch(line) else {
            let folded = matches!(rows.lines.and_then(|lines| lines.get(line)), Some(Line::Group { folded: true, .. }));
            anchors.push(
                Anchor::new(format!("group:{name}"), "row-group", rect(0.0, roll_y + y, keys_w, cam.row))
                    .inside("keys")
                    .with("row_group", text(&name))
                    .with("folded", Value::Flag(folded)),
            );
            continue;
        };
        let chosen = rows.chosen.is_some() && rows.chosen == rows.lines.and_then(|lines| lines.key(line));
        anchors.push(
            Anchor::new(format!("key:{line}"), "key", rect(0.0, roll_y + y, keys_w, cam.row))
                .inside("keys")
                .with("key", num(f64::from(pitch)))
                .with("chosen", Value::Flag(chosen))
                .with("key_name", text(&name)),
        );
        anchors.push(
            Anchor::new(format!("row:{line}"), "roll-row", rect(roll_x, roll_y + y, roll_w, cam.row))
                .inside("roll")
                .with("roll_row", num(f64::from(pitch)))
                .with("key_name", text(&name)),
        );
    }
    // The notes on screen, and their stems.
    if !at.inline {
        anchors.push(
            Anchor::new("velocity", "velocity-lane", rect(roll_x, velocity_y, roll_w, VELOCITY_H)).with("velocity_lane", text("true")),
        );
    }
    for note in notes {
        anchors.push(
            Anchor::new(
                format!("note:{}", note.id.0),
                "note",
                rect(roll_x + note.x, roll_y + note.y, note.w, note.h),
            )
            .with("note", num(note.id.0 as f64))
            .with("note_name", text(&note.name))
            .with("pitch", num(f64::from(note.pitch)))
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
        if at.inline {
            continue;
        }
        let top = lanes::y_of(None, f64::from(note.velocity), VELOCITY_H);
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
    // The lanes, their points, and their names (which open the choice).
    let mut lane_y = lane_y;
    for (n, (shown, before, points)) in lanes_on.iter().enumerate() {
        let id = format!("cc:{n}");
        let name = lanes::lane_name(shown.lane);
        anchors.push(Anchor::new(&*id, "cc-lane", rect(roll_x, lane_y, roll_w, shown.height)).with("cc_lane", text(&name)));
        anchors.push(
            Anchor::new(format!("control:lane:{n}"), "control", rect(0.0, lane_y, keys_w, shown.height)).with("control", text("lane")),
        );
        anchors
            .push(Anchor::new(format!("lane-top:{n}"), "lane-top", rect(roll_x, lane_y - 2.0, roll_w, 4.0)).with("lane_top", text(&name)));
        for (n, point) in points.iter().enumerate() {
            let (x, y) = (
                roll_x + cam.x_of(point.at as f64),
                lane_y + lanes::y_of(Some(shown.lane), point.value, shown.height),
            );
            anchors.push(
                Anchor::new(
                    format!("point:{}", point.id.0),
                    "point",
                    rect(
                        x - (at.sizes.point.0 / 2.0).floor(),
                        y - (at.sizes.point.1 / 2.0).floor(),
                        at.sizes.point.0,
                        at.sizes.point.1,
                    ),
                )
                .inside(&*id)
                .with("point", num(point.id.0 as f64))
                .with("point_index", num((before + n + 1) as f64))
                .with("value", num(point.value))
                .with("point_selected", Value::Flag(points_chosen.contains(&point.id))),
            );
        }
        lane_y += shown.height;
    }
    if let Some((from, to)) = marquee {
        let (x0, x1) = (cam.x_of(from.ticks.min(to.ticks) as f64), cam.x_of(from.ticks.max(to.ticks) as f64));
        let (y0, y1) = (cam.y_of(from.pitch.max(to.pitch)), cam.y_of(from.pitch.min(to.pitch)) + cam.row);
        anchors.push(Anchor::new("marquee", "marquee", rect(roll_x + x0, roll_y + y0, x1 - x0, y1 - y0)).with("marquee", text("true")));
    }
    for other in others {
        for note in notes.iter().map(|note| note.id).filter(|id| other.notes.contains(id)) {
            let Some(at) = anchors.iter().find(|anchor| anchor.id == format!("note:{}", note.0)) else {
                continue;
            };
            let held = Anchor::new(format!("held:{}:{}", other.name, note.0), "held", at.rect)
                .with("presence", text("note"))
                .with("person", text(&other.name));
            anchors.push(held);
        }
        for (n, draft) in other.drafts.iter().enumerate() {
            let Some(line) = line_of(lines, draft.pitch) else { continue };
            let start = draft.start as f64 + ahead;
            let (x0, x1) = (cam.x_of(start), cam.x_of(start + draft.length as f64));
            if x1 < 0.0 || x0 > roll_w {
                continue;
            }
            let on = rect(roll_x + x0, roll_y + cam.y_of(line), x1 - x0, cam.row);
            anchors.push(
                Anchor::new(format!("draft:{}:{n}", other.name), "draft", on)
                    .with("presence", text("draft"))
                    .with("person", text(&other.name))
                    .with("draft_pitch", num(f64::from(draft.pitch)))
                    .with("draft_start", num(draft.start as f64))
                    .with("draft_length", num(draft.length as f64)),
            );
        }
        let Some(ticks) = other.ticks else { continue };
        let x = roll_x + cam.x_of(ticks + ahead);
        anchors.push(
            Anchor::new(format!("pointer:{}", other.name), "pointer", rect(x, roll_y, 1.0, roll_h))
                .with("pointer", text(&other.name))
                .with("in_hand", text(other.tool.as_deref().unwrap_or("Point")))
                .with("presence", text("pointer"))
                .with("person", text(&other.name)),
        );
    }
    let width = roll_x + roll_w;
    // Content ticks across the roll: what a time is placed by (`remote`).
    let ticks = tool::Axis {
        along: tool::Along::X,
        unit: "ticks".into(),
        points: vec![
            (roll_x, cam.ticks_at(0.0)),
            (roll_x + roll_w.max(1.0), cam.ticks_at(roll_w.max(1.0))),
        ],
    };
    tool::Geometry {
        view: "midi-editor".into(),
        revision: 0,
        size: (width, lane_y),
        visible: rect(0.0, 0.0, width, lane_y),
        anchors,
        axes: vec![ticks],
    }
}
