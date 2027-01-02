//! The Project Media Bay, the FX Bay and the Track Manager in a window:
//! each panel drawn from the window's project and selection, its gestures
//! run as this window's person (`Screen::run_actions`, one step each).
//! Opened from the View menu, or `session do command.toggle_media_bay`,
//! `command.toggle_fx_bay`, `command.toggle_track_manager`, `command.toggle_mark_manager`, `command.toggle_mix_check`, `command.toggle_envelope_manager`, each floating
//! over the window (their kinds' home in `screen.rs`'s catalog).
//!
//! What the media bay knows of the disk is looked at on a thread of its
//! own (`media_bay::disk`), as `follow_media` does for the browser: when
//! the panel opens, when the files the session plays change, after a
//! rename or a deletion, and every few seconds while it's open (files
//! arrive, a drive is plugged in). The window's thread only takes the
//! answer in.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use actions::Action;
use dioxus::prelude::*;
use media_bay::{Scan, disk};
use mixer_view_model::hit::Drag;
use mixer_view_model::rides::Rides;

use crate::screen::Screen;

/// How often an open media bay looks at the disk again.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// How often it checks whether a look has finished.
const POLL: Duration = Duration::from_millis(200);

type RenameResult = (String, String, Result<(), disk::DiskError>);
type DeleteResult = (String, Result<(), disk::DiskError>);

/// What the media bay asked of the disk and hasn't heard back from.
#[derive(Default)]
struct Asked {
    /// A look, and the files it was asked about.
    scan: Option<(Receiver<Scan>, Vec<String>)>,
    /// Renames (from, to), and what each came to.
    renames: Vec<Receiver<RenameResult>>,
    /// Files put aside, and what each came to.
    deletes: Vec<Receiver<Vec<DeleteResult>>>,
}

/// The engine's media store and the session's folder, when this window has
/// an engine with a session open.
fn disk_of(screen: &Screen) -> Option<(media::MediaStoreRef, PathBuf)> {
    let hub = screen.platform.hub.as_ref()?;
    let hub = hub.borrow();
    Some((hub.engine().media.clone(), hub.session_folder()?))
}

/// A look at the disk for `used` files, on its own thread; none when
/// there's no session folder here or no thread to look with.
fn look(screen: &Screen, used: Vec<String>) -> Option<(Receiver<Scan>, Vec<String>)> {
    let (store, folder) = disk_of(screen)?;
    let (tell, told) = std::sync::mpsc::channel();
    let asked = used.clone();
    std::thread::Builder::new()
        .name("media-bay-scan".into())
        .spawn(move || {
            let availability = |id: &str| media::MediaStore::availability(&*store, media::MediaId(id.to_owned()));
            // The panel may have closed: nobody to tell is fine.
            let _ = tell.send(disk::scan(&folder, &asked, &availability));
        })
        .ok()?;
    Some((told, used))
}

