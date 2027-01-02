//! The editor on screen: its bar, the mics' heads, the painted lanes and
//! the one surface every gesture lands on.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use audio_editor::{AudioEditorAction, AudioKey, AudioView, Camera, Drawn, EditTool, Extent, Line, Quantise, Side, SpectralRange};
use audio_editor_canvas::{
    Aim, Arrived, HIT_ROW, Held, Hit, Lane, Lanes, Live, Marked, Marking, Meter, Over, RULER, Sheet, Spectral, head_height,
};
use components::{Menu, MenuRow, Press};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use item::{Item, ItemId};
use media::{MediaStoreRef, PeakStoreRef};
use project::ProjectState;
use project::lanes::{LaneAction, Owner};
use tool::{Anchor, Geometry, Point, Rect, Value};
use tool_host::host::{Effects, Host, Preview, Raw};

use crate::bar::{self, Comes, QuantiseBar};
use crate::controls::{Gap, Number, Refocus, icon};
use crate::drawn::{self, Marks, Sounds};
use crate::heads::{Drum, Drums, HEADS, Mic, Mics, NAMES};
use crate::judge::{JudgeLine, Judging, LINE, Listed, NARROW};
use crate::model::asking::Asking;
use crate::model::cuts;
use crate::model::hits::{self, Heard, Offer, Picked};
use crate::model::judging::{self, Back, Place};
use crate::model::lines;
use crate::model::overview as strip;
use crate::model::pins;
use crate::model::pointer::{self, Act, FINGER, Hand, LetGo, Row, Scene, SceneRef, Slice};
use crate::model::quantise;
use crate::model::touch::{Fingers, Touched};
use crate::model::{
    Shown, look as looking, shown,
    shown::{laid, recorded, take as taken, takes_of, turned_to, used},
    sounding,
};
use crate::overview::{self, Overview};
use crate::remote::{AudioRemote, Served};
use crate::spectra::{self, Under};
use crate::{Ask, Edit, Reads};

/// How long before a hit it's cut in a kit that says nothing of it, s.
const LEAD: f64 = 0.005;
/// How tall the bar is.
const BAR: f64 = 38.0;
/// A mouse event this soon after a finger is that finger's, said again.
const ECHO: std::time::Duration = std::time::Duration::from_millis(700);

/// The engine's peaks and media.
#[derive(Clone)]
pub struct Stores {
    pub peaks: PeakStoreRef,
    pub media: MediaStoreRef,
}

