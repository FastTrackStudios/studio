//! Show mode, and the check before it: what [`show_mode`] says of the set
//! open, the devices and the songs is looked at here. While it's on, an
//! edit is refused where it's asked for ([`Engine::unlocked`]) and the work
//! in the background waits (`job_board::EngineJobs::pause`).

use crate::*;

use ::show_mode::{
    Class, Listening, ShowModeAction, ShowModeError, ShowModeNow,
    check::{Facts, Held, Late, Report, Song, Tried, report},
};
use std::collections::BTreeSet;

/// How much of a song is played through: its busiest bars, this many.
const BARS: i32 = 8;

/// What agents began, by the ids they were answered: theirs to stop while
/// somebody listens. Anything not here counts as the owner's.
#[derive(Default)]
struct Agents {
    jobs: BTreeSet<u64>,
    renders: BTreeSet<render::RenderId>,
}

#[derive(Default)]
pub(crate) struct ShowModeHere {
    now: Mutex<ShowModeNow>,
    agents: Mutex<Agents>,
    jobs: job_board::EngineJobs,
}

impl ShowModeHere {
    pub(crate) fn over(jobs: job_board::EngineJobs) -> ShowModeHere {
        ShowModeHere {
            now: Mutex::default(),
            agents: Mutex::default(),
            jobs,
        }
    }

    fn now(&self) -> std::sync::MutexGuard<'_, ShowModeNow> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn agents(&self) -> std::sync::MutexGuard<'_, Agents> {
        self.agents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine's jobs, as the board that can be paused.
    pub(crate) fn jobs(&self) -> &job_board::EngineJobs {
        &self.jobs
    }

    /// Background work waits, or goes on, as `now` has it.
    fn pause(&self, now: &ShowModeNow) {
        self.jobs.pause(now.background_waits());
    }
}

/// The engine gone: whoever waits for work of its own to end isn't left
/// waiting.
impl Drop for ShowModeHere {
    fn drop(&mut self) {
        self.jobs.pause(false);
    }
}

impl Engine {
    pub(crate) fn run_show_mode(&self, action: &actions::Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            Action::Read(ReadAction::GetShowMode) => return Ok(answer(serde_json::to_value(self.show_mode()))),
            Action::ShowMode(ShowModeAction::EnterShow) => self.enter_show().map(|()| None),
            Action::ShowMode(ShowModeAction::LeaveShow) => self.leave_show().map(|()| None),
            Action::ShowMode(ShowModeAction::CheckShow) => self.check_show().map(|report| answer(serde_json::to_value(report))),
            Action::ShowMode(ShowModeAction::StartListening) => {
                self.listening_now(true);
                Ok(None)
            }
            Action::ShowMode(ShowModeAction::StopListening) => {
                self.listening_now(false);
                Ok(None)
            }
            _ => unreachable!("routed here by `run`"),
        }
        .map_err(actions::Refusal::ShowMode)
    }

    /// Whether show mode is on, and the last check.
    pub fn show_mode(&self) -> ShowModeNow {
        self.show_mode.now().clone()
    }

    /// Check the set, and lock it. Takes a moment for each song: never on a
    /// window's thread.
    ///
    /// # Errors
    /// It's on already, or something would stop the show.
    pub fn enter_show(&self) -> Result<(), ShowModeError> {
        if self.show_mode.now().mode.is_show() {
            return Err(ShowModeError::AlreadyInShow);
        }
        let report = self.check_show()?;
        {
            let mut now = self.show_mode.now();
            now.mode = now.mode.enter(wall(), &report)?;
            self.show_mode.pause(&now);
        }
        self.show_recording_with_show();
        self.say_in_log(show_log::Kind::ShowMode { on: true });
        Ok(())
    }