/// The Project Media Bay, on this window's project.
#[component]
pub(crate) fn MediaBayHere() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let used: Vec<String> = media_bay::uses(&project).into_keys().collect();
    let mut scan = use_signal(Scan::default);
    let asked = use_hook(|| Rc::new(RefCell::new(Asked::default())));
    // The files the session plays, for the loop to see a change by.
    let playing = use_hook(|| Rc::new(RefCell::new(Vec::<String>::new())));
    *playing.borrow_mut() = used;

    let looking = (screen.clone(), asked.clone(), playing.clone());
    use_future(move || {
        let (screen, asked, playing) = looking.clone();
        async move {
            let mut since = Duration::MAX;
            let mut looked_for: Option<Vec<String>> = None;
            loop {
                let wanted = playing.borrow().clone();
                let stale = since >= LOOK_AGAIN || looked_for.as_ref() != Some(&wanted);
                let idle = asked.borrow().scan.is_none();
                if stale && idle {
                    asked.borrow_mut().scan = look(&screen, wanted.clone());
                    looked_for = Some(wanted);
                    since = Duration::ZERO;
                }
                take_answers(&screen, &asked, &mut scan, &mut since);
                futures_timer::Delay::new(POLL).await;
                since = since.saturating_add(POLL);
            }
        }
    });

    let running = screen.clone();
    let execute = move |actions: Vec<Action>| running.run_actions(actions);
    let renaming = (screen.clone(), asked.clone());
    let on_rename = move |(from, to): (String, String)| {
        let (screen, asked) = &renaming;
        let Some((_, folder)) = disk_of(screen) else {
            let mut refused = screen.refused;
            refused.set(Some("there's no session folder here to rename a file in".into()));
            return;
        };
        let used: Vec<String> = media_bay::uses(&screen.project.peek()).into_keys().collect();
        let (tell, told) = std::sync::mpsc::channel();
        let started = std::thread::Builder::new().name("media-bay-rename".into()).spawn(move || {
            let done = disk::rename(&folder, &from, &to, &used);
            // The panel may have closed: the file is renamed, its items
            // keep the old name until relinked by hand.
            let _ = tell.send((from, to, done));
        });
        if started.is_ok() {
            asked.borrow_mut().renames.push(told);
        }
    };
    let deleting = (screen.clone(), asked.clone());
    let on_delete = move |ids: Vec<String>| {
        let (screen, asked) = &deleting;
        let Some((_, folder)) = disk_of(screen) else { return };
        // What the song plays now, not when the disk was last looked at.
        let used: Vec<String> = media_bay::uses(&screen.project.peek()).into_keys().collect();
        let (tell, told) = std::sync::mpsc::channel();
        let started = std::thread::Builder::new().name("media-bay-put-aside".into()).spawn(move || {
            // The panel may have closed: the files are put aside either way.
            let _ = tell.send(disk::put_aside(&folder, &ids, &used));
        });
        if started.is_ok() {
            asked.borrow_mut().deletes.push(told);
        }
    };
    rsx! {
        media_bay::MediaBay { project, scan: scan(), execute, on_rename, on_delete }
    }
}

/// What an item playing `source` plays now the file `from` in the song's
/// `folder` is `to`: the file may be named by its whole path too. None when
/// it plays another.
fn renamed_to(folder: Option<&Path>, source: &str, from: &str, to: &str) -> Option<String> {
    if source == from {
        return Some(to.to_owned());
    }
    let folder = folder?;
    (Path::new(source).is_absolute() && Path::new(source) == folder.join(from)).then(|| folder.join(to).to_string_lossy().into_owned())
}

/// Takes in whatever the disk has answered: a look's facts, a rename (its
/// items relinked to the new name, one step), a deletion (looked at again).
/// A refusal is said in the window's words.
fn take_answers(screen: &Screen, asked: &Rc<RefCell<Asked>>, scan: &mut Signal<Scan>, since: &mut Duration) {
    let mut asked = asked.borrow_mut();
    if let Some((told, _)) = &asked.scan {
        match told.try_recv() {
            Ok(fresh) => {
                if *scan.peek() != fresh {
                    scan.set(fresh);
                }
                asked.scan = None;
            }
            Err(TryRecvError::Empty) => {}
            // No folder, or its thread ended without one: the next look tries again.
            Err(TryRecvError::Disconnected) => asked.scan = None,
        }
    }
    let mut refused = screen.refused;
    let mut relinks = Vec::new();
    asked.renames.retain(|told| match told.try_recv() {
        Ok((from, to, Ok(()))) => {
            relinks.push((from, to));
            false
        }
        Ok((_, _, Err(why))) => {
            refused.set(Some(why.to_string()));
            false
        }
        Err(TryRecvError::Empty) => true,
        Err(TryRecvError::Disconnected) => false,
    });
    let mut deleted = false;
    asked.deletes.retain(|told| match told.try_recv() {
        Ok(done) => {
            deleted = true;
            if let Some((_, Err(why))) = done.into_iter().find(|(_, done)| done.is_err()) {
                refused.set(Some(why.to_string()));
            }
            false
        }
        Err(TryRecvError::Empty) => true,
        Err(TryRecvError::Disconnected) => false,
    });
    drop(asked);
    let folder = disk_of(screen).map(|(_, folder)| folder);
    for (from, to) in &relinks {
        // Every item playing it, whatever its kind (a video too), its takes
        // and the guides that name it.
        let renamed = audio_item::sources_changed(screen.project.peek().items.all(), |source| {
            renamed_to(folder.as_deref(), source, from, to)
        });
        if !renamed.is_empty() {
            screen.run_actions(renamed.into_iter().map(Into::into).collect());
        }
    }
    if deleted || !relinks.is_empty() {
        // Look again now: what's on disk has changed.
        *since = Duration::MAX;
    }
}

