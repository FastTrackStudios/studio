//! The editor on screen: its bar, the mics' heads, the painted lanes and
//! the one surface every gesture lands on.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use audio_editor::{AudioEditorAction, AudioKey, AudioView, Camera, Extent, Side};
use audio_editor_canvas::{Aim, Arrived, HIT_ROW, Held, Lanes, Live, Meter, Over, RULER, Sheet, head_height};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use item::{Item, ItemId};
use media::{MediaStoreRef, PeakStore as _, PeakStoreRef};
use project::ProjectState;
use tool::{Anchor, Geometry, Point, Rect, Value};
use tool_host::host::{Effects, Host, Preview, Raw};

use crate::Edit;
use crate::controls::{Gap, Press, icon};
use crate::drawn::{self, Marks, Sounds};
use crate::model::pointer::{self, Act, Hand, Row, Scene, SceneRef, Slice};
use crate::model::touch::{Fingers, Touched};
use crate::model::{Shown, look as looking, playing, shown};
use crate::remote::{AudioRemote, Served};
use crate::samples::Samples;

/// How wide the mics' heads are.
const HEADS: f64 = 168.0;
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

/// The editor of what `selected` and `view` open.
#[component]
pub fn AudioEditor(
    project: ReadSignal<ProjectState>,
    selected: ReadSignal<Vec<ItemId>>,
    view: ReadSignal<AudioView>,
    /// Seconds.
    playhead: ReadSignal<f32>,
    playing_now: ReadSignal<bool>,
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
    let side = use_memo(move || view.read().side);
    let plays = use_memo(move || {
        let (project, side) = (project.read(), side());
        opened
            .read()
            .as_ref()
            .map(|shown| {
                shown
                    .mics
                    .iter()
                    .map(|mic| Rc::new(playing(&project, mic.track, side)))
                    .collect::<Vec<Rc<Vec<Item>>>>()
            })
            .unwrap_or_default()
    });

    let sounds = use_hook(|| {
        stores.map(|stores| Sounds {
            samples: Some(Rc::new(RefCell::new(Samples::new(stores.media)))),
            peaks: stores.peaks,
        })
    });
    let arrived = use_hook(|| {
        let sounds = sounds.clone();
        Arrived(Rc::new(move || {
            sounds.as_ref().map_or(0, |sounds| {
                sounds
                    .peaks
                    .version()
                    .wrapping_add(sounds.samples.as_ref().map_or(0, |samples| samples.borrow().arrived() << 32))
            })
        }))
    });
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

    // ── what's drawn ────────────────────────────────────────────────────
    let marks = Marks::default();
    let class_names: Vec<(String, String)> = marks
        .classes
        .iter()
        .map(|class| (class.0.clone(), drawn::class_color(&look, class).css()))
        .collect();
    let head = head_height(marks.classes.len());
    rows.change(|rows| *rows = marks.classes.len());
    live.change(|live| live.inks = Some(drawn::inks(&look)));
    if let Some(shown) = opened.read().as_ref() {
        let (project, selected, plays) = (project.read(), selected.read(), plays.read());
        sheet.set(Some(Rc::new(drawn::sheet(
            &project,
            &look,
            shown,
            &plays,
            &selected,
            sounds.as_ref(),
            marks,
        ))));
        let mut scene = scene.borrow_mut();
        scene.head = head;
        scene.rows = shown
            .mics
            .iter()
            .zip(plays.iter())
            .map(|(mic, items)| Row {
                track: mic.track,
                alone: mic.alone,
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
        scene.selected.clone_from(&selected);
        // What there is to look at, and fitted to once for these tracks.
        let (width, height) = size();
        if width > 0.0 && height > head {
            let (start, end) = looking::span(plays.iter().flat_map(|items| items.iter()), |_| true).unwrap_or((0.0, 10.0));
            let extent = Extent {
                width,
                height: height - head,
                start: start.min(0.0),
                end,
                lanes: shown.mics.len() as u32,
            };
            scene.extent.set(Some(extent));
            let tracks: Vec<_> = shown.mics.iter().map(|mic| mic.track).collect();
            let kept = aim.with(|camera| *camera).filter(|_| fitted.borrow().as_ref() == Some(&tracks));
            let camera = match kept {
                Some(camera) => camera.held(&extent),
                None => looking::opening(
                    looking::span(plays.iter().flat_map(|items| items.iter()), |id| selected.contains(&id)),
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
    let does: Rc<dyn Fn(Effects<Act>)> = {
        let live = live.clone();
        Rc::new(move |effects: Effects<Act>| {
            let mut line = None;
            let mut run = |act: Act| match act {
                Act::Look(camera) => turn.call(camera),
                Act::Line(at, lane) => line = Some((at, lane)),
                Act::Edit(edit) => send.call(edit),
            };
            let keep = matches!(effects.preview, Preview::Keep);
            if let Preview::Show { actions, .. } = effects.preview {
                actions.into_iter().for_each(&mut run);
            }
            effects.commit.into_iter().for_each(&mut run);
            if !keep {
                live.change(|live| live.line = line);
            }
        })
    };
    let feed: Rc<dyn Fn(&Raw)> = {
        let (host, scene, does) = (host.clone(), scene.clone(), does);
        Rc::new(move |raw: &Raw| {
            let geometry = pointer::geometry(scene.borrow().head, *size.peek());
            let effects = host.borrow_mut().input(&geometry, raw);
            does(effects);
        })
    };
    let press_key = {
        let scene = scene.clone();
        use_callback(move |key: AudioKey| {
            let (camera, extent) = {
                let scene = scene.borrow();
                (scene.aim.with(|camera| *camera), scene.extent.get())
            };
            if key == AudioKey::SwitchSides {
                return send.call(Edit::View(other_side(side())));
            }
            let (Some(camera), Some(extent)) = (camera, extent) else { return };
            let picked = {
                let (plays, selected) = (plays.peek(), selected.peek());
                looking::span(plays.iter().flat_map(|items| items.iter()), |id| selected.contains(&id))
            };
            if let Some(next) = looking::key(key, camera, &extent, f64::from(*playhead.peek()), picked) {
                turn.call(next);
            }
        })
    };
    if let Some(remote) = &remote {
        let serving = use_hook(|| Rc::new(RefCell::new(None::<Rc<Served>>)));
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
        let remote = remote.clone();
        use_drop(move || {
            if let Some(served) = serving.borrow().as_ref() {
                remote.leave(served);
            }
        });
    }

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
    let pressed = |clicks: u8| {
        let mouse = mouse.clone();
        move |event: MouseEvent| {
            let button = button_of(event.trigger_button());
            mouse(&event, true, &|at, held| {
                button.map(|button| Raw::Down { at, held, button, clicks })
            });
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
    let touched: Rc<dyn Fn(Touched)> = {
        let (scene, feed) = (scene.clone(), feed);
        Rc::new(move |touched: Touched| {
            let (camera, extent, head) = {
                let scene = scene.borrow();
                (scene.aim.with(|camera| *camera), scene.extent.get(), scene.head)
            };
            let (Some(camera), Some(extent)) = (camera, extent) else { return };
            match touched {
                Touched::Nothing => {}
                Touched::Tap((x, y)) => {
                    let (at, held) = (Point { x, y }, tool::Held::default());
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
                            .lanes_zoomed(down, at.1 - head, &extent)
                            .scrolled(-by.0, -by.1, &extent),
                    );
                }
            }
        })
    };
    let finger = |then: fn(&mut Fingers, i32, (f64, f64)) -> Touched| {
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

    // ── the page ────────────────────────────────────────────────────────
    let chrome = &look.chrome;
    let Some(name) = opened.read().as_ref().map(|shown| shown.name.clone()) else {
        return rsx! {
            div { "data-audio-editor": "none", style: "flex:1 1 0; align-self:stretch; background:{chrome.surface_sunken.css()};" }
        };
    };
    let edited = {
        let project = project.read();
        opened
            .read()
            .as_ref()
            .and_then(|shown| shown.group)
            .and_then(|group| {
                project
                    .editing
                    .group(group)
                    .map(|group| group.tracks.iter().any(|track| track.lanes.is_some()))
            })
            .unwrap_or(false)
    };
    let following = view.read().following;
    let has_selection = !selected.read().is_empty();
    rsx! {
        div {
            "data-audio-editor": "{name}",
            tabindex: "0",
            style: "position:relative; flex:1 1 0; align-self:stretch; min-width:0; min-height:0; overflow:hidden; outline:none; user-select:none; \
                    display:flex; flex-direction:column; background:{chrome.surface_sunken.css()};",
            div {
                style: "flex:none; height:{BAR}px; padding:0 8px; display:flex; align-items:center; gap:2px; border-bottom:1px solid {chrome.border.css()};",
                div { "data-audio-name": "{name}", style: "flex:none; padding:0 10px 0 4px; max-width:220px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:13px; font-weight:600; color:{chrome.text_bright.css()};", "{name}" }
                if let Some(onnotes) = onnotes.filter(|_| opened.read().as_ref().is_some_and(|shown| shown.mics.len() == 1)) {
                    Press { name: "Audio", word: "Audio", on: true, onpress: |()| {} }
                    Press { name: "Notes", word: "Notes", onpress: move |()| onnotes.call(()) }
                    Gap {}
                }
                if edited {
                    Press { name: "Edited", word: "Edited", on: side() == Side::Playing, onpress: move |()| send.call(Edit::View(AudioEditorAction::ShowSide { side: Side::Playing })) }
                    Press { name: "Recorded", word: "Recorded", on: side() == Side::Recorded, onpress: move |()| send.call(Edit::View(AudioEditorAction::ShowSide { side: Side::Recorded })) }
                }
                div { style: "flex:1 1 0; min-width:0;" }
                Press { name: "Follow the playhead", icon: icon::FOLLOW, on: following, onpress: move |()| send.call(Edit::View(AudioEditorAction::SetFollow { on: !following })) }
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
            div { style: "position:relative; flex:1 1 0; min-height:0;",
                div { style: "position:absolute; left:0; top:0; bottom:0; width:{HEADS}px; overflow:hidden; border-right:1px solid {chrome.border.css()};",
                    Heads { project, opened, stand, head }
                    // The rulers' heads: over the mics scrolled under them.
                    div { style: "position:absolute; left:0; top:0; right:0; height:{head}px; background:{chrome.surface_sunken.css()};",
                        for (n, (class, ink)) in class_names.iter().enumerate() {
                            div {
                                key: "{class}",
                                "data-hit-row": "{class}",
                                style: "position:absolute; right:8px; top:{RULER + n as f64 * HIT_ROW}px; height:{HIT_ROW}px; line-height:{HIT_ROW}px; font-size:11px; color:{ink};",
                                "{class}"
                            }
                        }
                    }
                }
                div {
                    "data-geometry": "audio-editor",
                    style: "position:absolute; left:{HEADS}px; top:0; right:0; bottom:0; overflow:hidden; touch-action:none;",
                    onmousedown: pressed(1),
                    ondoubleclick: pressed(2),
                    onmousemove: move |event| moved(&event, true, &|at, held| Some(Raw::Move { at, held })),
                    onmouseup: move |event| let_go(&event, false, &|at, held| Some(Raw::Up { at, held })),
                    onwheel: wheeled,
                    onpointerdown: finger(|fingers, id, at| {
                        fingers.press(id, at);
                        Touched::Nothing
                    }),
                    onpointermove: finger(Fingers::slide),
                    onpointerup: finger(|fingers, id, _| fingers.lift(id)),
                    onpointercancel: finger(|fingers, _, _| {
                        fingers.gone();
                        Touched::Nothing
                    }),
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
                }
            }
        }
    }
}

fn other_side(side: Side) -> AudioEditorAction {
    AudioEditorAction::ShowSide {
        side: match side {
            Side::Playing => Side::Recorded,
            Side::Recorded => Side::Playing,
        },
    }
}

/// Each mic's name beside its lane.
#[component]
fn Heads(project: ReadSignal<ProjectState>, opened: ReadSignal<Option<Shown>>, stand: ReadSignal<(f64, f64)>, head: f64) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let (top, lane) = stand();
    let opened = opened.read();
    let mics = opened.as_ref().map(|shown| shown.mics.clone()).unwrap_or_default();
    let colors: Vec<String> = opened
        .iter()
        .flat_map(|shown| {
            shown
                .mics
                .iter()
                .map(|mic| drawn::mic_color(&project.read(), &look, shown, mic).css())
        })
        .collect();
    rsx! {
        for (n, mic) in mics.iter().enumerate() {
            div {
                key: "{mic.track.0}",
                "data-mic": "{mic.name}",
                style: "position:absolute; left:0; right:0; top:{head + n as f64 * lane - top}px; height:{lane - 1.0}px; padding:0 8px; box-sizing:border-box; overflow:hidden; \
                        display:flex; align-items:center; gap:7px; background:{chrome.surface.css()};",
                div {
                    style: "flex:none; width:4px; height:60%; max-height:40px; border-radius:2px; background:{colors[n]};",
                }
                div { style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:{chrome.text.css()};", "{mic.name}" }
            }
        }
    }
}

/// What's drawn where, by name: each track's lane, each item on it.
fn published(scene: &Scene, shown: Option<&Shown>, (width, height): (f64, f64)) -> Geometry {
    let mut geometry = pointer::geometry(scene.head, (width, height));
    let (Some(camera), Some(shown)) = (scene.aim.with(|camera| *camera), shown) else {
        return geometry;
    };
    let (from, to) = camera.shown(width);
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
