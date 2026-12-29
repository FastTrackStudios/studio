//! Signal's window: past a phone's width, always the rig's whole screen
//! (`signal-live-view`), the set in its sidebar and the rig chooser a
//! panel over it: no start page (docs/apps.md). On a phone, the mode bar
//! over the launcher's frame as Signal (`App::Signal`), opening into
//! Signal's view when a set is open.

use std::time::Duration;

use dioxus::prelude::*;
use launcher_model::editing::{self, Shelf};
use launcher_model::navigation::{App, Opened, Place, Where};
use launcher_model::phone_page::RigPage;
use launcher_model::{Does, RowKind, RunningOrder, SessionFacts, SongSheet};
use launcher_view::editing::{Change, Editing};
use signal_live_view::status::{EngineStatus, Interfaces};
use signal_live_view::tokens::{DESK, FILL, FONT, INK, INK_2, INK_3, LIVE, LIVE_BG, R_MD, RULE, RULE_STRONG, SHEET, WARN};
use signal_live_view::{Around, LiveRef, ProgramHost, RigHere, RigState, SongSwitch};

use signal_arrangement_view::{SignalArrangement, SongRef};
use signal_cues::{Cue, CueEdit};
use signal_performance::Template;

use crate::chart_pane::{ChartFoot, ChartPlace, ChartView};
use crate::home::Home;
use crate::host::{Began, HostRef, RigNow, Transport};
use crate::mode::Link;
use crate::navigation::{arrive, following, opening, rig_page, switch_set};
use crate::new_rig::{NewRig, NewRigWindow};
use crate::setlist_side::{SetPages, SetlistActions, SetlistSide};
use crate::song_strip::{BarSong, SongStrip, StripSteps, StripTransport, bar_song, playhead, section_at, tempo_text};
use crate::window::{GROUNDS, RigTabs, ShellKeys, Strip, TabAsk, asked};

/// A section step button's look.
const STEP: &str = "flex:none; padding:2px 9px; border-radius:6px; border:1px solid #8884; background:transparent; color:inherit; font:700 13px sans-serif;";
/// How often the links are polled.
const TICK: Duration = Duration::from_millis(50);
/// The mode bar's height, logical px.
pub const MODE_BAR: f64 = 44.0;
/// Under this width (logical px) the rig's top bar is cut down.
const UPRIGHT: f64 = 1000.0;
/// Under this window width (pt, a phone) the mode bar keeps its status
/// short and drops the rig's words.
const PHONE_BAR: f64 = 520.0;

/// Given as a root context (`signal shot --as-playing`, the pages
/// gallery): the rig is drawn as playing though nothing loaded it (a shot
/// plays nothing). Never in the app.
#[derive(Clone, Copy, Debug)]
pub struct ShownPlaying;

/// Signal's window, `width` logical px wide, on `host`.

/// Each song of `order` that names its own profile, and the profile (read
/// again after `_edits` edits of the cue sheet).
fn song_profiles(host: &HostRef, order: Option<&RunningOrder>, _edits: u32) -> Vec<(setlist::EntryId, String)> {
    let Some(order) = order else { return Vec::new() };
    order
        .songs()
        .iter()
        .filter_map(|row| {
            host.0
                .song_overrides(row.entry)
                .and_then(|(_, overrides)| overrides.profile)
                .map(|profile| (row.entry, profile))
        })
        .collect()
}

