//! The Session set on a phone or a tablet: `session-touch`'s pages over the
//! same [`SessionSource`] the desktop's views use, kept from tab to tab. Edits
//! are saved once the hand rests, not at each step of a drag.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use elsewhere_view::{Do, Known};
use launcher_model::device_mode::{DeviceMode, Mode};
use launcher_model::navigation::Tab;
use launcher_model::{Press, RowKind, RunningOrder};
use launcher_view::InLauncher;
use project::{HistoryAction, ProjectAction, ProjectState};
use session_touch::{Kept, Page, SetSong, Slots, Touch, TouchSession};
use show_position::SongOf;
use timeline_view_model::Edit;
use timeline_view_model::source::Source;

use crate::elsewhere::{LineTo, SongThere};
use crate::library::SongRead;
use crate::session_view::{Keep, Played, SessionSource};
use crate::show::now_ms;

/// An edit is saved this long after the last one, ms.
const REST_MS: f64 = 500.0;
/// The meters are read this often, ms.
const METER_MS: f64 = 45.0;
/// What came to be known of the recordings is drawn this often, ms.
const SHAPES_MS: f64 = 250.0;

/// What a thumb's pages need besides the song: the set, and this device.
#[derive(Clone, PartialEq)]
pub struct Touched {
    pub width: f64,
    pub songs: Vec<SetSong>,
    /// The song's chart and its words.
    pub read: Rc<SongRead>,
    pub on_open: EventHandler<usize>,
    pub mode: DeviceMode,
    pub on_mode: EventHandler<DeviceMode>,
}

/// Past this width there is room for two panes.
const WIDE: f64 = 720.0;

/// Whether the Session set is a thumb's at `width`: a phone's or an
/// upright tablet's, or any tablet a finger points at.
pub fn is_touched(width: f64) -> bool {
    width <= 900.0 || (width <= 1400.0 && crate::browser::touched())
}

/// The set's songs as its list says them.
pub fn set_songs(order: &RunningOrder) -> Vec<SetSong> {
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
}

fn page_of(tab: Tab) -> Page {
    match tab {
        Tab::Mixer => Page::Mix,
        Tab::Editor => Page::Arrange,
        Tab::SessionFx => Page::Fx,
        _ => Page::Play,
    }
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

/// Where this browser keeps the frame's mode, and which of its bars show.
const FRAME: &str = "fts.session.frame";

fn kept() -> Kept {
    crate::browser::stored(FRAME).map_or_else(Kept::default, |line| Kept::read(&line))
}

/// The song's chart, or its words, over the whole page: a press goes there.
#[cfg(feature = "chart-pages")]
#[component]
fn Read(tab: Tab, read: Rc<SongRead>, width: f64) -> Element {
    let touch = use_context::<Touch>();
    let on_seek = use_callback(move |seconds: f64| touch.run.call(transport::TransportAction::Seek { seconds }.into()));
    rsx! {
        // A column, for the page's height to reach the sheet (WEB_CSS).
        div { style: "position:absolute; inset:0; display:flex; flex-direction:column; overflow-y:auto;",
            crate::sheet::SheetPage { tab, read, width, seconds: touch.playhead, on_seek }
        }
    }
}

#[cfg(feature = "chart-pages")]
fn slots(read: &Rc<SongRead>, width: f64) -> Slots {
    let of = |tab| Some(rsx! { Read { tab, read: read.clone(), width } });
    Slots {
        chart: of(Tab::Chart),
        lyrics: of(Tab::Lyrics),
        ..Slots::default()
    }
}

#[cfg(not(feature = "chart-pages"))]
fn slots(_read: &Rc<SongRead>, _width: f64) -> Slots {
    Slots::default()
}

/// What's edited and not yet saved: the session before it, the session now,
/// and when it was.
type Unsaved = Rc<RefCell<Option<(ProjectState, ProjectState, f64)>>>;

fn save(unsaved: &Unsaved, keep: Option<&Keep>) {
    let taken = unsaved.borrow_mut().take();
    if let (Some((was, project, _)), Some(keep)) = (taken, keep) {
        keep(&was, &project);
    }
}

/// What the effects are: Signal's own, by their panels.
const EFFECTS: session_touch::Effects = session_touch::Effects {
    parameters: |processor| {
        let name = processor.strip_prefix("fts:").unwrap_or_default();
        let mut found = signal_view::builtin::for_panel(name).processors;
        found.pop().map(|processor| processor.parameters).unwrap_or_default()
    },
    response: eq_view::registered::response,
};

/// What an effect shows of itself as it plays, asked at each `beat`: the song's
/// computer says. The page's own engine keeps it to itself.
fn use_live(there: Option<&SongThere>, beat: ReadSignal<u64>) -> Option<session_touch::Live> {
    let song = there.map(|there| there.song.clone());
    let says = song.is_some();
    let of = use_callback(move |id: effect_chains::BlockId| song.as_ref()?.borrow_mut().effect_feeds(id.0, now_ms()));
    says.then_some(session_touch::Live { of, beat })
}

/// The faces a phone draws effects with, for the pages under it. They are
/// served beside the page (`just faces-into`).
fn use_phone_faces() {
    async fn file(path: String) -> Option<Vec<u8>> {
        crate::browser::get_bytes(&format!("faces/{path}")).await
    }
    effect_panel::window::use_faces_fetched(effect_schemas::all, file);
}

/// An effect of a wide page's mixer: its strip, its block, and how many were
/// opened before it, so that one pressed again shows itself again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opened {
    pub strip: mixer::StripId,
    pub block: effect_chains::BlockId,
    pub nth: u32,
}