    /// Edits and background work again.
    ///
    /// # Errors
    /// Show mode isn't on.
    pub fn leave_show(&self) -> Result<(), ShowModeError> {
        {
            let mut now = self.show_mode.now();
            now.mode = now.mode.leave()?;
            self.show_mode.pause(&now);
        }
        self.say_in_log(show_log::Kind::ShowMode { on: false });
        self.show_recording_after_show();
        Ok(())
    }

    /// A person listens from now on, or no more: background work waits and
    /// agents don't edit ([`Engine::held_from_agents`]). On already: it's
    /// theirs from now on, an agent's too.
    pub fn listening_now(&self, on: bool) {
        self.listens(on, false);
    }

    fn listens(&self, on: bool, by_agent: bool) {
        let mut now = self.show_mode.now();
        now.listening = on.then(|| match now.listening {
            Some(listening) => Listening {
                by_agent: listening.by_agent && by_agent,
                ..listening
            },
            None => Listening { since: wall(), by_agent },
        });
        self.show_mode.pause(&now);
    }

    /// `request` of an agent, done by `run`, on `song` when it names one:
    /// what it begins (a listening, a render, a bounce) is an agent's, so an
    /// agent may end it while somebody listens.
    ///
    /// # Errors
    /// Those of `run`.
    pub fn run_for_agent(
        &self,
        song: Option<&str>,
        request: actions::Request,
        run: impl FnOnce(actions::Request) -> Result<Option<serde_json::Value>, actions::Refusal>,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::Action;
        use render::ListenAction;
        enum Begins {
            Bounce,
            Render,
            Nothing,
        }
        let begins = match &request.action {
            Action::ShowMode(ShowModeAction::StartListening) => {
                self.listens(true, true);
                return Ok(None);
            }
            Action::Listen(ListenAction::StartBounce(_)) => Begins::Bounce,
            // Another song's renders are numbered by themselves, so their ids
            // don't say whose a render of the open song is.
            Action::Listen(ListenAction::StartRender(_)) if song.is_none() => Begins::Render,
            _ => Begins::Nothing,
        };
        let answer = run(request)?;
        let id = |field: &str| answer.as_ref().and_then(|answer| answer[field].as_u64());
        match begins {
            Begins::Bounce => self.show_mode.agents().jobs.extend(id("job")),
            Begins::Render => self.show_mode.agents().renders.extend(id("id")),
            Begins::Nothing => {}
        }
        Ok(answer)
    }

    /// Why an agent's request called `name`, which may change the song or
    /// what plays, isn't done now: somebody listens. None when nobody does,
    /// or when `action` only ends what an agent began.
    pub fn held_from_agents(&self, name: &str, action: Option<&actions::Action>) -> Option<actions::Refusal> {
        use actions::Action;
        let listening = self.show_mode.now().listening?;
        let ends_an_agents = match action {
            Some(Action::ShowMode(ShowModeAction::StopListening)) => listening.by_agent,
            Some(Action::Jobs(jobs::JobsAction::CancelJob { id })) => self.show_mode.agents().jobs.contains(&id.0),
            Some(Action::Listen(render::ListenAction::CancelRender { id })) => self.show_mode.agents().renders.contains(id),
            _ => false,
        };
        (!ends_an_agents).then(|| actions::Refusal::Action(actions::ActionError::SomebodyListens { name: name.to_owned() }))
    }

