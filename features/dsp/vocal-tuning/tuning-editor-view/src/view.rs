//! The editor on screen: its bar, the keys, the painted notes and the one
//! surface every gesture lands on.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use audio_editor::Side;
use audio_editor_canvas::{Aim, Held, Layered, Live, Marquee, Meter, Over, Painter, RULER};
use audio_editor_view::model::playing;
use audio_editor_view::model::touch::{Fingers, Touched};
use audio_editor_view::{Gap, Stores, Strip, button_of, held_of, icon, turned};
use audio_item::comp;
use components::Press;
use dioxus::prelude::*;
use item::{Item, ItemAction, ItemId};
use media::MediaId;
use project::{ProjectState, lanes::Owner};
use theme::Look;
use theme::pages::paint_of;
use tool::{Anchor, Geometry, Point, Rect, Value as Said};
use tool_host::host::{Effects, Host, Preview, Raw};
use tuning_editor::{
    Act, Camera, Does, Extent, Hand, Picked, Scene, SceneRef, Sung, Take, ToGrid, TuningKey, TuningTool, TuningView, applied, blobs,
    gesture, range,
};
use vocal_tuning::{Note, Scale, ScaleKind, TuningAction};

use crate::Edit;
use crate::bar::{self, BAR, Field, ScaleChoice, Tools, Turning, Value, Values};
use crate::paint::{self, Inks, KEYS, Score};
use crate::remote::{Served, TuningRemote};

/// The ruler and the waveform under it.
const STRIP: f64 = RULER + 46.0;
/// A mouse event this soon after a finger is that finger's, said again.
const ECHO: std::time::Duration = std::time::Duration::from_millis(700);
/// Pixels a semitone, turning the picked note's pitch in the bar: a cent each.
const TURN: f64 = 100.0;

/// What's sung in each recording of one song, as it comes from the engine.
/// Another song may have a recording by the same name (`Media/Lead.wav`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Heard {
    song: u64,
    sung: HashMap<MediaId, Rc<Sung>>,
}

impl Heard {
    /// Nothing yet, of the song that's the window's `song`th.
    #[must_use]
    pub fn of(song: u64) -> Heard {
        Heard {
            song,
            sung: HashMap::new(),
        }
    }

    /// Which song it's of.
    #[must_use]
    pub fn song(&self) -> u64 {
        self.song
    }

    /// What's sung in `source`, asked for in `song`; an answer that comes
    /// after another song was opened is let go.
    pub fn take_in(&mut self, song: u64, source: MediaId, sung: Rc<Sung>) {
        if song == self.song {
            self.sung.insert(source, sung);
        }
    }

    #[must_use]
    pub fn get(&self, source: &MediaId) -> Option<&Rc<Sung>> {
        self.sung.get(source)
    }
}

/// The voice opened: what plays on the selected item's track.
#[derive(Clone, PartialEq)]
struct Opened {
    name: String,
    ink: peniko::Color,
    items: Rc<Vec<Item>>,
    /// Those of them whose notes are the item's: an item with several takes
    /// comped within it has the notes of the one heard longest.
    tuned: Rc<Vec<Item>>,
}

/// The fields of the take heard in an item.
fn heard_in<'p>(project: &'p ProjectState, item: &'p Item) -> &'p item::KindData {
    comp::played_data(item, project.compings.get(Owner::Item(item.id)))
}

fn opened(project: &ProjectState, selected: &[ItemId], look: &Look) -> Option<Opened> {
    let item = selected
        .iter()
        .find_map(|id| project.items.get(*id).filter(|item| item.kind == audio_item::KIND))?;
    let color = project.mixer.look(item.track).color.map(|rgb| theme::Color {
        r: (rgb >> 16) as u8,
        g: (rgb >> 8) as u8,
        b: rgb as u8,
        a: 255,
    });
    let items = Rc::new(playing(project, item.track, Side::Playing));
    let own = |piece: &Item| {
        let item = project.items.get(piece.id);
        item.is_none_or(|item| item.takes.is_empty() || *heard_in(project, item) == piece.data)
    };
    let tuned = match items.iter().all(own) {
        true => items.clone(),
        false => Rc::new(items.iter().filter(|piece| own(piece)).cloned().collect()),
    };
    Some(Opened {
        name: project.tracks.get(item.track).map(|track| track.name.clone()).unwrap_or_default(),
        ink: paint_of(look.track(color)),
        items,
        tuned,
    })
}

fn inks(look: &Look, voice: peniko::Color) -> Inks {
    let (chrome, midi) = (&look.chrome, &look.midi);
    Inks {
        ground: paint_of(chrome.surface_deep),
        row: paint_of(midi.row_white),
        outside: paint_of(midi.row_black),
        rule: paint_of(midi.grid_sub),
        bar: paint_of(midi.grid_beat),
        text: paint_of(chrome.text_bright),
        text_dim: paint_of(chrome.text_dim),
        accent: paint_of(chrome.accent),
        caution: paint_of(look.meters.warn),
        voice,
    }
}

/// Each take's curve as its notes ask for it.
fn asked(take: &Take) -> Rc<Vec<f32>> {
    let (Some(sung), Some(tuning)) = (&take.sung, &take.tuning) else {
        return Rc::default();
    };
    Rc::new(vocal_tuning_dsp::asked_curve(&sung.pitch, &tuning.notes))
}

/// Each take's curve, as it's asked to be sung.
type Curves = Vec<Rc<Vec<f32>>>;