/// The inspector opened when it isn't on screen: the picked track's chain is
/// in it.
fn show_inspector(screen: &Screen) {
    let shown = screen.dock().is_some_and(|dock| {
        let space = dock.space();
        space
            .of_kind(key_bindings::command::INSPECTOR)
            .any(|panel| space.on_screen(panel.id))
    });
    if !shown {
        screen.run_action(
            workspace::DockAction::OpenPanel {
                kind: key_bindings::command::INSPECTOR.to_owned(),
            }
            .into(),
        );
    }
}

/// The mix check, of this window's song: looked at again whenever the song
/// changes, listened to when asked.
#[component]
pub(crate) fn MixCheckHere() -> Element {
    let screen: Screen = use_context();
    let (project, checking) = (screen.project, screen.clone());
    use_effect(move || {
        let _ = project.read();
        checking.check_mix();
    });
    let said = (screen.mix_check_said)();
    let marked = project.read().script_state.clone();
    let findings = said.findings(|key| marked.get(None, mix_check::INTENDED, key).is_some());
    let timeline = screen.timeline;
    let selected = use_memo(move || {
        let range = timeline.read().presence.time_selection?;
        Some(render::Span {
            from: range.start,
            to: range.end,
        })
    });
    rsx! {
        mix_check_view::MixCheck {
            said,
            findings,
            selected: selected(),
            wish: move |wish| grant(&screen, wish),
        }
    }
}

fn grant(screen: &Screen, wish: mix_check_view::Wish) {
    use mix_check_view::Wish;
    use script_state::ScriptStateAction as Note;
    let section = mix_check::INTENDED.to_owned();
    match wish {
        Wish::Show { tracks, effect } => {
            let how = timeline::Pick::Only;
            screen.run_action(timeline::TimelineAction::SelectTracks { tracks, how }.into());
            if effect {
                show_inspector(screen);
            }
        }
        Wish::Fix(actions) => match actions.into_iter().map(serde_json::from_value).collect() {
            Ok(actions) => screen.run_actions(actions),
            Err(why) => {
                let mut refused = screen.refused;
                refused.set(Some(why.to_string()));
            }
        },
        Wish::Intend { key, intended: true } => {
            let value = "intended".to_owned();
            screen.run_action(
                Note::SetScriptState {
                    track: None,
                    section,
                    key,
                    value,
                }
                .into(),
            );
        }
        Wish::Intend { key, intended: false } => {
            screen.run_action(Note::RemoveScriptState { track: None, section, key }.into());
        }
        Wish::Listen(span) => screen.listen_to_mix(span),
    }
}

/// The FX Bay, on this window's project, offering the plug-ins this
/// window's engine found as replacements.
#[component]
pub(crate) fn FxBayHere() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let installed = use_hook(|| {
        screen
            .platform
            .hub
            .as_ref()
            .map(|hub| hub.borrow().engine().installed_plugins())
            .unwrap_or_default()
    });
    let running = screen.clone();
    let execute = move |actions: Vec<Action>| running.run_actions(actions);
    let opening = screen.clone();
    // The effect's track is picked (its own action); the inspector shows the
    // picked track's chain, so it's opened when it isn't on screen.
    let on_open = move |_: track::TrackId| show_inspector(&opening);
    rsx! {
        fx_bay::FxBay { project, installed, execute, on_open }
    }
}