    /// Everything that would stop the set open, or spoil it. While the show
    /// is on no song is played through: that would take from the sound.
    ///
    /// # Errors
    /// One is being made.
    pub fn check_show(&self) -> Result<Report, ShowModeError> {
        let is_show = {
            let mut now = self.show_mode.now();
            if now.checking {
                return Err(ShowModeError::Checking);
            }
            now.checking = true;
            now.mode.is_show()
        };
        /// However the check ends, another can be made.
        struct Checking<'a>(&'a ShowModeHere);
        impl Drop for Checking<'_> {
            fn drop(&mut self) {
                self.0.now().checking = false;
            }
        }
        let _checking = Checking(&self.show_mode);
        let found = report(&self.show_facts(!is_show), wall());
        self.show_mode.now().report = Some(found.clone());
        Ok(found)
    }

    /// Why `action` isn't done now: show mode is on. None when it may be.
    pub fn locked(&self, action: &actions::Action) -> Option<actions::Refusal> {
        use transport::Transport as _;
        let mode = self.show_mode.now().mode;
        if !mode.is_show() {
            return None;
        }
        let class = action.class();
        let until = match class {
            Class::Save => "the song has stopped",
            _ => "show mode is left",
        };
        (!mode.lets(class, self.transport.sent().playing)).then(|| {
            actions::Refusal::Action(actions::ActionError::Locked {
                name: action.name().to_string(),
                until: until.to_owned(),
            })
        })
    }

    /// Whether nothing may be written beside the show now: it's on, and a
    /// song plays.
    pub fn writes_wait(&self) -> bool {
        use transport::Transport as _;
        !self.show_mode.now().mode.lets(Class::Save, self.transport.sent().playing)
    }

    /// What the check looks at; each song played through when it's to be
    /// `tried`.
    fn show_facts(&self, tried: bool) -> Facts {
        use jobs::Jobs as _;
        use set_playback::SetPlayback as _;
        use setlist::{SetPerformer as _, SetlistStore as _};
        let (set, performance) = (self.set(), self.set().and_then(|set| set.performer.performance()));
        let resolved = set
            .as_ref()
            .zip(performance)
            .and_then(|(set, performance)| set.store.resolve(performance.setlist).ok());
        let held = set.as_ref().map(|set| set.performer.prepared()).unwrap_or_default();
        let mut facts = Facts {
            set: resolved.as_ref().map(|resolved| resolved.setlist.name.clone()),
            broken: self
                .setlist_store()
                .map(|store| store.problems())
                .unwrap_or_default()
                .into_iter()
                .map(|file| (file.path, file.why))
                .collect(),
            output_lost: self.device_status().lost.then(|| self.device_name()),
            priority: self.priority_refused(),
            rate: self.config.rate.hz(),
            monitor_ms: f64::from(self.device_settings().recording.monitor_ms),
            working: self.jobs.list().into_iter().map(|job| job.label).collect(),
            ..Facts::default()
        };
        let mut states = Vec::new();
        let songs = resolved
            .iter()
            .flat_map(|resolved| resolved.setlist.entries.iter().zip(&resolved.availability));
        for (entry, found) in songs.filter(|(entry, _)| entry.song().is_some()) {
            let mut song = Song {
                title: entry.piece.title(),
                ..Song::default()
            };
            match found {
                setlist::Availability::NotASong => continue,
                setlist::Availability::NotHere(why) => song.not_here = Some(said(why)),
                setlist::Availability::Here { folder, length, .. } => {
                    let folder = Path::new(folder);
                    let prepared = held.songs.iter().find(|held| held.song == set_playback::SongId(entry.id.0));
                    song.held = held_as(prepared.map(|song| &song.prepared));
                    self.look_at_recordings(folder, &mut song);
                    match self.mixdown.song_in(folder) {
                        Ok(as_it_is) => {
                            let state = as_it_is.state.clone();
                            song.seconds = length.unwrap_or_else(|| crate::mixdown::playback_end(&state, self.config.rate));
                            song.tried = tried.then(|| as_it_is.played_through(busiest(&state)));
                            states.push(state);
                        }
                        Err(why) => song.not_here = Some(why),
                    }
                }
            }
            facts.songs.push(song);
        }
        let ports = self.listed_midi_ports();
        for state in &states {
            facts
                .ports_missing
                .extend(ports.iter().flat_map(|ports| misses_ports(state, ports)));
            facts.unheard.extend(unheard_by_the_players(state));
        }
        for names in [&mut facts.ports_missing, &mut facts.unheard] {
            names.sort();
            names.dedup();
        }
        let open = self.project.state();
        if open.mixer.strips().any(|(_, strip)| strip.armed) {
            facts.recording_seconds = self.recording_seconds_left();
        }
        facts.late = self.played_late(&open);
        facts
    }

    /// The recordings of the song in `folder` that don't read, and the
    /// rates of those at another than the engine's: their headers read.
    fn look_at_recordings(&self, folder: &Path, song: &mut Song) {
        let hearing = self.mix.lock().unwrap_or_else(PoisonError::into_inner).hearing;
        for id in crate::parts::setlists::recordings(folder, hearing) {
            let name = Path::new(&id.0).file_name().map(|name| name.to_string_lossy().into_owned());
            match self.media.read(id) {
                Ok(frames) if frames.rate() != self.config.rate.hz() => song.rates.push(frames.rate()),
                Ok(_) => {}
                Err(_) => song.unread.extend(name),
            }
        }
        song.rates.sort_unstable();
        song.rates.dedup();
    }

    /// How the sound card's thread is scheduled, when that's as any other.
    fn priority_refused(&self) -> Option<String> {
        let how = matches!(self.config.output, Output::SoundCard).then(|| self.worker_reading().audio_priority)?;
        how.starts_with("normal").then_some(how)
    }

    /// The tracks somebody plays live, and how late they hear themselves.
    fn played_late(&self, project: &ProjectState) -> Vec<Late> {
        let device = self.device_status().latency;
        let ms = |frames: u32| 1_000.0 * f64::from(frames) / f64::from(self.config.rate.hz());
        let played = project
            .mixer
            .strips()
            .filter(|(_, strip)| strip.input.is_some() && strip.monitoring != mixer::Monitoring::Off);
        played
            .filter_map(|(track, _)| {
                let frames = self
                    .monitored_late(track)
                    .saturating_add(device.input_frames)
                    .saturating_add(device.output_frames);
                Some(Late {
                    track: project.tracks.get(track)?.name.clone(),
                    ms: ms(frames),
                    why: self.monitor_route(track).reason,
                })
            })
            .collect()
    }
}

