//! The Session tab set's views (Session, Mixer, …): the desktop's own
//! arrangement and mixer (`view-shell`'s `Shell`, painted into canvases by
//! `web-canvas` on wasm) over the song shown. Their [`Source`] is the
//! song's session as the page read it, edited in memory with the project's
//! own rules (and on the engine's copy too, when one plays; and saved to
//! Drive, through the session's file, when the page can write), its playhead
//! and transport the page's [`ShowPlayer`]: the same place the set plays
//! that Chart and Lyrics follow.

#![cfg_attr(
    not(feature = "session-pages"),
    allow(dead_code, reason = "what plays and keeps the views' edits: without the views, unused")
)]

use std::rc::Rc;

use project::{ProjectAction, ProjectState};
use show_position::ShowPlayer;

#[cfg(feature = "session-pages")]
pub use views::*;

/// Where a project edit goes besides the page's copy: the engine's, if one plays.
pub type Forward = Rc<dyn Fn(&ProjectAction)>;

/// Where an edited session is kept: what was changed from the first to the
/// second, made in its file and saved to Drive.
pub type Keep = Rc<dyn Fn(&ProjectState, &ProjectState)>;

/// Each strip's meter now.
pub type Levels = Rc<dyn Fn() -> Vec<(mixer::StripId, mixer::Levels)>>;

/// The song through its mastering section or not (`Some`, said by a press),
/// what it goes out through now, and how much louder that makes it, dB.
#[cfg(feature = "session-pages")]
pub type Mastering = Rc<dyn Fn(Option<bool>) -> (session_touch::Through, Option<f64>)>;
#[cfg(not(feature = "session-pages"))]
pub type Mastering = Rc<dyn Fn(Option<bool>)>;

/// What plays the set, and where edits go too: compared by reference (a prop).
#[derive(Clone)]
pub struct Played {
    pub player: Rc<dyn ShowPlayer>,
    pub forward: Option<Forward>,
    pub keep: Option<Keep>,
    /// The meters of what plays, where something sounds here.
    pub levels: Option<Levels>,
    /// The song's mastering section heard, where something sounds here.
    pub mastering: Option<Mastering>,
    /// Who asks for the edits this page hasn't kept yet.
    pub rests: crate::engine::Rests,
}

impl PartialEq for Played {
    fn eq(&self, other: &Played) -> bool {
        Rc::ptr_eq(&self.player, &other.player)
            && self.forward.as_ref().map(Rc::as_ptr) == other.forward.as_ref().map(Rc::as_ptr)
            && self.keep.as_ref().map(Rc::as_ptr) == other.keep.as_ref().map(Rc::as_ptr)
            && self.levels.as_ref().map(Rc::as_ptr) == other.levels.as_ref().map(Rc::as_ptr)
            && self.mastering.as_ref().map(Rc::as_ptr) == other.mastering.as_ref().map(Rc::as_ptr)
    }
}

/// The views themselves (the `session-pages` feature): the song's session
/// as view-shell's [`Source`], and the views over it.
#[cfg(feature = "session-pages")]
mod views {
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;

    use dioxus::prelude::*;
    use effect_chains::Owner;
    use launcher_model::navigation::Tab;
    use mixer::StripId;
    use project::{HistoryAction, ProjectAction, ProjectState};
    use session_touch::undo::History;
    use show_position::{ShowAction, ShowPlayer, SongOf};
    use timeline::Timeline;
    use timeline_view_model::source::{Shown, Source};
    use timeline_view_model::{Edit, Refusal};
    use transport::TransportAction;
    use view_shell::{Host, Shell, SourceRef, View};

    use super::{Forward, Keep, Mastering, Played};
    use crate::session_touched::{BESIDE_PX, Benched, EffectBeside, MasteringBeside, Opened};
    use crate::song_rig_page::{SongRig, is_rig};

    /// The meters are read this often, ms.
    const METER_MS: u32 = 45;

    /// The line under the views: the last step, and the mastering section's.
    const LINE_PX: u32 = 36;

    /// The loop turns this long before its end, so a late frame doesn't miss it.
    const ROUND_AHEAD: f64 = 0.04;