/// `takes` with `actions` done to them, and the curves of those changed.
pub(crate) fn with(takes: &[Take], curves: &[Rc<Vec<f32>>], actions: &[TuningAction]) -> Option<(Vec<Take>, Curves)> {
    let changed = applied(takes, actions).ok()?;
    let (mut takes, mut curves) = (takes.to_vec(), curves.to_vec());
    for (id, tuning) in changed {
        // Every piece of it that's heard, comped with other takes.
        for (take, curve) in takes.iter_mut().zip(&mut curves).filter(|(take, _)| take.item == id) {
            take.tuning = Some(tuning.clone());
            *curve = asked(take);
        }
    }
    Some((takes, curves))
}

/// The stretch being auditioned: played once the playhead has come to it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Audition {
    from: f64,
    to: f64,
    begun: bool,
}

/// The note editor of the selected audio item's track.
#[component]
pub fn TuningEditor(
    project: ReadSignal<ProjectState>,
    selected: ReadSignal<Vec<ItemId>>,
    view: ReadSignal<TuningView>,
    /// The arrangement's grid, quarter notes a line; none, by the zoom.
    grid: ReadSignal<Option<f64>>,
    /// Seconds.
    playhead: ReadSignal<f32>,
    playing_now: ReadSignal<bool>,
    heard: ReadSignal<Heard>,
    /// The engine is hearing something it was asked to.
    hearing: ReadSignal<bool>,
    #[props(default)] stores: Option<Stores>,
    execute: Callback<Edit>,
    #[props(default)] meter: Option<Meter>,
    #[props(default)] remote: Option<TuningRemote>,
) -> Element {
    let look = theme::current::use_look();
    let voice = {
        let look = look.clone();
        use_memo(move || opened(&project.read(), &selected.read(), &look))
    };
    let items = use_memo(move || voice.read().as_ref().map(|voice| voice.items.clone()).unwrap_or_default());
    let tempo = use_memo(move || Rc::new(project.read().tempo.clone()));
    let takes = use_memo(move || {
        let heard = heard.read();
        let voice = voice.read();
        let tuned = voice.iter().flat_map(|voice| voice.tuned.iter());
        Rc::new(
            tuned
                .filter_map(|item| Take::of(item, |source| heard.get(source).cloned()))
                .collect::<Vec<Take>>(),
        )
    });
    let curves = use_memo(move || takes.read().iter().map(asked).collect::<Vec<_>>());
    // The song's key where the voice's first item is.
    let song = use_memo(move || {
        let at = items.read().first().map_or(0.0, |item| item.position);
        project
            .read()
            .key
            .key_at(at)
            .map(|key| Scale::new(key.root, if key.minor { ScaleKind::Minor } else { ScaleKind::Major }))
    });
    let scale: Memo<Scale> = use_memo(move || view.read().scale_for(&takes.read(), song()));
    let notes = use_memo(move || Rc::new(blobs(&takes.read(), &view.read().snap(scale()))));
    let mut picked = use_signal(Picked::new);

    let aim: Held<Option<Camera>> = use_hook(Held::default);
    let strip: Aim = use_hook(Held::default);
    let live: Held<Live> = use_hook(Held::default);
    let score: Held<Option<Rc<Score>>> = use_hook(Held::default);
    let rows: Held<usize> = use_hook(Held::default);
    let scene: SceneRef = use_hook(Rc::default);
    // The actions a held gesture would make, drawn and not yet done.
    let previewed: Rc<RefCell<Vec<TuningAction>>> = use_hook(Rc::default);
    let said = use_signal(|| None::<(f64, f64, Rc<str>)>);
    let mut turning = use_signal(|| None::<Turning>);
    // The picked note as a held gesture has it.
    let mut turned_note = use_signal(|| None::<Note>);
    let host = use_hook(|| {
        Rc::new(RefCell::new(Host::new(
            vec![Box::new(Hand::new(scene.clone())) as Box<dyn tool::Tool<Action = Act>>],
            tuning_editor::profile(),
        )))
    });
    let mut size = use_signal(|| (0.0f64, 0.0f64));
    let fitted = use_hook(|| Rc::new(RefCell::new(None::<Vec<ItemId>>)));

    // The one way the camera moves.
    let turn = {
        let (aim, strip, scene) = (aim.clone(), strip.clone(), scene.clone());
        use_callback(move |camera: Camera| {
            scene.borrow_mut().camera = Some(camera);
            aim.change(|held| *held = Some(camera));
            strip.change(|held| {
                *held = Some(audio_editor::Camera {
                    from: camera.from,
                    zoom: camera.zoom,
                    top: 0.0,
                    lane: STRIP - RULER,
                    gain: 1.0,
                })
            });
        })
    };

    // ── what's drawn ────────────────────────────────────────────────────
    let ink = voice.read().as_ref().map_or(peniko::Color::WHITE, |voice| voice.ink);
    let draw = {
        let (score, previewed, look) = (score.clone(), previewed.clone(), look.clone());
        use_callback(move |()| {
            let ink = voice.peek().as_ref().map_or(peniko::Color::WHITE, |voice| voice.ink);
            let (base, held) = (takes.peek(), previewed.borrow());
            let (takes, asked, blobs) = match (!held.is_empty()).then(|| with(&base, &curves.peek(), &held)).flatten() {
                Some((takes, asked)) => {
                    let blobs = blobs(&takes, &view.peek().snap(*scale.peek()));
                    (Rc::new(takes), asked, Rc::new(blobs))
                }
                None => (base.clone(), curves.peek().clone(), notes.peek().clone()),
            };
            let next = Score {
                inks: inks(&look, ink),
                tempo: tempo.peek().clone(),
                grid: *grid.peek(),
                scale: *scale.peek(),
                takes,
                asked,
                blobs,
                picked: picked.peek().clone(),
            };
            score.set(Some(Rc::new(next)));
        })
    };
    rows.change(|rows| *rows = 0);
    live.change(|live| live.inks = Some(strip_inks(&look)));
    if voice.read().is_some() {
        let (takes, notes) = (takes.read(), notes.read());
        // Read, so a change of any draws again.
        let _ = (curves.read(), tempo.read(), grid.read(), picked.read(), scale());
        draw.call(());
        let (width, height) = size();
        let looked = {
            let mut scene = scene.borrow_mut();
            scene.head = STRIP;
            scene.takes = takes.clone();
            scene.blobs = notes.clone();
            scene.picked = picked
                .read()
                .iter()
                .filter(|key| notes.iter().any(|blob| blob.key == **key))
                .copied()
                .collect();
            let view = view.read();
            scene.tool = view.tool;
            scene.snaps = view.snaps.then(&*scale);
            (width > 0.0 && height > STRIP && !takes.is_empty()).then(|| {
                let across = |of: fn(&Take) -> f64, pick: fn(f64, f64) -> f64| takes.iter().map(of).reduce(pick).unwrap_or(0.0);
                // A voice's middle octaves until its notes are known.
                let (low, high) = range(&notes).unwrap_or((48.0, 72.0));
                let extent = Extent {
                    width,
                    height: height - STRIP,
                    start: across(|take| take.from, f64::min).min(0.0),
                    end: across(|take| take.to, f64::max),
                    low,
                    high,
                };
                scene.extent = Some(extent);
                let shown: Vec<ItemId> = takes.iter().map(|take| take.item).collect();
                let kept = scene
                    .camera
                    .filter(|_| fitted.borrow().as_ref() == Some(&shown) && !notes.is_empty());
                let camera = kept.map_or_else(|| opening(&takes, &notes, &selected.peek(), &extent), |camera| camera.held(&extent));
                // Fitted again once there are notes to fit to.
                *fitted.borrow_mut() = (!notes.is_empty()).then_some(shown);
                camera
            })
        };
        if let Some(camera) = looked {
            turn.call(camera);
        }
    }

    // Another take of an item playing: its notes have the same numbers, and
    // aren't the ones picked.
    let playing = use_hook(|| Rc::new(RefCell::new(HashMap::<ItemId, MediaId>::new())));
    use_effect(move || {
        let now: HashMap<ItemId, MediaId> = takes.read().iter().map(|take| (take.item, take.source.clone())).collect();
        let was = playing.replace(now.clone());
        let same = |item: &ItemId| was.get(item).zip(now.get(item)).is_none_or(|(was, now)| was == now);
        let kept: Picked = picked.peek().iter().filter(|key| same(&key.item)).copied().collect();
        if kept != *picked.peek() {
            picked.set(kept);
        }
    });

    // The curves not here yet, asked for once each.
    let wanted = use_hook(|| Rc::new(RefCell::new((0, HashSet::<MediaId>::new()))));
    use_effect(move || {
        let song = heard.read().song();
        if wanted.borrow().0 != song {
            wanted.replace((song, HashSet::new()));
        }
        for take in takes.read().iter().filter(|take| take.tuning.is_some() && take.sung.is_none()) {
            if wanted.borrow_mut().1.insert(take.source.clone()) {
                execute.call(Edit::Sung(take.item));
            }
        }
    });

    // The playhead, moved on the canvas alone; its page turned while it
    // plays; an audition stopped where it ends.
    let auditioned = use_hook(|| Rc::new(Cell::new(None::<Audition>)));
    {
        let (live, scene, auditioned) = (live.clone(), scene.clone(), auditioned.clone());
        use_effect(move || {
            let at = f64::from(playhead());
            live.change(|live| live.playhead = at);
            if let Some(now) = auditioned.get() {
                if now.begun && (at >= now.to || at < now.from - 0.1) {
                    auditioned.set(None);
                    live.change(|live| live.looped = None);
                    if at >= now.to {
                        execute.call(Edit::Stop);
                        execute.call(Edit::Seek(now.from));
                    }
                } else if !now.begun && (now.from - 0.1..now.to).contains(&at) && playing_now() {
                    auditioned.set(Some(Audition { begun: true, ..now }));
                }
                return;
            }
            let looks = scene.borrow().looks();
            if playing_now()
                && view.peek().follows
                && let Some((camera, extent)) = looks
            {
                let next = camera.showing(at, &extent);
                if next != camera {
                    turn.call(next);
                }
            }
        });
    }

    // ── what each gesture does ──────────────────────────────────────────
    // The actions done, as one step on the document.
    let tune = use_callback(move |actions: Vec<TuningAction>| {
        if actions.is_empty() {
            return;
        }
        let takes = takes.peek().clone();
        match applied(&takes, &actions) {
            Ok(changed) => {
                // Let go before the edit is made: that writes the project.
                let project = project.peek();
                let edits: Vec<ItemAction> = changed
                    .into_iter()
                    .filter(|(id, tuning)| takes.iter().any(|take| take.item == *id && take.tuning.as_ref() != Some(tuning)))
                    .filter_map(|(id, tuning)| {
                        let item = project.items.get(id)?;
                        let data = tuning.write_into(heard_in(&project, item));
                        Some(comp::with_data(item, project.compings.get(Owner::Item(id)), data))
                    })
                    .collect();
                drop(project);
                if !edits.is_empty() {
                    execute.call(Edit::Items(edits));
                }
            }
            Err(why) => execute.call(Edit::Refused(why.to_string())),
        }
    });
    let mut pick = move |next: Picked| {
        if *picked.peek() != next {
            picked.set(next);
        }
    };
    // What a held gesture would do, drawn.
    let preview = {
        let previewed = previewed.clone();
        use_callback(move |actions: Vec<TuningAction>| {
            if previewed.borrow().is_empty() && actions.is_empty() {
                return;
            }
            let first = picked.peek().first().copied();
            let shown = first.filter(|_| !actions.is_empty()).and_then(|key| {
                let changed = applied(&takes.peek(), &actions).ok()?;
                changed.iter().find(|(item, _)| *item == key.item)?.1.note(key.note).copied()
            });
            previewed.replace(actions);
            draw.call(());
            if *turned_note.peek() != shown {
                turned_note.set(shown);
            }
        })
    };
    let does: Rc<dyn Fn(Effects<Act>, Point)> = {
        let (live, scene) = (live.clone(), scene.clone());
        Rc::new(move |effects: Effects<Act>, at: Point| {
            let (mut pick, mut said) = (pick, said);
            let (mut swept, mut line) = (None, None);
            match effects.preview {
                Preview::Keep => {}
                Preview::Show { actions, readout } => {
                    let mut held = Vec::new();
                    for act in actions {
                        match act {
                            Act::Look(camera) => turn.call(camera),
                            Act::Tune(actions) => held = actions,
                            Act::Pick(next) => pick(next),
                            Act::Sweep(box_) => swept = Some(box_),
                            Act::Seek(at) => line = Some((at, None)),
                        }
                    }
                    preview.call(held);
                    said.set(readout.filter(|said| !said.is_empty()).map(|said| (at.x, at.y, Rc::from(said))));
                    let camera = scene.borrow().camera;
                    let marquee = swept.zip(camera).map(|(swept, camera)| Marquee {
                        from: camera.time_at(swept.x),
                        to: camera.time_at(swept.x + swept.w),
                        top: swept.y - RULER,
                        bottom: swept.y + swept.h - RULER,
                    });
                    live.change(|live| (live.marquee, live.line) = (marquee, line));
                }
                Preview::Clear => {
                    preview.call(Vec::new());
                    if said.peek().is_some() {
                        said.set(None);
                    }
                    live.change(|live| (live.marquee, live.line) = (None, None));
                }
            }
            for act in effects.commit {
                match act {
                    Act::Look(camera) => turn.call(camera),
                    Act::Tune(actions) => tune.call(actions),
                    Act::Pick(next) => pick(next),
                    Act::Sweep(_) => {}
                    Act::Seek(at) => execute.call(Edit::Seek(at)),
                }
            }
        })
    };
    let cursor = use_signal(|| "default".to_owned());
    // Whether a gesture is on.
    let holding = use_hook(|| Rc::new(Cell::new(false)));
    let feed: Rc<dyn Fn(&Raw)> = {
        let holding = holding.clone();
        Rc::new(move |raw: &Raw| {
            let at = match raw {
                Raw::Down { at, .. } | Raw::Move { at, .. } | Raw::Up { at, .. } | Raw::Wheel { at, .. } => *at,
                Raw::Key { .. } => Point { x: 0.0, y: 0.0 },
            };
            let mut effects = host.borrow_mut().input(&tuning_editor::geometry(STRIP, *size.peek()), raw);
            holding.set(effects.holding.is_some());
            if let Some(next) = effects.cursor.take()
                && *cursor.peek() != next
            {
                let mut cursor = cursor;
                cursor.set(next);
            }
            does(effects, at);
        })
    };
    let press_key = {
        let (scene, live, auditioned, feed, holding) = (scene.clone(), live.clone(), auditioned.clone(), feed.clone(), holding.clone());
        use_callback(move |key: TuningKey| {
            // Escape lets go of what's held before it lets go of the notes.
            if key == TuningKey::PickNone && holding.get() {
                return feed(&Raw::Key {
                    name: "Escape".into(),
                    held: tool::Held::NONE,
                });
            }
            let (scale, snap) = (*scale.peek(), view.peek().snap(*scale.peek()));
            let (tempo, step) = (tempo.peek().clone(), *grid.peek());
            let zoom = scene.borrow().camera.map_or(0.0, |camera| camera.zoom);
            let to_grid = ToGrid {
                nearest: &|at| crate::grid::nearest(&tempo, step, zoom, at),
                strength: view.peek().timing,
            };
            let done = tuning_editor::press(&scene.borrow(), key, f64::from(*playhead.peek()), scale, snap, to_grid);
            match done {
                Does::Nothing => {}
                Does::Act(Act::Look(camera)) => turn.call(camera),
                Does::Act(Act::Tune(actions)) => tune.call(actions),
                Does::Act(Act::Pick(next)) => pick(next),
                Does::Act(Act::Seek(at)) => execute.call(Edit::Seek(at)),
                Does::Act(Act::Sweep(_)) => {}
                Does::Show(next, camera) => {
                    pick(next);
                    turn.call(camera);
                }
                Does::Audition(from, to) => {
                    auditioned.set(Some(Audition { from, to, begun: false }));
                    live.change(|live| live.looped = Some((from, to)));
                    execute.call(Edit::Seek(from));
                    if !*playing_now.peek() {
                        execute.call(Edit::Play);
                    }
                }
                Does::Tool(tool) => {
                    // Copied out first: the answer writes what's read here.
                    let now = *view.peek();
                    execute.call(Edit::View(TuningView { tool, ..now }));
                }
            }
        })
    };
    let serving = use_hook(|| Rc::new(RefCell::new(None::<Rc<Served>>)));
    if let Some(remote) = &remote {
        let served = Rc::new(Served {
            key: Box::new(move |key| press_key.call(key)),
            geometry: {
                let scene = scene.clone();
                Box::new(move || published(&scene.borrow(), *size.peek()))
            },
            feed: {
                let feed = feed.clone();
                Box::new(move |raw| feed(raw))
            },
            sized: Box::new(move |now| {
                let mut size = size;
                size.set(now);
            }),
        });
        remote.serve(served.clone());
        *serving.borrow_mut() = Some(served);
    }
    let served_by = remote.clone();
    use_drop(move || {
        if let (Some(remote), Some(served)) = (&served_by, serving.borrow().as_ref()) {
            remote.leave(served);
        }
    });

    // ── a value turned in the bar ───────────────────────────────────────
    let turned_by = {
        let scene = scene.clone();
        move |value: Value, up: f64| -> Vec<TuningAction> {
            let scene = scene.borrow();
            let Value::Note(tool) = value else { return Vec::new() };
            let first = scene
                .blobs
                .iter()
                .find(|blob| scene.picked.first() == Some(&blob.key))
                .map(|blob| blob.note);
            match (tool, first) {
                (TuningTool::Main, Some(first)) => gesture::pitched(&scene.takes, &scene.picked, &first, up / TURN, None),
                _ => gesture::valued(&scene.takes, &scene.picked, tool, up),
            }
        }
    };
    let turned_on = {
        let turned_by = turned_by.clone();
        move |event: MouseEvent| {
            let Some(held) = *turning.peek() else { return };
            let y = event.client_coordinates().y;
            if !matches!(held.value, Value::Note(_)) {
                let now = *view.peek();
                turning.set(Some(Turning {
                    from: y,
                    up: held.up + 1.0,
                    ..held
                }));
                let turned = |was: f64| (was + (held.from - y) / 150.0).clamp(0.0, 1.0);
                execute.call(Edit::View(match held.value {
                    Value::Timing => TuningView {
                        timing: turned(now.timing),
                        ..now
                    },
                    _ => TuningView {
                        strength: turned(now.strength),
                        ..now
                    },
                }));
                return;
            }
            // Shift turns it a tenth as far.
            let up = (held.from - y) * if event.modifiers().shift() { 0.1 } else { 1.0 };
            turning.set(Some(Turning { up, ..held }));
            preview.call(turned_by(held.value, up));
        }
    };
    let turned_off = move |_: MouseEvent| {
        let Some(held) = turning.take() else { return };
        preview.call(Vec::new());
        if held.up != 0.0 {
            tune.call(turned_by(held.value, held.up));
        }
    };
    let (typed, put_back) = {
        let (typing, putting) = (scene.clone(), scene.clone());
        (
            use_callback(move |(tool, text): (TuningTool, String)| {
                let actions = {
                    let scene = typing.borrow();
                    gesture::typed(&scene.takes, &scene.picked, tool, &text)
                };
                actions.map(|actions| tune.call(actions)).is_some()
            }),
            use_callback(move |tool: TuningTool| {
                let actions = {
                    let scene = putting.borrow();
                    let first = scene.blobs.iter().find(|blob| scene.picked.first() == Some(&blob.key));
                    first
                        .map(|first| gesture::put_back(&scene.takes, &scene.picked, tool, gesture::Part::Body, first))
                        .unwrap_or_default()
                };
                tune.call(actions);
            }),
        )
    };
    let shown_note = use_memo(move || {
        turned_note().or_else(|| {
            let (picked, notes) = (picked.read(), notes.read());
            picked
                .iter()
                .find_map(|key| notes.iter().find(|blob| blob.key == *key))
                .map(|blob| blob.note)
        })
    });

    // ── the pointer and fingers ─────────────────────────────────────────
    let corner = use_hook(|| Rc::new(Cell::new((0.0f64, 0.0f64))));
    let fingered = use_hook(|| Rc::new(Cell::new(None::<web_time::Instant>)));
    let mouse = {
        let (feed, corner, fingered) = (feed.clone(), corner, fingered.clone());
        Rc::new(
            move |event: &MouseEvent, found: bool, raw: &dyn Fn(Point, tool::Held) -> Option<Raw>| {
                if fingered.get().is_some_and(|at| at.elapsed() < ECHO) || turning.peek().is_some() {
                    return;
                }
                let (on, client) = (event.element_coordinates(), event.client_coordinates());
                if found {
                    corner.set((client.x - on.x, client.y - on.y));
                }
                let (left, top) = corner.get();
                if let Some(raw) = raw(
                    Point {
                        x: client.x - left,
                        y: client.y - top,
                    },
                    held_of(event.modifiers()),
                ) {
                    feed(&raw);
                }
            },
        )
    };
    let pressed = |clicks: u8| {
        let mouse = mouse.clone();
        move |event: MouseEvent| {
            let button = button_of(event.trigger_button());
            mouse(&event, true, &|at, held| {
                button.map(|button| Raw::Down { at, held, button, clicks })
            });
            // A double click comes after both have been let go.
            if clicks > 1 {
                mouse(&event, true, &|at, held| Some(Raw::Up { at, held }));
            }
        }
    };
    let (moved, let_go) = (mouse.clone(), mouse.clone());
    let wheeled = {
        let feed = feed.clone();
        move |event: WheelEvent| {
            event.prevent_default();
            let on = event.element_coordinates();
            let (across, lines) = turned(event.delta());
            feed(&Raw::Wheel {
                at: Point { x: on.x, y: on.y },
                lines,
                across,
                held: held_of(event.modifiers()),
            });
        }
    };
    // A finger on a note is the pointer; anywhere else one pans, two pinch
    // and a tap is a click.
    let fingers = use_hook(|| Rc::new(RefCell::new(Fingers::default())));
    let began = use_hook(web_time::Instant::now);
    let clock = move || began.elapsed().as_secs_f64() * 1000.0;
    let noted = use_hook(|| Rc::new(Cell::new(None::<i32>)));
    let touched: Rc<dyn Fn(Touched)> = {
        let (scene, feed) = (scene.clone(), feed.clone());
        Rc::new(move |touched: Touched| {
            let Some((camera, extent)) = scene.borrow().looks() else { return };
            match touched {
                // A finger on a note never gets here, so nothing's carried.
                Touched::Nothing | Touched::Carry { .. } | Touched::Drop(_) | Touched::Dropped => {}
                Touched::Tap((x, y)) | Touched::Long((x, y)) => {
                    let (at, held) = (Point { x, y }, tool::Held::NONE);
                    feed(&Raw::Down {
                        at,
                        held,
                        button: tool::Button::Left,
                        clicks: 1,
                    });
                    feed(&Raw::Up { at, held });
                }
                Touched::Pan(x, y) => turn.call(camera.scrolled(-x, -y, &extent)),
                Touched::Pinch { across, down, at, by } => {
                    turn.call(
                        camera
                            .zoomed(across, at.0, &extent)
                            .rows_zoomed(down, at.1 - STRIP, &extent)
                            .scrolled(-by.0, -by.1, &extent),
                    );
                }
            }
        })
    };
    let finger = |phase: Phase| {
        let (fingers, touched, fingered, noted) = (fingers.clone(), touched.clone(), fingered.clone(), noted.clone());
        let (scene, feed) = (scene.clone(), feed.clone());
        move |event: PointerEvent| {
            if event.pointer_type() != "touch" {
                return;
            }
            event.prevent_default();
            fingered.set(Some(web_time::Instant::now()));
            let (id, on) = (event.pointer_id(), event.element_coordinates());
            let (at, held) = (Point { x: on.x, y: on.y }, tool::Held::NONE);
            if phase == Phase::Down && noted.get().is_none() && on.y >= STRIP && scene.borrow().at(on.x, on.y - STRIP).is_some() {
                noted.set(Some(id));
                return feed(&Raw::Down {
                    at,
                    held,
                    button: tool::Button::Left,
                    clicks: 1,
                });
            }
            if noted.get().is_some() {
                // Another finger while a note is held does nothing.
                if noted.get() != Some(id) {
                    return;
                }
                if phase != Phase::Move {
                    noted.set(None);
                }
                return match phase {
                    Phase::Down => {}
                    Phase::Move => feed(&Raw::Move { at, held }),
                    Phase::Up => feed(&Raw::Up { at, held }),
                    Phase::Gone => feed(&Raw::Key {
                        name: "Escape".into(),
                        held,
                    }),
                };
            }
            let asked = {
                let mut fingers = fingers.borrow_mut();
                match phase {
                    Phase::Down => fingers.press(id, (on.x, on.y), clock(), false),
                    Phase::Move => fingers.slide(id, (on.x, on.y)),
                    Phase::Up => fingers.lift(id, (on.x, on.y), clock()),
                    Phase::Gone => {
                        fingers.gone();
                        Touched::Nothing
                    }
                }
            };
            touched(asked);
        }
    };

    // ── the page ────────────────────────────────────────────────────────
    let chrome = &look.chrome;
    let Some(name) = voice.read().as_ref().map(|voice| voice.name.clone()) else {
        return rsx! {
            div { "data-tuning-editor": "none", style: "flex:1 1 0; align-self:stretch; background:{chrome.surface_sunken.css()};" }
        };
    };
    let now = *view.read();
    let set = move |view: TuningView| execute.call(Edit::View(view));
    let unheard: Vec<ItemId> = takes
        .read()
        .iter()
        .filter(|take| take.tuning.is_none())
        .map(|take| take.item)
        .collect();
    let any = takes.read().iter().any(|take| take.tuning.is_some());
    let bypassed = takes
        .read()
        .iter()
        .filter_map(|take| take.tuning.as_ref())
        .all(|tuning| tuning.bypass);
    let doubtful = notes.read().iter().filter(|blob| blob.doubt.is_some()).count();
    let some = !picked.read().is_empty();
    let find = {
        let unheard = unheard.clone();
        move |()| execute.call(Edit::Hear(unheard.clone()))
    };
    let find_again = find.clone();
    let notes_painter = use_hook(|| {
        let (score, aim) = (score.clone(), aim.clone());
        let (stamped, looked) = (score.clone(), aim.clone());
        Painter {
            stamp: Rc::new(move || stamped.version() << 32 | looked.version()),
            paint: Rc::new(move |size, at, canvas| {
                if let (Some(score), Some(camera)) = (score.with(Clone::clone), aim.with(|camera| *camera)) {
                    paint::paint(&score, &camera, size, at, canvas);
                }
            }),
        }
    });
    let keys_painter = use_hook(|| {
        let (score, aim) = (score.clone(), aim.clone());
        let (stamped, looked) = (score.clone(), aim.clone());
        Painter {
            stamp: Rc::new(move || stamped.version() << 32 | looked.version()),
            paint: Rc::new(move |size, at, canvas| {
                if let (Some(score), Some(camera)) = (score.with(Clone::clone), aim.with(|camera| *camera)) {
                    paint::paint_keys(&camera, score.scale, &score.inks, size, at, canvas);
                }
            }),
        }
    });
    rsx! {
        div {
            "data-tuning-editor": "{name}",
            tabindex: "0",
            style: "position:relative; flex:1 1 0; align-self:stretch; min-width:0; min-height:0; overflow:hidden; outline:none; user-select:none; \
                    display:flex; flex-direction:column; background:{chrome.surface_sunken.css()};",
            onmousemove: turned_on,
            onmouseup: turned_off,
            div {
                style: "flex:none; min-height:{BAR}px; padding:0 8px; display:flex; flex-wrap:wrap; align-items:center; gap:2px; border-bottom:1px solid {chrome.border.css()};",
                div { "data-voice-name": "{name}", style: "flex:none; padding:0 10px 0 4px; max-width:220px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:13px; font-weight:600; color:{chrome.text_bright.css()};", "{name}" }
                Press { name: "Audio", word: "Audio", onpress: move |()| set(TuningView { open: false, ..now }) }
                Press { name: "Notes", word: "Notes", on: true, onpress: |()| {} }
                Gap {}
                if any {
                    Tools { tool: now.tool, ontool: move |tool| set(TuningView { tool, ..now }) }
                    ScaleChoice { scale: scale(), own: now.scale.is_none(), song: song().is_some(), onscale: move |scale| set(TuningView { scale, ..now }) }
                    Press { name: "Drag to the scale", icon: MAGNET, on: now.snaps, onpress: move |()| set(TuningView { snaps: !now.snaps, ..now }) }
                    Field {
                        value: Value::Strength,
                        said: "{now.strength * 100.0:.0} %",
                        turning,
                        ontype: move |text: String| bar::percent(&text).map(|strength| set(TuningView { strength, ..now })).is_some(),
                        onback: move |()| set(TuningView { strength: TuningView::default().strength, ..now }),
                    }
                    Press { name: "Snap", word: "Snap", onpress: move |()| press_key.call(TuningKey::Snap) }
                    Field {
                        value: Value::Timing,
                        said: "{now.timing * 100.0:.0} %",
                        turning,
                        ontype: move |text: String| bar::percent(&text).map(|timing| set(TuningView { timing, ..now })).is_some(),
                        onback: move |()| set(TuningView { timing: TuningView::default().timing, ..now }),
                    }
                    Press { name: "Time", word: "Time", onpress: move |()| press_key.call(TuningKey::Quantise) }
                    if doubtful > 0 {
                        Press { name: "Next doubtful note", word: "{doubtful} to check", onpress: move |()| press_key.call(TuningKey::NextDoubtful) }
                    }
                    if !unheard.is_empty() {
                        Press { name: "Find the notes", word: "Find the rest", off: hearing(), onpress: find }
                    }
                }
                div { style: "flex:1 1 0; min-width:0;" }
                if any {
                    Values { note: shown_note, tool: now.tool, turning, ontype: typed, onback: put_back }
                    Gap {}
                }
                if any {
                    Press { name: "Play the notes picked", icon: AUDITION, off: !some, onpress: move |()| press_key.call(TuningKey::Audition) }
                    Press { name: "As recorded", word: "Before", on: bypassed, onpress: move |()| press_key.call(TuningKey::Compare) }
                    Gap {}
                }
                Press { name: "Follow the playhead", icon: icon::FOLLOW, on: now.follows, onpress: move |()| set(TuningView { follows: !now.follows, ..now }) }
                Press { name: "Zoom out", icon: icon::LESS_TIME, onpress: move |()| press_key.call(TuningKey::ZoomOut) }
                Press { name: "Zoom in", icon: icon::MORE_TIME, onpress: move |()| press_key.call(TuningKey::ZoomIn) }
                Press { name: "Shorter rows", icon: icon::SHORTER, onpress: move |()| press_key.call(TuningKey::RowsShorter) }
                Press { name: "Taller rows", icon: icon::TALLER, onpress: move |()| press_key.call(TuningKey::RowsTaller) }
                Press { name: "Show everything", icon: icon::ALL, onpress: move |()| press_key.call(TuningKey::FitAll) }
            }
            div { style: "position:relative; flex:1 1 0; min-height:0;",
                div { style: "position:absolute; left:0; top:{STRIP}px; bottom:0; width:{KEYS}px; overflow:hidden; border-right:1px solid {chrome.border.css()};",
                    Layered { painter: keys_painter }
                }
                div {
                    "data-geometry": "tuning-editor",
                    style: "position:absolute; left:{KEYS}px; top:0; right:0; bottom:0; overflow:hidden; touch-action:none; cursor:{cursor};",
                    onmousedown: pressed(1),
                    ondoubleclick: pressed(2),
                    onmousemove: move |event| moved(&event, true, &|at, held| Some(Raw::Move { at, held })),
                    onmouseup: move |event| let_go(&event, false, &|at, held| Some(Raw::Up { at, held })),
                    onwheel: wheeled,
                    onpointerdown: finger(Phase::Down),
                    onpointermove: finger(Phase::Move),
                    onpointerup: finger(Phase::Up),
                    onpointercancel: finger(Phase::Gone),
                    div { style: "position:absolute; left:0; top:0; right:0; height:{STRIP}px; pointer-events:none;",
                        Strip { items, selected: selected.read().clone(), tempo, ink, aim: strip.clone(), stores }
                    }
                    div { style: "position:absolute; left:0; top:{STRIP}px; right:0; bottom:0; pointer-events:none;",
                        Layered {
                            painter: notes_painter,
                            apart: true,
                            meter,
                            onsize: move |(width, height): (f64, f64)| {
                                let now = (width, height + STRIP);
                                if *size.peek() != now {
                                    size.set(now);
                                }
                            },
                        }
                    }
                    Over { live, aim: strip, classes: rows }
                    bar::Said { said }
                    if !any {
                        div { style: "position:absolute; left:0; top:{STRIP}px; right:0; bottom:0; display:flex; align-items:center; justify-content:center;",
                            div {
                                "data-press": "Find the notes",
                                role: "button",
                                style: "height:44px; padding:0 22px; display:flex; align-items:center; border-radius:10px; background:{chrome.accent.css()}; \
                                        color:{chrome.text_bright.css()}; font-size:14px; font-weight:600; cursor:pointer;",
                                onmousedown: |event: MouseEvent| event.stop_propagation(),
                                onclick: move |event: MouseEvent| {
                                    event.stop_propagation();
                                    if !hearing() {
                                        find_again(());
                                    }
                                },
                                if hearing() { "Listening…" } else { "Find the notes" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A finger's comings and goings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Down,
    Move,
    Up,
    Gone,
}

const MAGNET: &str = "M4 2v6a4 4 0 0 0 8 0V2M4 5h2.5V2M12 5H9.5V2";
const AUDITION: &str = "M5 3l8 5-8 5z";

/// The playhead's and the box's colours, as the audio editor's.
fn strip_inks(look: &Look) -> audio_editor_canvas::Inks {
    let chrome = &look.chrome;
    audio_editor_canvas::Inks {
        ground: paint_of(chrome.surface_deep),
        head: paint_of(chrome.surface_sunken),
        lane: paint_of(chrome.surface_sunken),
        rule: paint_of(chrome.border),
        bar: paint_of(chrome.border_strong),
        text: paint_of(chrome.text_bright),
        text_dim: paint_of(chrome.text_dim),
        accent: paint_of(chrome.accent),
        playhead: paint_of(chrome.text_bright),
    }
}

/// Where it opens: the selected item's notes, some ten seconds of them.
fn opening(takes: &[Take], notes: &[tuning_editor::Blob], selected: &[ItemId], extent: &Extent) -> Camera {
    let take = takes.iter().find(|take| selected.contains(&take.item)).or_else(|| takes.first());
    let (from, to) = take.map_or((extent.start, extent.end), |take| (take.from, take.to));
    let mine: Vec<_> = notes
        .iter()
        .filter(|blob| take.is_some_and(|take| take.item == blob.key.item))
        .copied()
        .collect();
    let from = mine.first().map_or(from, |blob| blob.from - 0.25);
    let to = to.min(from + 10.0);
    let near: Vec<_> = mine.into_iter().filter(|blob| blob.from < to).collect();
    Camera::on((from, to), range(&near).unwrap_or((extent.low, extent.high)), extent)
}

/// What's drawn where, by name: each note on screen.
fn published(scene: &Scene, (width, height): (f64, f64)) -> Geometry {
    let mut geometry = tuning_editor::geometry(scene.head, (width, height));
    let Some((camera, _)) = scene.looks() else { return geometry };
    for blob in scene
        .blobs
        .iter()
        .filter(|blob| camera.x_of(blob.to) > 0.0 && camera.x_of(blob.from) < width)
    {
        let (x, end) = (camera.x_of(blob.from), camera.x_of(blob.to));
        let rect = Rect {
            x,
            y: scene.head + camera.y_of(blob.note.pitch()) - camera.row / 2.0,
            w: end - x,
            h: camera.row,
        };
        geometry.anchors.push(
            Anchor::new(format!("tuned-note:{}:{}", blob.key.item.0, blob.key.note.0), "tuned-note", rect)
                .inside(tuning_editor::NOTES)
                .with("item", Said::Num(blob.key.item.0 as f64))
                .with("note", Said::Num(f64::from(blob.key.note.0)))
                .with("start", Said::Num(blob.from))
                .with("pitch", Said::Num(blob.note.pitch()))
                .with("name", Said::Text(gesture::said(blob.note.pitch()).as_str().into()))
                .with("doubtful", Said::Flag(blob.doubt.is_some()))
                .with("selected", Said::Flag(scene.picked.contains(&blob.key))),
        );
    }
    geometry
}
