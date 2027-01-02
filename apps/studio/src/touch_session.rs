//! The Session set on a phone or a tablet: `session-touch`'s pages over this
//! window's own session ([`Screen`]), its engine, its history and its
//! recorder.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use dioxus::prelude::*;
use effect_chains::BlockId;
use launcher_model::Press;
use launcher_model::RowKind;
use launcher_model::navigation::Tab;
use launcher_model::phone_page::SessionPage;
use launcher_view::InLauncher;
use session_touch::{Kept, Page, SetSong, Slots, Touch, TouchSession};
use setlist::PerformAction;
use timeline_view_model::Edit;

use crate::screen::Screen;

/// Whether the Session set is a thumb's pages here: the phone app at any
/// size (an iPad too), or a window as narrow as a phone.
pub fn is_touched(width: f64) -> bool {
    cfg!(feature = "phone") || width <= launcher_view::PHONE_WIDTH
}

fn page_of(page: SessionPage) -> Page {
    match page {
        SessionPage::Arrangement => Page::Play,
        SessionPage::Mixer => Page::Mix,
        SessionPage::Editor => Page::Arrange,
        SessionPage::Fx => Page::Fx,
    }
}

/// What's in place of the performer's page.
#[derive(Clone, Copy, PartialEq)]
enum Showing {
    Page,
    Buttons,
}

/// The Launcher's tab for `page`; the frame's other pages have none.
fn tab_of(page: Page) -> Option<Tab> {
    match page {
        Page::Play => Some(Tab::Session),
        Page::Mix => Some(Tab::Mixer),
        Page::Arrange => Some(Tab::Editor),
        Page::Fx => Some(Tab::SessionFx),
        Page::Inspector | Page::Tracks | Page::Review | Page::Takes | Page::Songs | Page::Chart | Page::Lyrics => None,
    }
}

/// Where the frame's mode, and which of its bars show, are kept.
fn frame_file() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("studio").join("session-frame"))
}

fn kept() -> Kept {
    let line = frame_file().and_then(|path| std::fs::read_to_string(path).ok());
    line.map_or_else(Kept::default, |line| Kept::read(&line))
}

fn keep(kept: Kept) {
    let Some(path) = frame_file() else { return };
    let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    if let Err(why) = folder.and_then(|()| std::fs::write(&path, kept.written())) {
        tracing::warn!(%why, path = %path.display(), "the song's bars weren't remembered");
    }
}