    /// A song's session, shown and edited by the views.
    pub struct SessionSource {
        project: ProjectState,
        timeline: Timeline,
        song: SongOf,
        player: Rc<dyn ShowPlayer>,
        forward: Option<Forward>,
        keep: Option<Keep>,
        /// Seconds played round and round, and whether they are.
        round: Option<(f64, f64)>,
        looping: bool,
        /// What was done here, to be taken back.
        history: History,
    }

    impl SessionSource {
        pub fn new(project: ProjectState, song: SongOf, played: Played) -> SessionSource {
            SessionSource {
                project,
                timeline: Timeline::default(),
                song,
                player: played.player,
                forward: played.forward,
                keep: played.keep,
                round: None,
                looping: false,
                history: History::default(),
            }
        }

        /// Whether the player is on this song.
        fn on_it(&self) -> bool {
            self.player.position().song.as_ref() == Some(&self.song)
        }

        /// `action` for the player, refused or not (the views show the result).
        fn act(&self, action: ShowAction) {
            let _ = self.player.act(&action);
        }

        /// The session as Drive has it now: changed elsewhere, what was done
        /// here can't be told from the rest any more; or the page's own edits,
        /// saved and read again.
        pub fn read_again(&mut self, project: ProjectState) {
            if self.project != project {
                self.project = project;
                self.history = History::default();
            }
        }

        /// `actions` made, a step to take back.
        fn edit(&mut self, actions: Vec<ProjectAction>) -> Result<(), Refusal> {
            let next = match &actions[..] {
                [action] => self.project.apply(action)?,
                _ => self.project.apply_all(&actions)?,
            };
            let was = self.step(next, &actions);
            match &actions[..] {
                [action] if !session_touch::undo::inverse(&was, action).is_empty() => self.history.did(&was, action),
                _ => self.history.together(session_text::changes(&self.project, &was), actions),
            }
            Ok(())
        }

        /// The last step taken back, or made again. With none, nothing happens.
        fn go(&mut self, way: HistoryAction) -> Result<(), Refusal> {
            let back = way == HistoryAction::Undo;
            let actions = self.history.step(back);
            if actions.is_empty() {
                return Ok(());
            }
            match self.project.apply_all(&actions) {
                Ok(next) => {
                    self.step(next, &actions);
                    Ok(())
                }
                Err(why) => {
                    // Still the last step.
                    self.history.step(!back);
                    Err(why.into())
                }
            }
        }

        /// The session is `next` by `actions`; what it was.
        fn step(&mut self, next: ProjectState, actions: &[ProjectAction]) -> ProjectState {
            let was = std::mem::replace(&mut self.project, next);
            if let Some(forward) = &self.forward {
                actions.iter().for_each(|action| forward(action));
            }
            if let Some(keep) = &self.keep {
                keep(&was, &self.project);
            }
            was
        }
    }

    impl Source for SessionSource {
        fn project(&self) -> &ProjectState {
            &self.project
        }

        fn timeline(&self) -> &Timeline {
            &self.timeline
        }

        fn playhead(&self, now_ms: f64) -> f64 {
            let position = self.player.position();
            if position.song.as_ref() == Some(&self.song) {
                position.at(now_ms).max(0.0)
            } else {
                0.0
            }
        }

        fn shown(&self) -> Shown {
            Shown {
                playing: self.on_it() && self.player.position().playing,
                looping: self.looping,
            }
        }

        fn execute(&mut self, edit: Edit, _now_ms: f64) -> Result<(), Refusal> {
            match edit {
                Edit::Project(ProjectAction::History(way)) => self.go(way)?,
                Edit::Project(action) => self.edit(vec![action])?,
                Edit::Together(actions) => self.edit(actions)?,
                Edit::Timeline(action) => self.timeline = self.timeline.apply(&action)?,
                // Listening to the audio is the desktop engine's (the web's has no analysis yet).
                Edit::Engine(_) | Edit::Preset(_) => return Err(Refusal::NoEngine),
                Edit::Transport(action) => {
                    let song = self.song.clone();
                    match action {
                        TransportAction::Play if self.on_it() => self.act(ShowAction::Play),
                        TransportAction::Play => self.act(ShowAction::PlayFrom { song, seconds: 0.0 }),
                        TransportAction::Stop | TransportAction::StopAt { .. } => self.act(ShowAction::Pause),
                        TransportAction::Seek { seconds }
                        | TransportAction::SeekNow { seconds }
                        | TransportAction::LocateOnBlock { seconds, .. }
                        | TransportAction::LocateAt { seconds, .. } => match self.on_it() {
                            true => self.act(ShowAction::Seek { seconds: seconds.max(0.0) }),
                            false => self.act(ShowAction::Cue {
                                song,
                                seconds: seconds.max(0.0),
                            }),
                        },
                        TransportAction::SetLoopRange { start, end } => {
                            self.round = (end - start >= transport::MIN_LOOP_SECONDS).then_some((start, end))
                        }
                        TransportAction::SetLooping { on } => self.looping = on && self.round.is_some(),
                        // Tempo, the click and the rate are the session's, not the set's.
                        _ => {}
                    }
                }
            }
            Ok(())
        }