/// The routing matrix, on this window's project.
#[component]
pub(crate) fn RoutingMatrixHere() -> Element {
    let screen: Screen = use_context();
    // The sends as they're heard, a tenth of a second at a time: its cells
    // are drawn with the rest of the matrix.
    let (song, playhead) = (screen.project, screen.playhead);
    let rides = use_memo(move || Rides::of(&song.read()));
    let tenth = use_memo(move || (f64::from(playhead()) * 10.0).floor() / 10.0);
    // Theirs alone: a fader's ride is no reason to draw it again.
    let riding = use_memo(move || {
        let mut now = rides.read().at(tenth());
        now.retain(|ride| matches!(ride.on.1, Drag::Send(_)));
        now
    });
    let project = mixer_view_model::rides::sends_heard(&song.read(), &riding.read());
    let running = screen.clone();
    let execute = move |actions: Vec<Action>| {
        let own = |action: Action| match action {
            Action::Routing(set) => match mixer_view_model::rides::typed(&riding.peek(), set.clone().into()) {
                mixer_view_model::Edit::Project(project::ProjectAction::Routing(set)) => Action::Routing(set),
                _ => Action::Routing(set),
            },
            other => other,
        };
        let actions: Vec<Action> = actions.into_iter().map(own).collect();
        let ridden = matches!(&actions[..], [one] if one.project().is_some_and(|one| running.rides_a_send(&one)));
        if !ridden {
            running.run_actions(actions);
        }
    };
    rsx! {
        routing_matrix::RoutingMatrix { project, execute }
    }
}

/// The envelope manager, on this window's project: an effect's parameters
/// asked of the engine once each.
#[component]
pub(crate) fn EnvelopeManagerHere() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let known = use_hook(|| Rc::new(RefCell::new(HashMap::new())));
    let asking = screen.clone();
    let parameters = use_callback(move |id: effect_chains::BlockId| {
        let song = asking.project.peek();
        let (_, _, block) = song.effects.block(id.0)?;
        let kind = block.kind.processor().to_string();
        known
            .borrow_mut()
            .entry((id, kind))
            .or_insert_with(|| {
                let hub = asking.platform.hub.as_ref()?.borrow();
                studio_engine::rig::parameters_of(block, &hub.engine().built_ins()).map(Rc::new)
            })
            .clone()
    });
    let running = screen.clone();
    let execute = move |actions: Vec<Action>| running.run_actions(actions);
    rsx! {
        envelope_manager::EnvelopeManager { project, parameters, execute }
    }
}

/// The Track Manager, on this window's project and track selection.
#[component]
pub(crate) fn TrackManagerHere() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let selected = screen.timeline.read().presence.tracks.clone();
    let running = screen.clone();
    let execute = move |actions: Vec<Action>| running.run_actions(actions);
    rsx! {
        track_manager::TrackManager { project, selected, execute }
    }
}

/// The marks selected in this window that `project` has, for their editor.
pub(crate) fn chosen_marks(screen: &Screen, project: &project::ProjectState) -> Vec<mark_manager::Row> {
    mark_manager::chosen(project, &screen.timeline.read().presence.marks)
}

/// The Marker Manager, on this window's project, mark selection and lanes.
#[component]
pub(crate) fn MarkManagerHere() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let (selected, hidden) = {
        let timeline = screen.timeline.read();
        (timeline.presence.marks.clone(), timeline.view.mark_lanes_hidden.clone())
    };
    let running = screen.clone();
    let execute = move |actions: Vec<Action>| running.run_actions(actions);
    rsx! {
        mark_manager::MarkManager { project, selected, hidden, execute }
    }
}

/// Organize Tracks, on this window's project and track selection, with the
/// track templates kept on this computer.
#[component]
pub(crate) fn TrackOrganizerHere() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let selected = screen.timeline.read().presence.tracks.clone();
    let folder = use_hook(|| screen.platform.keymaps.as_deref().map(crate::track_templates::folder));
    let mut own = {
        let folder = folder.clone();
        use_signal(move || folder.as_deref().map(crate::track_templates::read).unwrap_or_default())
    };
    let running = screen.clone();
    rsx! {
        track_organizer::TrackOrganizer {
            project,
            selected,
            own: own(),
            execute: move |actions: Vec<project::ProjectAction>| {
                running.run_actions(actions.into_iter().filter_map(crate::studio::named).collect());
            },
            on_save: move |template: track_template::TrackTemplate| {
                let folder = folder.as_deref().ok_or("There's no folder here to keep a template in.")?;
                crate::track_templates::save(folder, &template)?;
                own.set(crate::track_templates::read(folder));
                Ok(())
            },
        }
    }
}