/// The wide page's window: the same one all along (a prop).
#[derive(Clone)]
pub struct Benched(pub view_shell::Bench);

impl PartialEq for Benched {
    fn eq(&self, _: &Benched) -> bool {
        true
    }
}

/// How wide [`EffectBeside`] is, px.
pub const BESIDE_PX: u32 = 400;

/// An effect opened in a wide page's mixer, at the page's right: the touch
/// pages' own, over the wide page's `bench`.
#[component]
pub fn EffectBeside(
    opened: Opened,
    bench: Benched,
    there: Option<SongThere>,
    /// Where another of the strip's effects goes, when that is a rig.
    on_rig: Callback<effect_chains::BlockId>,
    on_close: Callback<()>,
) -> Element {
    use_phone_faces();
    let Benched(bench) = bench;
    let mut beat = use_signal(|| 0_u64);
    use_future(move || async move {
        loop {
            crate::browser::sleep(METER_MS as u32).await;
            beat += 1;
        }
    });
    let (project, shown, position) = (bench.project, bench.shown, bench.playhead);
    let playhead = use_memo(move || f64::from(position()));
    let playing = use_memo(move || shown().playing);
    let looping = use_memo(move || shown().looping);
    use_hook(|| there.as_ref().map(|there| provide_context(there.kit.clone())));
    let live = use_live(there.as_ref(), beat.into());
    let holding = bench.clone();
    let run = use_callback(move |edit: Edit| {
        // A refusal is on the page's line already.
        let _ = bench.run(edit);
    });
    let held = use_callback(move |on: bool| holding.hold(on));
    // Put away with a finger still on a control: that drag is over.
    use_drop(move || held.call(false));
    let levels = use_signal(Vec::new);
    let (songs, song) = (use_signal(Vec::new), use_signal(|| 0_usize));
    let (recording, far) = (use_signal(|| false), use_signal(|| None));
    // What the panel has no press for.
    let (undo, again, open) = (use_callback(|_| {}), use_callback(|()| {}), use_callback(|_| {}));
    use_context_provider(|| Touch {
        project: project.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        looping: looping.into(),
        levels: levels.into(),
        songs: songs.into(),
        song: song.into(),
        run,
        held,
        open,
        undo,
        record: None,
        recording: recording.into(),
        far: far.into(),
        heard: None,
        again,
        shapes: None,
        effects: EFFECTS,
        live,
        now_ms,
    });
    use_context_provider(|| session_touch::RigEditor {
        opens: crate::song_rig_page::is_rig,
        open: on_rig,
    });
    rsx! {
        div { "data-effect-beside": "", style: "position:absolute; inset:0 0 96px auto; width:{BESIDE_PX}px; box-sizing:border-box; border-left:1px solid var(--rule-soft);",
            session_touch::EffectWindow { strip: opened.strip, effect: opened.block, width: f64::from(BESIDE_PX) - 1.0, on_close }
        }
    }
}