#[component]
pub fn TouchedSession(page: SessionPage, width: f64) -> Element {
    // As wide as it's drawn: on its side, a phone's page is between its notch
    // and as much across, of a window `width` wide.
    let mut drawn = use_signal(|| None::<f64>);
    let width = drawn().unwrap_or(width);
    let screen: Screen = use_context();
    crate::screen::use_phone_hands(&screen);
    crate::keyboard::use_page(&screen);
    let folders = use_folders(&screen);
    let launcher: InLauncher = use_context();
    let playhead = use_memo({
        let screen = screen.clone();
        move || f64::from((screen.playhead)())
    });
    let shown = screen.transport;
    let playing = use_memo(move || shown.read().asked_playing);
    let looping = use_memo(move || shown.read().asked_looping);
    let recording = use_memo(move || shown.read().recording);
    let songs = use_memo(move || {
        launcher.order.read().as_ref().map_or_else(Vec::new, |order| {
            let key = |what: &RowKind| match what {
                RowKind::Song { key, .. } => key.clone().unwrap_or_default(),
                _ => String::new(),
            };
            order
                .songs()
                .iter()
                .map(|row| SetSong {
                    title: row.title.clone(),
                    hue: launcher_view::cover_hue(&row.title),
                    entry: (order.id.0.clone(), row.entry.0),
                    key: key(&row.what),
                })
                .collect()
        })
    });
    let set = screen.set;
    // The song the engine has, else the one the page is on.
    let sets = screen.setlists;
    let song = use_memo(move || {
        let current = set.read().current;
        let order = launcher.order.read();
        // Entries are numbered within their set: another may be shown.
        let order = order
            .as_ref()
            .filter(|order| sets.read().iter().any(|listed| listed.shown && listed.id == order.id));
        let loaded = order
            .as_ref()
            .and_then(|order| order.songs().iter().position(|row| Some(row.entry) == current));
        loaded.unwrap_or(launcher.at.read().song)
    });
    let run = use_callback({
        let screen = screen.clone();
        move |edit: Edit| screen.run(edit)
    });
    let undo = use_callback({
        let screen = screen.clone();
        move |back: bool| {
            screen.run_action(
                if back {
                    project::HistoryAction::Undo
                } else {
                    project::HistoryAction::Redo
                }
                .into(),
            )
        }
    });
    let record = use_callback({
        let screen = screen.clone();
        move |()| screen.toggle_recording()
    });
    let open = use_callback({
        let screen = screen.clone();
        move |n: usize| {
            let entry = launcher
                .order
                .peek()
                .as_ref()
                .and_then(|order| Some((order.id.clone(), order.songs().get(n)?.entry)));
            let (Some((setlist, entry)), Some(hub)) = (entry, screen.platform.hub.clone()) else {
                return;
            };
            if setlist.0 == elsewhere_view::SET {
                return;
            }
            let mut refused = screen.refused;
            let mut hub = hub.borrow_mut();
            if !crate::launcher::local_song(&screen, &mut hub, &setlist, (screen.platform.now_ms)()) {
                return;
            }
            // Entries are numbered within their set.
            let action = if hub.sets().shown.as_ref() == Some(&setlist) {
                PerformAction::GoToSong { entry }
            } else if *playing.peek() {
                refused.set(Some("Another setlist is playing: stop it first".to_owned()));
                return;
            } else {
                PerformAction::OpenSetlist {
                    setlist,
                    from: Some(entry),
                }
            };
            if let Err(why) = hub.perform_apart(action, (screen.platform.now_ms)()) {
                refused.set(Some(why.to_string()));
            }
        }
    });
    let held = use_callback({
        let screen = screen.clone();
        move |on: bool| screen.platform.studio.borrow_mut().drag(on)
    });
    // Left for another page with a finger still down: that drag is over.
    use_drop({
        let screen = screen.clone();
        move || screen.platform.studio.borrow_mut().drag(false)
    });
    let now_ms = screen.platform.now_ms;
    let far = crate::machines::use_far();
    let elsewhere = use_memo(move || far.read().is_some());
    let peaks = use_hook(|| screen.peak_store().map(|(store, _)| store));
    let shapes = session_touch::review::use_shapes(peaks, screen.peaks.into());
    let again = use_callback(|()| crate::machines::open_again());
    // What an effect shows of itself, from this device's engine; what it said
    // last while the engine changes its mix.
    let hub = screen.platform.hub.clone();
    let listens = hub.is_some();
    let last = use_hook(|| Rc::new(RefCell::new(None)));
    let of = use_callback(move |id: BlockId| {
        let feeds = hub.as_ref()?.borrow().engine().effect_feeds(id.0);
        let mut last = last.borrow_mut();
        match feeds {
            Ok(feeds) => *last = feeds.map(|feeds| (id, feeds)),
            Err(_) if last.as_ref().is_some_and(|(of, _)| *of != id) => *last = None,
            Err(_) => {}
        }
        last.as_ref().map(|(_, feeds)| feeds.clone())
    });
    let beat = screen.live_beat;
    // "Listen" plays a set by its references: its tracks are one press away.
    let hearing = screen.hearing;
    let by_reference = use_memo(move || hearing().is_reference());
    let hear = use_callback({
        let screen = screen.clone();
        move |by| screen.choose_link_mode(crate::link_mode::Choice::Reference(by))
    });
    use_context_provider(|| crate::kit::host(&screen));
    let browse = use_callback({
        let screen = screen.clone();
        move |place| screen.browse(place)
    });
    use_context_provider(|| session_touch::Browsing(browse));
    use_context_provider(|| Touch {
        project: screen.project.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        looping: looping.into(),
        levels: screen.levels.into(),
        songs: songs.into(),
        song: song.into(),
        run,
        held,
        open,
        undo,
        record: Some(record),
        recording: recording.into(),
        far: far.into(),
        heard: Some(session_touch::Heard {
            by_reference: by_reference.into(),
            hear,
        }),
        again,
        shapes,
        effects: session_touch::Effects {
            parameters: |processor| {
                let name = processor.strip_prefix("fts:").unwrap_or_default();
                let mut found = signal_view::builtin::for_panel(name).processors;
                found.pop().map(|processor| processor.parameters).unwrap_or_default()
            },
            response: eq_view::registered::response,
        },
        live: listens.then(|| session_touch::Live { of, beat: beat.into() }),
        now_ms,
    });
    let press = launcher.press;
    let settings = crate::screen::use_open_settings_on(&screen);
    let master = use_callback({
        let screen = screen.clone();
        move |()| screen.run_command(key_bindings::Command::ToggleMasterTrack)
    });
    let save = use_callback({
        let screen = screen.clone();
        move |()| screen.run_action(project_file::ProjectFileAction::SaveSession { to: None }.into())
    });
    let open_settings = use_callback(move |()| settings.call(None));
    let mut keyboard = screen.keyboard.under;
    let steps = screen.status.steps.read();
    // What's in place of the performer's page, opened from it or from More.
    let mut showing = use_signal(|| None::<Showing>);
    let has_set = screen.set.read().current.is_some();
    let opens = |what| has_set.then(|| Callback::new(move |()| showing.set(Some(what))));
    let heard = (screen.mastering)();
    let mastering = screen.clone();
    let hear =
        use_callback(move |on: bool| mastering.run_action(mastering_section::MasteringAction::HearMastering { mastering: on }.into()));
    let options = session_touch::Options {
        undisturbed: crate::status::undisturbed(&screen),
        mastering: Some(session_touch::Mastering {
            through: if heard.on {
                session_touch::Through::Mastering
            } else {
                session_touch::Through::Mix
            },
            louder_db: heard.louder_db,
            hear,
        }),
        history: [
            steps.last().map(|line| line.words.clone()),
            steps.lines.iter().find(|line| line.undone).map(|line| line.words.clone()),
        ],
        sessions: Some(use_callback(move |()| {
            press.call(Press::Place(launcher_model::navigation::Place::Sessions))
        })),
        master: Some(master),
        settings: Some(open_settings),
        save: Some(save),
        keyboard: Some(use_callback(move |()| keyboard.toggle())),
        show: opens(Showing::Page),
        show_buttons: opens(Showing::Buttons),
        kits: Some(rsx! { crate::in_place::Kits { tall: true } }),
    };
    drop(steps);
    let beside = launcher.at.read().beside_session();
    let also: Vec<String> = beside
        .iter()
        .map(|(name, _)| *name)
        .chain(["Settings"])
        .map(str::to_owned)
        .collect();
    let on_also = move |n: usize| match beside.get(n) {
        Some((_, to)) => press.call(to.clone()),
        None => settings.call(None),
    };
    #[expect(clippy::cast_possible_truncation, reason = "a page's width in pixels")]
    let across = width as f32;
    let me = crate::review::use_writer(&screen);
    let mut meter_at = use_signal(|| None);
    use_context_provider(|| mixer_view::components::mixer::TrackMeter(meter_at));
    let slots = Slots {
        review: Some(rsx! { session_touch::review::ReviewHere { width, me,send_mix:rsx!{crate::machines::send_mix::SendMix{}} } }),
        arrange: Some(rsx! { crate::touch_arrange::Arrange {} }),
        tracks: Some(rsx! { crate::touch_arrange::Tracks {} }),
        chart: Some(rsx! {
            div { "data-home-chart": "live", style: "position:absolute; inset:0; overflow-y:auto;",
                crate::screen::ChartSheet { width: across, height: None, stand: false, bare: true }
            }
        }),
        lyrics: Some(rsx! {
            div { "data-home-lyrics": "live", style: "position:absolute; inset:0;",
                crate::screen::LyricsSheet { width: across, height: 520.0 }
            }
        }),
        over_mix: meter_at().map(|(track, left): (track::TrackId, f64)| {
            rsx! { crate::screen::strip_meter::StripMeter { key: "meter-{track.0}", track, left, close: move |()| meter_at.set(None) } }
        }),
        perform: has_set.then(|| {
            rsx! {
                div { "data-home-performer": "live", style: "position:absolute; inset:0;",
                    match showing() {
                        Some(Showing::Page) => rsx! { crate::show_page::ShowHere { width, on_back: move |()| showing.set(None) } },
                        Some(Showing::Buttons) => rsx! { crate::show_buttons::ShowButtonsHere { on_back: move |()| showing.set(None) } },
                        None => rsx! { crate::performing::PerformerHere { width, on_show: move |()| showing.set(Some(Showing::Page)) } },
                    }
                }
            }
        }),
        keyboard: Some(rsx! { crate::keyboard::KeyboardUnder {} }),
        takes: Some(rsx! {
            div { "data-home-takes": "live", style: "position:absolute; inset:0;", crate::takes::TakesHere { width } }
        }),
        ..Slots::default()
    };
    rsx! {
        div { "data-home-session": "touch", style: "position:absolute; inset:0;",
            onresize: move |event| {
                let across = event.get_content_box_size().ok().map(|size| size.width).filter(|width| *width > 1.0);
                if across.is_some() && *drawn.peek() != across {
                    drawn.set(across);
                }
            },
            TouchSession {
                timeline: Some(screen.timeline.into()),
                page: page_of(page), width, wide: width > launcher_view::PHONE_WIDTH,
                slots, options, also, on_also,
                kept: use_hook(kept), on_kept: keep, folders,
                rack_settings: use_hook(|| frame_file().and_then(|path| std::fs::read_to_string(path.with_extension("rack")).ok()).unwrap_or_default()),
                on_rack_settings: move |text: String| {
                    let Some(path) = frame_file().map(|path| path.with_extension("rack")) else { return };
                    if let Err(why) = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, text)) {
                        tracing::warn!(%why, "could not save mixer folders");
                    }
                },
                on_page: move |page| if let Some(tab) = tab_of(page) { press.call(Press::Tab(tab)) },
                on_back: move |()| press.call(Press::Back),
                extra: elsewhere().then(|| rsx! {
                    crate::machines::Elsewhere { always: true }
                    div { style: "padding:0 12px 4px", crate::people_here::PeopleHere {} }
                }),
                under: rsx! { crate::machines::Elsewhere { always: false } },
                said: rsx! { crate::in_place::JustMoved { tall: true } },
            }
            BrowserSheet {}
        }
    }
}