/// The big clock: this window's song and playhead, counted as this window
/// counts.
#[component]
pub(crate) fn BigClockHere() -> Element {
    let screen: Screen = use_context();
    let (timeline, transport) = (screen.timeline, screen.transport);
    let counting = use_memo(move || {
        let timeline = timeline.read();
        big_clock::Counting {
            clock: timeline.view.clock,
            sample_rate: transport.read().rate,
            frames: timeline.view.rulers.rate,
        }
    });
    let running = screen.clone();
    rsx! {
        big_clock::BigClock {
            project: screen.project,
            playhead: screen.playhead,
            counting: counting(),
            onclock: move |clock| running.run_action(timeline::TimelineAction::SetClock { clock }.into()),
        }
    }
}

/// Clean Up, on this window's selection.
#[component]
pub(crate) fn CleanUpHere() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let on = timeline_view_model::by_hand::chosen(&project, &screen.timeline.read());
    let said = (screen.clean_up_said)();
    let mut found = screen.found_places;
    let (asking, applying, going, restoring) = (screen.clone(), screen.clone(), screen.clone(), screen.clone());
    let run = |screen: &Screen, request| screen.run_action(Action::Arrange(request));
    rsx! {
        clean_up_view::CleanUp {
            project,
            on,
            said,
            kept: screen.clean_up,
            ask: move |(number, request)| asking.preview_clean_up(number, request),
            apply: move |request| run(&applying, request),
            show: move |places: Vec<clean_up_view::Shown>| {
                let places = places.into_iter().map(|clean_up_view::Shown { track, start, end, left }| timeline_view::Found {
                    track,
                    start,
                    end,
                    left,
                    marker: None,
                });
                found.set(places.collect());
            },
            go: move |at: f64| going.run_actions(vec![timeline::TimelineAction::SetEditCursor { at }.into(), transport::TransportAction::Seek { seconds: at }.into()]),
            restore: move |on| run(&restoring, item_editing::ArrangeRequest::RestoreItems { on, across: 60.0 }),
        }
    }
}

/// How far in the arrangement is zoomed to show a marker, pixels a second:
/// its few milliseconds off are seen.
const MARKER_ZOOM: f64 = 400.0;

/// The drum markers with no hit under them, of this window's song.
#[component]
pub(crate) fn NoHitMarkersHere() -> Element {
    let screen: Screen = use_context();
    let editing = screen.project.read().editing.clone();
    let items = screen.project.read().items.clone();
    let listening = screen.clone();
    use_effect(use_reactive!(|(items,)| {
        let _ = items;
        listening.listen_for_hits();
    }));
    let said = (screen.no_hit_said)();
    let mut found = screen.found_places;
    let (listening, changing, going) = (screen.clone(), screen.clone(), screen.clone());
    rsx! {
        no_hit_view::WithoutAHit {
            said,
            editing,
            listen: move |()| listening.listen_for_hits(),
            change: move |change| {
                use timeline_view_model::editing_ui::EngineAsk;
                match change {
                    no_hit_view::Change::Moves(moves) => {
                        changing.run(timeline_view_model::Edit::Engine(moves.into_iter().map(EngineAsk::Edit).collect()));
                    }
                    no_hit_view::Change::Mark(action) => changing.run_action(Action::Editing(action)),
                }
            },
            show: move |markers: Vec<no_hit_view::Shown>| {
                let places = markers.into_iter().map(|no_hit_view::Shown { group, event, track, at }| timeline_view::Found {
                    track,
                    start: at,
                    end: at,
                    left: false,
                    marker: Some((group, event)),
                });
                found.set(places.collect());
            },
            go: move |(group, marker): (editing::EditGroupId, editing::NoHit)| {
                let at = marker.plays;
                let mut selection = going.hit_selection;
                selection.set(timeline_view_model::hits::Selection {
                    group: Some(group),
                    ids: vec![marker.event],
                    cleared_auto: false,
                });
                let zoom = going.timeline.peek().view.zoom.max(MARKER_ZOOM);
                going.run_actions(vec![
                    timeline::TimelineAction::SetZoom { zoom }.into(),
                    timeline::TimelineAction::ScrollTo { at: (at - 300.0 / zoom).max(0.0) }.into(),
                    timeline::TimelineAction::SetEditCursor { at }.into(),
                    transport::TransportAction::Seek { seconds: at }.into(),
                ]);
            },
        }
    }
}