/// The song's mastering section at a wide page's right, where
/// [`EffectBeside`] is when one of its effects is open.
#[component]
pub fn MasteringBeside(
    bench: Benched,
    mastering: Option<session_touch::Mastering>,
    on_open: Callback<effect_chains::BlockId>,
    on_close: Callback<()>,
) -> Element {
    use_phone_faces();
    let Benched(bench) = bench;
    let project = bench.project;
    let run = use_callback(move |edit: Edit| {
        // A refusal is on the page's line already.
        let _ = bench.run(edit);
    });
    rsx! {
        div { "data-mastering-beside": "", style: "position:absolute; inset:0 0 96px auto; width:{BESIDE_PX}px; box-sizing:border-box; border-left:1px solid var(--rule-soft);",
            session_touch::MasteringWindow { mastering, project, run, open: on_open, on_close }
        }
    }
}

#[component]
pub fn TouchedSession(
    tab: Tab,
    project: ProjectState,
    song: SongOf,
    played: Played,
    touch: Touched,
    there: Option<SongThere>,
    line: Option<LineTo>,
) -> Element {
    use_phone_faces();
    let unsaved = use_hook(Unsaved::default);
    // The latest props, for what outlives a render (the frames, the save).
    let latest = use_hook(|| Rc::new(RefCell::new(played.clone())));
    *latest.borrow_mut() = played.clone();
    // How wide the arrangement is, for the frames.
    let wide = use_hook(|| Rc::new(Cell::new(0.0)));
    wide.set(touch.width);
    // The page's own song, or the one on another computer: that one keeps itself, and its undo.
    let own = use_hook({
        let unsaved = unsaved.clone();
        let (project, song, played) = (project.clone(), song.clone(), played.clone());
        move || {
            let keep: Keep = Rc::new(move |was: &ProjectState, project: &ProjectState| {
                let mut unsaved = unsaved.borrow_mut();
                let first = unsaved.take().map_or_else(|| was.clone(), |(first, ..)| first);
                *unsaved = Some((first, project.clone(), now_ms()));
            });
            Rc::new(RefCell::new(SessionSource::new(
                project,
                song,
                Played {
                    keep: Some(keep),
                    ..played
                },
            )))
        }
    });
    let source: Rc<RefCell<dyn Source>> = match &there {
        Some(there) => there.song.clone(),
        None => own.clone(),
    };
    let mut shown = use_signal(|| source.borrow().project().clone());
    let mut timeline = use_signal(|| source.borrow().timeline().clone());
    let mut playhead = use_signal(|| source.borrow().playhead(now_ms()));
    let mut playing = use_signal(|| source.borrow().shown().playing);
    let mut looping = use_signal(|| false);
    let mut levels = use_signal(Vec::new);
    // Heard through its mastering section, and how much louder that is.
    let mut mastered = use_signal(|| (session_touch::Through::Mix, None::<f64>));
    let mut known_shapes = use_signal(|| 0_u64);
    let mut beat = use_signal(|| 0_u64);
    let mut people = use_signal(session_people::Here::default);
    let mut songs = use_signal(|| touch.songs.clone());
    let mut open = use_signal(|| song.song);
    if *songs.peek() != touch.songs {
        songs.set(touch.songs.clone());
    }
    if *open.peek() != song.song {
        open.set(song.song);
    }
    // Changed on another device and read again: shown, unless this one has
    // edits still to save (their save says what became of it).
    let handed = use_hook(|| Rc::new(RefCell::new(project.clone())));
    if *handed.borrow() != project {
        *handed.borrow_mut() = project.clone();
        if unsaved.borrow().is_none() && *shown.peek() != project {
            own.borrow_mut().read_again(project.clone());
            shown.set(project.clone());
        }
    }
    use_future({
        let (source, unsaved, latest, there) = (source.clone(), unsaved.clone(), latest.clone(), there.clone());
        let wide = wide.clone();
        move || {
            let (source, unsaved, latest, there) = (source.clone(), unsaved.clone(), latest.clone(), there.clone());
            let wide = wide.clone();
            async move {
                let (metered, looked) = (Cell::new(0.0), Cell::new(0.0));
                let mut version = None;
                loop {
                    crate::browser::next_frame().await;
                    let now = now_ms();
                    if let Some(there) = &there {
                        there.song.borrow_mut().is_drawn(wide.get());
                    }
                    source.borrow_mut().tick(now);
                    // Moved by following somebody.
                    if timeline.peek().view != source.borrow().timeline().view {
                        timeline.set(source.borrow().timeline().clone());
                    }
                    let (at, on) = (source.borrow().playhead(now), source.borrow().shown());
                    if (*playhead.peek() - at).abs() > 1e-4 {
                        playhead.set(at);
                    }
                    // Changed by whoever else is in it.
                    let now_at = there.as_ref().map(|there| there.song.borrow().version());
                    if version != now_at {
                        version = now_at;
                        shown.set(source.borrow().project().clone());
                    }
                    if *playing.peek() != on.playing {
                        playing.set(on.playing);
                    }
                    if *looping.peek() != on.looping {
                        looping.set(on.looping);
                    }
                    if now - looked.get() > SHAPES_MS {
                        looked.set(now);
                        let more = there.as_ref().map_or(0, |there| media::PeakStore::version(&*there.shapes));
                        if *known_shapes.peek() != more {
                            known_shapes.set(more);
                        }
                    }
                    if now - metered.get() > METER_MS {
                        metered.set(now);
                        let read = latest.borrow().levels.clone().map(|read| read()).unwrap_or_default();
                        if *levels.peek() != read {
                            levels.set(read);
                        }
                        let now = latest
                            .borrow()
                            .mastering
                            .clone()
                            .map(|mastering| mastering(None))
                            .unwrap_or_default();
                        if *mastered.peek() != now {
                            mastered.set(now);
                        }
                        // What an open effect shows is asked with it.
                        beat += 1;
                        let here = there.as_ref().map(|there| there.song.borrow().here()).unwrap_or_default();
                        if *people.peek() != here {
                            people.set(here);
                        }
                    }
                    let rested = unsaved.borrow().as_ref().is_some_and(|(.., at)| now - at > REST_MS);
                    if rested {
                        let keep = latest.borrow().keep.clone();
                        save(&unsaved, keep.as_ref());
                    }
                }
            }
        }
    });
    // The song is about to be read for the engine: saved now, so it's in it.
    let on_ask = use_hook(|| {
        let (unsaved, latest) = (unsaved.clone(), latest.clone());
        let ask: Rc<dyn Fn()> = Rc::new(move || {
            // Let go of first: what's kept is shown again.
            let keep = latest.borrow().keep.clone();
            save(&unsaved, keep.as_ref());
        });
        played.rests.held_by(ask.clone());
        ask
    });
    // Left with an edit just made: saved now.
    use_drop({
        let rests = played.rests.clone();
        move || {
            on_ask();
            rests.let_go(&on_ask);
        }
    });
    let execute = use_callback({
        let source = source.clone();
        move |edit: Edit| {
            let changes = matches!(edit, Edit::Project(_) | Edit::Together(_));
            source.borrow_mut().execute(edit, now_ms())?;
            if changes {
                shown.set(source.borrow().project().clone());
            }
            if *timeline.peek() != *source.borrow().timeline() {
                timeline.set(source.borrow().timeline().clone());
            }
            Ok(())
        }
    });
    let run = use_callback(move |edit| {
        let _ = execute.call(edit);
    });
    let go_through = use_callback(move |way: HistoryAction| {
        // Nothing left to take back: nothing happens.
        let _ = execute.call(Edit::Project(ProjectAction::History(way)));
    });
    crate::browser::use_history_keys(go_through);
    let undo = use_callback(move |back: bool| {
        go_through.call(if back { HistoryAction::Undo } else { HistoryAction::Redo });
    });
    let held = use_callback({
        let source = source.clone();
        move |on: bool| source.borrow_mut().hold(on)
    });
    // Left with a finger still on a control: that drag is over.
    use_drop(move || held.call(false));
    let on_open = touch.on_open;
    let go = use_callback(move |n: usize| on_open.call(n));
    let recording = use_signal(|| false);
    // Told apart from the page: the delay it names is another every moment.
    let told = line.as_ref().map(|(known, _)| *known);
    let far = use_memo(use_reactive!(|told| {
        let known = told?;
        let known = known.read();
        let there = known.there.as_ref()?;
        Some(session_touch::Far {
            project: there.open_id.map(|id| (there.key.clone(), id)),
            delay_ms: there.delay_ms,
            name: there.name.clone(),
            says: there.mark(),
            cut: there.is_cut_off(),
            heard: there.is_heard(),
            asks: there.asks_for_a_tap(),
            closed: there.to_open_again().map(|(_, song)| session_touch::Closed {
                song: song.clone(),
                opens: there.opening.is_some(),
                problem: known.problem.clone(),
            }),
        })
    }));
    // The page's own set, by its references: its tracks are one press away.
    let Touched {
        width,
        mode,
        on_mode,
        read,
        ..
    } = touch;
    let by_reference = use_memo(use_reactive!(|mode| mode.hears_references()));
    let hear = use_callback(move |reference: bool| {
        on_mode.call(DeviceMode {
            mode: Mode::Full,
            reference,
            ..mode
        });
    });
    let quiet = line;
    let asks = line;
    let again = use_callback(move |()| {
        let Some((known, on)) = &asks else { return };
        let song = known.peek().there.as_ref().and_then(|there| there.to_open_again().cloned());
        if let Some((project, _)) = song {
            on.call(Do::Open { project, copy: false });
        }
    });
    // What the recordings look like: that computer's to say. A song of the page's own has none.
    let shapes = session_touch::review::use_shapes(
        there.as_ref().map(|there| there.shapes.clone() as media::PeakStoreRef),
        known_shapes.into(),
    );
    use_hook(|| {
        there.as_ref().map(|there| {
            provide_context(timeline_view::Waves {
                store: there.shapes.clone(),
                version: known_shapes.into(),
                media: None,
            })
        })
    });
    use_hook(|| there.as_ref().map(|there| provide_context(there.kit.clone())));
    let live = use_live(there.as_ref(), beat.into());
    use_context_provider(|| Touch {
        project: shown.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        looping: looping.into(),
        levels: levels.into(),
        songs: songs.into(),
        song: open.into(),
        run,
        held,
        open: go,
        undo,
        // A browser records nothing yet.
        record: None,
        recording: recording.into(),
        far: far.into(),
        heard: crate::product::get().plays_tracks().then(|| session_touch::Heard {
            by_reference: by_reference.into(),
            hear,
        }),
        again,
        shapes,
        effects: EFFECTS,
        live,
        now_ms,
    });
    let guest = use_hook(|| {
        const KEY: &str = "session-review-writer";
        let id = crate::browser::stored(KEY).unwrap_or_else(|| {
            let id = web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .to_string();
            crate::browser::store(KEY, &id);
            id
        });
        comment::Writer::signed_out(&id, "Browser")
    });
    let me = use_memo(move || line.and_then(|(known, _)| known.read().me.clone()).unwrap_or_else(|| guest.clone()));
    let mut pages = slots(&read, width);
    pages.review = Some(rsx! { session_touch::review::ReviewHere { width, me } });
    pages.arrange = Some(rsx! { SongPanel { timeline, execute, tracks: false } });
    pages.tracks = Some(rsx! { SongPanel { timeline, execute, tracks: true } });
    let on_person = use_callback({
        let there = there.clone();
        move |go| {
            let Some(there) = &there else { return };
            let mut song = there.song.borrow_mut();
            // Refused, the list says how it is: they left, or another leads.
            let _: Result<(), _> = match go {
                elsewhere_view::Go::Follow(whom) => song.follow(whom),
                elsewhere_view::Go::Gather => song.gather(),
                elsewhere_view::Go::End(person, what) => song.end_claim(person, what),
            };
            people.set(song.here());
        }
    });
    let extra = match line {
        Some((known, on)) => rsx! {
            Elsewhere { known, on, always: true }
            div { style: "padding:0 12px 4px", elsewhere_view::People { here: people(), on: on_person } }
        },
        None => rsx! { launcher_view::ModeSwitch { mode, on_mode } },
    };
    let under = line.map(|(known, on)| rsx! { Elsewhere { known, on, always: false } });
    let launcher = use_context::<InLauncher>();
    let press = launcher.press;
    let beside = launcher.at.read().beside_session();
    let master = use_callback(move |()| {
        let on = !timeline_view_model::envelope::master_shown(&shown.peek(), &timeline.peek().view);
        let _ = execute.call(Edit::Timeline(timeline::TimelineAction::ShowMaster { on }));
    });
    let save_now = use_callback({
        let (unsaved, latest) = (unsaved.clone(), latest.clone());
        move |()| save(&unsaved, latest.borrow().keep.as_ref())
    });
    let hear = use_callback({
        let latest = latest.clone();
        move |on: bool| {
            if let Some(mastering) = latest.borrow().mastering.clone() {
                mastered.set(mastering(Some(on)));
            }
        }
    });
    let undisturbed = quiet
        .as_ref()
        .and_then(|(known, on)| crate::elsewhere::undisturbed(known.read().there.as_ref()?, *on));
    let options = session_touch::Options {
        undisturbed,
        mastering: played.mastering.is_some().then(|| session_touch::Mastering {
            through: mastered().0,
            louder_db: mastered().1,
            hear,
        }),
        history: {
            let _ = shown.read();
            source.borrow().steps()
        },
        sessions: Some(use_callback(move |()| {
            press.call(Press::Place(launcher_model::navigation::Place::Sessions))
        })),
        master: Some(master),
        settings: None,
        save: Some(save_now),
        // No engine to play into here.
        keyboard: None,
        show: None,
        show_buttons: None,
        kits: None,
    };
    // A rig among a strip's effects: over the pages, which are there as they were left.
    let mut rig = use_signal(|| None::<effect_chains::BlockId>);
    let edited = use_callback(move |action: ProjectAction| execute.call(Edit::Project(action)).map_err(|why| why.to_string()));
    let shut = use_callback(move |()| rig.set(None));
    let open_rig = use_callback(move |block| rig.set(Some(block)));
    use_context_provider(|| session_touch::RigEditor {
        opens: crate::song_rig_page::is_rig,
        open: open_rig,
    });
    let of_song = rig().map(|block| crate::song_rig_page::SongRig {
        project: shown.into(),
        run: edited,
        block,
        phone: width <= launcher_view::PHONE_WIDTH,
        on_close: shut,
    });
    let also: Vec<String> = beside.iter().map(|(name, _)| (*name).to_owned()).collect();
    rsx! {
        TouchSession {
                timeline: Some(timeline.into()),
            page: page_of(tab), width, wide: width > WIDE,
            slots: pages, options, also, extra, under,
            kept: use_hook(kept),
            rack_settings: use_hook(|| crate::browser::stored("fts.session.rack").unwrap_or_default()),
            on_rack_settings: |text: String| crate::browser::store("fts.session.rack", &text),
            on_kept: |kept: Kept| crate::browser::store(FRAME, &kept.written()),
            on_page: move |page| if let Some(tab) = tab_of(page) { press.call(Press::Tab(tab)) },
            on_back: move |()| press.call(Press::Back),
            on_also: move |n: usize| if let Some((_, to)) = beside.get(n) { press.call(to.clone()) },
        }
        for of in of_song {
            div { key: "{of.block.0}", style: "position:absolute; inset:0; z-index:60;",
                crate::split::Split { chunk: crate::song_rig_page::chunk(of) }
            }
        }
    }
}