/// Under this window width (pt, a tablet upright) the chart's foot keeps
/// zoom and fit only, clear of the foot bar's own buttons.
const CHART_FOOT_NARROW: f64 = 1000.0;
#[component]
pub fn SignalApp(host: HostRef, width: f64) -> Element {
    #[cfg(not(target_arch = "wasm32"))]
    signal_live_view::use_block_faces();
    // The launcher's frame reads the width as a signal: kept with the prop.
    let mut shown_width = use_signal(|| width);
    if *shown_width.peek() != width {
        shown_width.set(width);
    }
    let mut home = use_signal(|| host.0.launcher());
    let opens_on = use_hook(|| host.0.opens_on());
    // The rigs open, each in its tab of the strip; Home when none is, or
    // when it's pressed. A host with the one rig (a controller) has no Home:
    // its rigs are chosen in a panel, from the foot bar's Rigs.
    let mut tabs = use_signal(|| host.0.open_rigs());
    let mut on_home = use_signal(|| host.0.opens_rigs() && tabs.peek().active().is_none());
    let mut naming = use_signal(|| None::<Template>);
    // The window has the keyboard: from its start, and back again when a
    // field that had it is gone.
    let mut ground = use_signal(|| None::<std::rc::Rc<MountedData>>);
    // The rig's page while it's up, for its keys (undo, a new patch); else
    // the window's ground.
    let page = use_context_provider(|| signal_live_view::PageGround(Signal::new(None))).0;
    use_effect(move || {
        if let (Some(ground), None) = (page().or_else(|| ground()), naming()) {
            spawn(async move {
                let _ = ground.set_focus(true).await;
            });
        }
    });
    use_context_provider({
        let host = host.clone();
        || signal_live_view::AlsoPanic(Callback::new(move |()| host.0.panic_others()))
    });
    let answers = use_context_provider(|| crate::window::Answers(Signal::new(Vec::new())));
    let mut above = use_context_provider(|| signal_live_view::StripAbove(Signal::new(0.0))).0;
    // What the player has open on the rig's page, which is made again with
    // each rig: a press on it isn't lost to the rig that's still coming.
    use_context_provider(signal_live_view::PageOpen::new);
    let mut choosing = use_signal(|| false);
    let mut at = use_signal(|| {
        let at = opening(opens_on.clone());
        if opens_on.is_some() { arrive(at.open_view()) } else { at }
    });
    let mut order = use_signal(|| opens_on.as_ref().and_then(|set| host.0.order(set)));
    let session = use_signal(|| None::<SessionFacts>);
    let song = use_signal(|| None::<SongSheet>);
    // Counted on each Load, Unload and rig the device changes: the rig's
    // pages are made again from the host.
    let mut made = use_signal(|| 0_u32);
    let mut link = use_signal(|| Link::None);
    let mut transported = use_signal(|| None::<bool>);
    let mut source = use_signal(|| None::<String>);
    let mut playing = use_signal(|| None::<(setlist::EntryId, bool)>);
    let mut cue = use_signal(|| None::<String>);
    let mut place = use_signal(|| None::<(setlist::EntryId, usize)>);
    // Counted on each change to a song's sections: they're read again.
    let mut edits = use_signal(|| 0_u32);
    let mut position = use_signal(|| None::<f64>);
    let mut tempo = use_signal(|| None::<f64>);
    let mut auto = use_signal(|| host.0.auto_patches());
    // The setlists changed on their pages: shown at once, kept by the host.
    let mut shelf = use_signal(Shelf::default);
    let mut refused = use_signal(|| None::<String>);
    // Where the sidebar's setlists are ([`SetPages`]).
    let mut sets_at = use_signal(|| Where {
        app: App::Signal,
        ..Where::at(Place::Setlists)
    });
    let change_sets = use_callback({
        let host = host.clone();
        move |change: Change| {
            let after = shelf.peek().after(&change.actions);
            match after {
                Ok(after) => {
                    let amended = order.peek().as_ref().and_then(|order| editing::amended(order, &after));
                    if amended.is_some() {
                        order.set(amended);
                    }
                    shelf.set(after);
                    refused.set(None);
                    host.0.keep_sets(change.actions, change.then);
                }
                Err(why) => refused.set(Some(why)),
            }
        }
    });
    if use_hook(|| host.0.edits_sets()) {
        use_context_provider(|| Editing {
            shelf: shelf.into(),
            act: change_sets,
        });
    }
    {
        let host = host.clone();
        use_future(move || {
            let host = host.clone();
            async move {
                loop {
                    let tick = host.0.tick();
                    if let Some(kept) = host.0.sets_kept() {
                        if kept.refused.is_some() {
                            refused.set(kept.refused);
                        }
                        if *shelf.peek() != kept.shelf {
                            shelf.set(kept.shelf);
                            home.set(host.0.launcher());
                        }
                        let now = kept.then.clone().or_else(|| order.peek().as_ref().map(|order| order.id.clone()));
                        let now = now.and_then(|set| host.0.order(&set));
                        if *order.peek() != now {
                            order.set(now);
                        }
                        if let Some(made) = kept.then {
                            let next = sets_at.peek().push(Opened::Setlist(made.clone()));
                            sets_at.set(next);
                            let next = switch_set(&at.peek(), made);
                            at.set(next);
                        }
                    }
                    if let Some(set) = tick.set
                        && let Some(now) = host.0.order(&set)
                    {
                        order.set(Some(now));
                        let next = switch_set(&at.peek(), set);
                        at.set(next);
                    }
                    if tick.rig_changed {
                        made += 1;
                    }
                    let tabs_now = host.0.open_rigs();
                    if *tabs.peek() != tabs_now {
                        if host.0.opens_rigs() && tabs_now.active().is_none() {
                            on_home.set(true);
                        }
                        tabs.set(tabs_now);
                    }
                    let auto_now = host.0.auto_patches();
                    if *auto.peek() != auto_now {
                        auto.set(auto_now);
                    }
                    if *transported.peek() != tick.transport {
                        transported.set(tick.transport);
                    }
                    if *position.peek() != tick.seconds {
                        position.set(tick.seconds);
                    }
                    if *tempo.peek() != tick.tempo {
                        tempo.set(tick.tempo);
                    }
                    if *place.peek() != tick.place {
                        place.set(tick.place);
                    }
                    if *cue.peek() != tick.cue {
                        cue.set(tick.cue);
                    }
                    if *link.peek() != tick.link {
                        link.set(tick.link);
                    }
                    if *source.peek() != tick.source {
                        source.set(tick.source);
                    }
                    if *playing.peek() != tick.following {
                        playing.set(tick.following);
                        if let (Some((entry, _)), Some(order)) = (tick.following, order.peek().as_ref()) {
                            let next = following(&at.peek(), order, entry);
                            if next != *at.peek() {
                                at.set(next);
                            }
                        }
                    }
                    futures_timer::Delay::new(TICK).await;
                }
            }
        });
    }
    let on_does = {
        let host = host.clone();
        move |does: Does| match does {
            Does::Go(next) => {
                let set = next.stack.iter().rev().find_map(|opened| match opened {
                    Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
                    Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
                });
                if set.as_ref() != order.peek().as_ref().map(|order| &order.id) {
                    order.set(set.as_ref().and_then(|set| host.0.order(set)));
                }
                let next = arrive(next);
                let song = (next.song != at.peek().song)
                    .then(|| {
                        order
                            .peek()
                            .as_ref()
                            .and_then(|order| order.songs().get(next.song).map(|row| row.entry))
                    })
                    .flatten();
                at.set(next);
                if let Some(entry) = song {
                    host.0.choose(entry);
                }
            }
            // Signal plays no tracks and makes no projects: the rest is
            // other apps' (refused by the model before it gets here).
            other => tracing::debug!(?other, "not Signal's"),
        }
    };
    // The sidebar's setlists: a set opened there is the one open; a song
    // pressed is gone to, and they close.
    let on_sets = {
        let host = host.clone();
        EventHandler::new(move |(does, close): (Does, EventHandler<()>)| {
            let Does::Go(next) = does else { return };
            let set = next.stack.iter().rev().find_map(|opened| match opened {
                Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
                Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
            });
            if let Some(set) = &set
                && order.peek().as_ref().map(|order| &order.id) != Some(set)
            {
                order.set(host.0.order(set));
                let now = switch_set(&at.peek(), set.clone());
                at.set(now);
            }
            if rig_page(next.tab()).is_none() {
                sets_at.set(next);
                return;
            }
            let entry = order
                .peek()
                .as_ref()
                .and_then(|order| order.songs().get(next.song).map(|row| row.entry));
            if let Some(entry) = entry {
                host.0.choose(entry);
            }
            close.call(());
        })
    };
    // Past a phone's width, Signal's view is the rig's whole screen (top
    // row, sidebar, foot bar), the way old Signal's iPad layout had it; on a
    // phone it is the launcher's pages under the mode bar.
    let wide = shown_width() > launcher_view::PHONE_WIDTH;
    // Upright (an iPad's 820), the sidebar leaves the top bar little room.
    let narrow = shown_width() < UPRIGHT;
    let rig_tab = rig_page(at.read().tab());
    // Wide, the rig's screen is always up (its Perform page when the
    // place is no rig page of its own).
    let screen = wide.then(|| rig_tab.unwrap_or(RigPage::Profile));
    let page = match rig_tab {
        Some(page) if !wide => rsx! { RigPageNow { key: "{made}", host: host.clone(), page, made, around: None } },
        _ => rsx! {},
    };
    let title = playing().and_then(|(entry, _)| title_of(order.read().as_ref(), entry));
    let following = title.map(|title| (title, playing().is_some_and(|(_, on)| on)));
    let cue = cue();
    let on_words = match (&following, &cue) {
        (Some((title, _)), Some(cue)) => format!("{title} · {cue}"),
        (Some((title, _)), None) => title.clone(),
        (None, _) => String::new(),
    };
    let stepper = cue.is_some().then(|| {
        let host = host.clone();
        EventHandler::new(move |forward: bool| host.0.step(forward))
    });
    let rig = use_memo({
        let host = host.clone();
        move || {
            made();
            host.0.rig()
        }
    });
    // Old Signal's opening screen over the window while a rig loads (the
    // remembered one at the start, one chosen in the chooser): a fresh one
    // (`round`) each time, lifting by itself once the rig is in.
    let mut round = use_signal(|| rig.peek().loading_round(Began::Opening, 0));
    // The last one that's done: lifted, or its rig came in behind Home. A
    // tab gone back to never shows it again.
    let mut lifted = use_signal(|| 0);
    use_effect(move || {
        if on_home() && !rig.read().loading() {
            lifted.set(*round.peek());
        }
    });
    // Each song's sections (the cue sheet's), read with the set.
    let sections = use_memo({
        let host = host.clone();
        move || {
            edits();
            order
                .read()
                .as_ref()
                .map(|order| {
                    order
                        .songs()
                        .iter()
                        .map(|row| (row.entry, host.0.sections(row.entry)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        }
    });
    // The song strip's song: the one on (the pedal's place, else the song
    // Session plays), its number, title and facts, and its bar.
    let up = use_memo(move || {
        let entry = place().map(|(entry, _)| entry).or(playing().map(|(entry, _)| entry))?;
        let order = order.read();
        let songs = order.as_ref()?.songs();
        let at = songs.iter().position(|row| row.entry == entry)?;
        Some((at, songs[at].clone()))
    });
    // The song's session, read once a song: the strip's sections and the
    // chart.
    let session_now = use_memo({
        let host = host.clone();
        move || up().and_then(|(_, row)| host.0.song_project(row.entry))
    });
    let bar = use_memo({
        let host = host.clone();
        move || {
            edits();
            let Some((_, row)) = up() else { return BarSong::default() };
            let length = match &row.what {
                RowKind::Song { length, .. } => *length,
                RowKind::Section | RowKind::Item { .. } => None,
            };
            let session = session_now.read();
            let length = length.or_else(|| session.as_ref().map(project::ProjectState::end).filter(|end| *end > 0.0));
            bar_song(session.as_ref(), &host.0.sections(row.entry), length)
        }
    });
    let chart_place = use_signal(ChartPlace::default);
    let bar_project = use_memo(move || bar.read().project.clone());
    // Where the bar was tapped, in a song with no sections to go to.
    let mut tapped = use_signal(|| None::<(setlist::EntryId, f64)>);
    let bar_head = use_memo(move || {
        let on = place().map(|(_, section)| section);
        let tapped = up().and_then(|(_, row)| tapped().filter(|(entry, _)| *entry == row.entry));
        playhead(position(), &bar.read().starts, on, tapped.map(|(_, seconds)| seconds)) as f32
    });
    // A tap on the bar or the chart: the section there, played as the pedal;
    // a song with none has the playhead put there.
    let go_there = use_callback({
        let host = host.clone();
        move |seconds: f64| {
            let Some(entry) = up.peek().as_ref().map(|(_, row)| row.entry) else {
                return;
            };
            match section_at(&bar.peek().starts, seconds) {
                Some(section) => host.0.go_to(entry, section),
                None => tapped.set(Some((entry, seconds))),
            }
        }
    });
    let steps = use_memo({
        let host = host.clone();
        move || {
            edits();
            let order = order.read();
            let songs = order.as_ref().map(RunningOrder::songs).unwrap_or_default();
            let sections: Vec<usize> = songs.iter().map(|row| host.0.sections(row.entry).len()).collect();
            let at = place().and_then(|(entry, cue)| {
                let song = songs.iter().position(|row| row.entry == entry)?;
                Some(signal_cues::Place { song, cue })
            });
            StripSteps::of(&sections, up().map_or(0, |(at, _)| at), at)
        }
    });
    let strip = {
        let (host_seek, host_step, host_play, host_section) = (host.clone(), host.clone(), host.clone(), host.clone());
        let transport = StripTransport {
            playing: transported().unwrap_or_default(),
            linked: transported().is_some(),
        };
        let row = up();
        let facts = row.as_ref().map(|(_, row)| song_facts(row)).unwrap_or_default();
        let length = progress_view_model::song(&bar_project.read()).end;
        rsx! {
            SongStrip {
                number: row.as_ref().map(|(at, _)| at + 1),
                title: row.as_ref().map(|(_, row)| row.title.clone()),
                facts,
                project: bar_project,
                playhead: bar_head,
                length,
                // Following a show, a tap is a seek of the show (the patches
                // follow it); else the section there, played as the pedal.
                on_seek: move |seconds: f64| {
                    if transported.peek().is_some() && host_seek.0.transport(Transport::Seek(seconds)) {
                        return;
                    }
                    go_there.call(seconds);
                },
                steps: steps(),
                transport,
                on_play: move |play: bool| {
                    let from = f64::from(*bar_head.peek());
                    let ask = if play { Transport::Play { from } } else { Transport::Stop };
                    if !host_play.0.transport(ask) {
                        tracing::info!(?ask, "signal: no show followed to ask");
                    }
                },
                on_section: move |forward: bool| host_section.0.step(forward),
                on_step: move |by: isize| {
                    let order = order.peek();
                    let Some(songs) = order.as_ref().map(RunningOrder::songs) else { return };
                    let at = up.peek().as_ref().map_or(0, |(at, _)| *at);
                    let next = at.saturating_add_signed(by).min(songs.len().saturating_sub(1));
                    if next != at && let Some(row) = songs.get(next) {
                        host_step.0.choose(row.entry);
                    }
                },
            }
        }
    };
    let mode = host.0.mode();
    // The song the Arrangement view shows: where the set is stepped to,
    // else the one Session plays, else the set's first.
    let arranged = place()
        .map(|(entry, _)| entry)
        .or(playing().map(|(entry, _)| entry))
        .or_else(|| order.read().as_ref().and_then(|order| order.songs().first().map(|row| row.entry)));
    let arranged = arranged.map(|entry| {
        (
            entry,
            title_of(order.read().as_ref(), entry).unwrap_or_default(),
            place().filter(|(at, _)| *at == entry).map(|(_, cue)| cue),
        )
    });
    let open_rig = use_callback({
        let host = host.clone();
        move |name: String| {
            host.0.load_rig(&name);
            let next = host.0.rig().loading_round(Began::Chosen, *round.peek());
            round.set(next);
            made += 1;
            tabs.set(host.0.open_rigs());
            on_home.set(false);
            choosing.set(false);
        }
    });
    // The song on, for a Song switch, and its overrides: the rig's screen has
    // them, and the rig played with no page of it up.
    let song_switch = {
        let host = host.clone();
        move || {
            order.read().is_some().then(|| SongSwitch {
                title: up().map(|(_, row)| row.title),
                next: EventHandler::new({
                    let host = host.clone();
                    move |()| {
                        let order = order.peek();
                        let Some(songs) = order.as_ref().map(RunningOrder::songs) else {
                            return;
                        };
                        let next = up.peek().as_ref().map_or(0, |(at, _)| at + 1);
                        if let Some(row) = songs.get(next) {
                            host.0.choose(row.entry);
                        }
                    }
                }),
            })
        }
    };
    let song_overrides = {
        let host = host.clone();
        move || {
            edits();
            up().and_then(|(_, row)| {
                let (title, overrides) = host.0.song_overrides(row.entry)?;
                let host = host.clone();
                Some(signal_live_view::SongOverridesNow {
                    title,
                    overrides,
                    on_edit: Callback::new(move |edit: signal_cues::OverrideEdit| {
                        let done = host.0.edit_overrides(row.entry, edit);
                        if done.is_ok() {
                            edits += 1;
                        }
                        done
                    }),
                })
            })
        }
    };
    // The rig's whole screen: the mode, the link and the song Session plays
    // in its top bar, the way back to the Overview at the foot bar's left.
    let screen = screen.map(|page| {
        let around = Around {
            tempo: tempo(),
            // The strip's Home, where the host has one.
            way_out: (!host.0.opens_rigs()).then(|| ("Rigs", EventHandler::new(move |()| choosing.set(true)))),
            narrow,
            setlist: (order.read().is_some() || !home.read().setlists.is_empty() || host.0.edits_sets()).then(|| rsx! { SetlistSide { order: order(), playing: playing(), place: place(), sections: sections(), sets: home.read().setlists.clone(),
                pages: host.0.edits_sets().then(|| SetPages { home, at: sets_at, order, session, song, refused, on_does: on_sets }),
                rigs: host.0.rigs(),
                song_profiles: song_profiles(&host, order.read().as_ref(), edits()),
                actions: SetlistActions {
                    pick: EventHandler::new({
                        let host = host.clone();
                        move |entry| host.0.choose(entry)
                    }),
                    section: EventHandler::new({
                        let host = host.clone();
                        move |(entry, section)| host.0.go_to(entry, section)
                    }),
                    edit: EventHandler::new({
                        let host = host.clone();
                        move |(entry, edit): (setlist::EntryId, signal_cues::CueEdit)| {
                            match host.0.edit_cues(entry, edit) {
                                Ok(()) => edits += 1,
                                Err(why) => tracing::warn!(%why, "signal: the section isn't changed"),
                            }
                        }
                    }),
                    profile: EventHandler::new({
                        let host = host.clone();
                        move |(entry, profile): (setlist::EntryId, Option<String>)| {
                            match host.0.edit_overrides(entry, signal_cues::OverrideEdit::SetProfile { profile }) {
                                Ok(()) => edits += 1,
                                Err(why) => tracing::warn!(%why, "signal: the song's profile isn't changed"),
                            }
                        }
                    }),
                    set: EventHandler::new({
                        let host = host.clone();
                        move |set: setlist::SetlistId| {
                            order.set(host.0.order(&set));
                            let next = switch_set(&at.peek(), set);
                            at.set(next);
                        }
                    }),
                },
            } }),
            // No song to step through without a set.
            strip: order.read().is_some().then_some(strip),
            chart: Some((
                rsx! {
                    ChartView {
                        project: session_now,
                        title: up().map(|(_, row)| row.title),
                        width: (shown_width() as f32 - signal_live_view::tokens::SIDEBAR_W as f32 - 20.0).max(240.0),
                        place: chart_place(),
                        playhead: f64::from(bar_head()),
                        on_seek: move |seconds: f64| go_there.call(seconds),
                    }
                },
                rsx! { ChartFoot { place: chart_place, narrow: shown_width() < CHART_FOOT_NARROW } },
            )),
            arrangement: Some(match arranged.clone() {
                Some((entry, title, on)) => rsx! { ArrangementNow { key: "{entry.0}", host: host.clone(), entry, title, on, position, playing } },
                None => rsx! { NoArrangement { why: "No set is open: open one to see its songs' arrangements." } },
            }),
            // The song on's overrides of the profile's sounds (kept with
            // the song, in the cue sheet), and their edits.
            overrides: song_overrides(),
            // The player's own keys over Signal's.
            keys: Some(host.0.own_keys()).filter(|keys| !keys.trim().is_empty()),
            // A profile made in Build, loaded as the rig chooser loads one.
            load_rig: Some(EventHandler::new(move |name: String| open_rig.call(name))),
            // The layout choices (the switches' layout), kept across starts.
            prefs: Some(signal_live_view::PrefsHost {
                now: signal_live_view::ViewPrefs::from_json(&host.0.view_prefs()),
                on_change: Callback::new({
                    let host = host.clone();
                    move |prefs: signal_live_view::ViewPrefs| host.0.set_view_prefs(&prefs.to_json())
                }),
            }),
            // Program mode: a patch pressed while following goes into the
            // section the show is in (the host's program).
            program: Some(ProgramHost {
                following: source().is_some(),
                program: Callback::new({
                    let host = host.clone();
                    move |patch: String| host.0.program(&patch)
                }),
            }),
            // A Song switch, while a set is open: the next song, as ⏭.
            song: song_switch(),
            engine: Some(EngineStatus {
                mode: mode.name().to_owned(),
                mode_words: mode.words(),
                link: link().words(),
                lost: link() == Link::Lost,
                source: source(),
                sources: host.0.sources(),
                failed: match rig() {
                    RigNow::None { failed } => failed,
                    RigNow::Asked | RigNow::Loading { .. } | RigNow::Playing { .. } => None,
                },
                on_follow: Some(EventHandler::new({
                    let host = host.clone();
                    move |source: Option<String>| host.0.follow(source)
                })),
                interfaces: host.0.chooses_interface().then(|| Interfaces {
                    list: Callback::new({
                        let host = host.clone();
                        move |()| host.0.interfaces()
                    }),
                    on_pick: EventHandler::new({
                        let host = host.clone();
                        move |interface: String| {
                            if let Err(why) = host.0.play_through(&interface) {
                                tracing::warn!(%why, %interface, "signal: the interface isn't chosen");
                            }
                        }
                    }),
                }),
            }),
            // The rig's top bar says no mode or song (owner, 2026-12-12): the
            // song and its sections are the progress bar's, the engine and
            // what it follows the engine-status icon's at the top right.
            // Beside it, the automated patch changes' switch.
            status: match auto() {
                Some(now) => rsx! {
                    AutoPatchesSwitch {
                        now,
                        on_set: {
                            let host = host.clone();
                            move |on: bool| {
                                host.0.set_auto_patches(on, false);
                                auto.set(host.0.auto_patches());
                            }
                        },
                    }
                },
                None => rsx! {},
            },
        };
        rsx! { RigPageNow { key: "{made}", host: host.clone(), page, made, around: Some(around) } }
    });
    let ask = use_callback({
        let host = host.clone();
        move |ask: TabAsk| {
            match ask {
                TabAsk::Home => on_home.set(host.0.opens_rigs()),
                TabAsk::Show(id) => {
                    host.0.show_rig(id);
                    on_home.set(false);
                }
                TabAsk::Close(id) => host.0.close_rig(id),
                TabAsk::Pin(id, pinned) => host.0.pin_rig(id, pinned),
                TabAsk::New => naming.set(host.0.opens_rigs().then_some(Template::Guitar)),
            }
            let now = host.0.open_rigs();
            if host.0.opens_rigs() && now.active().is_none() {
                on_home.set(true);
            }
            tabs.set(now);
        }
    });
    let make_rig = use_callback({
        let host = host.clone();
        move |new: NewRig| -> Result<(), String> {
            host.0.new_rig(&new)?;
            open_rig.call(new.name);
            Ok(())
        }
    });
    let one = use_memo(move || match rig() {
        RigNow::Playing { profile, .. } | RigNow::Loading { profile } if !profile.is_empty() => profile,
        _ => "Rig".to_owned(),
    });
    let strip_now = Strip {
        rigs: tabs,
        on_home,
        opens: host.0.opens_rigs(),
        one,
        ask,
    };
    // What the window is on: Home, or the rig's screen.
    let centre = if on_home() {
        rsx! { Home { host: host.clone(), open: tabs, onopen: open_rig, onnew: move |template: Template| naming.set(Some(template)) } }
    } else {
        rsx! { {screen.clone()} }
    };
    let splash = rsx! {
        if round() > lifted() && !on_home() {
            crate::splash::Splash { key: "{round}", ready: !rig().loading(), ongone: move |()| lifted.set(round()) }
        }
    };
    // No page of the rig is up: it's played by the pedal and the songs still.
    let kept = matches!(rig(), RigNow::Playing { .. }) && if wide { on_home() } else { rig_tab.is_none() };
    let splash = rsx! {
        {splash}
        if kept {
            RigKept { key: "kept {made}", host: host.clone(), song: song_switch(), overrides: song_overrides() }
        }
    };
    let title = tabs.read().active_rig().map_or_else(|| "Signal".to_owned(), |rig| rig.name.clone());
    let strip_h = if screen.is_some() { app_frame::look::STRIP_H } else { 0.0 };
    if *above.peek() != strip_h {
        above.set(strip_h);
    }
    let keymap = use_hook(|| app_shell::ui::KeymapHandle::new(ShellKeys));
    rsx! {
        div {
            tabindex: "-1",
            onmounted: move |event: MountedEvent| ground.set(Some(event.data())),
            onkeydown: move |event: KeyboardEvent| {
                let held = event.modifiers();
                // The New rig window's keys are its own.
                if !(held.ctrl() || held.meta() || held.alt()) || naming.peek().is_some() {
                    answers.hear(&event.key().to_string());
                    return;
                }
                let ask_now = asked(&event.key().to_string(), held.ctrl() || held.meta(), held.shift(), held.alt(), &tabs.peek(), *on_home.peek());
                if let Some(now) = ask_now {
                    event.prevent_default();
                    event.stop_propagation();
                    ask.call(now);
                }
            },
            "data-signal": "",
            // The song and cue on, for a script or an agent reading the
            // window (the rig's top bar no longer says them).
            "data-signal-on": "{on_words}",
            style: "position:absolute; inset:0; display:flex; flex-direction:column; outline:none; background:{DESK}; color:{INK}; font:400 14px/1.3 {FONT};",
            // The family's window (a phone has no strip: its pages fill it).
            if screen.is_some() {
                app_frame::frame::Frame { title, grounds: GROUNDS, keymap, form: app_shell::ui::FormFactor::Desktop,
                    inside: rsx! { RigTabs { strip: strip_now } },
                    {centre}
                    {splash.clone()}
                }
            }
            if let Some(from) = naming() {
                NewRigWindow { from, taken: host.0.rigs(), onmake: make_rig, onclose: move |()| naming.set(None) }
            }
            if choosing() {
                RigChooser {
                    rigs: host.0.rigs(),
                    rig: rig(),
                    on_choose: move |name: String| {
                        open_rig.call(name);
                        if rig_page(at.peek().tab()).is_none() && order.peek().is_some() {
                            let into = arrive(at.peek().open_view());
                            at.set(into);
                        }
                    },
                    on_back: move |()| choosing.set(false),
                }
            } else if screen.is_none() {
                ModeBar {
                    mode: mode.name(),
                    kind: mode.kind(),
                    words: mode.words(),
                    link: link(),
                    source: source(),
                    following,
                    cue,
                    on_step: stepper,
                    rig: rig(),
                    narrow: shown_width() < PHONE_BAR,
                    on_load: {
                        let host = host.clone();
                        move |load: bool| {
                            host.0.load(load);
                            made += 1;
                        }
                    },
                }
                div { style: "position:relative; flex:1 1 0px; min-height:0; display:flex;",
                    launcher_view::LauncherPage { home, at, order, session, song, width: shown_width, page, on_does }
                }
            }
            if screen.is_none() {
                {splash}
            }
        }
    }
}

/// The automated patch changes' switch in the top bar: a compact toggle,
/// AUTO lit green while the show's changes fire (its dot amber while a
/// patch played by hand holds till the next change point, or while back
/// on and waiting for it), MANUAL in amber while nothing fires. A press
/// turns it over; back on, the patch waits for the next change point. What
/// it is doing is its title (and its `data-` attributes, for a script).
#[component]
fn AutoPatchesSwitch(now: crate::host::AutoNow, on_set: EventHandler<bool>) -> Element {
    let look = auto_look(&now);
    let on = now.on;
    rsx! {
        button {
            "data-auto-patches": if on { "on" } else { "off" },
            "data-auto-detail": "{look.detail}",
            "aria-pressed": "{on}",
            "aria-label": "Auto patches: {look.label}, {look.detail}",
            title: "Auto patches: {look.detail}. {look.press}",
            style: "align-self: center; flex-shrink: 0; height: 36px; display: flex; align-items: center; gap: 8px; margin: 0 6px; padding: 0 12px; border: 1.5px solid {look.colour}; border-radius: 999px; background: {look.fill}; color: {look.colour}; font-size: 13px; font-weight: 800; letter-spacing: 0.05em; white-space: nowrap; cursor: pointer; box-sizing: border-box;",
            onclick: move |_| on_set.call(!on),
            span { style: "width: 8px; height: 8px; border-radius: 999px; background: {look.dot};" }
            "{look.label}"
        }
    }
}

/// How the Auto Patches toggle looks for `now`.
#[derive(Debug, PartialEq)]
struct AutoLook {
    label: &'static str,
    detail: String,
    press: &'static str,
    colour: &'static str,
    fill: &'static str,
    dot: &'static str,
}

fn auto_look(now: &crate::host::AutoNow) -> AutoLook {
    const AMBER_FILL: &str = "rgba(232,160,48,0.16)";
    match (now.on, &now.manual, now.waiting) {
        (false, _, _) => AutoLook {
            label: "MANUAL",
            detail: "no programmed change fires".to_owned(),
            press: "Press to follow again, from the next change.",
            colour: WARN,
            fill: AMBER_FILL,
            dot: WARN,
        },
        (true, Some(patch), _) => AutoLook {
            label: "AUTO",
            detail: format!("{patch} held till the next change"),
            press: "Press for manual.",
            colour: LIVE,
            fill: LIVE_BG,
            dot: WARN,
        },
        (true, None, true) => AutoLook {
            label: "AUTO",
            detail: "from the next change".to_owned(),
            press: "Press for manual.",
            colour: LIVE,
            fill: LIVE_BG,
            dot: WARN,
        },
        (true, None, false) => AutoLook {
            label: "AUTO",
            detail: "following".to_owned(),
            press: "Press for manual.",
            colour: LIVE,
            fill: LIVE_BG,
            dot: LIVE,
        },
    }
}

/// A song's key and tempo as the strip says them: "Key Db · 140 bpm ·
/// Bbm" (the key, the tempo, then what else its key line says).
fn song_facts(row: &launcher_model::Row) -> String {
    let RowKind::Song { key, tempo, .. } = &row.what else {
        return String::new();
    };
    let (chip, rest) = key.as_deref().map(crate::setlist_side::split_key).unwrap_or_default();
    [
        (!chip.is_empty()).then(|| format!("Key {chip}")),
        tempo.filter(|bpm| *bpm > 0.0).map(tempo_text),
        (!rest.is_empty()).then_some(rest),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// A song's title in `order`, by its entry.
fn title_of(order: Option<&RunningOrder>, entry: setlist::EntryId) -> Option<String> {
    order?.songs().iter().find(|row| row.entry == entry).map(|row| row.title.clone())
}

/// What the mode, the link and the song Session plays say: along the top of
/// every page on a phone and the Overview, in the rig screen's top bar
/// (`bar`) past a phone's width.
#[component]
fn Status(
    mode: &'static str,
    kind: &'static str,
    words: String,
    link: Link,
    #[props(default)] source: Option<String>,
    following: Option<(String, bool)>,
    #[props(default)] cue: Option<String>,
    #[props(default)] on_step: Option<EventHandler<bool>>,
    #[props(default)] bar: bool,
    #[props(default)] narrow: bool,
) -> Element {
    let edge = match (bar, narrow) {
        (true, true) => "padding:0 8px; align-self:center; flex:none;",
        (true, false) => "padding:0 12px; align-self:center; flex:none;",
        (false, _) => "",
    };
    rsx! {
        div {
            "data-signal-mode": kind,
            title: "{words}",
            style: "display:flex; align-items:center; gap:12px; min-width:0; overflow:hidden; white-space:nowrap; {edge}",
            if !narrow {
                b { style: "color:{INK}; font-weight:700;", "Signal" }
            }
            span { "data-signal-mode-name": "", style: "padding:2px 8px; border-radius:10px; background:{FILL}; color:{INK_2};", "{mode}" }
            if link == Link::Lost {
                // Lost sync is never quiet: the patches stop following.
                span { "data-signal-link": link.kind(), "data-signal-source": source.clone().unwrap_or_default(), style: "color:{WARN}; font-weight:700;",
                    if narrow { "SYNC LOST" } else { "SYNC LOST · {link.words()}" }
                }
            } else if link != Link::None {
                // At a phone's width not drawn (the step buttons need the
                // room), still read by scripts and screen readers.
                span { "data-signal-link": link.kind(), "data-signal-source": source.clone().unwrap_or_default(), style: if narrow { UNDRAWN.to_owned() } else { format!("color:{INK_3};") },
                    if let Some(source) = source.as_ref() { "Following {source} · {link.words()}" } else { "{link.words()}" }
                }
            }
            if let (Some((title, _)), Some(cue)) = (following.as_ref(), cue.as_ref()) {
                span { "data-signal-following": "{title}", style: "color:{INK}; overflow:hidden; text-overflow:ellipsis;",
                    b { "{title}" }
                    span { "data-signal-cue": "{cue}", style: "color:{INK_2}; font-weight:700;", " · {cue}" }
                }
                if let Some(step) = on_step {
                    button { "data-signal-step": "back", title: "Section back (pedal 5 held)", style: "{STEP}", onclick: move |_| step.call(false), "◀" }
                    button { "data-signal-step": "on", title: "Section on (pedal 5)", style: "{STEP}", onclick: move |_| step.call(true), "▶" }
                }
            } else if let Some((title, on)) = following {
                span { "data-signal-following": "{title}", style: if narrow { UNDRAWN.to_owned() } else { format!("color:{INK}; overflow:hidden; text-overflow:ellipsis;") },
                    if on { "Session plays " } else { "Session is on " }
                    b { "{title}" }
                }
            }
        }
    }
}

/// A mark not drawn but kept in the page, for a script and a screen
/// reader: what a phone's bar leaves out for want of room.
const UNDRAWN: &str = "position:absolute; width:1px; height:1px; overflow:hidden; clip-path:inset(50%); white-space:nowrap;";

/// The mode, the link, the song Session plays, and the rig with Load or
/// Unload: along the top of every page on a phone, and of the Overview.
#[component]
fn ModeBar(
    mode: &'static str,
    kind: &'static str,
    words: String,
    link: Link,
    source: Option<String>,
    following: Option<(String, bool)>,
    cue: Option<String>,
    on_step: Option<EventHandler<bool>>,
    rig: RigNow,
    on_load: EventHandler<bool>,
    /// A phone's width: the status in short, the rig words not drawn (Load
    /// / Unload and the page say it) but kept for scripts and screen readers.
    #[props(default)]
    narrow: bool,
) -> Element {
    let (rig_words, press, label) = match &rig {
        RigNow::None { failed: Some(why) } => (format!("No rig loaded: {why}"), "load", "Load rig"),
        RigNow::None { failed: None } => ("No rig loaded".to_owned(), "load", "Load rig"),
        RigNow::Asked => ("Loading on the device…".to_owned(), "unload", "Unload"),
        RigNow::Loading { profile } => (format!("Loading {profile}…"), "unload", "Unload"),
        RigNow::Playing { profile, device } => (format!("{profile} · {device}"), "unload", "Unload"),
    };
    let load = press == "load";
    // A Mac's window buttons sit over the bar's left end.
    let buttons = signal_live_view::window_buttons();
    rsx! {
        div {
            style: "flex:0 0 {MODE_BAR}px; display:flex; align-items:center; gap:12px; padding:0 12px 0 {12 + buttons}px; border-bottom:1px solid {RULE}; background:{SHEET}; box-sizing:border-box; white-space:nowrap; overflow:hidden;",
            Status { mode, kind, words, link, source, following, cue, on_step, narrow }
            span { style: "flex:1; align-self:stretch;", onmousedown: move |_| signal_live_view::drag_window() }
            if narrow {
                // Not drawn at a phone's width, still read: a script's and a
                // screen reader's rig state.
                span { "data-signal-rig": rig.kind(), style: UNDRAWN, "{rig_words}" }
            } else {
                span { "data-signal-rig": rig.kind(), style: "color:{INK_3}; overflow:hidden; text-overflow:ellipsis;", "{rig_words}" }
            }
            button {
                "data-signal-press": press,
                style: "flex:none; padding:6px 12px; border-radius:{R_MD}; border:1px solid {RULE_STRONG}; background:{FILL}; color:{INK_2}; font:600 13px {FONT};",
                onclick: move |_| on_load.call(load),
                "{label}"
            }
            telemetry_view::SettingsButton { width: 36.0, height: MODE_BAR }
        }
    }
}

/// The rig playing while none of its pages is up.
#[component]
fn RigKept(host: HostRef, song: Option<SongSwitch>, overrides: Option<signal_live_view::SongOverridesNow>) -> Element {
    let live = use_hook(|| LiveRef(host.0.live()));
    rsx! { signal_live_view::SignalKept { live, song, overrides } }
}

/// A rig page as the rig is now: the host's `live` (the rig playing, else
/// the profile unplugged), with Load and Unload in its sidebar too. With
/// `around` (a window wide enough) it is the rig's whole screen, the
/// pages in one; else the page alone, for the launcher.
#[component]
fn RigPageNow(host: HostRef, page: RigPage, made: Signal<u32>, around: Option<Around>) -> Element {
    let live = use_hook(|| host.0.live());
    let shown_playing = try_use_context::<ShownPlaying>().is_some();
    let state = match host.0.rig() {
        _ if shown_playing => RigState::Loaded,
        RigNow::Playing { .. } | RigNow::Asked => RigState::Loaded,
        RigNow::None { failed } => RigState::Controller { failed },
        RigNow::Loading { .. } => RigState::Controller { failed: None },
    };
    {
        let host = host.clone();
        use_context_provider(|| RigHere {
            state,
            on_load: EventHandler::new(move |load: bool| {
                host.0.load(load);
                made += 1;
            }),
        });
    }
    let live = LiveRef(live);
    if let Some(around) = around {
        return rsx! {
            div { "data-signal-page": "signal", style: "position:absolute; inset:0; display:flex;",
                signal_live_view::SignalLive { live, around }
            }
        };
    }
    rsx! {
        div { "data-home-switches": "", "data-signal-page": page_name(page), style: "position:absolute; inset:0; display:flex; padding:12px 12px 96px; box-sizing:border-box;",
            match page {
                RigPage::Profile => rsx! { signal_live_view::SignalProfile { live } },
                RigPage::Switches => rsx! { signal_live_view::SignalSwitches { live } },
                RigPage::Macros => rsx! { signal_live_view::SignalMacros { live } },
                RigPage::Browser => rsx! { signal_live_view::SignalBrowser { live } },
            }
        }
    }
}

/// Song `entry`'s arrangement, read from its session through the host,
/// its patch changes the cue sheet's: `on` the cue playing. While the
/// followed show plays this song (`playing`), the cursor is its place
/// (`position`, the ticks' seconds, on the song's own timeline). A click
/// plays the cue in force there; a patch edit goes to the cue sheet.
#[component]
fn ArrangementNow(
    host: HostRef,
    entry: setlist::EntryId,
    title: String,
    on: Option<usize>,
    position: ReadSignal<Option<f64>>,
    playing: ReadSignal<Option<(setlist::EntryId, bool)>>,
) -> Element {
    let song = use_hook({
        let host = host.clone();
        move || host.0.song(entry).map(|song| SongRef(std::rc::Rc::new(song)))
    });
    let start = use_hook({
        let host = host.clone();
        move || host.0.entry_start(entry)
    });
    let mut edits = use_signal(|| 0_u32);
    let mut trouble = use_signal(|| None::<String>);
    let cues = use_memo({
        let host = host.clone();
        move || {
            edits();
            host.0
                .sections(entry)
                .into_iter()
                .map(|section| Cue {
                    section: section.name,
                    patch: section.patch,
                    alternate: None,
                })
                .collect::<Vec<_>>()
        }
    });
    let patches = use_hook({
        let host = host.clone();
        move || host.0.patches()
    });
    // The show's place, when it's this song the show plays.
    let followed = use_memo(move || playing().filter(|(on, _)| *on == entry).and(position()));
    // The set stepped here with no show playing isn't one.
    let following = followed().is_some() && playing().is_some_and(|(on, plays)| on == entry && plays);
    let Some(song) = song else {
        return rsx! { NoArrangement { why: "This song has no session to read its sections from." } };
    };
    rsx! {
        signal_live_view::KeysBack {}
        SignalArrangement {
            title,
            song,
            cues: cues(),
            patches,
            on,
            followed,
            following,
            start,
            trouble: trouble(),
            on_cue: {
                let host = host.clone();
                move |cue: usize| host.0.go_to(entry, cue)
            },
            on_transport: {
                let host = host.clone();
                move |(ask, here): (signal_arrangement_view::Ask, f64)| {
                    use signal_arrangement_view::Ask;
                    host.0.transport(match ask {
                        Ask::Play => Transport::Play { from: here },
                        Ask::Pause => Transport::Stop,
                        Ask::Seek(seconds) => Transport::Seek(seconds),
                        _ => return false,
                    })
                }
            },
            on_edit: move |made: Vec<CueEdit>| {
                let mut refused = None;
                for edit in made {
                    if let Err(why) = host.0.edit_cues(entry, edit) {
                        refused = Some(why);
                        break;
                    }
                }
                trouble.set(refused);
                edits += 1;
            },
        }
    }
}

/// The Arrangement view with nothing to show, and why.
#[component]
fn NoArrangement(why: &'static str) -> Element {
    rsx! {
        div { "data-signal-arrangement": "", style: "flex:1; display:flex; align-items:center; justify-content:center; color:{INK_3}; font:600 15px {FONT};", "{why}" }
    }
}

/// A rig page's name, for a script.
fn page_name(page: RigPage) -> &'static str {
    match page {
        RigPage::Profile => "signal",
        RigPage::Switches => "switches",
        RigPage::Macros => "macros",
        RigPage::Browser => "browser",
    }
}

/// Where a window opened on `set` starts, for a caller that draws it
/// itself.
#[must_use]
pub fn starts_at(set: Option<setlist::SetlistId>) -> Where {
    opening(set)
}

impl SignalAppProps {
    /// [`SignalApp`]'s props, for a window or a test that makes the
    /// virtual DOM itself (they're not built by literal outside this crate).
    #[must_use]
    pub fn new(host: HostRef, width: f64) -> SignalAppProps {
        SignalAppProps { host, width }
    }
}

/// The rig chooser: the rigs there are, the one playing marked, each one a
/// press from loading. Where the rig screen's way out goes, and where a
/// first start with no rig remembered opens.
#[component]
fn RigChooser(rigs: Vec<String>, rig: RigNow, on_choose: EventHandler<String>, on_back: EventHandler<()>) -> Element {
    let playing = match &rig {
        RigNow::Playing { profile, .. } => Some(profile.clone()),
        RigNow::None { .. } | RigNow::Asked | RigNow::Loading { .. } => None,
    };
    rsx! {
        // A panel over the rig (no page of its own): the scrim behind it.
        div { "data-signal-rigs": "", style: "position:absolute; inset:0; z-index:80; display:flex; flex-direction:column; align-items:center; overflow-y:auto; background:rgba(0,0,0,0.62); color:{INK}; font-family:{FONT};",
            div { style: "width:min(560px, 100% - 32px); margin:56px 0 32px; padding:24px; box-sizing:border-box; border:1px solid {RULE}; border-radius:14px; background:{SHEET}; display:flex; flex-direction:column; gap:12px;",
                div { style: "display:flex; align-items:baseline; gap:12px;",
                    span { style: "flex:1; font-size:28px; font-weight:750;", "Choose a rig" }
                    button { "data-signal-rigs-back": "", style: "padding:6px 12px; border-radius:{R_MD}; border:1px solid {RULE_STRONG}; background:{FILL}; color:{INK_2}; font:600 13px {FONT};",
                        onclick: move |_| on_back.call(()),
                        if playing.is_some() { "Back to the rig" } else { "No rig for now" }
                    }
                }
                span { style: "font-size:14px; color:{INK_3}; margin-bottom:8px;", "The rig you choose loads now, and again when Signal next starts." }
                for name in rigs {
                    {
                        let on = playing.as_deref() == Some(name.as_str());
                        let chosen = name.clone();
                        rsx! {
                            button { key: "{name}", "data-signal-rig-choice": "{name}",
                                style: "display:flex; align-items:center; gap:12px; padding:16px 18px; border-radius:12px; border:1px solid {RULE}; background:{SHEET}; color:{INK}; font:650 17px {FONT}; text-align:left; cursor:pointer;",
                                onclick: move |_| on_choose.call(chosen.clone()),
                                span { style: "flex:1;", "{name}" }
                                if on {
                                    span { style: "padding:2px 8px; border-radius:6px; background:{LIVE_BG}; color:{LIVE}; font-size:12px; font-weight:800; letter-spacing:0.06em;", "LOADED" }
                                } else {
                                    span { style: "color:{INK_3}; font-size:13px;", "Load" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::AutoNow;

    fn now(on: bool, manual: Option<&str>, waiting: bool) -> AutoNow {
        AutoNow {
            on,
            manual: manual.map(str::to_owned),
            waiting,
        }
    }

    #[test]
    fn the_auto_toggle_says_auto_or_manual_and_its_dot_what_holds() {
        let following = auto_look(&now(true, None, false));
        assert_eq!(
            (following.label, following.dot, following.detail.as_str()),
            ("AUTO", LIVE, "following")
        );
        let held = auto_look(&now(true, Some("Lead"), false));
        assert_eq!((held.label, held.dot), ("AUTO", WARN));
        assert!(held.detail.contains("Lead"), "the held patch is named");
        let waiting = auto_look(&now(true, None, true));
        assert_eq!((waiting.dot, waiting.detail.as_str()), (WARN, "from the next change"));
        let manual = auto_look(&now(false, Some("Lead"), true));
        assert_eq!((manual.label, manual.colour), ("MANUAL", WARN));
    }
}