/// The browser over the page, up for the slot it was opened for: all of the
/// page but its top, away by its cross or once something's added.
#[component]
fn BrowserSheet() -> Element {
    let screen: Screen = use_context();
    let mut into = screen.browse_into;
    let touched = screen.touched.clone();
    use_hook(|| touched.set(true));
    use_drop(move || touched.set(false));
    if into.read().is_none() {
        return rsx! {};
    }
    rsx! {
        div { "data-browser-sheet-away": "", style: "position:absolute; inset:0; z-index:20; background:#0009;", onclick: move |_| into.set(None) }
        components::OnTop { on_close: move |()| into.set(None) }
        div { role: "dialog", aria_label: "Browser", "data-browser-sheet": "",
            style: "position:absolute; left:0; right:0; top:max(24px, env(safe-area-inset-top)); bottom:0; z-index:21; overflow:hidden; border-radius:18px 18px 0 0; background:#18191c; padding-bottom:var(--st-home, 0px); box-sizing:border-box;",
            crate::screen::BrowserHere { touch: true }
        }
    }
}

/// The arrangement restores the per-song view. A newly restored view wins
/// over the old mixer bank, while a finger tap changes just that folder.
fn use_folders(screen: &Screen) -> Signal<Vec<track::TrackId>> {
    let timeline = screen.timeline;
    let mut folded = use_signal(|| timeline.peek().view.folded.clone());
    let mut prior = use_signal(|| folded.peek().clone());
    let screen = screen.clone();
    use_effect(move || {
        let now = timeline.read().view.folded.clone();
        let wanted = folded();
        if now != *prior.peek() {
            prior.set(now.clone());
            if wanted != now {
                folded.set(now);
            }
        } else if wanted != now {
            let changes = folder_edits(&now, &wanted);
            screen.run_actions(changes.into_iter().map(Into::into).collect());
        }
    });
    folded
}

fn folder_edits(now: &[track::TrackId], wanted: &[track::TrackId]) -> Vec<timeline::TimelineAction> {
    now.iter()
        .chain(wanted)
        .copied()
        .filter(|id| now.contains(id) != wanted.contains(id))
        .map(|track| timeline::TimelineAction::FoldTrack {
            track,
            folded: wanted.contains(&track),
        })
        .collect()
}

#[test]
fn the_phone_changes_only_the_tapped_folder_in_the_saved_view() {
    use track::TrackId;
    let (kick, lead) = (TrackId(1), TrackId(2));
    assert_eq!(
        folder_edits(&[kick], &[kick, lead]),
        [timeline::TimelineAction::FoldTrack { track: lead, folded: true }]
    );
    assert_eq!(
        folder_edits(&[kick, lead], &[kick]),
        [timeline::TimelineAction::FoldTrack {
            track: lead,
            folded: false
        }]
    );
    assert!(folder_edits(&[kick], &[kick]).is_empty());
}
