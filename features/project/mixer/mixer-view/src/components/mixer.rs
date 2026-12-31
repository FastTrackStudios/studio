//! Mixer Panel — a channel strip for every track, each drawn by the look's
//! pack (`mcp.strip`, `super::strip`).

use super::touch::{TouchHost, Touching, touch};
use crate::controls::{Execute, MeterFeed, run, use_strips, use_track_store};
use crate::prelude::*;
use mixer::{Levels, StripId};
use mixer_view_model::gang;
use mixer_view_model::hit::{self, Control};
use mixer_view_model::inserts::Ask;
use mixer_view_model::list::Row;
use mixer_view_model::pointer;
use mixer_view_model::{Edit, Refusal, Strip as Track};
use project::ProjectState;
use timeline::Timeline;

/// A strip's meter card, opened next to it by whoever holds the engine:
/// from the strip's menu, or by its name under a finger.
#[derive(Clone, Copy)]
pub struct TrackMeter(pub Signal<Option<(track::TrackId, f64)>>);

/// The mixer: a strip for every track of `project`, drawn from the view
/// model's rows, every edit handed to `execute`.
///
/// (Old Studio's panel polled a live `daw_control::Daw` for its tracks
/// and subscribed to its meters; this one is handed the project, the
/// arrangement's timeline and the meter readings, and holds no engine.)
#[component]
pub fn MixerPanel(
    /// A single full-height strip beside its inserts.
    #[props(default)]
    only: Option<StripId>,
    #[props(default)] fingers: Option<crate::Fingers>,
    /// Keep a short touch strip in a single column beside the inspector.
    #[props(default)]
    compact: bool,
    /// The project, as it is now.
    project: ProjectState,
    /// This person's presence and this window's view, when the mixer sits
    /// with an arrangement: what's selected, which folders are shut.
    /// Without one the mixer keeps its own folds.
    #[props(default)]
    timeline: Option<Timeline>,
    /// The engine's meter readings, by strip (a Measurement: read at the
    /// reader's pace). Without them every meter is at rest.
    #[props(default)]
    levels: Option<ReadSignal<Vec<(StripId, Levels)>>>,
    /// Where every edit goes: the project's actions and the timeline's.
    execute: Callback<Edit, Result<(), Refusal>>,
    /// The height the strips are drawn at.
    ///
    /// One number, not two: the strip is drawn at this height *and*
    /// collapses by it. `h-full` plus a separate collapse prop let the two
    /// disagree silently — the strip resolved its bands for one height and
    /// was stretched to another, so every measured offset landed in the
    /// wrong band.
    ///
    /// The default is a *seed*, not the answer: the panel measures its own
    /// strip row on mount and draws at what it finds, so a short dock does
    /// not clip the name plate and a tall one actually reaches the
    /// [`Collapse`] thresholds. The prop remains for a caller that knows
    /// its box better than a measurement would.
    #[props(default = 371.0)]
    height: f32,
    /// Told what the mixer draws (its strips, their steps and hit areas),
    /// each render: what tools, tests and scripts aim by.
    #[props(default)]
    on_geometry: Option<EventHandler<std::sync::Arc<tool::Geometry>>>,
    /// What the mixer costs, measured for whoever reports for the window.
    #[props(default)]
    meter: Option<mixer_canvas::Meter>,
    /// A host's hold on the mixer shown: an agent's pointer, the strips'
    /// scroll, where the strips are in the window ([`crate::MixerRemote`]).
    #[props(default)]
    remote: Option<crate::MixerRemote>,
    /// Told what the wheel asks (`mixer_view.scroll_mixer`), to run it as
    /// the named action it is (back through `remote`); none: the panel
    /// scrolls itself.
    #[props(default)]
    on_scroll: Option<EventHandler<mixer::MixerViewAction>>,
    /// The master's strip alone, to stand beside the tracks'.
    #[props(default)]
    master: bool,
    #[props(default)] layout: mixer_view_model::views::Layout,
) -> Element {
    let hand = super::fingers::use_hand(fingers);
    let selected: Vec<track::TrackId> = timeline
        .as_ref()
        .map(|timeline| timeline.presence.tracks.clone())
        .unwrap_or_default();
    // What the faders are: the tracks' own levels, or the sends to one.
    let own_faders = use_signal(|| None);
    let mut faders = try_use_context::<super::rack::FadersShown>().map_or(own_faders, |shown| shown.0);
    let sends_to = faders().filter(|to| project.tracks.get(*to).is_some());
    let local = mixer_store::use_folder_state();
    let mut folders = fingers.map_or(local, |host| host.folded);
    let mut measured_h = use_signal(|| Option::<f32>::None);
    // An edit made on the sends' faders is the sends'.
    let edited = project.clone();
    let execute = use_callback(move |edit: Edit| {
        execute.call(match sends_to {
            Some(to) => mixer_view_model::faders::edit(&edited, to, edit),
            None => edit,
        })
    });
    let execute = use_context_provider(|| Execute(execute));

    // The vector controls read their track from here, reseeded from the
    // view model's rows whenever the project changes.
    let mut strips = mixer_view_model::strips(&project, timeline.as_ref());
    if let Some(to) = sends_to {
        for strip in &mut strips {
            mixer_view_model::faders::strip(&project, to, strip);
        }
    }
    mixer_store::use_missing_ports(&mut strips);
    let levels_shown = mixer_store::use_meters();
    use_strips(use_track_store(), strips.clone());

    // Shut folders: the timeline's when there is one, the panel's own when not.
    let folded = timeline
        .as_ref()
        .map_or_else(|| folders.read().clone(), |timeline| timeline.view.folded.clone());
    let scope = try_use_context::<super::rack::InsertsHost>()
        .and_then(|h| h.scope)
        .and_then(|scope| scope())
        .filter(|(id, _)| project.tracks.get(*id).is_some());
    let visible = || layout.bank(&project, &strips, &folded, scope);
    let (track_list, depths) = if master {
        (vec![mixer_view_model::master(&project)], vec![0])
    } else if let Some(id) = only {
        let rows: Vec<_> = strips.iter().filter(|s| s.id == id).cloned().collect();
        let depths = vec![0; rows.len()];
        (rows, depths)
    } else {
        visible()
    };
    // The inserts of the strips on the other side of the master's edge: the
    // two racks are as tall as each other, so every fader lines up.
    let beside: Vec<effect_chains::Owner> = if master {
        visible().0.iter().map(|strip| owner_of(strip.id)).collect()
    } else {
        vec![effect_chains::Owner::Master]
    };
    // Measured beats seeded: the strips draw at the row the dock actually
    // gave them, or the prop until the measurement lands.
    let mut dock_height = use_signal(|| height);
    let strip_h = measured_h.read().unwrap_or(height);
    // A strip's input menu, open: whose, and where in the strips' box.
    let mut choosing_input = use_signal(|| None::<(Track, f64, f64)>);
    // One of a strip's other lists, open: which, whose, and where.
    let mut matrix = use_signal(|| false);
    let track_meter = try_use_context::<TrackMeter>();
    let mut list_open = use_signal(|| None::<(hit::Menu, StripId, f64, f64)>);
    // The inserts with their controls shown, and a preset being named.
    let own_open = use_signal(Vec::new);
    let inserts_open = try_use_context::<super::rack::InsertsShown>().map_or(own_open, |shown| shown.0);
    let naming = use_signal(|| None);
    let inserts_host = try_use_context::<super::rack::InsertsHost>();

    // A lone strip's own hold (`super::strip`), none held in the panel:
    // the panel's pointer is the mixer's tool, run by the tool host.
    use_context_provider(|| super::strip::FaderHeld(Signal::new(None)));
    let store = use_track_store();
    let drafts = store.drafts();
    let touches = try_use_context::<TouchHost>();
    let hands = try_use_context::<crate::Hands>();
    let peers = hands.map(|h| (h.others)()).unwrap_or_default();
    let rides = try_use_context::<super::touch::RidesHost>();
    let blocked = move || {
        if let Some(mut host) = inserts_host {
            host.refused.set(Some(
                "An envelope controls this value. Use Trim/Read or write a pass in Touch.".into(),
            ));
        }
    };
    let feel = crate::core::sensitivity::DragSensitivity::DEFAULT;
    let feel = mixer_view_model::gesture::Feel {
        normal_pixels: feel.normal_pixels,
        fine_multiplier: feel.fine_multiplier,
    };
    // What the tool reads (the strips shown, the value controls' mouse
    // map), the tool host that runs it, and the geometry it aims by.
    let values = try_use_context::<value_drag::ValueMap>().unwrap_or_default();
    let scene = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(pointer::Scene::default())));
    let tools = use_hook(|| {
        let tool: Box<dyn tool::Tool<Action = pointer::Act>> = Box::new(pointer::MixerTool::new(scene.clone()));
        let mut host = tool_host::host::Host::new(vec![tool], pointer::profile());
        // Armed, the mixer's tool hears the keys: Enter over a control types it.
        host.arm(pointer::MIXER);
        std::rc::Rc::new(std::cell::RefCell::new(host))
    });
    // A value being typed over a strip's control: whose, which, and the
    // box it's typed in (the strips' coordinates), what's typed so far, and
    // why the last try was refused.
    let mut typing = use_signal(|| None::<Typing>);
    let aimed = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(std::sync::Arc::new(tool::Geometry::default()))));
    // The surface's top in the window, as a press found it: a move or a
    // release anywhere over the panel is placed against it.
    let surface_top = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0.0f64)));

    // The strips as the canvas draws them (`mixer_canvas`): each from the
    // project's row, a held fader's draft over it, its folder step
    // over it when it's in a folder or is one.
    let look = ::theme::current::use_look();
    // The hit areas reach as far as the strips are seen: laid out again as
    // that changes, or a panel made wider had strips that took no press.
    let mut measured_w = use_signal(|| 0.0f64);
    let hover = use_hook(mixer_canvas::Hover::new);
    let mut hovered = use_signal(|| 0u64);
    // What the control under the pointer is ([`tip`]): nothing once it's
    // pressed or the strips roll under it, until the pointer is on another.
    let mut tip = use_signal(|| None::<components::ToldWords>);
    let compact = compact && fingers.is_some();
    let shown: Vec<(Track, bool, bool)> = track_list
        .iter()
        .enumerate()
        .map(|(i, track)| {
            // The project's own row, as this render has it (the track
            // store follows it a render later, through an effect).
            let mut live = track.clone();
            super::strip::held_drafts(&mut live, drafts);
            for peer in &peers {
                if peer.ride.on.0 == live.id {
                    peer.show(&mut live);
                }
            }
            let stepped = only.is_none() && !compact && (live.is_folder || depths[i] > 0);
            let collapsed = folded.iter().any(|folder| StripId::Track(*folder) == live.id);
            (live, stepped, collapsed)
        })
        .collect();

    let pinned = matches!(only,Some(StripId::Track(id)) if layout.pins.contains(&id));
    let width = if pinned || master && fingers.is_none() {
        super::strip::strip_width(&look)
    } else if only.is_some() {
        56.
    } else if compact {
        super::fingers::compact_width(strip_h)
    } else if fingers.is_some() {
        super::fingers::width(strip_h)
    } else {
        use mixer_view_model::views::Width;
        match layout.width {
            Width::Narrow => 68.,
            Width::Wide => 120.,
            Width::Auto => super::strip::width_in(super::strip::strip_width(&look), shown.len(), measured_w()),
        }
    };
    let canvas_strips = {
        let strips: Vec<mixer_canvas::Strip> = shown
            .iter()
            .enumerate()
            .map(|(i, (track, stepped, collapsed))| {
                let top = if *stepped { STEP_H } else { 0.0 };
                let values = super::strip::strip_values(&look, track, (width, (strip_h - top).max(1.0)), Levels::default(), None)
                    .flag("ui.fingers", fingers.is_some())
                    .flag("ui.compact", compact)
                    .flag("ui.mixing", fingers.is_some() || layout.hide_channel)
                    .flag("track.collapsed", *collapsed)
                    .text("ui.pressed", super::strip::pressed(&track.guid, drafts));
                let values = peers
                    .iter()
                    .filter(|p| p.ride.on.0 == track.id)
                    .fold(values, |values, p| p.badge(values));
                let step = stepped.then(|| {
                    let own = track.color.map(|c| ::theme::Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
                    let values = ::theme::pages::Values::new()
                        .color("folder.tint", look.track(own))
                        .num("folder.level", f64::from(depths[i]));
                    mixer_canvas::Step {
                        key: hash_of(&values.key()),
                        values,
                    }
                });
                mixer_canvas::Strip {
                    guid: track.guid.clone(),
                    key: hash_of(&values.still_key()),
                    values,
                    step,
                }
            })
            .collect();
        std::rc::Rc::new(mixer_canvas::Strips {
            pages: look.pages.clone(),
            ink: ::theme::pages::paint_of(look.chrome.text),
            strips,
            width: f64::from(width),
            step_h: f64::from(STEP_H),
        })
    };
    let strips_shown = use_hook(mixer_canvas::Shown::new);
    strips_shown.set(canvas_strips.clone());

    // Where the strips are scrolled: the canvas's camera, moved here (no
    // native scroll, no element moved).
    let aim = use_hook(mixer_canvas::Aim::new);
    let meters = use_hook(mixer_canvas::Meters::new);
    let scroll = use_hook(|| {
        std::rc::Rc::new(std::cell::Cell::new(
            fingers.filter(|_| !master).map_or(0.0, |host| *host.bank.peek()),
        ))
    });
    // The same for the inserts over them, which are elements: only they are
    // drawn again as it moves.
    let mut scrolled = use_signal(|| 0.0f64);
    let view_w = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0.0f64)));
    // The room and a strip's width, as the strips were last laid out.
    let laid_out = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    let reveal = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None)));
    // A keyboard insertion comes through the window command, outside
    // the strip menu. Selection can arrive one publication after the row.
    let appended = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((track_list.len(), None))));
    let last = track_list.last().and_then(|strip| match strip.id {
        StripId::Track(id) => Some(id),
        _ => None,
    });
    let (count, pending) = appended.get();
    let pending = if track_list.len() == count + 1 {
        last
    } else {
        pending.filter(|id| Some(*id) == last)
    };
    if let Some(id) = pending
        && selected.as_slice() == [id]
    {
        reveal.set(Some(id));
        appended.set((track_list.len(), None));
    } else {
        appended.set((track_list.len(), pending));
    }
    let length = canvas_strips.length();
    if let Some(id) = reveal.get()
        && project.tracks.get(id).is_some()
    {
        reveal.set(None);
        scroll.set(length);
    }
    {
        // The strip something is shown beside the mixer for stays in view.
        let room = (view_w.get(), f64::from(width));
        let before = laid_out.replace(room);
        let kept = remote
            .as_ref()
            .and_then(crate::MixerRemote::kept)
            .or_else(|| selected.first().copied())
            .filter(|_| before != room);
        if let Some(nth) = kept.and_then(|kept| track_list.iter().position(|strip| strip.id == StripId::Track(kept))) {
            scroll.set(crate::remote::still_in_view(scroll.get(), nth, before, room));
        }
        let at = scroll.get().clamp(0.0, (length - view_w.get()).max(0.0));
        scroll.set(at);
        aim.set(mixer_canvas::Camera {
            scroll: at,
            width: view_w.get(),
            ..aim.get().unwrap_or_default()
        });
        if *scrolled.peek() != at {
            scrolled.set(at);
        }
    }
    // The geometry: every strip, its folder step and its page's hit areas,
    // in the strips' own coordinates (`visible` the scroll), for tools,
    // tests and scripts to aim by.

    {
        let mut scene = scene.borrow_mut();
        scene.strips = shown.iter().map(|(track, ..)| track.clone()).collect();
        scene.values = values.0.borrow().1.clone();
        scene.feel = feel;
    }
    // The page layout belongs to this rendering of the strips. Scrolls
    // keep it, but any change of fields, look or height starts afresh.
    let places = std::rc::Rc::new(Vec::from_iter((0..canvas_strips.strips.len()).map(|_| std::cell::OnceCell::new())));
    let publish = {
        let places = places.clone();
        let (aimed, strips, scene) = (aimed.clone(), canvas_strips.clone(), scene.clone());
        move |at, width| {
            let next = std::sync::Arc::new(geometry(&strips, &scene.borrow().strips, &places, (at, width, f64::from(strip_h))));
            *aimed.borrow_mut() = next.clone();
            if let Some(on_geometry) = on_geometry {
                on_geometry.call(next);
            }
        }
    };
    publish(scroll.get(), view_w.get());
    // The overview and input see the viewport. Keep a stable aim for
    // the touch canvas, including its first frame before measurement.
    let buffered = use_hook(mixer_canvas::Aim::new);
    let (paint_aim, paint_left, span) = if fingers.is_some() && !master {
        let room = view_w.get();
        let (left, wide) = if room > 0. && length > room {
            super::fingers::paint_window(scroll.get(), room, length)
        } else {
            (scroll.get(), room)
        };
        buffered.set(mixer_canvas::Camera {
            scroll: left,
            width: wide,
            ..Default::default()
        });
        (buffered, left, (wide > room).then_some(wide))
    } else {
        (aim.clone(), scroll.get(), None)
    };
    // A view action on the strips' scroll: the wheel's, an agent's, `session do`'s.
    let scroll_by: crate::remote::Scroll = {
        let (scroll, view_w, aim) = (scroll.clone(), view_w.clone(), aim.clone());
        std::rc::Rc::new(move |action: mixer::MixerViewAction| {
            let at = action.scrolled(scroll.get(), length - view_w.get())?;
            if at != scroll.get() {
                scroll.set(at);
                let mut scrolled = scrolled;
                scrolled.set(at);
                publish(at, view_w.get());
                // Touch moves the canvas and its camera together on render.
                if fingers.is_none() {
                    aim.set(mixer_canvas::Camera {
                        scroll: at,
                        ..aim.get().unwrap_or_default()
                    });
                }
            }
            Ok(())
        })
    };
    let bank = try_use_context::<Signal<super::overview::Bank>>().filter(|_| !master && only.is_none());
    let room = measured_w();
    let overflow = !compact && room > 0. && length > room + 0.5;
    if let Some(bank) = bank {
        let mut visible = bank.peek().overflow;
        if *visible.peek() != overflow {
            visible.set(overflow);
        }
    }
    let native = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let move_bank = scroll_by.clone();
    let go = use_callback(move |x: f64| {
        let action = mixer::MixerViewAction::ScrollMixerTo { x };
        if let Some(run) = on_scroll {
            run.call(action);
        } else {
            let _ = move_bank(action);
        }
        if let Some(mut host) = fingers {
            host.bank.set(x);
            if let Some(surface) = native.peek().clone() {
                spawn(async move {
                    let _ = surface
                        .scroll(dioxus::html::geometry::PixelsVector2D::new(x, 0.), ScrollBehavior::Instant)
                        .await;
                });
            }
        }
    });
    // The wheel: the named action, run by the window when it has one.
    let wheel = {
        let scroll_by = scroll_by.clone();
        move |lines: f64| {
            let action = mixer::MixerViewAction::ScrollMixer { by: lines * WHEEL_PX };
            match on_scroll {
                Some(on_scroll) => on_scroll.call(action),
                // A wheel's lines are always a number.
                None => drop(scroll_by(action)),
            }
        }
    };
    // Where the strips' box is in the window, as the last press or render
    // found it: what an agent's window points are placed against.
    let origin = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    let mut surface_box: Signal<Option<std::rc::Rc<MountedData>>> = use_signal(|| None);
    // The feed served last, taken back when the panel goes.
    let serving = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<crate::remote::Feed>)));
    let leaving = (remote.clone(), serving.clone());
    use_drop(move || {
        if let (Some(remote), Some(feed)) = (&leaving.0, leaving.1.borrow().as_ref()) {
            remote.leave(feed);
        }
    });
    // Where an agent's pointer last was, in the window.
    let last_point = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<(f64, f64)>)));
    if let (Some(remote), Some(mounted)) = (remote.clone(), surface_box.peek().clone()) {
        let origin = origin.clone();
        spawn(async move {
            if let Ok(rect) = mounted.get_client_rect().await {
                origin.set((rect.origin.x, rect.origin.y));
                remote.place_surface((rect.origin.x, rect.origin.y, rect.size.width, rect.size.height));
            }
        });
    }

    // What the tool says, done: a held control drawn at its value, then
    // written once; an edit run; a folder folded; the input list opened.
    // Worked out from the project, or from it as the faders have it.
    let song = std::rc::Rc::new(project.clone());
    let sent = sends_to.map(|to| std::rc::Rc::new(mixer_view_model::faders::song(&project, to)));
    let mut anchor = use_signal(|| None::<track::TrackId>);
    let picked = if sends_to.is_none() { selected.clone() } else { Vec::new() };
    let grouped = {
        let picked = picked.clone();
        let (song, sent) = (song.clone(), sent.clone());
        move |edit: Edit, alone: bool| match &sent {
            Some(_) if mixer_view_model::faders::is_of_a_send(&edit) => edit,
            _ => gang::selected(&song, &picked, edit, alone),
        }
    };
    let gripped = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<Gripped>)));
    // Where the pointer last was in a drag, in the strips' coordinates.
    let dragged = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<tool::Point>)));
    let apply = {
        let (shown, song, gripped, grouped) = (shown.clone(), song.clone(), gripped.clone(), grouped.clone());
        let aimed_now = aimed.clone();
        let levels_shown = levels_shown.clone();
        move |effects: tool_host::host::Effects<pointer::Act>, at: (f64, f64)| {
            // A held control drawn at its value, on its strip and on those
            // that follow it; which strips those are.
            // Heard as it moves, too: and on which it's being written.
            // Its envelopes are read as it's taken hold of, not as they move on.
            let riding = || rides.map(|host| host.0.peek().clone()).unwrap_or_default();
            let from = |drag: hit::Drag| match &sent {
                Some(sent) if matches!(drag, hit::Drag::Volume | hit::Drag::Pan) => sent,
                _ => &song,
            };
            let hold = |guid: &str, drag: hit::Drag, value: f64, alone: bool| -> (Vec<gang::Moved>, Vec<StripId>) {
                let mut drafts = drafts;
                let Some(id) = mixer_view_model::id_of(guid) else {
                    return (Vec::new(), Vec::new());
                };
                if drag == hit::Drag::Volume && shown.iter().any(|(track, _, _)| track.id == id && track.volume_locked) {
                    return (Vec::new(), Vec::new());
                }
                let mut gripped = gripped.borrow_mut();
                let gripped = gripped.get_or_insert_with(|| Gripped {
                    id,
                    sends_to,
                    rides: riding(),
                });
                // The faders changed under the hand, or it has nothing there.
                if gripped.sends_to != sends_to || sends_to.is_some_and(|to| !mixer_view_model::faders::moves(&song, to, id, drag)) {
                    return (Vec::new(), Vec::new());
                }
                let moved = gang::held_selection(from(drag), &gripped.rides, id, drag, value, alone, &picked);
                if hands.is_some_and(|hands| moved.iter().any(|m| hands.busy(m.id, drag))) {
                    return (Vec::new(), Vec::new());
                }
                let written = touch(
                    touches,
                    Touching::Held(moved.iter().filter_map(|moved| Some((moved.id, drag, moved.told?))).collect()),
                );
                for moved in &moved {
                    drafts.set(&mixer_view_model::guid_of(moved.id), crate::controls::Held::of(drag), moved.seen);
                }
                (moved, written)
            };
            if let tool_host::host::Preview::Show { actions, .. } = &effects.preview {
                for act in actions {
                    if let pointer::Act::Set { guid, drag, value, alone } = act {
                        hold(guid, *drag, *value, *alone);
                    }
                }
            }
            // Escape in the middle of a drag, or a list opened over it: the
            // faders back where they were.
            let set = effects.commit.iter().any(|act| matches!(act, pointer::Act::Set { .. }));
            if effects.preview == tool_host::host::Preview::Clear && !set {
                let mut drafts = drafts;
                drafts.cancel();
                touch(touches, Touching::LetGo);
                gripped.take();
            }
            let mut open = |which: hit::Menu, guid: &str| {
                if let Some(strip) = mixer_view_model::id_of(guid) {
                    list_open.set(Some((which, strip, at.0, at.1)));
                }
            };
            for act in effects.commit {
                let strip = |guid: &str| shown.iter().map(|(track, ..)| track).find(|track| track.guid == guid).cloned();
                match act {
                    // A press where a track sends nothing makes no send.
                    pointer::Act::Edit(edit) | pointer::Act::EditAlone(edit) if nothing_sent(&song, sends_to, &edit) => {}
                    pointer::Act::Reset { edit, .. } if nothing_sent(&song, sends_to, &edit) => {}
                    pointer::Act::Reset { guid, drag, edit } => {
                        let edit = match (&sent, mixer_view_model::id_of(&guid)) {
                            (Some(_), _) if mixer_view_model::faders::is_of_a_send(&edit) => edit,
                            (_, Some(id)) => gang::put_back(&song, &picked, id, drag, edit),
                            (_, None) => edit,
                        };
                        run(execute, "mixer", edit);
                    }
                    pointer::Act::ClearClips => levels_shown.clear_clips(),
                    pointer::Act::Edit(edit) => run(execute, "mixer", grouped(edit, false)),
                    pointer::Act::EditAlone(edit) => run(execute, "mixer", grouped(edit, true)),
                    pointer::Act::Set { guid, drag, value, alone } => {
                        if drag == hit::Drag::Volume
                            && let Some(track) = strip(&guid).filter(|track| track.volume_locked)
                        {
                            hand.notice.show(track.id);
                            continue;
                        }
                        let what = crate::controls::Held::of(drag);
                        let (moved, written) = hold(&guid, drag, value, alone);
                        if moved.iter().any(|m| m.own.is_none() && !written.contains(&m.id)) {
                            blocked();
                        }
                        let edit = gang::release(from(drag), &moved, drag, &written, alone, &picked);
                        // Written to their envelopes, or nothing of their own to
                        // set: the strips' own levels stay.
                        let kept = |moved: &gang::Moved| edit.is_none() || written.contains(&moved.id);
                        let mut drafts = drafts;
                        if moved.is_empty() {
                            drafts.cancel();
                        }
                        let (kept, set): (Vec<&gang::Moved>, Vec<&gang::Moved>) = moved.iter().partition(|moved| kept(moved));
                        for moved in kept {
                            drafts.forget(&mixer_view_model::guid_of(moved.id), what);
                        }
                        if let Some(edit) = edit {
                            let set: Vec<String> = set.iter().map(|moved| mixer_view_model::guid_of(moved.id)).collect();
                            crate::controls::commit_group(execute, drafts, edit, what, &set);
                        }
                        // After the level's in the project: the fader glides to it.
                        touch(touches, Touching::LetGo);
                        gripped.take();
                    }
                    pointer::Act::Select { track, range, toggle } => {
                        let visible: Vec<_> = shown
                            .iter()
                            .filter_map(|(row, ..)| match row.id {
                                StripId::Track(id) => Some(id),
                                _ => None,
                            })
                            .collect();
                        let selection = timeline.as_ref().map(|t| t.presence.tracks.as_slice()).unwrap_or_default();
                        let start = anchor().filter(|id| selection.contains(id)).or_else(|| selection.last().copied());
                        let (action, next) = mixer_view_model::select_name(track, range, toggle, start, &visible);
                        anchor.set(Some(next));
                        run(execute, "select", Edit::Timeline(action));
                    }
                    pointer::Act::Fold { guid } => {
                        let Some(track) = strip(&guid) else { continue };
                        match (&timeline, track.id) {
                            // Shared with the arrangement: the timeline's fold.
                            (Some(timeline), _) => run(execute, "fold", mixer_view_model::fold(&track, timeline).map(Edit::from)),
                            (None, StripId::Track(id)) => {
                                let mut folds = folders.write();
                                match folds.iter().position(|folder| *folder == id) {
                                    Some(at) => {
                                        folds.remove(at);
                                    }
                                    None => folds.push(id),
                                }
                            }
                            (None, StripId::Master(_)) => {}
                        }
                    }
                    pointer::Act::OpenInput { guid } => {
                        if let Some(track) = strip(&guid) {
                            choosing_input.set(Some((track, at.0, super::input_menu::menu_top(at.1, f64::from(strip_h)))));
                        }
                    }
                    pointer::Act::Open { guid, menu } => open(menu, &guid),
                    pointer::Act::Type { guid, entry } => {
                        if let Some(track) = strip(&guid) {
                            typing.set(Some(Typing::over(&riding_strip(&track, rides), entry, &aimed_now.borrow())));
                        }
                    }
                }
            }
        }
    };

    // A disappeared strip cannot take a release. Cancel through the
    // same tool path as Escape so grouped drafts and touch end together.
    let missing = |id| matches!(id,StripId::Track(track) if project.tracks.get(track).is_none());
    let lost_drag = gripped.borrow().as_ref().is_some_and(|grip| missing(grip.id));
    let lost_field = typing
        .peek()
        .as_ref()
        .and_then(|field| mixer_view_model::id_of(&field.guid))
        .is_some_and(missing);
    if lost_drag {
        let effects = tools.borrow_mut().input(
            &aimed.borrow(),
            &tool_host::host::Raw::Key {
                name: "Escape".into(),
                held: tool::Held::NONE,
            },
        );
        apply.clone()(effects, (0.0, 0.0));
        dragged.set(None);
    }
    if lost_field {
        typing.set(None);
    }
    if (lost_drag || lost_field)
        && let Some(mut host) = inserts_host
    {
        host.refused.set(Some("The track was removed.".into()));
    }

    // Who's under a point (strips' coordinates): the strip, and its step or
    // its page's hit area there.
    let under = {
        let canvas_strips = canvas_strips.clone();
        move |x: f64, y: f64| -> Option<(usize, Option<String>, bool)> {
            let index = (x / canvas_strips.width.max(1.0)).floor();
            if index < 0.0 {
                return None;
            }
            let index = index as usize;
            let strip = canvas_strips.strips.get(index)?;
            let top = if strip.step.is_some() { canvas_strips.step_h } else { 0.0 };
            if y < top {
                return Some((index, None, true));
            }
            let size = (canvas_strips.width, (f64::from(strip_h) - top).max(1.0));
            let point = kurbo::Point::new(x - index as f64 * canvas_strips.width, y - top);
            Some((
                index,
                canvas_strips.pages.hit(mixer_canvas::STRIP, size, &strip.values, point),
                false,
            ))
        }
    };

    // An agent's pointer: placed on the geometry, then given to the tool
    // host as the mouse's events are (a double click as the panel's).
    if let Some(remote) = &remote {
        let (tools, aimed, origin, apply, wheel, last) = (
            tools.clone(),
            aimed.clone(),
            origin.clone(),
            std::cell::RefCell::new(apply.clone()),
            wheel.clone(),
            last_point.clone(),
        );
        let feed: crate::remote::Feed = std::rc::Rc::new(move |input: crate::remote::PointerInput| {
            use crate::remote::{Aim, Pointed, PointerInput, in_window, place};
            use tool_host::host::Raw;
            let geometry = aimed.borrow().clone();
            let from = last.get();
            let point = |aim: Option<&Aim>| -> Result<tool::Point, String> {
                match aim {
                    Some(aim) => place(&geometry, aim, origin.get()).ok_or_else(|| format!("{aim:?} isn't drawn in the mixer")),
                    None => {
                        let (x, y) = from.ok_or("the pointer isn't anywhere yet: say where")?;
                        Ok(place(&geometry, &Aim::Window { x, y }, origin.get()).expect("a window point is always placed"))
                    }
                }
            };
            let mut committed = Vec::new();
            let mut give = |raw: Raw, at: tool::Point| {
                let effects = tools.borrow_mut().input(&geometry, &raw);
                committed.extend(effects.commit.iter().map(crate::remote::committed));
                (apply.borrow_mut())(effects, (at.x - geometry.visible.x, at.y));
            };
            let at = match input {
                PointerInput::Press { at, held, button, clicks } => {
                    let at = point(Some(&at))?;
                    give(
                        Raw::Down {
                            at,
                            held,
                            button,
                            clicks: clicks.max(1),
                        },
                        at,
                    );
                    if clicks >= 2 {
                        give(Raw::Up { at, held }, at);
                    }
                    at
                }
                PointerInput::Move { to, held } => {
                    let at = point(Some(&to))?;
                    give(Raw::Move { at, held }, at);
                    at
                }
                PointerInput::Release { at, held } => {
                    let at = point(at.as_ref())?;
                    give(Raw::Up { at, held }, at);
                    at
                }
                PointerInput::Wheel { at, lines } => {
                    let at = point(at.as_ref())?;
                    wheel(lines);
                    at
                }
                PointerInput::Place { at } => point(Some(&at))?,
            };
            let now = in_window(&geometry, at, origin.get());
            last.set(Some(now));
            Ok(Pointed { from, at: now, committed })
        });
        remote.serve(feed.clone(), scroll_by.clone());
        *serving.borrow_mut() = Some(feed);
    }
    // A move or a release anywhere over the panel: to the tool host, placed
    // in the strips' coordinates against the surface found at the press.
    let follow = {
        let dragged = dragged.clone();
        let (tools, aimed, surface_top, scroll, mut apply, gripped) = (
            tools.clone(),
            aimed.clone(),
            surface_top.clone(),
            scroll.clone(),
            apply.clone(),
            gripped.clone(),
        );
        move |evt: MouseEvent, up: bool| {
            let client = evt.client_coordinates();
            let mut at = tool::Point {
                x: client.x + scroll.get(),
                y: client.y - surface_top.get(),
            };
            // Let go of where nobody told us (another window, a lock
            // screen): the pointer comes back with no button down, and the
            // control stays where the hand last had it.
            let lost = !up && gripped.borrow().is_some() && evt.held_buttons().is_empty();
            if lost {
                at = dragged.get().unwrap_or(at);
            }
            dragged.set(Some(at));
            let up = up || lost;
            let held = held_of(evt.modifiers());
            let raw = if up {
                tool_host::host::Raw::Up { at, held }
            } else {
                tool_host::host::Raw::Move { at, held }
            };
            let effects = tools.borrow_mut().input(&aimed.borrow(), &raw);
            apply(effects, (at.x - scroll.get(), at.y));
        }
    };
    let (mut follow_move, mut follow_up, mut follow_leave) = (follow.clone(), follow.clone(), follow);

    // The master's panel is one strip wide: its lists open over the tracks'.
    let (cut, aside) = if master || pinned { ("visible", 600.0) } else { ("hidden", 0.0) };

    rsx! {
        if bank.is_some() && overflow {
            super::overview::Overview{
                strips:strips_shown.clone(),aim:aim.clone(),meters:meters.clone(),
                range:super::overview::Range{length,room},scrolled,go,
                names:shown.iter().map(|s|s.0.name.clone()).collect::<Vec<_>>(),
            }
        }
        div { "data-mixer": "",
            onresize: move |evt| {
                if let Ok(size) = evt.get_content_box_size() && size.height > 0. && *dock_height.peek()!=size.height as f32 {
                    dock_height.set(size.height as f32);
                }
            }, style: "height:100%; width:100%; display:flex; flex-direction:column; overflow:{cut}; background:{look.mixer.strip.css()};",
            onmousemove: move |evt: MouseEvent| follow_move(evt, false),
            onmouseup: move |evt: MouseEvent| follow_up(evt, true),
            // A held control goes on past the panel's edge (the strips keep the
            // pointer, `data-pointer-capture`): the button let go ends it. A
            // browser's page has no such hold, and it ends here.
            onmouseleave: move |evt: MouseEvent| {
                if cfg!(target_arch = "wasm32") || evt.held_buttons().is_empty() {
                    follow_leave(evt, true);
                }
            },
            // One meter feed for the whole mixer, and its readings copied to
            // the canvas (a leaf: a meter moving renders it alone).
            if let Some(levels) = levels {
                MeterFeed { levels }
            }
            MeterCopy { guids: shown.iter().map(|(track, ..)| track.guid.clone()).collect::<Vec<_>>(), meters: meters.clone() }
            HoverCopy { hovered }

            super::touch::RideCopy { meters: meters.clone(), drafts, scene: super::touch::Shared(scene.clone()) }

            // What the faders are, when not the tracks' own levels: the
            // master's panel as tall, so its fader stays in line.
            if let Some(to) = sends_to {
                SendsBar { name: (!master).then(|| project.tracks.get(to).map(|track| track.name.clone())).flatten(), onshut: move |()| faders.set(None) }
            }

            // The tracks' inserts, over their strips.
            if fingers.is_none() && !layout.hide_rack { super::rack::InsertRack {
                project: project.clone(),
                owners: shown.iter().map(|(track, ..)| owner_of(track.id)).collect::<Vec<_>>(),
                beside,
                picked: selected.clone(),
                width: f64::from(width),
                scroll: scrolled,
                room: (view_w.get(), f64::from(dock_height()) - if sends_to.is_some(){32.}else{0.}),
                aside,
                open: inserts_open,
                naming,
            } }

            // The strips: one painted widget, and one surface over it that
            // takes every press, move and wheel.
            div {
                "data-pointer-capture": "strips",
                "data-tips": "",
                style: "position:relative; flex:1 1 0; min-height:0; overflow:{cut};",
                onresize: {let room=view_w.clone(); move |evt| {
                    if let Ok(size_box) = evt.get_content_box_size()
                        && size_box.height > 0.0
                    {
                        room.set(size_box.width);
                        if *measured_w.peek()!=size_box.width {measured_w.set(size_box.width);}
                        measured_h.set(Some(size_box.height as f32));
                    }
                }},
                onmounted: move |evt: MountedEvent| {
                    surface_box.set(Some(evt.data()));
                    spawn(async move {
                        for _ in 0..8 {
                            if let Ok(rect) = evt.get_client_rect().await
                                && rect.size.height > 0.0
                            {
                                measured_h.set(Some(rect.size.height as f32));
                                return;
                            }
                            Yield(false).await;
                        }
                    });
                },
                onwheel: {
                    let (view_w, wheel) = (view_w.clone(), wheel.clone());
                    move |evt: WheelEvent| {
                        evt.prevent_default();
                        tip.set(None);
                        let lines = match evt.delta() {
                            dioxus::html::geometry::WheelDelta::Lines(lines) => lines.y + lines.x,
                            dioxus::html::geometry::WheelDelta::Pixels(px) => (px.y + px.x) / WHEEL_PX,
                            dioxus::html::geometry::WheelDelta::Pages(pages) => (pages.y + pages.x) * view_w.get() / WHEEL_PX,
                        };
                        wheel(lines);
                    }
                },
                onmousemove: {
                    let (under, scroll, shown, hover, canvas_strips) =
                        (under.clone(), scroll.clone(), shown.clone(), hover.clone(), canvas_strips.clone());
                    let (tools, aimed) = (tools.clone(), aimed.clone());
                    move |evt: MouseEvent| {
                        // Where on the surface (its canvas has the same
                        // coordinates): the strips' coordinates, scrolled.
                        let on = evt.element_coordinates();
                        let (x, y) = (on.x + scroll.get(), on.y);
                        let aimed_at = under(x, y).and_then(|(index, name, _)| Some((index, Control::named(name.as_deref()?)?)));
                        hover.set(aimed_at.and_then(|(index, area)| Some((shown.get(index)?.0.guid.clone(), area.name()))));
                        if *hovered.peek() != hover.changes() {
                            hovered.set(hover.changes());
                            let open = list_open.peek().is_some() || typing.peek().is_some() || choosing_input.peek().is_some();
                            tip.set(aimed_at.filter(|_| !open).and_then(|(index, area)| {
                                let strip = canvas_strips.strips.get(index)?;
                                strip_tip(&shown.get(index)?.0, area, strip, &aimed.borrow(), scroll.get())
                            }));
                        }
                        // The tool hears where the pointer is (no button
                        // held: a drag's moves are its own): Enter types there.
                        if evt.held_buttons().is_empty() {
                            let at = tool::Point { x, y };
                            let _hover = tools.borrow_mut().input(&aimed.borrow(), &tool_host::host::Raw::Move { at, held: held_of(evt.modifiers()) });
                        }
                    }
                },
                // Keys to the tool host: Enter over a control types its value.
                tabindex: "0",
                onkeydown: {
                    let (tools, aimed, mut apply) = (tools.clone(), aimed.clone(), apply.clone());
                    let track = selected.last().copied();
                    move |evt: KeyboardEvent| {
                        if typing.peek().is_some() {
                            return;
                        }
                        let name = evt.key().to_string();
                        let mods = evt.modifiers();
                        if !mods.ctrl() && !mods.alt() && !mods.meta() {
                            // Drop the project read before the edit publishes its result.
                            let lane = inserts_host.zip(track).and_then(|(host, id)| {
                                mixer_view_model::passes::shortcut(&host.song.peek(), id, &name, mods.shift())
                            });
                            if let Some(edit) = lane {
                                evt.prevent_default();
                                evt.stop_propagation();
                                if !evt.is_auto_repeating() {
                                    run(execute, "automation", edit);
                                }
                                return;
                            }
                        }
                        let effects = tools.borrow_mut().input(&aimed.borrow(), &tool_host::host::Raw::Key { name, held: held_of(evt.modifiers()) });
                        if !effects.commit.is_empty() {
                            evt.prevent_default();
                            evt.stop_propagation();
                        }
                        apply(effects, (0.0, 0.0));
                    }
                },
                // A press, and a double click (sent after its press and
                // release, as the arrangement sends it): to the tool host.
                onmousedown: {
                    let (tools, aimed, surface_top, scroll, mut apply, origin) = (tools.clone(), aimed.clone(), surface_top.clone(), scroll.clone(), apply.clone(), origin.clone());
                    move |evt: MouseEvent| {
                        let on = evt.element_coordinates();
                        let client = evt.client_coordinates();
                        surface_top.set(client.y - on.y);
                        origin.set((client.x - on.x, client.y - on.y));
                        tip.set(None);
                        let at = tool::Point { x: on.x + scroll.get(), y: on.y };
                        let button = if evt.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) { tool::Button::Right } else { tool::Button::Left };
                        let raw = tool_host::host::Raw::Down { at, held: held_of(evt.modifiers()), button, clicks: 1 };
                        let effects = tools.borrow_mut().input(&aimed.borrow(), &raw);
                        apply(effects, (on.x, on.y));
                    }
                },
                ondoubleclick: {
                    let (tools, aimed, scroll, mut apply) = (tools.clone(), aimed.clone(), scroll.clone(), apply.clone());
                    move |evt: MouseEvent| {
                        let on = evt.element_coordinates();
                        let at = tool::Point { x: on.x + scroll.get(), y: on.y };
                        let held = held_of(evt.modifiers());
                        let pressed = tools.borrow_mut().input(&aimed.borrow(), &tool_host::host::Raw::Down { at, held, button: tool::Button::Left, clicks: 2 });
                        apply(pressed, (on.x, on.y));
                        let released = tools.borrow_mut().input(&aimed.borrow(), &tool_host::host::Raw::Up { at, held });
                        apply(released, (on.x, on.y));
                    }
                },
                {
                    let canvas = rsx! {
                        mixer_canvas::Canvas {
                            strips: strips_shown.clone(),
                            aim: paint_aim,
                            meters: Some(meters.clone()),
                            hover: Some(hover.clone()),
                            meter: meter.clone(),
                            // Its laid-out size is the strips' height: what their
                            // pages, their hit areas and the geometry are laid out at.
                            onsize: {
                                let view_w = view_w.clone();
                                move |(width, height): (f64, f64)| {
                                    // The surface measures the viewport when the canvas extends beyond it.
                                    if span.is_some() { return; }
                                    view_w.set(width);
                                    if *measured_w.peek() != width {
                                        measured_w.set(width);
                                    }
                                    if *measured_h.peek() != Some(height as f32) {
                                        measured_h.set(Some(height as f32));
                                    }
                                }
                            },
                            style: "position:absolute; left:0; top:0; right:0; bottom:0;",
                        }
                    };
                    match fingers {
                        Some(host) => super::fingers::surface(
                            host, hand, execute, &canvas_strips, &shown, &places,
                            (view_w.get(), f64::from(strip_h)), master, scroll_by.clone(), native,
                            canvas, paint_left, span, compact,
                        ),
                        None => canvas,
                    }
                }
                mixer_store::UnlockVolume { notice: hand.notice }
                components::Told { words: tip }
                // Said once: the master's and a pinned strip stand beside the others.
                if !master && !pinned {
                    super::learn::Waiting {}
                }
                // Where the strips' box is, unmoved by the scroll: what the
                // published geometry is placed against.
                div { "data-strips": "origin", "data-geometry": "mixer", style: "position:absolute; left:0; top:0; right:0; bottom:0; pointer-events:none;" }
                if let Some((track, left, top)) = choosing_input() {
                    super::input_menu::StripInputMenu { track, left, top, onchosen: move |()| choosing_input.set(None) }
                }
                if let Some((which, strip, left, top)) = list_open() {
                    super::strip_list::AskList {
                        named: which.name(),
                        rows: rows_of(which, &project, strip, &selected, sends_to, inserts_host, &riding_now(rides)),
                        finds: finds_of(which, &project, strip, &selected),
                        left,
                        top,
                        room: (view_w.get(), f64::from(strip_h)),
                        aside,
                        onpick: {
                            let project = project.clone();
                            let reveal=reveal.clone();
                            move |ask: Ask| match ask {
                                // As it's shown: a send's level times its envelope.
                                Ask::Edit(edit @ Edit::Project(project::ProjectAction::Routing(_))) => {
                                    let ask = Ask::Edit(mixer_view_model::rides::typed(&riding_now(rides), edit));
                                    super::rack::done(&project, ask, owner_of(strip), execute, inserts_host, inserts_open, naming);
                                }
                                Ask::Edit(Edit::Together(ref actions)) if matches!(actions.first(),Some(project::ProjectAction::Track(track::TrackAction::AddTrack{..})))=>{
                                    if let Some(project::ProjectAction::Track(track::TrackAction::AddTrack{track}))=actions.first(){reveal.set(Some(track.id));}
                                    super::rack::done(&project, ask, owner_of(strip), execute, inserts_host, inserts_open, naming);
                                }
                                Ask::Meter(id) => if let Some(TrackMeter(mut selected))=track_meter { selected.set(Some((id,left))); },
                                Ask::GroupMatrix => matrix.set(true),
                                Ask::Faders(to) => faders.set(to),
                                ask => super::rack::done(&project, ask, owner_of(strip), execute, inserts_host, inserts_open, naming),
                            }
                        },
                        onchosen: move |()| list_open.set(None),
                    }
                }
                if matrix() {
                    super::strip_list::GroupMatrix {project:project.clone(), edit:move |edit|run(execute,"groups",edit),close:move |_|matrix.set(false)}
                }
                // A value typed over a control: Enter sets it (a refusal
                // keeps the field open and says why), and so does going
                // elsewhere, but for a refusal; Escape leaves it as it was.
                if let Some(now) = typing() {
                    {
                        let left = now.rect.0 - scroll.get();
                        let (top, w, h) = (now.rect.1, now.rect.2.max(64.0), now.rect.3.max(22.0));
                        let refused = now.refused.clone();
                        let border = if refused.is_some() { "#e5484d" } else { "#3b82f6" };
                        let (shown, grouped) = (shown.clone(), grouped.clone());
                        // What's typed, set: the entry as it was refused, else none.
                        let set = std::rc::Rc::new(move || {
                            let now = typing.peek().clone()?;
                            // Nothing typed: it stays as it is.
                            if now.text.trim().is_empty() {
                                return None;
                            }
                            let track = shown.iter().map(|(track, ..)| track).find(|track| track.guid == now.guid)?;
                            // `+3` is from the level it shows.
                            match mixer_view_model::entry::typed(now.entry, &riding_strip(track, rides), &now.text) {
                                Ok(edit) => {
                                    let riding = riding_now(rides);
                                    let control=match now.entry{
                                        hit::Entry::Volume=>Some(hit::Drag::Volume),
                                        hit::Entry::Pan=>Some(hit::Drag::Pan),
                                        hit::Entry::Send(send)=>Some(hit::Drag::Send(send)),
                                        _=>None,
                                    };
                                    if control.is_some_and(|drag|mixer_view_model::rides::own(&riding,track.id,drag,1.).is_none()){
                                        blocked();
                                        return None;
                                    }
                                    let edit = mixer_view_model::rides::typed(&riding, edit);
                                    run(execute, "mixer", grouped(edit, false));
                                    None
                                }
                                Err(why) => Some(Typing { refused: Some(why.to_string()), ..now }),
                            }
                        });
                        let left_with = set.clone();
                        rsx! {
                            input {
                                "data-strip-entry": "{now.entry:?}",
                                "data-refused": "{refused.clone().unwrap_or_default()}",
                                r#type: "text",
                                value: "{now.text}",
                                placeholder: "{now.now}",
                                title: "{refused.clone().unwrap_or_default()}",
                                style: "position:absolute; z-index:5; left:{left}px; top:{top}px; width:{w}px; height:{h}px; box-sizing:border-box; padding:0 4px; font-size:12px; font-variant-numeric:tabular-nums; background:#0b0b0d; color:#f4f4f5; border:1px solid {border}; border-radius:4px; outline:none;",
                                onmounted: move |evt: MountedEvent| async move {
                                    let _ = evt.set_focus(true).await;
                                },
                                // Its own presses: never the strips' under it.
                                onmousedown: move |evt: MouseEvent| evt.stop_propagation(),
                                ondoubleclick: move |evt: MouseEvent| evt.stop_propagation(),
                                oninput: move |evt: FormEvent| {
                                    let mut now = typing.write();
                                    if let Some(now) = now.as_mut() {
                                        now.text = evt.value();
                                        now.refused = None;
                                    }
                                },
                                onkeydown: move |evt: KeyboardEvent| {
                                    evt.stop_propagation();
                                    match evt.key().to_string().as_str() {
                                        "Escape" => typing.set(None),
                                        "Enter" => {
                                            let refused = set();
                                            typing.set(refused);
                                        }
                                        _ => {}
                                    }
                                },
                                onblur: move |_| {
                                    let _ = left_with(); // A refusal goes with the field.
                                    typing.set(None);
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The line over the strips while the faders are the sends to `name` (none:
/// kept empty, beside the panel that says it): a press puts them back.
#[component]
fn SendsBar(name: Option<String>, onshut: EventHandler<()>) -> Element {
    let accent = ::theme::current::use_look().chrome.accent.css();
    rsx! {
        div { style: "flex:0 0 32px; height:32px; box-sizing:border-box; display:flex; align-items:center; border-bottom:2px solid {accent};",
            if let Some(name) = name {
                button {
                    "data-sends-on-faders": "{name}",
                    r#type: "button",
                    style: "height:100%; padding:0 14px; border:0; background:transparent; color:{accent}; font-size:13px; font-weight:600; display:flex; align-items:center; gap:10px; cursor:pointer;",
                    onmousedown: move |evt: MouseEvent| evt.stop_propagation(),
                    onclick: move |_| onshut.call(()),
                    "Sends to {name}"
                    span { style: "font-size:15px;", "×" }
                }
            }
        }
    }
}

/// What a drag was taken hold of in: the faders as they were, and where the
/// envelopes played them.
struct Gripped {
    id: StripId,
    sends_to: Option<track::TrackId>,
    rides: Vec<mixer_view_model::rides::Ride>,
}

/// Whether `edit`, made on the faders of the sends to `sends_to`, is on a
/// strip that sends nothing there.
fn nothing_sent(project: &ProjectState, sends_to: Option<track::TrackId>, edit: &Edit) -> bool {
    use mixer::MixerAction::{SetMute, SetPan, SetVolume};
    let Edit::Project(project::ProjectAction::Mixer(SetVolume { id, .. } | SetPan { id, .. } | SetMute { id, .. })) = edit else {
        return false;
    };
    sends_to.is_some_and(|to| !mixer_view_model::faders::sends_there(project, to, *id))
}

/// `strip` with the level its fader shows: its envelope's part of it too.
fn riding_strip(strip: &Track, rides: Option<super::touch::RidesHost>) -> Track {
    let riding = riding_now(rides);
    let shown = |drag: hit::Drag, own: f64| mixer_view_model::rides::shown(&riding, strip.id, drag, own);
    let mut strip = strip.clone();
    strip.volume = shown(hit::Drag::Volume, strip.volume);
    if let Some(send) = &mut strip.send {
        send.gain = shown(hit::Drag::Send(send.id), send.gain);
    }
    strip
}

/// Where the envelopes play the strips' controls as this is asked.
fn riding_now(rides: Option<super::touch::RidesHost>) -> Vec<mixer_view_model::rides::Ride> {
    rides.map(|host| host.0.peek().clone()).unwrap_or_default()
}

/// Whose effects strip `id`'s inserts are.
fn owner_of(id: StripId) -> effect_chains::Owner {
    match id {
        StripId::Track(track) => effect_chains::Owner::Track(track),
        StripId::Master(_) => effect_chains::Owner::Master,
    }
}

/// What typing finds in list `which` of `strip`: where it could be sent, and
/// where it could go.
fn finds_of(which: hit::Menu, project: &ProjectState, strip: StripId, picked: &[track::TrackId]) -> Vec<Row<Ask>> {
    use mixer_view_model::{output, sends};
    let StripId::Track(track) = strip else { return Vec::new() };
    let (to_send, to_go) = match which {
        hit::Menu::Routing => (true, true),
        hit::Menu::Sends => (true, false),
        hit::Menu::Output => (false, true),
        _ => return Vec::new(),
    };
    let mut rows = Vec::new();
    if to_send {
        rows.extend(sends::finds(project, track, picked));
    }
    if to_go {
        rows.extend(output::finds(project, track, picked));
    }
    rows.into_iter().map(|row| row.map(&Ask::Edit)).collect()
}

/// The list button `which` of `strip` opens.
fn rows_of(
    which: hit::Menu,
    project: &ProjectState,
    strip: StripId,
    picked: &[track::TrackId],
    sends_to: Option<track::TrackId>,
    host: Option<super::rack::InsertsHost>,
    riding: &[mixer_view_model::rides::Ride],
) -> Vec<Row<Ask>> {
    use mixer_view_model::{groups, inserts, modes, output, rides, sends};
    let edits = |rows: Vec<Row>| rows.into_iter().map(|row| row.map(&Ask::Edit)).collect();
    let lock = || {
        let of = match strip {
            StripId::Track(id) => project.mixer.strip(id),
            StripId::Master(_) => project.mixer.master,
        };
        mixer_view_model::staging::lock(strip, of.volume_locked, of.locked_level)
    };
    match (which, strip) {
        (hit::Menu::Envelope(control), _) => {
            let rows = |song: &ProjectState| mixer_view_model::passes::control_rows(song, strip, control, sends_to);
            let mut entries: Vec<_> = edits(host.map_or_else(|| rows(project), |host| rows(&host.song.read())));
            if control == hit::Control::Fader && sends_to.is_none() {
                entries.insert(0, lock());
            }
            if sends_to.is_none() {
                entries.extend(super::learn::rows(strip, control));
            }
            entries
        }
        (hit::Menu::Sends, StripId::Track(track)) => {
            let menu = |song: &ProjectState| sends::menu(&rides::sends_heard(song, riding), track);
            let mut rows: Vec<_> = edits(host.map_or_else(|| menu(project), |host| menu(&host.song.read())));
            rows.extend(mixer_view_model::faders::menu(project, track, sends_to));
            rows
        }
        (hit::Menu::Group, StripId::Track(track)) => {
            let mut rows = edits(groups::menu(project, track, picked));
            if project.groups.all().next().is_some() {
                rows.insert(
                    1,
                    Row::Pick {
                        label: "Group links…".into(),
                        checked: false,
                        edit: Ask::GroupMatrix,
                    },
                );
            }
            rows
        }
        (hit::Menu::Output, StripId::Track(track)) => edits(output::menu(project, track, picked)),
        (hit::Menu::Routing, StripId::Track(track)) => {
            let mut rows: Vec<_> = edits(output::routing(project, track, picked));
            let sends = rows_of(hit::Menu::Sends, project, strip, picked, sends_to, host, riding);
            rows.push(Row::Sub("Sends and receives".into(), sends));
            rows
        }
        (hit::Menu::Automation, _) => {
            let mut rows = modes::automation_menu(project, strip, picked);
            if let (Some(host), StripId::Track(track)) = (host, strip) {
                rows.extend(mixer_view_model::passes::menu(
                    &host.song.read(),
                    &host.timeline.read().presence,
                    track,
                ));
            }
            let mut entries: Vec<_> = edits(rows);
            if let (Some(host), StripId::Master(_)) = (host, strip) {
                for (label, control) in [
                    ("Volume", hit::Control::Fader),
                    ("Balance", hit::Control::Pan),
                    ("Mute", hit::Control::Mute),
                ] {
                    entries.push(Row::Sub(
                        label.into(),
                        edits(mixer_view_model::passes::control_rows(&host.song.read(), strip, control, None)),
                    ));
                }
            }
            if let Some(previews) = host.and_then(|h| h.previews) {
                entries.extend(previews.call(strip));
            }
            entries
        }
        (hit::Menu::PanMode, _) => edits(modes::pan_menu(project, strip, picked)),
        (hit::Menu::Fx, _) => inserts::chain_menu(project, owner_of(strip), picked, &super::rack::presets()),
        (hit::Menu::Strip, _) => {
            let lists = [
                ("Output", hit::Menu::Output),
                ("Sends", hit::Menu::Sends),
                ("Inserts", hit::Menu::Fx),
                ("Automation", hit::Menu::Automation),
                ("Pan", hit::Menu::PanMode),
                ("Groups", hit::Menu::Group),
            ];
            let lists = lists
                .into_iter()
                .map(|(label, which)| (label, rows_of(which, project, strip, picked, sends_to, host, riding)));
            let colours = match strip {
                StripId::Track(id) => edits(modes::colours(project, id, picked)),
                StripId::Master(_) => Vec::new(),
            };
            let staging = match strip {
                StripId::Track(track) => {
                    let of = project.mixer.strip(track);
                    let mut rows = mixer_view_model::staging::menu(track, picked, of.volume_locked, of.locked_level);
                    if try_consume_context::<TrackMeter>().is_none() {
                        rows.retain(|row| !matches!(row, Row::Pick { edit: Ask::Meter(_), .. }));
                    }
                    rows
                }
                StripId::Master(_) => mixer_view_model::staging::report(
                    project.mixer.strips().filter_map(|(id, strip)| strip.volume_locked.then_some(id)),
                    "Check locked faders…",
                )
                .into_iter()
                .collect(),
            };
            let reference = match strip {
                StripId::Track(track) => Some(mixer_view_model::staging::reference(track, project.mixer.reference)),
                StripId::Master(_) => None,
            };
            let mixes = match strip {
                StripId::Track(_) => Vec::new(),
                StripId::Master(_) => {
                    let mut rows = edits(mixer_view_model::mixes::menu(project));
                    if host.and_then(|h| h.versions).is_some() {
                        rows.insert(
                            0,
                            Row::Pick {
                                label: "Snapshots…".into(),
                                checked: false,
                                edit: Ask::MixVersions,
                            },
                        );
                    }
                    rows.insert(
                        0,
                        Row::Pick {
                            label: "Copy mix from song…".into(),
                            checked: false,
                            edit: Ask::TransferMix,
                        },
                    );
                    rows
                }
            };
            lists
                .chain([
                    ("Gain stage", staging),
                    ("Mixes", mixes),
                    ("Controller", super::learn::all(strip)),
                    ("Colour", colours),
                ])
                .filter(|(_, rows)| !rows.is_empty())
                .map(|(label, rows)| Row::Sub(label.into(), rows))
                .chain([lock()])
                .chain([false, true].into_iter().filter_map(|vca| {
                    let StripId::Track(id) = strip else { return None };
                    host?.show_only?;
                    if mixer_view_model::spill::members(project, id, vca).len() <= 1 {
                        return None;
                    }
                    Some(Row::Pick {
                        label: if vca { "Spill VCA" } else { "Show only folder / bus" }.into(),
                        checked: false,
                        edit: Ask::ShowOnly(id, vca),
                    })
                }))
                .chain(match strip {
                    StripId::Track(id) if host.and_then(|h| h.print_path).is_some() => {
                        let path = project::prints::returns(project, id);
                        let back = path.iter().any(|i| project::prints::owners(i).contains(&id.0));
                        (back || path.iter().any(|i| !i.muted || !project::prints::owners(i).is_empty())).then(|| Row::Pick {
                            label: if back { "Back to print…" } else { "Mix live from here…" }.into(),
                            checked: false,
                            edit: Ask::PrintPath(id),
                        })
                    }
                    _ => None,
                })
                .chain(reference)
                .chain(match strip {
                    StripId::Track(id) if host.and_then(|h| h.render_stems).is_some() => Some(Row::Pick {
                        label: "Render stems…".into(),
                        checked: false,
                        edit: Ask::RenderStems(output::chosen(id, picked)),
                    }),
                    _ => None,
                })
                .chain(match strip {
                    StripId::Track(id) => Some(Row::Pick {
                        label: "Freeze or unfreeze…".into(),
                        checked: false,
                        edit: Ask::Freeze(id),
                    }),
                    _ => None,
                })
                .collect()
        }
        // The master goes to the outputs, and is in no group. The input's
        // list is its own (`input_menu`); icons' lands with #856.
        (hit::Menu::Sends | hit::Menu::Routing | hit::Menu::Group | hit::Menu::Output, StripId::Master(_))
        | (hit::Menu::Input | hit::Menu::Icon, _) => Vec::new(),
    }
}

/// A value being typed over a strip's control.
#[derive(Debug, Clone, PartialEq)]
struct Typing {
    guid: String,
    entry: mixer_view_model::hit::Entry,
    /// Where the field goes, the strips' coordinates: `(x, y, w, h)`.
    rect: (f64, f64, f64, f64),
    /// What it holds now, shown in the empty field (what's typed replaces it).
    now: String,
    text: String,
    refused: Option<String>,
}

impl Typing {
    /// Typing over `entry` on `track`, its field on the control's own box
    /// (its readout's, for a fader), what it holds now written in it.
    fn over(track: &Track, entry: mixer_view_model::hit::Entry, geometry: &tool::Geometry) -> Typing {
        use mixer_view_model::hit::Entry;
        let areas: &[&str] = match entry {
            Entry::Volume => &["readout", "fader"],
            Entry::Pan => &["pan"],
            Entry::Trim => &["trim"],
            Entry::Send(_) => &["send-level"],
            Entry::Name => &["name"],
            Entry::Notes => &["notes"],
        };
        let rect = areas
            .iter()
            .find_map(|area| {
                geometry
                    .anchors
                    .iter()
                    .find(|anchor| anchor.id.as_ref() == format!("strip:{}@{area}", track.guid))
            })
            .or_else(|| {
                geometry
                    .anchors
                    .iter()
                    .find(|anchor| anchor.id.as_ref() == format!("strip:{}", track.guid))
            })
            .map_or((0.0, 0.0, 64.0, 22.0), |anchor| {
                (anchor.rect.x, anchor.rect.y, anchor.rect.w, anchor.rect.h.min(28.0))
            });
        Typing {
            guid: track.guid.clone(),
            entry,
            rect,
            now: mixer_view_model::entry::shown(entry, track),
            text: String::new(),
            refused: None,
        }
    }
}

/// The keys held, as the tool host has them.
fn held_of(modifiers: Modifiers) -> tool::Held {
    tool::Held {
        shift: modifiers.shift(),
        ctrl: modifiers.ctrl(),
        alt: modifiers.alt(),
        meta: modifiers.meta(),
    }
}

/// How far a wheel's line scrolls the strips, pixels.
pub(super) const WHEEL_PX: f64 = 48.0;

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// What a pointer resting on control `on` of `track` is told, and its box on
/// the surface, the strips rolled by `scroll`. A name is said when `drawn`
/// had to cut it.
fn strip_tip(
    track: &Track,
    on: Control,
    drawn: &mixer_canvas::Strip,
    placed: &tool::Geometry,
    scroll: f64,
) -> Option<components::ToldWords> {
    let says = match on {
        Control::Name => (drawn.values.text_of("track.label")? != track.name).then(|| track.name.clone())?,
        on => mixer_view_model::tip::tip(on, track)?,
    };
    let at = placed.get(&format!("strip:{}@{}", track.guid, on.name()))?.rect;
    Some((says, [at.x - scroll, at.y, at.w, at.h]))
}

/// What the mixer publishes of what it draws: each strip (`strip:<guid>`,
/// its name and track), its folder step (`step:<guid>`) and its page's hit
/// areas (`strip:<guid>@<control>`), in the strips' coordinates.
fn geometry(
    strips: &mixer_canvas::Strips,
    shown: &[Track],
    places: &[std::cell::OnceCell<::theme::pages::Places>],
    (scroll, width, height): (f64, f64, f64),
) -> tool::Geometry {
    use tool::{Anchor, Rect, Value};
    let mut anchors = Vec::new();
    // Before the first size report (or with a headless event host),
    // keep the first strip addressable without laying out the song.
    let visible = strips.between(scroll, scroll + if width > 0.0 { width } else { strips.width });
    for (index, (strip, track)) in strips.strips.iter().zip(shown).enumerate() {
        let x = index as f64 * strips.width;
        let top = if strip.step.is_some() { strips.step_h } else { 0.0 };
        let id = format!("strip:{}", strip.guid);
        let mut anchor = Anchor::new(
            id.clone(),
            "strip",
            Rect {
                x,
                y: top,
                w: strips.width,
                h: (height - top).max(1.0),
            },
        )
        .with("name", Value::Text(track.name.as_str().into()));
        if let StripId::Track(track) = track.id {
            anchor = anchor.with("track", Value::Num(track.0 as f64));
        }
        anchors.push(anchor);
        if strip.step.is_some() {
            anchors.push(
                Anchor::new(
                    format!("step:{}", strip.guid),
                    "step",
                    Rect {
                        x,
                        y: 0.0,
                        w: strips.width,
                        h: strips.step_h,
                    },
                )
                .with("name", Value::Text(track.name.as_str().into())),
            );
        }
        // The strip itself is always addressable. Lay out controls only
        // for strips meeting the viewport, including partial strips.
        if !visible.contains(&index) {
            continue;
        }
        let layout = places[index].get_or_init(|| {
            strips
                .pages
                .places(mixer_canvas::STRIP, (strips.width, (height - top).max(1.0)), &strip.values)
        });
        for (area, at) in &layout.targets {
            anchors.push(
                Anchor::new(
                    format!("{id}@{area}"),
                    format!("strip@{area}"),
                    Rect {
                        x: x + at.x0,
                        y: top + at.y0,
                        w: at.width(),
                        h: at.height(),
                    },
                )
                .inside(id.clone()),
            );
        }
    }
    tool::Geometry {
        view: "mixer".into(),
        revision: 0,
        size: (strips.length(), height),
        visible: Rect {
            x: scroll,
            y: 0.0,
            w: width,
            h: height,
        },
        anchors,
        axes: Vec::new(),
    }
}

/// Every strip's meter, copied to the canvas: a leaf of its own, so a meter
/// moving renders this alone (and no element), and the canvas paints it.
#[component]
fn MeterCopy(guids: Vec<String>, meters: mixer_canvas::Meters) -> Element {
    let store = mixer_store::use_meters();
    for guid in &guids {
        let levels = store.signal(guid)();
        let peak = levels.hold_left.max(levels.hold_right);
        meters.set(
            guid,
            mixer_canvas::Reading {
                left: super::strip::travel(levels.peak_left),
                right: super::strip::travel(levels.peak_right),
                hold_left: super::strip::travel(levels.hold_left),
                hold_right: super::strip::travel(levels.hold_right),
                peak: super::strip::travel(peak),
                clip: levels.clips > 0,
                correlation: f64::from(levels.correlation),
            },
        );
    }
    rsx! {}
}

/// The pointer over another control: runs, and draws nothing. The window then
/// asks the canvas for its new picture, which it does of a canvas the pointer
/// is on, and of any once something ran; the pointer is on the surface.
#[component]
fn HoverCopy(hovered: ReadSignal<u64>) -> Element {
    hovered();
    rsx! {}
}

/// One strip, for a caller that already has its track: drawn by the pack
/// (`super::strip::PackStrip`), under a folder step (`mcp.step`) when it's
/// in a folder or is one. Public so a test, a playground or a design review
/// can photograph a strip with no backend behind it.
#[component]
pub fn ChannelStripPreview(
    track: Track,
    #[props(default)] index: u32,
    /// The strip's height in px, its folder step's included.
    #[props(default = 371.0)]
    height: f32,
    #[props(default)] depth: u32,
    #[props(default)] collapsed: bool,
    #[props(default)] onfoldertoggle: Option<EventHandler<()>>,
) -> Element {
    let look = ::theme::current::use_look();
    let guid = track.guid.clone();
    let stepped = onfoldertoggle.is_some() || depth > 0;
    let width = super::strip::strip_width(&look);
    let own = track.color.map(|c| ::theme::Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    let step = stepped.then(|| {
        let values = ::theme::pages::Values::new()
            .color("folder.tint", look.track(own))
            .num("folder.level", f64::from(depth));
        look.pages
            .draw(
                "mcp.step",
                (f64::from(width), f64::from(STEP_H)),
                &values,
                &format!("step{guid}"),
                look.chrome.text,
                &mut |_, _| {},
            )
            .map(|drawn| drawn.svg)
            .unwrap_or_default()
    });
    rsx! {
        div { "data-testid": "mcp-{guid}", style: "display:flex; flex-direction:column; flex:0 0 auto; height:100%;",
            if let Some(step) = step {
                div {
                    style: "position:relative; width:{width}px; height:{STEP_H}px; line-height:0;",
                    div { style: "position:absolute; left:0; top:0; pointer-events:none;", dangerous_inner_html: "{step}" }
                    if track.is_folder {
                        if let Some(ontoggle) = onfoldertoggle {
                            div {
                                "data-testid": "folder-{track.name}",
                                title: if collapsed { "Expand {track.name}" } else { "Collapse {track.name}" },
                                style: "position:absolute; left:0; top:0; width:{width}px; height:{STEP_H}px; cursor:pointer;",
                                onclick: move |event| {
                                    event.stop_propagation();
                                    ontoggle.call(());
                                },
                            }
                        }
                    }
                }
            }
            super::strip::PackStrip { track, height: (height - if stepped { STEP_H } else { 0.0 }).max(1.0), onfoldertoggle }
        }
    }
}

/// A folder step's height over a nested strip: a line of its colour, the
/// rest of the height the fader's.
const STEP_H: f32 = 8.0;

/// Pending once, then ready: lets the host lay out (and poll again) before
/// what follows runs.
struct Yield(bool);

impl std::future::Future for Yield {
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

#[test]
fn scrolling_places_the_controls_of_newly_visible_strips() {
    let look = ::theme::Look::fts();
    let shown = [Track::new(track::TrackId(1), 0, "Kick"), Track::new(track::TrackId(2), 1, "Snare")];
    let strips = mixer_canvas::Strips {
        pages: look.pages.clone(),
        ink: ::theme::pages::paint_of(look.chrome.text),
        width: 86.0,
        step_h: 0.0,
        strips: shown
            .iter()
            .map(|track| mixer_canvas::Strip {
                guid: track.guid.clone(),
                values: super::strip::strip_values(&look, track, (86., 371.), Levels::default(), None),
                key: 0,
                step: None,
            })
            .collect(),
    };
    let places = [std::cell::OnceCell::new(), std::cell::OnceCell::new()];
    let at = |scroll| geometry(&strips, &shown, &places, (scroll, 86., 371.));
    let has = |view: &tool::Geometry, name: &str| view.anchors.iter().any(|a| a.id.as_ref() == name);
    let unmeasured = geometry(&strips, &shown, &places, (0., 0., 371.));
    assert!(has(&unmeasured, "strip:1@fader"));
    assert_eq!(places.iter().filter(|cell| cell.get().is_some()).count(), 1);
    let first = at(0.);
    assert!(has(&first, "strip:1@fader") && has(&first, "strip:2"));
    assert!(places[1].get().is_none());
    let part = at(43.);
    assert!(has(&part, "strip:1@fader") && has(&part, "strip:2@fader"));
    let next = at(86.);
    assert!(has(&next, "strip:2@fader") && !has(&next, "strip:1@fader"));
    assert_eq!(next.visible.x, 86.);
}