/// The song's line to its computer: `always`, or while there's more to it
/// than the mark by the song's name says.
#[component]
fn Elsewhere(known: ReadSignal<Known>, on: EventHandler<Do>, always: bool) -> Element {
    let known = known.read();
    let Some(there) = known.there.clone().filter(|there| always || there.wants_a_row()) else {
        return rsx! {};
    };
    rsx! {
        div { style: "padding:0 12px 4px", elsewhere_view::SongLine { there, on } }
    }
}

/// Both phone pages read the same source as the transport and the wide editor.
#[component]
fn SongPanel(
    timeline: Signal<timeline::Timeline>,
    execute: Callback<Edit, Result<(), timeline_view_model::Refusal>>,
    tracks: bool,
) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<session_touch::Frame>();
    let zoom = timeline.read().view.zoom;
    let folded = timeline.read().view.folded.len();
    let position = use_memo(move || (touch.playhead)() as f32);
    use_effect(move || {
        if !tracks && !timeline.peek().view.follow {
            let _ = execute.call(Edit::Timeline(timeline::TimelineAction::SetFollow { on: true }));
        }
    });
    rsx! {
        div { "data-timeline-zoom": "{zoom}", "data-folded": "{folded}", style: "position:absolute; inset:0; display:flex; overflow:hidden;",
            timeline_view::ArrangementView {
                project: (touch.project)(),
                timeline: timeline(),
                play_position: position,
                playing: Some(touch.playing),
                execute,
                only_tracks: tracks,
                rows_for: timeline_view::tcp::RowsFor::Fingers { arm: frame.mode() == session_touch::Mode::Record },
                track_panel_width: (!tracks).then_some(0.0),
                toolbar: false,
                on_master_fx: move |()| frame.open_fx(mixer::StripId::MASTER),
                on_open: move |what| if let timeline_view_model::tools::Opens::Effects(id) = what {
                    frame.open_fx(mixer::StripId::Track(id));
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use headless_window::Headless;
    use launcher_model::RowKind;
    use launcher_model::navigation::{Opened, Place, Where};

    use super::*;
    use crate::engine::{EnginePlayer, Hears, Media};
    use crate::library::{self, Library};
    use crate::players::Players;
    use crate::session_view::SessionViews;

    /// The song a phone's page shows, and what plays it.
    #[derive(Clone)]
    struct Opens {
        library: Library,
        players: Rc<Players>,
        song: SongOf,
        file: std::path::PathBuf,
        project: ProjectState,
    }

    #[component]
    fn Page() -> Element {
        let opens = use_context::<Opens>();
        use_context_provider(session_touch::Stay::new);
        let set = setlist::SetlistId(opens.song.setlist.clone());
        let (home, order) = (use_signal(Default::default), use_signal(|| None));
        let at = use_signal(|| Where::at(Place::Setlists).push(Opened::Setlist(set)).show_tab(Tab::Mixer));
        let press = use_callback(|_| {});
        use_context_provider(|| InLauncher {
            home,
            at,
            order,
            press: EventHandler::new(move |to| press.call(to)),
        });
        let nowhere = use_callback(|_| {});
        let touch = Touched {
            width: 360.0,
            songs: Vec::new(),
            read: Rc::default(),
            on_open: EventHandler::new(move |_: usize| nowhere.call(())),
            mode: DeviceMode::default(),
            on_mode: EventHandler::new(move |_| nowhere.call(())),
        };
        let played = use_hook(|| {
            let (library, file) = (opens.library.clone(), opens.file.clone());
            Played {
                player: opens.players.clone(),
                forward: Some(opens.players.forward()),
                keep: Some(Rc::new(move |was, now| {
                    library::keep_session(&library, &file, was, now);
                })),
                levels: None,
                mastering: None,
                rests: opens.players.rests(),
            }
        });
        rsx! {
            div { style: "position:relative; width:360px; height:740px;",
                SessionViews { tab: Tab::Mixer, project: opens.project, song: opens.song, played, touch, there: None, line: None }
            }
        }
    }

    /// Release 21's fault: an effect put in the mastering section and Play
    /// pressed at once, the engine read the song before the page had kept it,
    /// and played the mix with the switch on.
    #[test]
    fn an_effect_put_in_just_before_the_engine_reads_the_song_is_in_it() {
        let drive = crate::fixture::drive(20_000).unwrap();
        let drive = studio_web_assembly::AnyDrive::Fake(drive);
        let library = pollster::block_on(library::open(drive, crate::fixture::org(), Rc::new(|_| {}))).unwrap();
        let id = library::setlist_named(&library.store, crate::fixture::MADE_UP_SET).unwrap();
        let order = library::running_order(&library.store, &id).unwrap();
        pollster::block_on(library::fetch_sessions(&library, &order));
        let RowKind::Song { folder: Some(folder), .. } = &order.songs()[0].what else {
            panic!("a song with a session")
        };
        let engine = EnginePlayer::new(library.clone(), Media::Plain(String::new()), None, Hears::Tracks);
        let made = engine.clone();
        let opens = Opens {
            file: library::session_file(&library.store, std::path::Path::new(folder)).unwrap(),
            project: library::read_song(&library.store, &order, 0).unwrap().project,
            players: Players::new(DeviceMode::default(), move |_| (Rc::new(made.clone()), Some(made.clone()))),
            song: SongOf { setlist: id.0, song: 0 },
            library,
        };
        let song = opens.song.clone();
        let mut window = Headless::new(VirtualDom::new(Page).with_root_context(opens), (360, 740), 0.0);
        let mut now = 0.0;
        let mut settle = |window: &mut Headless| {
            for _ in 0..12 {
                now += 50.0;
                window.settle(now);
            }
            now
        };
        settle(&mut window);
        for press in ["[data-touch=more]", "[data-touch=mastering]", "[data-touch-to=Limiter]"] {
            let at = window.middle(press).unwrap_or_else(|| panic!("{press} is there"));
            let now = settle(&mut window);
            window.down(at, now);
            window.up(at, now + 40.0);
            // The last one isn't given the time to rest: no frame passes.
            if press != "[data-touch-to=Limiter]" {
                settle(&mut window);
            }
        }
        let loaded = window.in_runtime(|| engine.reads(&song)).expect("its session is here");
        assert!(loaded.contains("master-limiter"), "what the page shows is what's played");
    }
}