        fn steps(&self) -> [Option<String>; 2] {
            self.history.labels()
        }

        fn hold(&mut self, on: bool) {
            self.history.hold(on);
        }

        /// The loop taken round: back by its length as its end comes, so the
        /// beat keeps on.
        fn tick(&mut self, now_ms: f64) {
            let Some((start, end)) = self.round.filter(|_| self.looping && self.shown().playing) else {
                return;
            };
            let at = self.playhead(now_ms);
            // Past it on purpose (sought there) is left alone.
            if (end - ROUND_AHEAD..end + 1.0).contains(&at) {
                self.act(ShowAction::Seek {
                    seconds: (at - (end - start)).max(0.0),
                });
            }
        }
    }

    /// The view a Session tab shows: Session's the whole song at a glance (the
    /// arrangement over the mixer), as an installed Session has it.
    pub fn view_of(tab: Tab) -> View {
        match tab {
            Tab::Session => View::Session,
            Tab::Mixer => View::Mixer,
            _ => View::Arrangement,
        }
    }

    fn next_frame() -> Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(crate::browser::next_frame())
    }

    /// The views of song `song` (its session `project`) for `tab`.
    #[component]
    pub fn SessionViews(
        tab: Tab,
        project: ProjectState,
        song: SongOf,
        played: Played,
        touch: Option<crate::session_touched::Touched>,
        /// The song itself, when it's on another computer: `project` says nothing then.
        there: Option<crate::elsewhere::SongThere>,
        /// The line to that computer.
        line: Option<crate::elsewhere::LineTo>,
    ) -> Element {
        // Made again for each song: a one-item keyed list remounts.
        let key = format!("{}-{}{}", song.setlist, song.song, opened(there.as_ref()));
        if let Some(touch) = touch {
            return rsx! {
                for key in [key] {
                    crate::session_touched::TouchedSession { key: "{key}", tab, project: project.clone(), song: song.clone(), played: played.clone(), touch: touch.clone(), there: there.clone(), line }
                }
            };
        }
        rsx! {
            for key in [key] {
                DeskViews { key: "{key}", tab, project: project.clone(), song: song.clone(), played: played.clone(), there: there.clone() }
            }
        }
    }

    /// Which of the songs opened elsewhere, for a key.
    fn opened(there: Option<&crate::elsewhere::SongThere>) -> String {
        there.map_or_else(String::new, |there| format!("-{}", there.opened()))
    }

    /// The song its pages show, its edits, what's selected in it and where it
    /// is: compared by reference (a prop).
    #[derive(Clone)]
    struct SongShown(SourceRef);

    impl PartialEq for SongShown {
        fn eq(&self, other: &SongShown) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    /// A wide page's views, one at a time, of one song: what's done to it on
    /// one page is done on the next.
    #[component]
    fn DeskViews(tab: Tab, project: ProjectState, song: SongOf, played: Played, there: Option<crate::elsewhere::SongThere>) -> Element {
        let own = use_hook(|| Rc::new(RefCell::new(SessionSource::new(project.clone(), song.clone(), played.clone()))));
        // What's handed down changes when another device's edit was read from
        // Drive (the demo's visitors edit one session together), the page's own
        // in it: shown.
        let handed = use_hook(|| Rc::new(RefCell::new(project.clone())));
        if *handed.borrow() != project {
            handed.borrow_mut().clone_from(&project);
            own.borrow_mut().read_again(project.clone());
        }
        let shown = SongShown(match &there {
            Some(there) => there.song.clone(),
            None => own,
        });
        let view = view_of(tab);
        rsx! {
            for view in [view] {
                ViewsOf { key: "{view:?}", view, shown: shown.clone(), played: played.clone(), there: there.clone() }
            }
        }
    }

    #[component]
    fn ViewsOf(view: View, shown: SongShown, played: Played, there: Option<crate::elsewhere::SongThere>) -> Element {
        let mut opened = use_signal(|| None::<Opened>);
        let mut rig = use_signal(|| None::<effect_chains::BlockId>);
        let of = shown.0.clone();
        let open = use_callback(move |block: effect_chains::BlockId| {
            // A rig has an editor of its own, the whole page's.
            if is_rig(of.borrow().project(), block) {
                opened.set(None);
                rig.set(Some(block));
                return;
            }
            let strip = match of.borrow().project().effects.block(block.0) {
                Some((Owner::Track(track), ..)) => StripId::Track(track),
                Some((Owner::Master | Owner::Mastering, ..)) => StripId::MASTER,
                _ => return,
            };
            let nth = opened.peek().map_or(0, |last| last.nth + 1);
            opened.set(Some(Opened { strip, block, nth }));
        });
        let close = use_callback(move |()| opened.set(None));
        let host = use_hook(|| {
            let host = Host {
                windowed: true,
                presents: true,
                ..Host::new(shown.0.clone(), view, crate::show::now_ms, next_frame)
                    .with_window_bar()
                    .with_effects(open)
                    .with_master()
            };
            match &there {
                Some(there) => host.with_peaks(there.shapes.clone()),
                None => host,
            }
        });
        use_context_provider(|| host.clone());
        let bench = host.bench.clone();
        let levels = played.levels.clone();
        // The song with its mastering section or without, and the section itself.
        let mut section = use_signal(|| false);
        let mut mastered = use_signal(|| (session_touch::Through::Mix, None::<f64>));
        let mastering = played.mastering.clone();
        let hear = use_callback({
            let mastering = mastering.clone();
            move |on: bool| {
                if let Some(mastering) = &mastering {
                    mastered.set(mastering(Some(on)));
                }
            }
        });
        let can_hear = mastering.is_some();
        // The page opens where nothing sounds, and is given an engine later.
        let hears = use_hook(|| Rc::new(RefCell::new(None::<Mastering>)));
        hears.replace(mastering);
        use_future(move || {
            let (host, levels, hears) = (host.clone(), levels.clone(), hears.clone());
            async move {
                let Some(levels) = levels else { return };
                loop {
                    crate::browser::sleep(METER_MS).await;
                    let bench = host.bench.borrow().clone();
                    let Some(mut shown) = bench.map(|bench| bench.strip_levels) else {
                        continue;
                    };
                    let now = levels();
                    if *shown.peek() != now {
                        shown.set(now);
                    }
                    let now = hears.borrow().as_ref().map(|mastering| mastering(None)).unwrap_or_default();
                    if *mastered.peek() != now {
                        mastered.set(now);
                    }
                }
            }
        });
        // An effect has the page's right side, and the views the rest.
        let beside = opened().and_then(|opened| Some((opened, bench.borrow().clone()?)));
        let edited = use_callback({
            let bench = bench.clone();
            move |action: ProjectAction| {
                let bench = bench.borrow().clone().ok_or_else(|| "the song isn't open".to_owned())?;
                bench.run(Edit::Project(action)).map_err(|why| why.to_string())
            }
        });
        let shut = use_callback(move |()| rig.set(None));
        let of_song = rig().and_then(|block| {
            let project = bench.borrow().as_ref()?.project.into();
            Some(SongRig {
                project,
                run: edited,
                block,
                phone: false,
                on_close: shut,
            })
        });
        let hearing = can_hear.then(|| session_touch::Mastering {
            through: mastered().0,
            louder_db: mastered().1,
            hear,
        });
        let on_mixer = matches!(view, View::Mixer | View::Session);
        // An effect of it opened takes its place, and gives it back.
        let listed = bench.borrow().clone().filter(|_| on_mixer && section() && beside.is_none());
        let room = if beside.is_some() || listed.is_some() { BESIDE_PX } else { 0 };
        rsx! {
            div { "data-session-view": "{view:?}", style: "position:absolute; inset:0 {room}px {96 + LINE_PX}px 0; overflow:hidden;", Shell {} }
            div { style: "position:absolute; left:0; right:{room}px; bottom:96px; height:{LINE_PX}px; box-sizing:border-box; padding:0 12px 0 2px; display:flex; gap:12px;",
                StepsHere { bench: BenchHere(bench.clone()) }
                if on_mixer {
                    button { "data-mastering": "open", aria_pressed: "{section}", style: "flex:none; align-self:center; height:28px; padding:0 12px; border:1px solid var(--rule-soft, #3a3a40); border-radius:6px; background:transparent; color:inherit; font-size:13px; cursor:pointer;",
                        onclick: move |_| section.toggle(),
                        if mastered().0 == session_touch::Through::Mastering { "Mastering · on" } else { "Mastering" }
                    }
                }
            }
            if let Some(bench) = listed {
                MasteringBeside { bench: Benched(bench), mastering: hearing, on_open: open, on_close: move |()| section.set(false) }
            }
            for (opened, bench) in beside {
                EffectBeside { key: "{opened.nth}", opened, bench: Benched(bench), there: there.clone(), on_rig: open, on_close: close }
            }
            // Over the mixer, which is there as it was left; the page's foot stays.
            for of in of_song {
                div { key: "rig{of.block.0}", style: "position:absolute; inset:0 0 96px; z-index:2;",
                    crate::split::Split { chunk: crate::song_rig_page::chunk(of) }
                }
            }
        }
    }

    /// Filled once the views are there: compared by reference (a prop).
    #[derive(Clone)]
    struct BenchHere(Rc<RefCell<Option<view_shell::Bench>>>);

    impl PartialEq for BenchHere {
        fn eq(&self, other: &BenchHere) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    /// The line under the views: the last step made here, and its undo and
    /// redo, pressed or by key. Built after the views, whose bench it reads.
    #[component]
    fn StepsHere(bench: BenchHere) -> Element {
        let here = use_hook(|| bench.0.borrow().clone());
        let going = here.clone();
        let go = use_callback(move |way: HistoryAction| {
            if let Some(bench) = &going {
                // A refusal is on the page's line already.
                let _ = bench.run(Edit::Project(ProjectAction::History(way)));
            }
        });
        crate::browser::use_history_keys(go);
        let steps = use_memo(move || {
            let Some(bench) = &here else { return [None, None] };
            // Each step changes the song.
            let _ = bench.project.read();
            bench.steps()
        });
        let [back, again] = steps();
        let press = |id, name, step: &Option<String>, keys: &str, way: HistoryAction| app_frame::steps::Press {
            id,
            name,
            title: step
                .as_ref()
                .map_or_else(|| name.to_owned(), |step| format!("{name}: {step} ({keys})")),
            can: step.is_some(),
            on_press: EventHandler::new(move |()| go.call(way)),
        };
        let presses = vec![
            press("undo", "Undo", &back, "Ctrl or Cmd+Z", HistoryAction::Undo),
            press("redo", "Redo", &again, "Shift+Ctrl or Cmd+Z", HistoryAction::Redo),
        ];
        rsx! {
            app_frame::steps::LastStep {
                words: back.unwrap_or_default(),
                tone: app_frame::look::DIM,
                ink: app_frame::look::INK,
                room: 130,
                presses,
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_views_transport_moves_the_set_and_edits_change_the_session() {
            let player: Rc<dyn ShowPlayer> = Rc::new(crate::show::ClockPlayer::default());
            let song = SongOf {
                setlist: "s".into(),
                song: 1,
            };
            let told = Rc::new(RefCell::new(0));
            let counting = told.clone();
            let forward: Forward = Rc::new(move |_| *counting.borrow_mut() += 1);
            let kept = Rc::new(RefCell::new(0));
            let keeping = kept.clone();
            let keep: Keep = Rc::new(move |_, _| *keeping.borrow_mut() += 1);
            let mut source = SessionSource::new(
                ProjectState::default(),
                song.clone(),
                Played {
                    player: player.clone(),
                    forward: Some(forward),
                    keep: Some(keep),
                    levels: None,
                    mastering: None,
                    rests: Default::default(),
                },
            );
            source
                .execute(Edit::Transport(TransportAction::Seek { seconds: 12.0 }), 0.0)
                .unwrap();
            assert_eq!(
                (player.position().song, player.position().seconds),
                (Some(song.clone()), 12.0),
                "cued where the views asked"
            );
            source.execute(Edit::Transport(TransportAction::Play), 0.0).unwrap();
            assert!(source.shown().playing);
            source.execute(Edit::Transport(TransportAction::Stop), 0.0).unwrap();
            assert!(!source.shown().playing);
            assert_eq!(source.execute(Edit::Engine(Vec::new()), 0.0), Err(Refusal::NoEngine));
            source
                .execute(Edit::Project(ProjectAction::History(HistoryAction::Undo)), 0.0)
                .unwrap();
            assert_eq!(*told.borrow(), 0, "nothing to take back is nothing done");
            let track = track::Track::new(track::TrackId(1), "Keys");
            source
                .execute(Edit::Project(track::TrackAction::AddTrack { track }.into()), 0.0)
                .unwrap();
            assert!(*kept.borrow() >= 1, "an edit is kept (saved to Drive)");
        }

        /// The page's own song, and what the engine and the file were told.
        fn song_of_one_track() -> (SessionSource, Rc<RefCell<Vec<ProjectAction>>>, Rc<RefCell<ProjectState>>) {
            let track = track::Track::new(track::TrackId(1), "Keys");
            let project = ProjectState::default()
                .apply(&track::TrackAction::AddTrack { track }.into())
                .unwrap();
            let (told, kept) = (Rc::<RefCell<Vec<ProjectAction>>>::default(), Rc::new(RefCell::new(project.clone())));
            let (telling, keeping) = (told.clone(), kept.clone());
            let played = Played {
                player: Rc::new(crate::show::ClockPlayer::default()),
                forward: Some(Rc::new(move |action| telling.borrow_mut().push(action.clone()))),
                keep: Some(Rc::new(move |_, now| keeping.borrow_mut().clone_from(now))),
                levels: None,
                mastering: None,
                rests: Default::default(),
            };
            let song = SongOf {
                setlist: "s".into(),
                song: 0,
            };
            (SessionSource::new(project, song, played), told, kept)
        }

        #[test]
        fn a_step_is_taken_back_and_made_again_in_the_song_its_file_and_its_engine() {
            use mixer::MixerAction;
            let (mut source, told, kept) = song_of_one_track();
            let engine = Rc::new(RefCell::new(source.project().clone()));
            let id = StripId::Track(track::TrackId(1));
            let was = source.project().clone();
            let gain = |source: &SessionSource| source.project().mixer.strip(track::TrackId(1)).gain;
            let does = |source: &mut SessionSource, action: ProjectAction| {
                source.execute(Edit::Project(action), 0.0).unwrap();
                let mut engine = engine.borrow_mut();
                for action in told.borrow_mut().drain(..) {
                    *engine = engine.apply(&action).unwrap();
                }
                assert_eq!(source.project(), &*engine, "what plays has it");
                assert_eq!(source.project(), &*kept.borrow(), "and the file");
            };
            // A drag is one step.
            source.hold(true);
            for gain in [0.8, 0.6, 0.5] {
                does(&mut source, MixerAction::SetVolume { id, gain }.into());
            }
            source.hold(false);
            does(&mut source, MixerAction::SetMute { id, muted: true }.into());
            // One whose inverse is worked out from the song before it.
            let track = track::Track::new(track::TrackId(2), "Bass");
            does(&mut source, track::TrackAction::AddTrack { track }.into());
            let done = source.project().clone();
            assert!(source.steps()[0].is_some() && source.steps()[1].is_none());

            does(&mut source, ProjectAction::History(HistoryAction::Undo));
            assert_eq!(source.project().tracks.len(), 1);
            does(&mut source, ProjectAction::History(HistoryAction::Undo));
            assert_eq!((source.project().mixer.strip(track::TrackId(1)).muted, gain(&source)), (false, 0.5));
            does(&mut source, ProjectAction::History(HistoryAction::Undo));
            assert_eq!(source.project(), &was, "the whole drag");
            assert!(source.steps()[0].is_none());
            for _ in 0..3 {
                does(&mut source, ProjectAction::History(HistoryAction::Redo));
            }
            assert_eq!(source.project(), &done);
            assert!(source.steps()[1].is_none());
            // The page's own edits read again from the file leave its steps.
            source.read_again(done.clone());
            assert!(source.steps()[0].is_some());
            source.read_again(was);
            assert_eq!(source.steps(), [None, None], "somebody else's song now");
        }

        #[test]
        fn the_desktops_keys_go_through_the_undo() {
            use key_bindings::Modifiers;
            let keys = view_shell::HistoryKeys::default();
            let (ctrl, shift, alt) = (
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                Modifiers {
                    ctrl: true,
                    alt: true,
                    ..Modifiers::default()
                },
            );
            let cmd = Modifiers {
                meta: true,
                ..Modifiers::default()
            };
            for held in [ctrl, cmd] {
                assert_eq!(keys.of("z", held), Some(HistoryAction::Undo));
                let held = Modifiers { shift: true, ..held };
                assert_eq!(keys.of("Z", held), Some(HistoryAction::Redo));
                // With Caps Lock on, Shift gives the small letter.
                assert_eq!(keys.of("z", held), Some(HistoryAction::Redo));
            }
            for (key, held) in [
                ("z", Modifiers::default()),
                ("Z", shift),
                ("z", alt),
                ("a", ctrl),
                ("Control", ctrl),
            ] {
                assert_eq!(keys.of(key, held), None, "{key} {held:?}");
            }
        }

        /// Each edit kept: the tracks before it, and after.
        type Tracks = Rc<RefCell<Vec<(usize, usize)>>>;

        /// A wide page on the tab its context says.
        #[component]
        fn Page() -> Element {
            let (tab, tracks) = (use_context::<Signal<Tab>>(), use_context::<Tracks>());
            let project = try_use_context::<ProjectState>().unwrap_or_default();
            let song = SongOf {
                setlist: "s".into(),
                song: 0,
            };
            let played = Played {
                player: use_hook(|| Rc::new(crate::show::ClockPlayer::default()) as Rc<dyn ShowPlayer>),
                forward: None,
                keep: Some(Rc::new(move |was, now| {
                    tracks.borrow_mut().push((was.tracks.len(), now.tracks.len()))
                })),
                levels: None,
                mastering: None,
                rests: Default::default(),
            };
            rsx! {
                div { style: "position:relative; width:1440px; height:900px;",
                    SessionViews { tab: tab(), project, song, played, touch: None, there: None, line: None }
                }
            }
        }

        #[test]
        fn whats_done_on_one_page_is_done_on_the_next() {
            let tracks = Tracks::default();
            let page = VirtualDom::new(Page).with_root_context(tracks.clone());
            let mut tab = page.in_runtime(|| Signal::new_in_scope(Tab::Editor, ScopeId::ROOT));
            let mut window = headless_window::Headless::new(page.with_root_context(tab), (1440, 900), 0.0);
            let mut now = 0.0;
            let mut add = |window: &mut headless_window::Headless| {
                now += 1000.0;
                window.settle(now);
                let plus = window.middle("[data-toolbar-widget=NewTrackBelow]").expect("under the last track");
                window.down(plus, now + 1.0);
                window.up(plus, now + 40.0);
                window.settle(now + 50.0);
            };
            add(&mut window);
            window.in_runtime(|| tab.set(Tab::Session));
            add(&mut window);
            assert_eq!(*tracks.borrow(), [(0, 1), (1, 2)], "the second beside the first");
        }

        #[test]
        fn a_step_is_taken_back_on_the_line_under_any_page_of_it() {
            let tracks = Tracks::default();
            let page = VirtualDom::new(Page).with_root_context(tracks.clone());
            let mut tab = page.in_runtime(|| Signal::new_in_scope(Tab::Editor, ScopeId::ROOT));
            let mut window = headless_window::Headless::new(page.with_root_context(tab), (1440, 900), 0.0);
            let mut now = 0.0;
            let mut press = |window: &mut headless_window::Headless, what: &str| {
                now += 1000.0;
                window.settle(now);
                let at = window.middle(what).unwrap_or_else(|| panic!("{what} is there"));
                window.down(at, now + 1.0);
                window.up(at, now + 40.0);
                window.settle(now + 50.0);
            };
            let (undo, redo) = ("[data-testid=undo]", "[data-testid=redo]");
            press(&mut window, undo);
            assert!(tracks.borrow().is_empty(), "nothing to take back");
            press(&mut window, "[data-toolbar-widget=NewTrackBelow]");
            press(&mut window, undo);
            press(&mut window, redo);
            window.in_runtime(|| tab.set(Tab::Mixer));
            press(&mut window, undo);
            press(&mut window, undo);
            assert_eq!(*tracks.borrow(), [(0, 1), (1, 0), (0, 1), (1, 0)]);
        }

        #[test]
        fn an_effect_pressed_in_the_mixer_is_shown_beside_it_and_put_away() {
            let track = track::Track::new(track::TrackId(1), "Keys");
            let keys = ProjectState::default()
                .apply(&track::TrackAction::AddTrack { track }.into())
                .unwrap();
            let added = mixer_view_model::inserts::add(&keys, Owner::Track(track::TrackId(1)), "fts:comp");
            let Some((block, mixer_view_model::Edit::Project(add))) = added else {
                panic!("a compressor is offered")
            };
            let page = VirtualDom::new(Page).with_root_context(Tracks::default());
            let page = page.with_root_context(keys.apply(&add).unwrap());
            let tab = page.in_runtime(|| Signal::new_in_scope(Tab::Mixer, ScopeId::ROOT));
            let mut window = headless_window::Headless::new(page.with_root_context(tab), (1440, 900), 0.0);
            let mut now = 0.0;
            let mut press = |window: &mut headless_window::Headless, what: &str| {
                now += 1000.0;
                window.settle(now);
                let at = window.middle(what).unwrap_or_else(|| panic!("{what} is there"));
                window.down(at, now + 1.0);
                window.up(at, now + 40.0);
                window.settle(now + 50.0);
                window.settle(now + 90.0);
            };
            press(&mut window, &format!("[data-fx-slot=\"{}\"]", block.0));
            let wide = |window: &headless_window::Headless, what: &str| window.find(what).map(|(.., wide, _)| wide);
            assert!(
                window.find("[data-effect-window] [data-touch-effect-page]").is_some(),
                "its controls"
            );
            assert_eq!(
                wide(&window, "[data-session-view]"),
                Some(1040.0),
                "the mixer beside it, not under it"
            );
            assert!(window.find("[data-master]").is_some(), "the master's strip too");
            press(&mut window, "[data-effect-window] [data-touch=shut]");
            assert!(window.find("[data-effect-window]").is_none());
            assert_eq!(wide(&window, "[data-session-view]"), Some(1440.0));
        }

        #[test]
        fn a_loop_turns_at_its_end_and_a_seek_past_it_is_left() {
            let player: Rc<dyn ShowPlayer> = Rc::new(crate::show::ClockPlayer::default());
            let song = SongOf {
                setlist: "s".into(),
                song: 0,
            };
            let mut source = SessionSource::new(
                ProjectState::default(),
                song,
                Played {
                    player,
                    forward: None,
                    keep: None,
                    levels: None,
                    mastering: None,
                    rests: Default::default(),
                },
            );
            let mut does = |action| source.execute(Edit::Transport(action), 0.0).unwrap();
            does(TransportAction::Seek { seconds: 7.99 });
            does(TransportAction::Play);
            does(TransportAction::SetLoopRange { start: 4.0, end: 8.0 });
            does(TransportAction::SetLooping { on: true });
            assert!(source.shown().looping);
            let now = crate::show::now_ms();
            source.tick(now);
            assert!((3.9..4.5).contains(&source.playhead(crate::show::now_ms())), "round to its start");
            source
                .execute(Edit::Transport(TransportAction::Seek { seconds: 20.0 }), 0.0)
                .unwrap();
            source.tick(crate::show::now_ms());
            assert!(source.playhead(crate::show::now_ms()) >= 20.0);
        }
    }
}