fn wall() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn said(why: &setlist::NotHere) -> String {
    use setlist::NotHere as N;
    match why {
        N::NotInLibrary => "the library has no such song".into(),
        N::NoSession => "it has no session yet".into(),
        N::Missing { folder } => format!("it isn't on this computer (looked for in {folder})"),
        N::NoSuchArrangement { name } => format!("it has no arrangement called {name}"),
    }
}

fn held_as(prepared: Option<&set_playback::Prepared>) -> Held {
    use set_playback::Prepared as P;
    match prepared {
        None | Some(P::Waiting | P::Loading) => Held::NotYet,
        // Its missing recordings are looked at by name.
        Some(P::Ready { .. }) => Held::Ready,
        Some(P::OverBudget) => Held::OverBudget,
        Some(P::Released) => Held::Released,
        Some(P::Failed { why }) => Held::Failed(why.clone()),
    }
}

/// The tracks of `state` whose MIDI input or output isn't among `ports`.
fn misses_ports(state: &ProjectState, ports: &mixer::ListedPorts) -> Vec<String> {
    let missing = state.mixer.strips().filter(|(track, strip)| {
        let kept = state.mixer.ports(*track);
        ports.misses_input(strip.input, kept.input.as_ref()) || ports.misses_output(strip.midi_output, kept.output.as_ref())
    });
    missing
        .filter_map(|(track, _)| Some(state.tracks.get(track)?.name.clone()))
        .collect()
}