impl PartialEq for Stores {
    /// One engine a window: they never change under it.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// What of the spectrum drawn is at `at`, on the item there.
fn under_at(scene: &Scene, sheet: &Held<Option<Rc<Sheet>>>, at: Point) -> Option<Under> {
    let camera = scene.aim.with(|camera| *camera)?;
    let (down, time) = (at.y - scene.head, camera.time_at(at.x));
    let row = camera.lane_at(down).filter(|_| down >= 0.0)?;
    let sheet = sheet.with(Clone::clone)?;
    let lane = sheet.lanes.get(row)?;
    let piece = lane.pieces.iter().find(|piece| (piece.from..piece.to).contains(&time))?;
    let up = 1.0 - (down - camera.y_of(row)) / (camera.lane - 1.0);
    spectra::under(piece.spectrum.as_ref()?, &sheet.spectral, &camera, time, up)
}

/// What's under the pointer on a spectrum, in the corner.
#[component]
fn Readout(under: ReadSignal<Option<Under>>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let Some(under) = under() else { return rsx! {} };
    let said = under.said();
    rsx! {
        div {
            "data-spectrum-under": "{said}",
            style: "position:absolute; right:8px; bottom:8px; padding:2px 8px; border-radius:4px; pointer-events:none; white-space:nowrap; font-size:11px; font-variant-numeric:tabular-nums; \
                    background:{chrome.surface.css()}; color:{chrome.text_bright.css()};",
            "{said}"
        }
    }
}

/// The lanes made once and shared: another sheet over the same ones isn't
/// another making of them.
#[derive(Clone)]
struct Made(Rc<Vec<Lane>>);

impl PartialEq for Made {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What a finger down, moved or lifted there comes to.
type Told = Box<dyn Fn(&mut Fingers, i32, (f64, f64)) -> Touched>;

/// The small menu: where in the lanes' box, and what's in it.
#[derive(Clone, PartialEq)]
struct Opened {
    at: (f64, f64),
    rows: Vec<hits::Row>,
}

/// The editor of what `selected` and `view` open.
#[component]
pub fn AudioEditor(
    project: ReadSignal<ProjectState>,
    selected: ReadSignal<Vec<ItemId>>,
    view: ReadSignal<AudioView>,
    /// Seconds.
    playhead: ReadSignal<f32>,
    playing_now: ReadSignal<bool>,
    /// The engine is at something it was asked.
    #[props(default)]
    busy: bool,
    /// What it said to the last [`Edit::Read`]s.
    reads: ReadSignal<Reads>,
    #[props(default)] stores: Option<Stores>,
    execute: Callback<Edit>,
    #[props(default)] meter: Option<Meter>,
    #[props(default)] remote: Option<AudioRemote>,
    /// Shows the notes sung on the track instead: offered for one track on
    /// its own, never a kit.
    #[props(default)]
    onnotes: Option<EventHandler<()>>,
) -> Element {
    let look = theme::current::use_look();
    let opened = use_memo(move || shown(&project.read(), &selected.read(), &view.read()));
    let side = use_memo(move || sounding(&project.read(), opened.read().as_ref().and_then(|shown| shown.group)));
    let kit = use_memo(move || opened.read().as_ref().and_then(|shown| shown.group));
    let heard = use_memo(move || {
        let project = project.read();
        Heard {
            editing: project.editing.clone(),
            items: project.items.clone(),
        }
    });
    let compings = use_memo(move || project.read().compings.clone());
    let plays = use_memo(move || {
        let (heard, compings, side) = (heard.read(), compings.read(), side());
        opened
            .read()
            .as_ref()
            .map(|shown| {
                shown
                    .mics
                    .iter()
                    .map(|mic| {
                        Rc::new(match mic.take {
                            Some(lane) => taken(&heard.items, mic.track, lane),
                            None => laid(&heard.items, &compings, &heard.editing, mic.track, side),
                        })
                    })
                    .collect::<Vec<Rc<Vec<Item>>>>()
            })
            .unwrap_or_default()
    });
    let sources = use_memo(move || {
        let heard = heard.read();
        opened
            .read()
            .as_ref()
            .map(|shown| {
                shown
                    .mics
                    .iter()
                    .map(|mic| Rc::new(recorded(&heard.items, &heard.editing, mic.track)))
                    .collect::<Vec<Rc<Vec<Item>>>>()
            })
            .unwrap_or_default()
    });
    let struck = use_memo(move || {
        let heard = heard.read();
        let group = kit().and_then(|id| heard.editing.group(id));
        group.map(hits::struck).unwrap_or_default()
    });
    let selection = use_memo(move || selected.read().iter().copied().collect::<BTreeSet<ItemId>>());

    let sounds = use_hook(|| stores.map(|stores| Sounds::of(stores, true)));
    let arrived = use_hook(|| {
        let sounds = sounds.clone();
        Arrived(Rc::new(move || sounds.as_ref().map_or(0, Sounds::arrived)))
    });
    let spectral = use_memo(move || {
        let view = view.read();
        Spectral {
            drawn: view.drawn,
            range: view.spectral,
        }
    });
    let pointed = use_signal(|| None::<Under>);
    let aim: Aim = use_hook(Held::default);
    let live: Held<Live> = use_hook(Held::default);
    let sheet: Held<Option<Rc<Sheet>>> = use_hook(Held::default);
    let rows: Held<usize> = use_hook(Held::default);
    let scene: SceneRef = use_hook(|| {
        Rc::new(RefCell::new(Scene {
            aim: aim.clone(),
            ..Scene::default()
        }))
    });
    let host = use_hook(|| {
        Rc::new(RefCell::new(Host::new(
            vec![Box::new(Hand::new(scene.clone())) as Box<dyn tool::Tool<Action = Act>>],
            pointer::profile(),
        )))
    });
    // The canvas's box: the ruler, the hit rows and the lanes.
    let mut size = use_signal(|| (0.0f64, 0.0f64));
    // How wide the editor is; nothing until it's laid out.
    let mut page = use_signal(|| 0.0f64);
    // Where the heads stand beside the lanes: the one part of the camera
    // anything is rendered from.
    let mut stand = use_signal(|| (0.0f64, 0.0f64));
    // Which tracks the camera was fitted to.
    let fitted = use_hook(|| Rc::new(RefCell::new(None::<Vec<track::TrackId>>)));

    // The one way the camera moves.
    let turn = {
        let aim = aim.clone();
        use_callback(move |camera: Camera| {
            aim.change(|held| *held = Some(camera));
            if *stand.peek() != (camera.top, camera.lane) {
                stand.set((camera.top, camera.lane));
            }
        })
    };
    let send = execute;

    // ── the hits ────────────────────────────────────────────────────────
    let marks = use_memo(move || heard.read().marks(kit(), side()));
    let mut picked = use_signal(Picked::new);
    // One an edit took away isn't picked any more.
    let picked_there = use_memo(move || {
        let (marks, picked) = (marks.read(), picked.read());
        let there = marks.iter().map(|mark| &mark.id).filter(|id| picked.contains(*id));
        there.cloned().collect::<Picked>()
    });
    // The points of an item's line picked, as long as it has them.
    let points = use_signal(|| None::<automation::PointSet>);
    let mut menu = use_signal(|| None::<Opened>);
    // Itself, to give the keys back to once a menu has had them.
    let own = use_hook(|| Rc::new(RefCell::new(None::<Rc<MountedData>>)));
    let refocus = {
        let own = own.clone();
        use_callback(move |()| {
            let Some(own) = own.borrow().clone() else { return };
            spawn(async move {
                // A host that can't leaves the keys to the next press.
                let _ = own.set_focus(true).await;
            });
        })
    };
    use_context_provider(|| Refocus(refocus));
    let colors = {
        let look = look.clone();
        use_memo(use_reactive!(|(look,)| {
            let (project, opened) = (project.read(), opened.read());
            opened
                .as_ref()
                .map(|shown| drawn::colors(&project, &look, shown))
                .unwrap_or_default()
        }))
    };
    // Made when what plays changes; a slice picked only marks them.
    let unmarked = {
        let sounds = sounds.clone();
        use_memo(move || {
            let (colors, plays, opened) = (colors.read(), plays.read(), opened.read());
            Made(Rc::new(opened.as_ref().map_or_else(Vec::new, |shown| {
                drawn::lanes(shown, &colors, &plays, sounds.as_ref())
            })))
        })
    };
    let made = use_memo(move || Made(drawn::picked_on(&unmarked.read().0, &selection.read())));

    // ── what a quantise would do ────────────────────────────────────────
    // The engine works it out on a copy, one at a time, the newest next.
    let mut trying = use_signal(Asking::opened);
    let mut edits = use_signal(|| 0u64);
    use_effect(move || {
        drop(heard.read());
        edits += 1;
    });
    let tried = use_hook(|| Rc::new(Cell::new(0u64)));
    use_effect(move || {
        let query = {
            let (view, opened, heard, picked) = (view.read(), opened.read(), heard.read(), picked_there.read());
            let group = opened.as_ref().and_then(|shown| shown.group).and_then(|id| heard.editing.group(id));
            group
                .filter(|_| view.quantising)
                .and_then(|group| quantise::preview(group, &picked, &view.quantise))
        };
        let changed = tried.replace(edits()) != *edits.peek();
        if trying.peek().wants(query.as_ref(), changed) {
            let ask = trying.write().want(query, changed);
            if let Some((number, query)) = ask {
                send.call(Edit::Read {
                    number,
                    query: Box::new(query),
                });
            }
        }
    });
    use_effect(move || {
        let answered = reads.read().preview.as_ref().map(|(number, _)| *number);
        if let Some(number) = answered {
            let next = trying.write().answered(number);
            if let Some((number, query)) = next {
                send.call(Edit::Read {
                    number,
                    query: Box::new(query),
                });
            }
        }
    });
    // And how the edit stands, the same way.
    let mut judging_now = use_signal(Asking::opened);
    let judged_at = use_hook(|| Rc::new(Cell::new(0u64)));
    use_effect(move || {
        let query = {
            let (view, opened, heard) = (view.read(), opened.read(), heard.read());
            let group = opened.as_ref().and_then(|shown| shown.group).and_then(|id| heard.editing.group(id));
            group
                .filter(|_| view.judging)
                .and_then(|group| judging::query(group, &view.quantise))
        };
        let changed = judged_at.replace(edits()) != *edits.peek();
        if judging_now.peek().wants(query.as_ref(), changed) {
            let ask = judging_now.write().want(query, changed);
            if let Some((number, query)) = ask {
                send.call(Edit::Read {
                    number,
                    query: Box::new(query),
                });
            }
        }
    });
    use_effect(move || {
        let answered = reads.read().judged.as_ref().map(|(number, _)| *number);
        if let Some(number) = answered {
            let next = judging_now.write().answered(number);
            if let Some((number, query)) = next {
                send.call(Edit::Read {
                    number,
                    query: Box::new(query),
                });
            }
        }
    });
    // What it said of this kit, not of the one shown before.
    let judged = use_memo(move || {
        let kit = kit()?;
        let (number, said) = reads.read().judged.clone()?;
        said.filter(|_| judging_now.read().about(number) == Some(kit))
    });
    // Those put back; the one being heard, and its row; and whether the
    // first is to be heard once they're known.
    let mut back = use_signal(Vec::<Back>::new);
    // Done, or refused: from now on the song says which of them stand.
    use_effect(use_reactive!(|(busy,)| {
        if !busy && back.peek().iter().any(|back| back.asked) {
            for back in back.write().iter_mut() {
                back.asked = false;
            }
        }
    }));
    let mut hearing = use_signal(|| None::<(Place, usize)>);
    let mut waiting = use_signal(|| false);
    let places = use_memo(move || {
        // The last list stays up while the next is worked out: what's been
        // dealt with is out of it at once.
        let (judged, heard) = (judged.read(), heard.read());
        let group = kit().and_then(|id| heard.editing.group(id));
        let judged = judged.as_ref().filter(|_| view.read().judging);
        Rc::new(
            group
                .zip(judged)
                .map_or_else(Vec::new, |(group, judged)| judging::left(judged, group, &back.read())),
        )
    });
    // The strip's picture of the song: counted again when the song changes,
    // not as it's looked at. No hits yet, its slices.
    let crowd = use_memo(move || {
        let (plays, marks, places) = (plays.read(), marks.read(), places.read());
        let (whole, places) = (strip::whole(&plays), places.iter().map(|spot| spot.at));
        Rc::new(if marks.is_empty() {
            strip::crowd(whole, plays.iter().flat_map(|items| items.iter()).map(|item| item.position), places)
        } else {
            strip::crowd(whole, marks.iter().map(|mark| mark.at), places)
        })
    });
    let overviewed: Held<overview::Drawn> = use_hook(Held::default);
    overviewed.change(|drawn| {
        *drawn = overview::Drawn {
            crowd: crowd(),
            inks: Some(drawn::inks(&look)),
        }
    });
    let previewed = {
        let (reads, trying) = (reads.read(), trying.read());
        reads
            .preview
            .as_ref()
            .filter(|(number, _)| trying.shows(*number) && trying.about(*number) == kit())
            .and_then(|(_, said)| said.clone())
    };

    // ── what's drawn ────────────────────────────────────────────────────
    let (classes, hits): (Vec<_>, Rc<[Hit]>) = {
        let (marks, picked) = (marks.read(), picked.read());
        let classes = match opened.read().as_ref() {
            Some(shown) if shown.group.is_some() => {
                let heard: BTreeSet<_> = marks.iter().map(|mark| &mark.class).collect();
                drawn::classes(shown, heard.into_iter().cloned())
            }
            _ => Vec::new(),
        };
        let hits = marks
            .iter()
            .filter_map(|mark| {
                Some(Hit {
                    at: mark.at,
                    class: classes.iter().position(|class| *class == mark.class)?,
                    standing: mark.standing,
                    selected: picked.contains(&mark.id),
                })
            })
            .collect();
        (classes, hits)
    };
    let marks_drawn = Marks {
        classes: classes.clone(),
        hits: hits.clone(),
        moves: previewed
            .as_ref()
            .map_or_else(|| Rc::new([]) as Rc<[_]>, |said| quantise::moves(said, &classes).into()),
    };
    let head = head_height(classes.len());
    rows.change(|rows| *rows = classes.len());
    live.change(|live| live.inks = Some(drawn::inks(&look)));
    if let Some(shown) = opened.read().as_ref() {
        let (project, selection, plays) = (project.read(), selection.read(), plays.read());
        sheet.set(Some(Rc::new(drawn::sheet(
            &project,
            &look,
            shown,
            made.read().0.clone(),
            spectral(),
            marks_drawn,
        ))));
        let mut scene = scene.borrow_mut();
        scene.head = head;
        (scene.tool, scene.lead) = (
            view.read().tool,
            shown
                .group
                .and_then(|id| project.editing.group(id))
                .map_or(LEAD, |group| group.settings.lead_ms / 1000.0),
        );
        let recorded = side() == Side::Recorded && edited(&project, shown);
        scene.audio = (!recorded).then(|| (plays.clone(), project.items.clone()));
        scene.automation.clone_from(&project.automation);
        if *scene.tempo != project.tempo {
            scene.tempo = Rc::new(project.tempo.clone());
        }
        scene.line = view.read().line;
        scene.points = points.read().clone().filter(|set| {
            let own = project.automation.get(set.envelope);
            own.is_some_and(|own| set.ids.iter().any(|id| own.index_of(*id).is_some()))
        });
        scene.recorded.clone_from(&sources.read());
        scene.struck.clone_from(&struck.read());
        scene.classes.clone_from(&classes);
        scene.marks = marks.read().clone();
        scene.picked = picked_there.read().clone();
        scene.rows = shown
            .mics
            .iter()
            .zip(plays.iter())
            .map(|(mic, items)| Row {
                track: mic.track,
                alone: mic.alone,
                class: mic.class.clone(),
                kit: mic.kit,
                take: mic.take,
                slices: items
                    .iter()
                    .map(|item| Slice {
                        item: item.id,
                        from: item.position,
                        to: item.end(),
                    })
                    .collect(),
            })
            .collect();
        scene.selected.clone_from(&selection);
        let marked = Marking(Rc::new(marked(&scene, &project, &plays, &[], None)));
        live.change(|live| live.marked = marked);
        // What there is to look at, and fitted to once for these tracks.
        let (width, height) = size();
        if width > 0.0 && height > head {
            let (start, end) = strip::whole(&plays);
            let extent = Extent {
                width,
                height: height - head,
                start,
                end,
                lanes: shown.mics.len() as u32,
            };
            scene.extent.set(Some(extent));
            let tracks: Vec<_> = shown.mics.iter().map(|mic| mic.track).collect();
            let kept = aim.with(|camera| *camera).filter(|_| fitted.borrow().as_ref() == Some(&tracks));
            let camera = match kept {
                Some(camera) => camera.held(&extent),
                None => looking::opening(
                    looking::span(plays.iter().flat_map(|items| items.iter()), |id| selection.contains(&id)),
                    &extent,
                ),
            };
            *fitted.borrow_mut() = Some(tracks);
            aim.change(|held| *held = Some(camera));
            if *stand.peek() != (camera.top, camera.lane) {
                stand.set((camera.top, camera.lane));
            }
        }
    }

    // The playhead, moved on the canvas alone; its page turned while it plays.
    {
        let (live, aim, extent) = (live.clone(), aim.clone(), scene.borrow().extent.clone());
        use_effect(move || {
            let at = f64::from(playhead());
            live.change(|live| live.playhead = at);
            if playing_now()
                && view.peek().following
                && let (Some(camera), Some(extent)) = (aim.with(|camera| *camera), extent.get())
            {
                let next = camera.showing(at, &extent);
                if next != camera {
                    turn.call(next);
                }
            }
        });
    }

    // ── what each gesture does ──────────────────────────────────────────
    let pick = {
        let scene = scene.clone();
        use_callback(move |now: Picked| {
            // The next move of the same drag reads it before the page is
            // drawn again.
            scene.borrow_mut().picked.clone_from(&now);
            if *picked.peek() != now {
                picked.set(now);
            }
        })
    };
    // The picked hits the menu and the keys are about, and their group.
    let chosen = {
        let scene = scene.clone();
        move || {
            let group = opened.peek().as_ref().and_then(|shown| shown.group)?;
            Some((group, scene.borrow().picked.clone())).filter(|(_, picked)| !picked.is_empty())
        }
    };
    let offered = {
        let (chosen, scene) = (chosen.clone(), scene.clone());
        use_callback(move |offer: Offer| {
            // Worked out first, sent with nothing held: the edit writes what
            // this reads.
            let edit = {
                let (opened, project) = (opened.peek(), project.peek());
                let Some(shown) = opened.as_ref() else { return };
                match offer {
                    Offer::Slice(at) => {
                        let scene = scene.borrow();
                        Some(scene.sliced(kit_row(&scene), &[at]))
                            .filter(|actions| !actions.is_empty())
                            .map(Edit::Items)
                    }
                    Offer::TakeOut(row, at) => Some(scene.borrow().taken_out(row, at))
                        .filter(|actions| !actions.is_empty())
                        .map(Edit::Items),
                    Offer::Lock => chosen()
                        .and_then(|(id, picked)| Some(hits::locked(project.editing.group(id)?, &picked)))
                        .map(Edit::Editing),
                    Offer::Remove => hits::deleted(shown.group, &scene.borrow().picked),
                    Offer::Add(class, at) => Some(Edit::Engine(hits::added(&project, shown, side(), class, at))),
                    Offer::Find(class) => Some(Edit::Engine(hits::find(&project, shown, Some(&class)))),
                    Offer::Drum(track, class) => Some(Edit::Editing(hits::mic_changed(&project, shown, track, |held| {
                        held.key &= class.is_some();
                        held.classes = class.clone().into_iter().collect();
                    }))),
                }
            };
            if let Some(edit) = edit {
                send.call(edit);
            }
        })
    };
    let open_menu = {
        let (scene, chosen) = (scene.clone(), chosen.clone());
        move |at: Point, slack: f64| {
            let (on, class, time, slice) = {
                let scene = scene.borrow();
                let Some(camera) = scene.aim.with(|camera| *camera) else { return };
                let time = camera.time_at(at.x).max(0.0);
                let row = camera.lane_at(at.y - scene.head).filter(|_| at.y >= scene.head);
                (
                    scene.hit_at(at, slack).map(|mark| mark.id.clone()),
                    scene.class_at(at.y).cloned(),
                    time,
                    row.filter(|row| !scene.taken_out(*row, time).is_empty()),
                )
            };
            if let Some(on) = on.as_ref().filter(|on| !scene.borrow().picked.contains(on)) {
                pick.call([on.clone()].into());
            }
            let all_locked = chosen().is_some_and(|(id, picked)| {
                project
                    .peek()
                    .editing
                    .group(id)
                    .is_some_and(|group| hits::all_locked(group, &picked))
            });
            let cut = on.is_some().then(|| scene.borrow().cut_at(at.x, false).unwrap_or(time));
            let rows = hits::offers(cut, all_locked, class.as_ref(), time, slice);
            if !rows.is_empty() {
                menu.set(Some(Opened { at: (at.x, at.y), rows }));
            }
        }
    };
    let does: Rc<dyn Fn(Effects<Act>)> = {
        let (live, scene, open_menu, chosen) = (live.clone(), scene.clone(), open_menu.clone(), chosen.clone());
        let (sheet, sounds) = (sheet.clone(), sounds.clone());
        // Whether the lanes are drawn as a drag would leave them.
        let redrawn = Cell::new(false);
        // And what's over them.
        let dragged = Cell::new(false);
        let lay = move |lanes: Rc<Vec<Lane>>| {
            if let Some(was) = sheet.with(Clone::clone) {
                sheet.set(Some(Rc::new(Sheet {
                    lanes,
                    ..Sheet::clone(&was)
                })));
            }
        };
        Rc::new(move |effects: Effects<Act>| {
            let (mut line, mut band, mut carried, mut cut) = (None, None, Vec::new(), None);
            // An item's line, or a take swiped, as the drag would leave it.
            let (mut ridden, mut swiped, mut said) = (None, None, None);
            // A drag let go of leaves its picture until the project says
            // the same.
            let commits = !effects.commit.is_empty();
            let mut run = |act: Act| match act {
                Act::Look(camera) => turn.call(camera),
                Act::Line(at, lane) => line = Some((at, lane)),
                Act::Edit(edit) => send.call(edit),
                Act::Cut(actions) => cut = Some(actions),
                Act::Band(marquee) => band = Some(marquee),
                Act::Pick(now) => pick.call(now),
                Act::Carry(by) => {
                    let scene = scene.borrow();
                    let class = |mark: &hits::Mark| scene.classes.iter().position(|class| *class == mark.class);
                    carried = scene
                        .marks
                        .iter()
                        .filter(|mark| scene.picked.contains(&mark.id))
                        .filter_map(|mark| Some((mark.at + by, class(mark)?)))
                        .collect();
                }
                Act::Carried(by) => {
                    if let Some((id, picked)) = chosen() {
                        send.call(Edit::Editing(hits::moved(id, &picked, by * 1000.0)));
                    }
                }
                Act::Add(class, at) => offered.call(Offer::Add(class, at)),
                Act::Remove(ids) => {
                    let group = opened.peek().as_ref().and_then(|shown| shown.group);
                    if let Some(id) = group {
                        send.call(Edit::Editing(hits::removed(id, &ids)));
                    }
                }
                Act::Ride(action) => ridden = Some(action),
                Act::Points(now) => {
                    scene.borrow_mut().points.clone_from(&now);
                    let mut points = points;
                    if *points.peek() != now {
                        points.set(now);
                    }
                }
                Act::Swipe(row, from, to) => swiped = Some((row, from, to)),
                Act::Said(at, down, words) => said = Some((at, down, words)),
                Act::Menu(at) => open_menu.clone()(at, 0.0),
            };
            let keep = matches!(effects.preview, Preview::Keep);
            if let Preview::Show { actions, .. } = effects.preview {
                actions.into_iter().for_each(&mut run);
            }
            effects.commit.into_iter().for_each(&mut run);
            if !keep {
                live.change(|live| (live.line, live.marquee, live.carried) = (line, band, carried));
                // Let go of, it stays as it was drawn until the song says so.
                let drags = ridden.is_some() || swiped.is_some() || cut.is_some() || band.is_some();
                if drags || (dragged.take() && !commits) {
                    dragged.set(drags);
                    let scene = scene.borrow();
                    let mut now = marked(
                        &scene,
                        &project.peek(),
                        &plays.peek(),
                        cut.as_deref().unwrap_or_default(),
                        ridden.as_ref(),
                    );
                    (now.swiped, now.said) = (swiped, said);
                    let now = Marking(Rc::new(now));
                    live.change(|live| live.marked = now);
                }
                if let Some(actions) = cut {
                    // A take lane is never cut: it's under what its track plays.
                    let rows = scene.borrow();
                    let tracks: Vec<_> = rows.rows.iter().take_while(|row| row.take.is_none()).map(|row| row.track).collect();
                    drop(rows);
                    let changed = cuts::previewed(&plays.peek(), &tracks, &actions);
                    lay(Rc::new(drawn::redrawn(
                        &made.peek().0,
                        &changed,
                        &selection.peek(),
                        sounds.as_ref(),
                    )));
                    redrawn.set(true);
                } else if redrawn.take() && !commits {
                    lay(made.peek().0.clone());
                }
            }
        })
    };
    let proposes = does.clone();
    let feed: Rc<dyn Fn(&Raw)> = {
        let (host, scene, does) = (host.clone(), scene.clone(), does);
        let sheet = sheet.clone();
        Rc::new(move |raw: &Raw| {
            if let Raw::Move { at, .. } | Raw::Down { at, .. } = raw
                && spectral.peek().drawn.spectrum()
            {
                let now = under_at(&scene.borrow(), &sheet, *at);
                if *pointed.peek() != now {
                    let mut pointed = pointed;
                    pointed.set(now);
                }
            }
            let geometry = pointer::geometry(scene.borrow().head, *size.peek());
            let effects = host.borrow_mut().input(&geometry, raw);
            does(effects);
        })
    };
    let find = use_callback(move |()| {
        let asks = opened
            .peek()
            .as_ref()
            .filter(|_| !busy)
            .map(|shown| hits::find(&project.peek(), shown, None));
        if let Some(asks) = asks {
            send.call(Edit::Engine(asks));
        }
    });
    // Which side is heard, and so seen.
    let switch = use_callback(move |to: Side| {
        let lanes = {
            let (project, opened) = (project.peek(), opened.peek());
            let group = opened
                .as_ref()
                .and_then(|shown| shown.group)
                .and_then(|id| project.editing.group(id));
            group.map(|group| turned_to(&project, group, to)).unwrap_or_default()
        };
        if !lanes.is_empty() {
            send.call(Edit::Lanes(lanes));
        }
    });
    // Compared only while it's shown here (whoever shows this ends it when
    // this is shut): the recording doesn't play on for the edit.
    let compared = use_hook(|| Rc::new(Cell::new(None::<editing::EditGroupId>)));
    use_effect(move || {
        let now = kit();
        let was = compared.replace(now).filter(|was| Some(*was) != now);
        let lanes: Vec<LaneAction> = {
            let project = project.peek();
            let Some(kit) = was.and_then(|id| project.editing.group(id)) else {
                return;
            };
            let of_kit = |lane: &LaneAction| matches!(lane.owner, Owner::Track(track) if kit.has(track));
            project.no_longer_compared().into_iter().filter(of_kit).collect()
        };
        if !lanes.is_empty() {
            send.call(Edit::Lanes(lanes));
        }
    });
    // The quantise the bar stands for, asked for; until it's done, the bar
    // says so.
    let mut quantising = use_signal(|| false);
    let apply = {
        let scene = scene.clone();
        use_callback(move |()| {
            let asks = {
                let (project, opened) = (project.peek(), opened.peek());
                let group = opened
                    .as_ref()
                    .and_then(|shown| shown.group)
                    .and_then(|id| project.editing.group(id))
                    .filter(|_| !busy);
                group.map(|group| quantise::asks(group, &scene.borrow().picked, &view.peek().quantise))
            };
            if let Some(asks) = asks {
                quantising.set(true);
                // What it makes is what's to be heard.
                if side() == Side::Recorded {
                    switch.call(Side::Playing);
                }
                send.call(Edit::Engine(asks));
            }
        })
    };
    use_effect(use_reactive!(|(busy,)| {
        if !busy && *quantising.peek() {
            quantising.set(false);
        }
    }));
    let mut grooving = use_signal(|| None::<f64>);
    // A place heard: its hit picked, the lanes at it, played from a little
    // before.
    let hear = {
        let (scene, live) = (scene.clone(), live.clone());
        use_callback(move |row: usize| {
            let Some(spot) = places.peek().get(row).cloned() else { return };
            hearing.set(Some((judging::place_of(&spot), row)));
            pick.call(spot.event.iter().cloned().collect());
            let (camera, extent) = {
                let scene = scene.borrow();
                (scene.aim.with(|camera| *camera), scene.extent.get())
            };
            if let Some((camera, extent)) = camera.zip(extent) {
                turn.call(judging::looked_at(camera, spot.at, &extent));
            }
            let (from, to) = judging::round(spot.at);
            let looped = view.peek().looping;
            live.change(|live| live.looped = Some((from, to)));
            send.call(Edit::Audition { from, to, looped });
        })
    };
    let step = use_callback(move |forward: bool| {
        if !view.peek().judging {
            waiting.set(true);
            return send.call(Edit::View(AudioEditorAction::ShowJudge { on: true }));
        }
        let next = {
            let hearing = hearing.peek();
            judging::step(&places.peek(), hearing.as_ref().map(|(place, row)| (place, *row)), forward)
        };
        if let Some(next) = next {
            hear.call(next);
        }
    });
    use_effect(move || {
        if !places.read().is_empty() && *waiting.peek() {
            waiting.set(false);
            hear.call(0);
        }
    });
    let judging_shown = use_memo(move || view.read().judging);
    // The whole list open over the lanes, where there's no room beside them.
    let mut listing = use_signal(|| false);
    use_effect(move || {
        if !judging_shown() && *listing.peek() {
            listing.set(false);
        }
    });
    {
        let live = live.clone();
        let heard_in = use_hook(|| Rc::new(Cell::new(None)));
        use_effect(move || {
            // One heard in another kit is none of this one's.
            let (now, judging) = (kit(), judging_shown());
            let elsewhere = heard_in.replace(now) != now;
            if (elsewhere || !judging) && hearing.peek().is_some() {
                hearing.set(None);
                live.change(|live| live.looped = None);
                if view.peek().looping {
                    send.call(Edit::Unloop);
                }
            }
        });
    }
    // The place being heard, while it's listed still.
    let heard_place = move || {
        let hearing = hearing.peek();
        let (place, _) = hearing.as_ref()?;
        let spot = places.peek().iter().find(|spot| judging::place_of(spot) == *place).cloned()?;
        let group = opened.peek().as_ref().and_then(|shown| shown.group)?;
        Some((spot, group))
    };
    // An edited kit not locked yet.
    let can_lock = use_memo(move || {
        let project = project.read();
        let Some(group) = kit().and_then(|id| project.editing.group(id)) else {
            return false;
        };
        let is_open = |id| project.tracks.get(id).is_some_and(|track| !track.edit_locked);
        group.tracks.iter().any(|track| track.lanes.is_some()) && group.tracks.iter().any(|track| is_open(track.track))
    });
    let lock = use_callback(move |()| {
        if let Some(group) = kit() {
            send.call(Edit::Engine(vec![Ask::Edit(editing::EditRequest::LockInPlace {
                group,
                locked: true,
            })]));
        }
    });
    let accept = use_callback(move |()| {
        let Some((spot, id)) = heard_place() else { return };
        let actions = project
            .peek()
            .editing
            .group(id)
            .map(|group| judging::accepted(group, &spot))
            .unwrap_or_default();
        if !actions.is_empty() {
            send.call(Edit::Editing(actions));
        }
        step.call(true);
    });
    let put_back = {
        let scene = scene.clone();
        use_callback(move |()| {
            let Some((spot, id)) = heard_place() else { return };
            let request = {
                let (project, scene) = (project.peek(), scene.borrow());
                let plays: std::collections::BTreeMap<_, _> = scene.marks.iter().map(|mark| (&mark.id, mark.at)).collect();
                project
                    .editing
                    .group(id)
                    .map(|group| judging::put_back(group, &spot, scene.lead, |event| plays.get(&event.id).copied()))
            };
            if let Some(request) = request {
                back.write().extend(Back::of(&spot, &request));
                send.call(Edit::Engine(vec![Ask::Edit(request)]));
            }
        })
    };
    let other_line = use_callback(move |()| {
        let Some((spot, id)) = heard_place() else { return };
        let request = project.peek().editing.group(id).and_then(|group| judging::other_line(group, &spot));
        if let Some(request) = request {
            send.call(Edit::Engine(vec![Ask::Edit(request)]));
        }
    });
    let press_key = {
        let (scene, feed) = (scene.clone(), feed.clone());
        use_callback(move |key: AudioKey| {
            let (camera, extent) = {
                let scene = scene.borrow();
                (scene.aim.with(|camera| *camera), scene.extent.get())
            };
            let (Some(camera), Some(extent)) = (camera, extent) else { return };
            if let Some(ms) = key.nudge() {
                if let Some((id, picked)) = chosen() {
                    send.call(Edit::Editing(hits::moved(id, &picked, ms)));
                }
                return;
            }
            match key {
                AudioKey::SwitchSides => return switch.call(other_side(side())),
                AudioKey::FindHits => return find.call(()),
                AudioKey::QuantiseBar => {
                    let on = !view.peek().quantising;
                    return send.call(Edit::View(AudioEditorAction::ShowQuantise { on }));
                }
                AudioKey::Quantise => return apply.call(()),
                AudioKey::JudgeList => {
                    let on = !view.peek().judging;
                    return send.call(Edit::View(AudioEditorAction::ShowJudge { on }));
                }
                AudioKey::NextPlace => return step.call(true),
                AudioKey::PreviousPlace => return step.call(false),
                AudioKey::AcceptPlace => return accept.call(()),
                AudioKey::PutBackPlace => return put_back.call(()),
                AudioKey::OtherLine => return other_line.call(()),
                AudioKey::NextHit | AudioKey::PreviousHit => {
                    let next = {
                        let scene = scene.borrow();
                        hits::next(&scene.marks, &scene.picked, f64::from(*playhead.peek()), key == AudioKey::NextHit).cloned()
                    };
                    if let Some(next) = next {
                        pick.call([next.id].into());
                        send.call(Edit::Seek(next.at));
                        turn.call(camera.showing(next.at, &extent));
                    }
                    return;
                }
                AudioKey::PickAllHits => {
                    let all = scene.borrow().marks.iter().map(|mark| mark.id.clone()).collect();
                    return pick.call(all);
                }
                AudioKey::PickNone => {
                    let what = scene.borrow().lets_go();
                    return match what {
                        LetGo::Drag => feed(&Raw::Key {
                            name: "Escape".into(),
                            held: tool::Held::default(),
                        }),
                        LetGo::Hits => pick.call(Picked::new()),
                        LetGo::Slices => send.call(Edit::Select(Vec::new())),
                    };
                }
                AudioKey::DeleteHits => return offered.call(Offer::Remove),
                AudioKey::LockHits => return offered.call(Offer::Lock),
                AudioKey::ToolPointer | AudioKey::ToolSlice | AudioKey::ToolSlip | AudioKey::ToolTrim | AudioKey::ToolFade => {
                    let Some(tool) = key.tool() else { return };
                    // In hand at once: the next press can come before the page is drawn.
                    scene.borrow_mut().tool = tool;
                    return send.call(Edit::View(AudioEditorAction::SetEditTool { tool }));
                }
                AudioKey::SliceHere => {
                    let actions = {
                        let scene = scene.borrow();
                        let mut at: Vec<f64> = scene
                            .marks
                            .iter()
                            .filter(|mark| scene.picked.contains(&mark.id))
                            .map(|mark| mark.at - scene.lead)
                            .collect();
                        if at.is_empty() {
                            at.push(f64::from(*playhead.peek()));
                        }
                        scene.sliced(kit_row(&scene), &at)
                    };
                    if !actions.is_empty() {
                        send.call(Edit::Items(actions));
                    }
                    return;
                }
                AudioKey::FillShownGaps => {
                    let span = {
                        let (plays, selected) = (plays.peek(), selection.peek());
                        looking::span(plays.iter().flat_map(|items| items.iter()), |id| selected.contains(&id))
                    };
                    let actions = {
                        let scene = scene.borrow();
                        // One slice picked: the gaps it touches.
                        let (from, to) = span.unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
                        scene.filled(kit_row(&scene), (from - 0.001, to + 0.001))
                    };
                    if !actions.is_empty() {
                        send.call(Edit::Items(actions));
                    }
                    return;
                }
                _ => {}
            }
            let picked = {
                let (plays, selected) = (plays.peek(), selection.peek());
                looking::span(plays.iter().flat_map(|items| items.iter()), |id| selected.contains(&id))
            };
            if let Some(next) = looking::key(key, camera, &extent, f64::from(*playhead.peek()), picked) {
                turn.call(next);
            }
        })
    };
    let serving = use_hook(|| Rc::new(RefCell::new(None::<Rc<Served>>)));
    if let Some(remote) = &remote {
        let served = Rc::new(Served {
            key: Box::new(move |key| press_key.call(key)),
            geometry: {
                let scene = scene.clone();
                Box::new(move || published(&scene.borrow(), opened.peek().as_ref(), *size.peek()))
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

    let corner = use_hook(|| Rc::new(Cell::new((0.0f64, 0.0f64))));
    let fingered = use_hook(|| Rc::new(Cell::new(None::<web_time::Instant>)));
    let mouse = {
        let (feed, corner, fingered) = (feed.clone(), corner, fingered.clone());
        Rc::new(
            move |event: &MouseEvent, found: bool, raw: &dyn Fn(Point, tool::Held) -> Option<Raw>| {
                if fingered.get().is_some_and(|at| at.elapsed() < ECHO) {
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
    let pressed = {
        let mouse = mouse.clone();
        move |event: MouseEvent| {
            let button = button_of(event.trigger_button());
            mouse(&event, true, &|at, held| {
                button.map(|button| Raw::Down {
                    at,
                    held,
                    button,
                    clicks: 1,
                })
            });
        }
    };
    // Said once the button is up again: a press and its release.
    let twice = {
        let mouse = mouse.clone();
        move |event: MouseEvent| {
            let button = tool::Button::Left;
            mouse(&event, true, &|at, held| {
                Some(Raw::Down {
                    at,
                    held,
                    button,
                    clicks: 2,
                })
            });
            mouse(&event, true, &|at, held| Some(Raw::Up { at, held }));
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

    // Fingers: pan and pinch the camera; a tap is a click.
    let fingers = use_hook(|| Rc::new(RefCell::new(Fingers::default())));
    let began = use_hook(web_time::Instant::now);
    let now = move || began.elapsed().as_secs_f64() * 1000.0;
    let on_hit = {
        let scene = scene.clone();
        move |(x, y): (f64, f64)| scene.borrow().hit_at(Point { x, y }, FINGER).is_some()
    };
    let touched: Rc<dyn Fn(Touched)> = {
        let (scene, feed) = (scene.clone(), feed);
        // A finger near a hit is on it.
        let landed = {
            let scene = scene.clone();
            move |(x, y): (f64, f64)| {
                let scene = scene.borrow();
                let hit = scene.hit_at(Point { x, y }, FINGER).map(|mark| mark.at);
                let x = hit.zip(scene.aim.with(|camera| *camera)).map_or(x, |(at, camera)| camera.x_of(at));
                Point { x, y }
            }
        };
        // What the finger carries: where it took hold, and how far off the
        // hit that was.
        let carrying = Cell::new(None::<f64>);
        Rc::new(move |touched: Touched| {
            let (camera, extent, head) = {
                let scene = scene.borrow();
                (scene.aim.with(|camera| *camera), scene.extent.get(), scene.head)
            };
            let (Some(camera), Some(extent)) = (camera, extent) else { return };
            match touched {
                Touched::Nothing => {}
                Touched::Tap(at) => {
                    let at = landed(at);
                    feed(&down(at));
                    feed(&Raw::Up {
                        at,
                        held: tool::Held::default(),
                    });
                }
                Touched::Long((x, y)) => open_menu.clone()(Point { x, y }, FINGER),
                Touched::Carry { from, to } => {
                    let off = carrying.get().unwrap_or_else(|| {
                        let at = landed(from);
                        feed(&down(at));
                        at.x - from.0
                    });
                    carrying.set(Some(off));
                    feed(&Raw::Move {
                        at: Point { x: to.0 + off, y: to.1 },
                        held: tool::Held::default(),
                    });
                }
                Touched::Drop(to) => {
                    if let Some(off) = carrying.take() {
                        feed(&Raw::Up {
                            at: Point { x: to.0 + off, y: to.1 },
                            held: tool::Held::default(),
                        });
                    }
                }
                Touched::Dropped => {
                    carrying.set(None);
                    feed(&Raw::Key {
                        name: "Escape".into(),
                        held: tool::Held::default(),
                    });
                }
                Touched::Pan(x, y) => turn.call(camera.scrolled(-x, -y, &extent)),
                Touched::Pinch { across, down, at, by } => {
                    turn.call(
                        camera
                            .zoomed(across, at.0, &extent)
                            .lanes_zoomed(down, at.1 - head, &extent)
                            .scrolled(-by.0, -by.1, &extent),
                    );
                }
            }
        })
    };
    let finger = |then: Told| {
        let (fingers, touched, fingered) = (fingers.clone(), touched.clone(), fingered.clone());
        move |event: PointerEvent| {
            if event.pointer_type() != "touch" {
                return;
            }
            event.prevent_default();
            fingered.set(Some(web_time::Instant::now()));
            let on = event.element_coordinates();
            let asked = then(&mut fingers.borrow_mut(), event.pointer_id(), (on.x, on.y));
            touched(asked);
        }
    };

    let listed = {
        let look = look.clone();
        use_memo(use_reactive!(|(look,)| {
            places
                .read()
                .iter()
                .map(|spot| {
                    let (kind, amount) = judging::words(spot);
                    Listed {
                        count: spot.count.clone(),
                        kind,
                        amount,
                        ink: spot.class.as_ref().map(|class| drawn::class_color(&look, class).css()),
                        why: spot.why.clone(),
                        other: spot.other.is_some(),
                    }
                })
                .collect::<Vec<_>>()
        }))
    };
    let row = use_memo(move || {
        let hearing = hearing.read();
        let (place, _) = hearing.as_ref()?;
        places.read().iter().position(|spot| judging::place_of(spot) == *place)
    });

    // ── the page ────────────────────────────────────────────────────────
    let chrome = &look.chrome;
    let Some(name) = opened.read().as_ref().map(|shown| shown.name.clone()) else {
        return rsx! {
            div { "data-audio-editor": "none", style: "flex:1 1 0; align-self:stretch; background:{chrome.surface_sunken.css()};" }
        };
    };
    let looped = view.read().looping;
    let edited = opened.read().as_ref().is_some_and(|shown| edited(&project.read(), shown));
    let (mics, drums, kit) = {
        let (project, opened, marks) = (project.read(), opened.read(), marks.read());
        let shown = opened.as_ref();
        let mics: Vec<Mic> = shown
            .iter()
            .flat_map(|shown| shown.mics.iter().map(|mic| (*shown, mic)))
            .map(|(shown, mic)| Mic {
                track: mic.track,
                name: mic.name.clone(),
                ink: drawn::mic_color(&project, &look, shown, mic).css(),
                class: mic.class.clone(),
                trigger: mic.trigger,
                alone: mic.alone,
                apart: shown.group.is_some() && mic.kit.is_none(),
                take: mic.take.is_some(),
            })
            .collect();
        let group = shown.and_then(|shown| shown.group).and_then(|id| project.editing.group(id));
        let drums: Vec<Drum> = classes
            .iter()
            .map(|class| Drum {
                class: class.clone(),
                ink: drawn::class_color(&look, class).css(),
                count: marks.iter().filter(|mark| mark.class == *class).count(),
                sensitivity: group.map_or(0.0, |group| hits::sensitivity(group, class)),
            })
            .collect();
        (
            mics,
            drums,
            shown.is_some_and(|shown| shown.folder.is_some() || shown.mics.iter().filter(|mic| mic.take.is_none()).count() > 1),
        )
    };
    let following = view.read().following;
    let held = view.read().tool;
    let cuts = scene.borrow().audio.is_some();
    let unlined = live.clone();
    let cursor = match held {
        _ if !cuts => "default",
        EditTool::Pointer => "default",
        EditTool::Slice => "crosshair",
        EditTool::Slip => "grab",
        EditTool::Trim => "col-resize",
        EditTool::Fade => "ew-resize",
        EditTool::Level => "default",
        EditTool::Draw => "crosshair",
        EditTool::Stretch => "col-resize",
    };
    let (barred, quantises, grooved) = {
        let (view, project) = (view.read(), project.read());
        let groove = view
            .quantise
            .groove
            .and_then(|track| project.tracks.get(track))
            .map(|track| track.name.clone());
        (view.quantising, view.quantise, groove)
    };
    let ready = !classes.is_empty() && !hits.is_empty();
    let bars = BAR + if barred { bar::TALL } else { 0.0 };
    let under = bars + overview::TALL;
    let narrow = page() > 0.0 && page() < NARROW;
    // On a phone names alone take less; a kit's mics have their buttons too.
    let named = opened.read().as_ref().is_none_or(|shown| shown.group.is_none());
    let heads = if narrow && named { NAMES } else { HEADS };
    let tall = if narrow { ((size().1 + LINE) * 0.8).max(240.0) } else { size().1 };
    let more = judged
        .read()
        .as_ref()
        .is_some_and(|said| said.spots.len() >= judging::MOST as usize);
    // Every tool is reached by a finger along the bar.
    let along = if narrow { "auto" } else { "hidden" };
    let extent = scene.borrow().extent.clone();
    let comes = previewed.as_ref().map(|said| Comes {
        before: said.before.average_ms,
        after: said.after.average_ms,
        moves: said.report.moved as usize,
    });
    let rooted = own.clone();
    let mut properties = use_signal(|| false);
    let single = match selected.read().as_slice() {
        [id] if project.read().items.get(*id).is_some_and(|item| item.kind == audio_item::KIND) => Some(*id),
        _ => None,
    };
    let has_selection = !selected.read().is_empty();
    // What recordings are drawn as: never nothing.
    let draw = use_callback(move |(waveform, spectrum): (bool, bool)| {
        let drawn = match (waveform, spectrum) {
            (true, true) => Drawn::Both,
            (false, true) => Drawn::Spectrum,
            (true, false) => Drawn::Waveform,
            // The one let go of was the only one: the other.
            (false, false) if spectral.peek().drawn == Drawn::Waveform => Drawn::Spectrum,
            (false, false) => Drawn::Waveform,
        };
        send.call(Edit::View(AudioEditorAction::SetDrawn { drawn }));
    });
    let range = use_callback(move |range: SpectralRange| send.call(Edit::View(AudioEditorAction::SetSpectralRange { range })));
    let whole = SpectralRange::default();
    // A track of its own with takes to choose between.
    let takes = opened.read().as_ref().is_some_and(|shown| {
        let mut own = shown.mics.iter().filter(|mic| mic.take.is_none());
        matches!((own.next(), own.next()), (Some(mic), None) if !takes_of(&project.read(), mic.track).is_empty())
    });
    rsx! {
        div {
            "data-audio-editor": "{name}",
            tabindex: "0",
            onmounted: move |event| *own.borrow_mut() = Some(event.data()),
            style: "position:relative; flex:1 1 0; align-self:stretch; min-width:0; min-height:0; overflow:hidden; outline:none; user-select:none; \
                    display:flex; flex-direction:column; background:{chrome.surface_sunken.css()};",
            div {
                style: "flex:none; height:{BAR}px; padding:0 8px; overflow-x:{along}; overflow-y:hidden; display:flex; align-items:center; gap:2px; border-bottom:1px solid {chrome.border.css()};",
                div { "data-audio-name": "{name}", style: "flex:none; padding:0 10px 0 4px; max-width:220px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:13px; font-weight:600; color:{chrome.text_bright.css()};", "{name}" }
                if let Some(onnotes) = onnotes.filter(|_| opened.read().as_ref().is_some_and(|shown| shown.mics.iter().filter(|mic| mic.take.is_none()).count() == 1)) {
                    Press { name: "Audio", word: "Audio", on: true, onpress: |()| {} }
                    Press { name: "Notes", word: "Notes", onpress: move |()| onnotes.call(()) }
                    Gap {}
                }
                Press { name: "Item properties", word: "Item", on: properties() && single.is_some(), off: single.is_none(), onpress: move |()| properties.toggle() }
                Press { name: "Render as take", word: "Render as take", off: !has_selection, onpress: move |()| send.call(Edit::RenderTakes(selected.peek().clone())) }
                for (tool, icon) in [
                    (EditTool::Pointer, icon::POINTER),
                    (EditTool::Slice, icon::SLICE),
                    (EditTool::Slip, icon::SLIP),
                    (EditTool::Trim, icon::TRIM),
                    (EditTool::Fade, icon::FADE),
                    (EditTool::Level, icon::LEVEL),
                    (EditTool::Draw, icon::DRAW),
                    (EditTool::Stretch, icon::PIN),
                ] {
                    Press {
                        key: "{tool.name()}",
                        name: tool.name(),
                        icon,
                        on: held == tool,
                        off: !cuts && tool != EditTool::Pointer,
                        onpress: move |()| send.call(Edit::View(AudioEditorAction::SetEditTool { tool })),
                    }
                }
                if held.is_on_the_line() {
                    for line in Line::ALL {
                        Press {
                            key: "{line.name()}",
                            name: "{line.name()} line",
                            word: line.name(),
                            on: view.read().line == line,
                            onpress: move |()| send.call(Edit::View(AudioEditorAction::SetItemLine { line })),
                        }
                    }
                    Gap {}
                }
                if takes {
                    Press { name: "Take lanes", word: "Takes", on: view.read().takes, onpress: move |()| {
                        let on = !view.peek().takes;
                        send.call(Edit::View(AudioEditorAction::ShowTakes { on }));
                    } }
                }
                Press { name: "Waveform", word: "Wave", on: spectral().drawn.waveform(), onpress: move |()| draw.call((!spectral().drawn.waveform(), spectral().drawn.spectrum())) }
                Press { name: "Spectrum", word: "Spectrum", on: spectral().drawn.spectrum(), onpress: move |()| draw.call((spectral().drawn.waveform(), !spectral().drawn.spectrum())) }
                if spectral().drawn.spectrum() {
                    Number { name: "Lowest frequency", value: spectral().range.low_hz, home: whole.low_hz, range: (10.0, spectral().range.high_hz / 2.0), per_px: 2.0, step: 1.0, unit: " Hz", onset: move |low_hz| range.call(SpectralRange { low_hz, ..spectral().range }) }
                    Number { name: "Highest frequency", value: spectral().range.high_hz, home: whole.high_hz, range: (spectral().range.low_hz * 2.0, 24_000.0), per_px: 50.0, step: 10.0, unit: " Hz", onset: move |high_hz| range.call(SpectralRange { high_hz, ..spectral().range }) }
                    Number { name: "Quietest drawn", value: spectral().range.floor_db, home: whole.floor_db, range: (-120.0, -20.0), per_px: 0.5, step: 1.0, unit: " dB", onset: move |floor_db| range.call(SpectralRange { floor_db, ..spectral().range }) }
                }
                Gap {}
                Press { name: "Fill the gaps", icon: icon::FILL, off: !cuts, onpress: move |()| press_key.call(AudioKey::FillShownGaps) }
                Gap {}
                Press { name: "Find hits", word: if busy && !quantising() { "Finding\u{2026}" } else { "Find hits" }, off: busy, onpress: move |()| find.call(()) }
                Press { name: "Quantise bar", word: "Quantise", on: barred, off: !ready, onpress: move |()| press_key.call(AudioKey::QuantiseBar) }
                Press { name: "Places worth a listen", word: "Judge", on: judging_shown(), off: !ready, onpress: move |()| press_key.call(AudioKey::JudgeList) }
                if edited {
                    Gap {}
                    Press { name: "Edited", word: "Edited", on: side() == Side::Playing, onpress: move |()| switch.call(Side::Playing) }
                    Press { name: "Recorded", word: "Recorded", on: side() == Side::Recorded, onpress: move |()| switch.call(Side::Recorded) }
                }
                div { style: "flex:1 1 0; min-width:0;" }
                Press { name: "Follow the playhead", icon: icon::FOLLOW, on: following, onpress: move |()| send.call(Edit::View(AudioEditorAction::SetViewFollow { on: !following })) }
                Gap {}
                Press { name: "Zoom out", icon: icon::LESS_TIME, onpress: move |()| press_key.call(AudioKey::ZoomOut) }
                Press { name: "Zoom in", icon: icon::MORE_TIME, onpress: move |()| press_key.call(AudioKey::ZoomIn) }
                Press { name: "Shorter lanes", icon: icon::SHORTER, onpress: move |()| press_key.call(AudioKey::LanesShorter) }
                Press { name: "Taller lanes", icon: icon::TALLER, onpress: move |()| press_key.call(AudioKey::LanesTaller) }
                Press { name: "Shorter waveforms", icon: icon::QUIET, onpress: move |()| press_key.call(AudioKey::WavesShorter) }
                Press { name: "Taller waveforms", icon: icon::LOUD, onpress: move |()| press_key.call(AudioKey::WavesTaller) }
                Gap {}
                Press { name: "Show the selection", icon: icon::SELECTION, off: !has_selection, onpress: move |()| press_key.call(AudioKey::FitSelection) }
                Press { name: "Show everything", icon: icon::ALL, onpress: move |()| press_key.call(AudioKey::FitAll) }
            }
            if let Some(id) = single.filter(|_| properties()) {
                crate::properties::Properties { key: "{id.0}", project, id, playhead, reads, send, onpropose: {
                    let does = proposes.clone();
                    move |actions: Vec<item::ItemAction>| does(Effects {
                        preview: if actions.is_empty() { Preview::Clear } else { Preview::Show { actions: vec![Act::Cut(actions)], readout: None } },
                        cursor: None,
                        commit: Vec::new(),
                        holding: None,
                        armed: None,
                    })
                } }
            }
            if barred {
                QuantiseBar {
                    quantise: quantises,
                    groove: grooved,
                    comes,
                    working: trying.read().waits(),
                    part: picked_there.read().len() > 1,
                    busy,
                    onset: move |quantise| send.call(Edit::View(AudioEditorAction::SetQuantise { quantise })),
                    ongroove: move |x: f64| {
                        let Some(own) = rooted.borrow().clone() else { return };
                        spawn(async move {
                            let left = own.get_client_rect().await.map_or(0.0, |rect| rect.origin.x);
                            grooving.set(Some((x - left).max(0.0)));
                        });
                    },
                    onapply: move |()| apply.call(()),
                }
            }
            Overview {
                drawn: overviewed,
                aim: aim.clone(),
                live: live.clone(),
                extent,
                onlook: move |camera| turn.call(camera),
                onwide: move |now: f64| {
                    if *page.peek() != now {
                        page.set(now);
                    }
                },
            }
            div { style: "flex:1 1 0; min-height:0; display:flex;",
                div { style: "position:relative; flex:1 1 0; min-width:0; align-self:stretch;",
                    div { style: "position:absolute; left:0; top:0; bottom:0; width:{heads}px; overflow:hidden; border-right:1px solid {chrome.border.css()};",
                        Mics {
                            mics,
                            stand,
                            head,
                            kit,
                            onclass: move |(track, down): (track::TrackId, f64)| {
                                let (project, opened) = (project.peek(), opened.peek());
                                if let Some(shown) = opened.as_ref() {
                                    let class = shown.mics.iter().find(|mic| mic.track == track).and_then(|mic| mic.class.as_ref());
                                    menu.set(Some(Opened { at: (-heads / 2.0, down), rows: hits::drums_of(&hits::group(&project, shown), track, class) }));
                                }
                            },
                            onalone: move |(track, alone): (track::TrackId, bool)| send.call(Edit::View(AudioEditorAction::SetTrackAlone { track, alone })),
                            ontrigger: move |(track, on): (track::TrackId, bool)| {
                                let edit = opened.peek().as_ref().map(|shown| hits::mic_changed(&project.peek(), shown, track, |held| held.key = on));
                                if let Some(edit) = edit {
                                    send.call(Edit::Editing(edit));
                                }
                            },
                        }
                        // The rulers' heads: over the mics scrolled under them.
                        div { style: "position:absolute; left:0; top:0; right:0; height:{head}px; background:{chrome.surface_sunken.css()};",
                            Drums {
                                drums,
                                busy: busy,
                                onsense: move |(class, db): (editing::ClassLabel, f64)| {
                                    let group = opened.peek().as_ref().and_then(|shown| shown.group);
                                    if let Some(group) = group {
                                        send.call(Edit::Engine(hits::sensed(group, &class, db)));
                                    }
                                },
                            }
                        }
                    }
                    div {
                        "data-geometry": "audio-editor",
                        style: "position:absolute; left:{heads}px; top:0; right:0; bottom:0; overflow:hidden; touch-action:none; cursor:{cursor};",
                        onmouseleave: move |_| unlined.change(|live| live.line = None),
                        "data-pointer-capture": "",
                        onmousedown: pressed,
                        ondoubleclick: twice,
                        oncontextmenu: |event| event.prevent_default(),
                        onmousemove: move |event| moved(&event, true, &|at, held| Some(Raw::Move { at, held })),
                        onmouseup: move |event| let_go(&event, false, &|at, held| Some(Raw::Up { at, held })),
                        onwheel: wheeled,
                        onpointerdown: finger(Box::new(move |fingers, id, at| fingers.press(id, at, now(), on_hit(at)))),
                        onpointermove: finger(Box::new(Fingers::slide)),
                        onpointerup: finger(Box::new(move |fingers, id, at| fingers.lift(id, at, now()))),
                        onpointercancel: finger(Box::new(|fingers, _, _| {
                            fingers.gone();
                            Touched::Dropped
                        })),
                        Lanes {
                            sheet,
                            aim: aim.clone(),
                            media: arrived,
                            meter,
                            onsize: move |now: (f64, f64)| {
                                if *size.peek() != now {
                                    size.set(now);
                                }
                            },
                        }
                        Over { live, aim, classes: rows }
                        if spectral().drawn.spectrum() {
                            Readout { under: pointed }
                        }
                    }
                }
                if judging_shown() && (!narrow || listing()) {
                    Judging {
                        places: listed,
                        now: row,
                        tall,
                        sheet: narrow,
                        looping: looped,
                        working: judging_now.read().waits(),
                        more,
                        onclose: move |()| listing.set(false),
                        onpick: move |row| {
                            listing.set(false);
                            hear.call(row);
                        },
                        onloop: move |on: bool| {
                            send.call(Edit::View(AudioEditorAction::SetAuditionLoop { on }));
                            let again = hearing.peek().as_ref().map(|(_, row)| *row);
                            match again {
                                Some(row) if on => hear.call(row),
                                _ if !on => send.call(Edit::Unloop),
                                _ => {}
                            }
                        },
                        onaccept: move |()| accept.call(()),
                        onback: move |()| put_back.call(()),
                        onother: move |()| other_line.call(()),
                        onlock: can_lock().then(|| EventHandler::new(move |()| lock.call(()))),
                    }
                }
            }
            if judging_shown() && narrow {
                JudgeLine {
                    places: listed,
                    now: row,
                    more,
                    working: judging_now.read().waits(),
                    onopen: move |()| listing.set(true),
                    onstep: move |forward: bool| step.call(forward),
                    onaccept: move |()| accept.call(()),
                    onback: move |()| put_back.call(()),
                    onlock: can_lock().then(|| EventHandler::new(move |()| lock.call(()))),
                }
            }
            if let Some(Opened { at: (x, y), rows }) = menu() {
                Menu {
                    rows: rows.iter().map(|(word, on, _)| MenuRow::item(word.clone(), *on)).collect::<Vec<_>>(),
                    left: heads + x,
                    top: under + y,
                    width: 190.0,
                    room: Some((heads + size().0, under + size().1)),
                    on_pick: move |n: usize| {
                        if let Some((_, _, offer)) = rows.get(n) {
                            offered.call(offer.clone());
                        }
                    },
                    on_close: move |()| {
                        menu.set(None);
                        refocus.call(());
                    },
                }
            }
            if let Some((left, (rows, picks))) = grooving().zip(opened.read().as_ref().map(|shown| quantise::groove_rows(&project.read(), shown, quantises))) {
                Menu {
                    rows,
                    left,
                    top: bars,
                    width: 220.0,
                    room: Some((heads + size().0, under + size().1)),
                    on_pick: move |n: usize| {
                        if let Some(&(groove, follow_reference)) = picks.get(n) {
                            send.call(Edit::View(AudioEditorAction::SetQuantise { quantise: Quantise { groove, follow_reference, ..quantises } }));
                        }
                    },
                    on_close: move |()| {
                        grooving.set(None);
                        refocus.call(());
                    },
                }
            }
        }
    }
}

/// A finger's press, as the left button's.
fn down(at: Point) -> Raw {
    Raw::Down {
        at,
        held: tool::Held::default(),
        button: tool::Button::Left,
        clicks: 1,
    }
}

/// The first mic edited with the kit: what a key or a menu edits through.
fn kit_row(scene: &Scene) -> usize {
    scene.rows.iter().position(|row| !row.alone).unwrap_or(0)
}

/// What the tool in hand works on, over the lanes: as the song has it, or
/// with `cut` and `ridden` done.
fn marked(
    scene: &Scene,
    project: &ProjectState,
    plays: &[Rc<Vec<Item>>],
    cut: &[item::ItemAction],
    ridden: Option<&automation::AutomationAction>,
) -> Marked {
    let mut out = Marked::default();
    for (n, row) in scene.rows.iter().enumerate() {
        let parts = row.take.map(|lane| used(&project.compings, row.track, lane)).unwrap_or_default();
        out.used.extend(parts.into_iter().map(|(from, to)| (n, from, to)));
    }
    let (rides, pinned) = (scene.tool.is_on_the_line(), scene.tool == EditTool::Stretch);
    let Some((_, items)) = scene.audio.as_ref().filter(|_| rides || pinned) else {
        return out;
    };
    // What each mic plays, the drag's items in place of their own.
    let mut lanes: Vec<Cow<[Item]>> = plays
        .iter()
        .zip(&scene.rows)
        .take_while(|(_, row)| row.take.is_none())
        .map(|(items, _)| Cow::Borrowed(items.as_slice()))
        .collect();
    let mut now = items.clone();
    if !cut.is_empty() && cut.iter().all(|action| now.apply_in_place(action).is_ok()) {
        let named: BTreeSet<ItemId> = cuts::named(cut).collect();
        for lane in lanes.iter_mut().filter(|lane| lane.iter().any(|item| named.contains(&item.id))) {
            for item in lane.to_mut().iter_mut().filter(|item| named.contains(&item.id)) {
                if let Some(changed) = now.get(item.id) {
                    *item = changed.clone();
                }
            }
        }
    }
    if pinned {
        out.pins = lanes
            .iter()
            .enumerate()
            .flat_map(|(n, items)| pins::places(items).map(move |at| (n, at)))
            .collect();
        return out;
    }
    let changed = ridden.and_then(|action| scene.automation.apply(action).ok());
    let song = lines::Song {
        items: &now,
        automation: changed.as_ref().unwrap_or(&scene.automation),
        tempo: &scene.tempo,
    };
    let lanes: Vec<&[Item]> = lanes.iter().map(|lane| &**lane).collect();
    out.lines = lines::drawn(song, scene.line, &lanes, scene.points.as_ref());
    out
}

/// Whether what's shown has an edit to tell from its recording.
fn edited(project: &ProjectState, shown: &Shown) -> bool {
    shown
        .group
        .and_then(|group| project.editing.group(group))
        .is_some_and(|group| group.tracks.iter().any(|track| track.lanes.is_some()))
}

const fn other_side(side: Side) -> Side {
    match side {
        Side::Playing => Side::Recorded,
        Side::Recorded => Side::Playing,
    }
}

/// What's drawn where, by name: each hit in its row, each track's lane,
/// each item on it.
fn published(scene: &Scene, shown: Option<&Shown>, (width, height): (f64, f64)) -> Geometry {
    let mut geometry = pointer::geometry(scene.head, (width, height));
    let (Some(camera), Some(shown)) = (scene.aim.with(|camera| *camera), shown) else {
        return geometry;
    };
    let (from, to) = camera.shown(width);
    for mark in scene.marks.iter().filter(|mark| mark.at >= from && mark.at <= to) {
        let Some(row) = scene.classes.iter().position(|class| *class == mark.class) else {
            continue;
        };
        let line = Rect {
            x: camera.x_of(mark.at) - 5.0,
            y: RULER + row as f64 * HIT_ROW,
            w: 10.0,
            h: HIT_ROW,
        };
        geometry.anchors.push(
            Anchor::new(format!("audio-hit:{}", mark.id.0), "audio-hit", line)
                .inside(pointer::HEAD)
                .with("class", Value::Text(mark.class.0.as_str().into()))
                .with("at", Value::Num(mark.at))
                .with("selected", Value::Flag(scene.picked.contains(&mark.id))),
        );
    }
    for (n, (row, mic)) in scene.rows.iter().zip(&shown.mics).enumerate() {
        let y = scene.head + camera.y_of(n);
        if y + camera.lane < scene.head || y > height {
            continue;
        }
        let lane = format!("audio-lane:{}", row.track.0);
        geometry.anchors.push(
            Anchor::new(
                lane.as_str(),
                "audio-lane",
                Rect {
                    x: 0.0,
                    y,
                    w: width,
                    h: camera.lane,
                },
            )
            .inside(pointer::LANES)
            .with("name", Value::Text(mic.name.as_str().into())),
        );
        for slice in row.slices.iter().filter(|slice| slice.to > from && slice.from < to) {
            let (x, end) = (camera.x_of(slice.from), camera.x_of(slice.to));
            geometry.anchors.push(
                Anchor::new(
                    format!("{lane}:{}", slice.item.0),
                    "audio-item",
                    Rect {
                        x,
                        y,
                        w: end - x,
                        h: camera.lane,
                    },
                )
                .inside(lane.as_str())
                .with("item", Value::Num(slice.item.0 as f64))
                .with("start", Value::Num(slice.from))
                .with("length", Value::Num(slice.to - slice.from))
                .with("selected", Value::Flag(scene.selected.contains(&slice.item))),
            );
        }
    }
    geometry
}

#[must_use]
pub fn held_of(held: Modifiers) -> tool::Held {
    tool::Held {
        ctrl: held.ctrl(),
        shift: held.shift(),
        alt: held.alt(),
        meta: held.meta(),
    }
}

#[must_use]
pub fn button_of(button: Option<MouseButton>) -> Option<tool::Button> {
    match button? {
        MouseButton::Primary => Some(tool::Button::Left),
        MouseButton::Auxiliary => Some(tool::Button::Middle),
        MouseButton::Secondary => Some(tool::Button::Right),
        _ => None,
    }
}

/// How far the wheel turned, across and down: lines, a trackpad's pixels
/// as parts of one.
#[must_use]
pub fn turned(delta: dioxus::html::geometry::WheelDelta) -> (f64, f64) {
    use dioxus::html::geometry::WheelDelta;
    match delta {
        WheelDelta::Lines(by) => (by.x, by.y),
        WheelDelta::Pages(by) => (by.x * 10.0, by.y * 10.0),
        // A notch of a wheel is said as 40 px a line by some hosts.
        WheelDelta::Pixels(by) => (by.x / 40.0, by.y / 40.0),
    }
}