/// The tracks for the players alone that come to none of their outputs.
fn unheard_by_the_players(state: &ProjectState) -> Vec<String> {
    let reaches = |track: TrackId| {
        let (mut seen, mut left) = (BTreeSet::new(), vec![track]);
        while let Some(at) = left.pop() {
            if !seen.insert(at) {
                continue;
            }
            if state.routing.parent_send(at) {
                left.extend(state.tracks.get(at).and_then(|track| track.parent));
            }
            for send in state.routing.sends_from(at).filter(|send| !send.muted) {
                match send.to {
                    routing::Destination::Track { track, .. } => left.push(track),
                    routing::Destination::Hardware { .. } => return true,
                }
            }
        }
        false
    };
    let theirs = state.routing.ears().tracks.iter().filter(|track| !reaches(**track));
    theirs.filter_map(|track| Some(state.tracks.get(*track)?.name.clone())).collect()
}

/// The [`BARS`] bars of `state` with the most items sounding in them,
/// seconds; the first ones of an empty song.
fn busiest(state: &ProjectState) -> (f64, f64) {
    let bars_from = |seconds: f64| {
        let bar = state.tempo.bar_at(time::Seconds(seconds)).bar.max(1);
        let start = |bar| {
            state
                .tempo
                .seconds_at_bar(tempo_map::BarPosition {
                    bar,
                    beat: 1,
                    fraction: 0.0,
                })
                .0
        };
        (start(bar), start(bar + BARS))
    };
    let sounding = || state.items.all().iter().filter(|item| !item.muted);
    let mut starts: Vec<f64> = sounding().map(|item| item.position).collect();
    let mut ends: Vec<f64> = sounding().map(item::Item::end).collect();
    starts.sort_by(f64::total_cmp);
    ends.sort_by(f64::total_cmp);
    let in_all = |(from, upto): (f64, f64)| starts.partition_point(|start| *start < upto) - ends.partition_point(|end| *end <= from);
    let mut most = (bars_from(0.0), 0);
    for start in &starts {
        let bars = bars_from(*start);
        let count = in_all(bars);
        if count > most.1 {
            most = (bars, count);
        }
    }
    most.0
}

impl crate::mixdown::SongAsItWas {
    /// The song played from `from` to `upto`, unheard, in the sound card's
    /// own blocks: how much of a block's time the slowest took (but the one
    /// in a hundred that anything else on the computer may have held up).
    fn played_through(mut self, (from, upto): (f64, f64)) -> Result<Tried, String> {
        use render::Mixdown as _;
        self.as_played = true;
        let frames = u64::from(self.block_frames());
        let block = frames as f64 / f64::from(self.rate());
        let mut copy = self.start(&render::Hears::Master, from, upto)?;
        let mut out = Vec::with_capacity(2 * frames as usize);
        // What it's lined up by isn't a block's work.
        copy.render(frames, &mut out)?;
        let blocks = ((upto - from) / block).ceil().max(1.0) as usize;
        let mut took = Vec::with_capacity(blocks);
        for _ in 0..blocks {
            out.clear();
            let began = std::time::Instant::now();
            copy.render(frames, &mut out)?;
            took.push(began.elapsed().as_secs_f64());
        }
        took.sort_by(f64::total_cmp);
        let slowest = took[(took.len() - 1) * 99 / 100];
        Ok(Tried {
            load: (100.0 * slowest / block).round() as u32,
            without: copy.unavailable().into_iter().map(|(_, said)| said).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_bars_are_those_with_the_most_in_them() {
        let item = |id, position, length| {
            let item = audio_item::AudioItem::new("a.wav").item(item::ItemId(id), TrackId(1), position, length);
            ProjectAction::Item(item::ItemAction::AddItem { item })
        };
        let state = ProjectState::default();
        assert_eq!(busiest(&state), (0.0, 16.0), "120 in 4/4");
        let track = ProjectAction::Track(track::TrackAction::AddTrack {
            track: track::Track::new(TrackId(1), "Band"),
        });
        let actions = [track, item(1, 0.0, 10.0), item(2, 41.0, 5.0), item(3, 50.0, 5.0)];
        let state = state.apply_all(&actions).unwrap();
        assert_eq!(busiest(&state), (40.0, 56.0));
    }
}
