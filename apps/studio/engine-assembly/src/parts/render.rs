//! Renders and listens: offline renders of the live engine, listens on a copy of the song, and the work going on (jobs).
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s render actions (its arms, as they were).
    pub(crate) fn run_render(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, ActionError, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            Action::Jobs(asked) => {
                use jobs::Jobs as _;
                let answered = match asked {
                    jobs::JobsAction::ListJobs => Ok(jobs::JobsAnswer::Jobs(self.jobs.list())),
                    jobs::JobsAction::CancelJob { id } => self.jobs.cancel(*id).map(|()| jobs::JobsAnswer::Cancelled { id: *id }),
                };
                answered
                    .map(|answered| answer(serde_json::to_value(answered)))
                    .map_err(Refusal::Jobs)
            }
            // A block's offline analysis waits on the audio arriving at a
            // block inside Signal, which nothing taps yet (mixdown.rs).
            Action::Analysis(_) => Err(Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })),
            // What the render engine doesn't do yet (each with its reason there).
            Action::Listen(_) if render_engine::waiting(&action.name().to_string()).is_some() => {
                Err(Refusal::Action(ActionError::NotServed {
                    name: action.name().to_string(),
                }))
            }
            // A song's analysis: what the session holds first, then what's computed (kept beside it).
            Action::Listen(render::ListenAction::AnalyzeSong(asked)) => {
                let mut answer = self
                    .listen(render::ListenAction::AnalyzeSong(asked.clone()))
                    .map_err(Refusal::Listen)?;
                answer["session"] = crate::song_analysis::from_session(&self.project.state());
                Ok(Some(answer))
            }
            Action::Listen(render::ListenAction::AnalyzeSetlist { setlist }) => self.analyze_setlist(setlist.as_deref()).map(Some),
            Action::Listen(render::ListenAction::Album { command }) => {
                self.album_command(command).map(|report| answer(serde_json::to_value(report)))
            }
            Action::Listen(render::ListenAction::Audition { command }) => self
                .run_audition(command)
                .map(|heard| answer(serde_json::to_value(heard)))
                .map_err(|why| Refusal::Listen(render::ListenError::Failed { why })),
            Action::Listen(render::ListenAction::ReadBounce { id, within }) => self
                .bounces
                .read_when_over(
                    *id,
                    std::time::Duration::from_secs(within.unwrap_or(0).min(render::LONGEST_BOUNCE_WAIT).into()),
                )
                .map(|report| answer(serde_json::to_value(report)))
                .map_err(Refusal::Listen),
            Action::Listen(render::ListenAction::StartBounce(asked)) => {
                if self.bounces.running() {
                    return Err(Refusal::Listen(render::ListenError::RenderRunning));
                }
                self.take_in_what_is_heard();
                self.wait_for_plugins(crate::parts::hosting::PLUGINS_WAIT)
                    .map_err(|why| Refusal::Listen(render::ListenError::NotYet { why: why.to_string() }))?;
                self.start_bounce(asked.clone()).map(|report| answer(serde_json::to_value(report)))
            }
            // Renders and listens: worked out offline on a copy of the
            // song, once every plug-in it uses is found.
            Action::Listen(listen) => {
                if renders_the_mix(listen) {
                    self.take_in_what_is_heard();
                    self.wait_for_plugins(crate::parts::hosting::PLUGINS_WAIT)
                        .map_err(|why| Refusal::Listen(render::ListenError::NotYet { why: why.to_string() }))?;
                }
                self.listen(listen.clone()).map(Some).map_err(Refusal::Listen)
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Freeze the song and the plug-in state once for both exact passes.
    fn compare_mix(&self, request: render::Compare) -> Result<serde_json::Value, render::ListenError> {
        use render::ListenError;
        let frozen = self.mixdown.as_it_is();
        let song = &frozen.state;
        let span = span_of(song, &request.span)?;
        let source = request.source.unwrap_or(render::Hears::Master);
        let check = |track| song.tracks.get(track).map(|_| ()).ok_or(ListenError::NoSuchTrack { track });
        match &source {
            render::Hears::Master => {}
            render::Hears::Solo { tracks } => {
                for track in tracks {
                    check(*track)?;
                }
            }
            render::Hears::Version { heard, silent } => {
                for track in heard.iter().chain(silent) {
                    check(*track)?;
                }
            }
            render::Hears::Point { point } => check(point.track)?,
        }
        let after = self.tried_on(song, request.change).map_err(|why| ListenError::Failed { why })?;
        let answers = render_engine::compare::Answers {
            inline: request.inline,
            short: request.short,
        };
        render_engine::compare::compare(frozen, |copy| copy.state = after, span, source, answers, &self.jobs)
    }

    /// A listening request answered by the render engine.
    pub(crate) fn listen(&self, action: render::ListenAction) -> Result<serde_json::Value, render::ListenError> {
        if let render::ListenAction::Compare(request) = action {
            return beside_the_sound(|| self.compare_mix(request));
        }
        if let render::ListenAction::ListenHits(request) = action {
            return beside_the_sound(|| self.hits_of_a_drum(request));
        }
        let answered = || match self.listen_to_trial(&self.mixdown, &action) {
            Some(answer) => answer,
            None => listen_with(&self.listening, action.clone()),
        };
        if answers_when_done(&action) {
            beside_the_sound(answered)
        } else {
            answered()
        }
    }

    /// Wait for the turn of an action that plays the mix before it answers
    /// ([`plays_the_mix`]), as a job anyone can see and stop: while somebody
    /// listens, at most [`TURN`]. Any other goes straight on.
    pub(crate) fn wait_its_turn(&self, action: &actions::Action) -> Result<(), actions::Refusal> {
        use job_board::Turn;
        use jobs::Jobs as _;
        let board = self.show_mode.jobs();
        if !board.is_paused() || !plays_the_mix(action) {
            return Ok(());
        }
        let name = action.name().to_string();
        let job = board.start(format!("Waiting while somebody listens: {name}"), 0, true);
        let turn = board.turn(job, TURN);
        board.finish(job);
        match turn {
            Turn::Begins => Ok(()),
            Turn::Cancelled => Err(actions::Refusal::Listen(render::ListenError::Cancelled)),
            Turn::StillPaused => Err(actions::Refusal::Action(actions::ActionError::SomebodyListens { name })),
        }
    }

    /// `setlist` and where each of its songs is (none: the one being
    /// played), for action `asked`.
    pub(crate) fn resolved_setlist(&self, setlist: Option<&str>, asked: &str) -> Result<setlist::Resolved, actions::Refusal> {
        use actions::{ActionError, Refusal};
        let store = self
            .setlist_store()
            .ok_or_else(|| Refusal::Action(ActionError::NotServed { name: asked.into() }))?;
        let id = match setlist {
            // By its id, else by its name, cased any way.
            Some(named) => {
                let setlists = store.setlists();
                let name = named.trim().to_lowercase();
                let found = setlists
                    .setlists()
                    .find(|setlist| setlist.id.0 == named)
                    .or_else(|| setlists.setlists().find(|setlist| setlist.name.trim().to_lowercase() == name));
                found.map_or_else(|| setlist::SetlistId(named.to_string()), |setlist| setlist.id.clone())
            }
            None => self
                .performer()
                .and_then(|p| {
                    use setlist::SetPerformer as _;
                    p.performance()
                })
                .map(|p| p.setlist)
                .ok_or_else(|| {
                    Refusal::Listen(render::ListenError::Failed {
                        why: "no setlist is being played: name one (`setlist`, from read.get_setlists)".into(),
                    })
                })?,
        };
        store.resolve(id).map_err(Refusal::Setlist)
    }

    /// `listen.analyze_setlist`: every song of `setlist` here (none: the
    /// one being played) analysed and kept beside it, on a thread of its
    /// own, as a job counting songs. A song whose kept analysis is current
    /// is passed over at once.
    pub(crate) fn analyze_setlist(&self, setlist: Option<&str>) -> Result<serde_json::Value, actions::Refusal> {
        use actions::Refusal;
        use jobs::Jobs as _;
        let resolved = self.resolved_setlist(setlist, "listen.analyze_setlist")?;
        let id = resolved.setlist.id.clone();
        let folders: Vec<std::path::PathBuf> = resolved
            .availability
            .iter()
            .filter_map(|found| match found {
                setlist::Availability::Here { folder, .. } => Some(std::path::PathBuf::from(folder)),
                _ => None,
            })
            .collect();
        let names: Vec<String> = folders
            .iter()
            .map(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            .collect();
        let jobs = self.jobs.clone();
        let job = jobs.start(format!("Analysing {} songs", folders.len()), folders.len() as u64, true);
        std::thread::Builder::new()
            .name("analyze-setlist".into())
            .spawn(move || {
                realtime_thread::give_way();
                for (n, folder) in folders.iter().enumerate() {
                    if jobs.is_cancelled(job) {
                        break;
                    }
                    let span = tracing::info_span!("engine.analyze_song", song.folder = %folder.display(), outcome = tracing::field::Empty);
                    let _in = span.enter();
                    match crate::song_analysis::analyse_folder(folder) {
                        Ok(how) => span.record("outcome", how),
                        Err(why) => span.record("outcome", why.as_str()),
                    };
                    let _ = jobs.progress(job, n as u64 + 1, folders.len() as u64);
                }
                jobs.finish(job);
            })
            .map_err(|why| Refusal::Listen(render::ListenError::Failed { why: why.to_string() }))?;
        Ok(
            serde_json::json!({"job": job, "setlist": id.0, "songs": names, "kept_as": format!("<song folder>/<song>.{}", render_engine::analyze::EXTENSION), "progress": "jobs.list_jobs"}),
        )
    }

    /// Hand the real-time side any graph change still waiting.
    pub(crate) fn commit(&self) -> Result<(), GraphError> {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if mix.uncommitted {
            mix.graph.commit()?;
            mix.uncommitted = false;
        }
        Ok(())
    }

    /// How late the graph's output is behind its sources, frames: the
    /// latency it compensates (its effects' that aren't bypassed, along the
    /// longest path), as the project now has it.
    ///
    /// # Errors
    ///
    /// The graph couldn't take the project's latest changes.
    pub fn latency(&self) -> Result<u32, GraphError> {
        self.commit()?;
        Ok(self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.latency())
    }

    /// Render the next `frames` frames into `samples`, interleaved. With
    /// room for them already, the rendering thread allocates nothing. Only
    /// the offline output renders.
    pub fn render_into(&self, frames: u64, samples: &mut Vec<f32>) -> Result<(), RenderError> {
        let Some(set) = self.set() else {
            return self.render_part(frames, samples);
        };
        // A setlist's hand-over is made on its frame: rendered up to it,
        // the next song loaded, rendered on from it.
        let now = self.device_status().frames;
        let rendered = set
            .performer
            .render(now, frames, |part| self.render_part(part, samples))
            .map_err(|why| match why {
                set_performance::RenderError::Render(why) => why,
                set_performance::RenderError::Perform(why) => RenderError::Set(why),
            });
        // A song handed over to (roll-on, a queued song): its on-open
        // steps. Nothing (an atomic and a warmed lock) when none was.
        self.song_opened_if_new();
        rendered
    }

    /// Offline only: from now on the inputs hear `channels` (one list of
    /// samples per input, at the engine's rate), round and round, in place
    /// of the loopback: an instrument at the inputs, so a track monitoring
    /// its input plays through its chain live with no sound card.
    pub fn play_at_inputs(&self, channels: Vec<Vec<f32>>) -> Result<(), RenderError> {
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        offline.hear(audio_device::fake::Microphone::looping(channels))?;
        Ok(())
    }

    pub(crate) fn render_part(&self, frames: u64, samples: &mut Vec<f32>) -> Result<(), RenderError> {
        // Media loading in the background is in before a block renders.
        self.wait_for_media();
        // Changes still waiting for the real-time side are taken by the
        // blocks rendered now: refusing to render would wait for ever.
        match self.commit() {
            Ok(()) | Err(GraphError::Busy { .. }) => {}
            Err(other) => return Err(other.into()),
        }
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        offline.render_into(frames, samples)?;
        Ok(())
    }

    /// Render the whole song as a 32-bit float WAV file, as the old
    /// engine's `MIX_RENDER` did: from the song's start to its end
    /// ([`ProjectState::song_frames`]), the project only (no metronome),
    /// through the render service on a copy of the song, so playback isn't
    /// touched. Gives the file and how many frames it holds.
    pub fn render_song_wav(&self) -> Result<(Vec<u8>, u64), RenderError> {
        let (_, wav, frames) = self.render_range_wav(render::Range::WholeSong, Arc::default(), |_| {})?;
        Ok((wav, frames))
    }

    /// [`render_song_wav`](Self::render_song_wav) of one `range` of the song
    /// (its first, if it names several): where it starts, seconds, the file
    /// and how many frames it holds. `begun` is told which job it is; `stop`
    /// set, it ends at its next block, or never begins.
    ///
    /// # Errors
    ///
    /// Nothing there to render, or the render failed or was stopped.
    pub fn render_range_wav(
        &self,
        range: render::Range,
        stop: Arc<std::sync::atomic::AtomicBool>,
        begun: impl FnOnce(jobs::JobId),
    ) -> Result<(f64, Vec<u8>, u64), RenderError> {
        self.wait_for_plugins(crate::parts::hosting::PLUGINS_WAIT)?;
        // The wait can take minutes, and whoever asked may have left.
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(RenderError::Stopped);
        }
        // The render service's master, through a copy of the song: playback
        // isn't touched.
        let renders = render_engine::RenderEngine::new(self.mixdown.clone()).with_jobs(self.jobs.clone());
        let request = render::RenderRequest {
            range,
            ..Default::default()
        };
        let files = renders.render_samples(&request, stop, begun).map_err(RenderError::Render)?;
        let (file, samples) = files.into_iter().next().ok_or(RenderError::Render(render::ListenError::Render(
            render::RenderError::NothingToRender,
        )))?;
        let rendered = offline_device::Rendered {
            config: audio_device::Config {
                rate: self.config.rate,
                block_frames: self.config.block_frames,
                channels: self.config.channels,
                inputs: 0,
            },
            start: 0,
            samples,
        };
        let frames = rendered.samples.len() as u64 / u64::from(self.config.channels.max(1));
        let mut wav = std::io::Cursor::new(Vec::new());
        offline_device::write_wav(&rendered, &mut wav)?;
        Ok((file.from, wav.into_inner(), frames))
    }

    /// Render the next `frames` frames as a 32-bit float WAV file, as fast
    /// as the machine can. Only the offline output renders.
    pub fn render_wav(&self, frames: u64) -> Result<Vec<u8>, RenderError> {
        self.render_wav_while(frames, || true)
    }

    /// [`render_wav`](Self::render_wav), asking `wanted` before each chunk
    /// (a whole number of blocks, about a second): when it answers no, the
    /// render stops there, and the engine's time with it. A render whose
    /// asker has gone (a closed connection) must not run the song on.
    ///
    /// # Errors
    ///
    /// [`RenderError::Stopped`] when `wanted` said no; otherwise as
    /// [`render_wav`](Self::render_wav).
    pub fn render_wav_while(&self, frames: u64, mut wanted: impl FnMut() -> bool) -> Result<Vec<u8>, RenderError> {
        self.wait_for_plugins(crate::parts::hosting::PLUGINS_WAIT)?;
        self.wait_for_media();
        // As `render_part`: changes still waiting for the real-time side
        // (offline, it takes them only as it renders) are taken by the
        // blocks rendered now. Eight edits in a row filled the queue, and a
        // render refused as Busy would never empty it.
        match self.commit() {
            Ok(()) | Err(GraphError::Busy { .. }) => {}
            Err(other) => return Err(other.into()),
        }
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        let block = u64::from(self.config.block_frames.max(1));
        let chunk = u64::from(self.config.rate.hz()).div_ceil(block) * block;
        let start = offline.status().frames;
        let mut samples = Vec::new();
        let mut config = None;
        while offline.status().frames < start + frames {
            if !wanted() {
                return Err(RenderError::Stopped);
            }
            let left = start + frames - offline.status().frames;
            config = Some(offline.render_into(left.min(chunk), &mut samples)?);
        }
        let rendered = match config {
            Some(config) => offline_device::Rendered { config, start, samples },
            None => offline.render(0)?,
        };
        let mut wav = std::io::Cursor::new(Vec::new());
        offline_device::write_wav(&rendered, &mut wav)?;
        Ok(wav.into_inner())
    }
}

/// Where `place` is in `song`, seconds: a section's start, or its `end`.
fn place_at(song: &ProjectState, place: &render::ListenPlace, end: bool) -> Result<f64, render::ListenError> {
    use render::ListenPlace;
    let failed = |why: String| render::ListenError::Failed { why };
    let unique = |name: &str, mut times: Vec<f64>| {
        if times.len() != 1 {
            return Err(failed(format!(
                "expected one marker or section named {name:?}, found {}",
                times.len()
            )));
        }
        Ok(times.remove(0))
    };
    match place {
        ListenPlace::Seconds(s) => Ok(*s),
        ListenPlace::Bar { bar } if *bar >= 1 => Ok(song.tempo.seconds_at_bar(tempo_map::BarPosition::in_bar(*bar, 0, 1)).0),
        ListenPlace::Bar { .. } => Err(failed("bars start at one".into())),
        ListenPlace::Marker { marker } => unique(
            marker,
            song.marks.markers().iter().filter(|m| m.name == *marker).map(|m| m.at).collect(),
        ),
        ListenPlace::Section { section } => unique(
            section,
            song.marks
                .regions()
                .iter()
                .filter(|m| m.name == *section)
                .map(|m| if end { m.end } else { m.start })
                .collect(),
        ),
    }
}

/// The stretch of `song` from one place to another (a section's end, when
/// it ends at one).
pub(crate) fn span_of(song: &ProjectState, range: &render::ListenRange) -> Result<render::Span, render::ListenError> {
    Ok(render::Span::new(
        place_at(song, &range.from, false)?,
        place_at(song, &range.to, true)?,
    ))
}

/// How long a listen that answers when it's done waits for its turn: whoever
/// asked is told before they give up on the answer.
const TURN: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether `listen` plays the mix and answers with what it heard, so whoever
/// asked waits for it. `start_render` and `start_bounce` answer at once, and
/// wait for their turn on threads of their own.
fn answers_when_done(listen: &render::ListenAction) -> bool {
    use render::ListenAction as L;
    matches!(
        listen,
        L::Listen(_)
            | L::ListenHits(_)
            | L::AlignMics(_)
            | L::MeasureMix(_)
            | L::MeasureSections
            | L::RenderPoints(_)
            | L::RenderMix(_)
            | L::AnalyzeSong(_)
            | L::Compare(_)
            | L::CompareSounds(_)
    )
}

/// Whether `action` plays the mix before it answers, whichever feature asks.
fn plays_the_mix(action: &actions::Action) -> bool {
    use actions::Action;
    match action {
        Action::Listen(listen) => answers_when_done(listen),
        Action::MixCheck(mix_check::MixCheckQuery::CheckMix { listen, .. }) => listen.is_some(),
        Action::Reference(asked) => matches!(asked, reference_compare::ReferenceAction::Match { .. }),
        Action::GainStaging(asked) => matches!(asked, gain_staging::GainStagingAction::MatchLoudness(_)),
        _ => false,
    }
}

/// `work` on a thread that lets the sound's through, waited for here.
pub(crate) fn beside_the_sound<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let span = tracing::Span::current();
    std::thread::scope(|scope| {
        let working = std::thread::Builder::new().name("listen".into()).spawn_scoped(scope, move || {
            realtime_thread::give_way();
            span.in_scope(work)
        });
        match working.expect("a thread to listen on").join() {
            Ok(done) => done,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

/// Whether `listen` renders the song through its effects (so waits for the
/// plug-ins being found): a tap, the cache, a track's own samples or peaks don't.
fn renders_the_mix(listen: &render::ListenAction) -> bool {
    use render::ListenAction as L;
    !matches!(
        listen,
        L::OpenLiveTap { .. }
            | L::CloseLiveTap { .. }
            | L::ReadLiveTaps(_)
            | L::TraceSound(_)
            | L::ReadListenCache
            | L::SetListenCacheLimit { .. }
            | L::ForgetListenCache
            | L::ReadTrackSamples(_)
            | L::ReadTrackPeaks(_)
    )
}

/// Why rendering didn't happen.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("rendering needs the offline output; this engine plays to the sound card")]
    NotOffline,
    #[error("the render was stopped: nobody wanted the rest")]
    Stopped,
    #[error(transparent)]
    Device(#[from] DeviceError),
    #[error("the graph: {0}")]
    Graph(#[from] GraphError),
    #[error("writing the WAV: {0}")]
    Wav(#[from] hound::Error),
    #[error("the transport: {0}")]
    Transport(#[from] TransportError),
    #[error("the setlist: {0}")]
    Set(setlist::PerformError),
    #[error("the render: {0}")]
    Render(render::ListenError),
    #[error("plug-ins are still being found for {}: try again when the scan is done", slots.join(", "))]
    PluginsLoading { slots: Vec<String> },
}

/// `action` answered by `listening`: the open song's render engine, or a
/// song's that isn't open (`parts::songs`).
pub(crate) fn listen_with(
    listening: &render::ListeningRef,
    action: render::ListenAction,
) -> Result<serde_json::Value, render::ListenError> {
    use render::{ListenAction as A, Listening as _};
    let value = |v: Result<serde_json::Value, serde_json::Error>| v.expect("our own values serialize");
    Ok(match action {
        A::Compare(_) => {
            return Err(render::ListenError::NotYet {
                why: "comparison needs the open song".into(),
            });
        }
        A::Listen(request) => value(serde_json::to_value(listening.listen(request)?)),
        A::TraceSound(request) => value(serde_json::to_value(listening.trace_sound(request)?)),
        A::ListenHits(request) => value(serde_json::to_value(listening.listen_hits(request)?)),
        A::CompareSounds(request) => {
            let is_short = request.short;
            let compared = listening.compare_sounds(request)?;
            value(if is_short {
                serde_json::to_value(compared.short())
            } else {
                serde_json::to_value(compared)
            })
        }
        A::AlignMics(request) => value(serde_json::to_value(listening.align_mics(request)?)),
        A::MeasureMix(request) => value(serde_json::to_value(listening.measure_mix(request)?)),
        A::MeasureSections => value(serde_json::to_value(listening.measure_sections()?)),
        A::RenderPoints(request) => value(serde_json::to_value(listening.render_points(request)?)),
        A::RenderMix(request) => value(serde_json::to_value(listening.render_mix(request)?)),
        A::OpenLiveTap { point, keep_s } => value(serde_json::to_value(listening.open_live_tap(point, keep_s)?)),
        A::CloseLiveTap { point } => serde_json::Value::Bool(listening.close_live_tap(point)),
        A::ReadLiveTaps(request) => value(serde_json::to_value(listening.read_live_taps(request))),
        A::ReadListenCache => value(serde_json::to_value(listening.listen_cache())),
        A::SetListenCacheLimit { limit_mb } => value(serde_json::to_value(listening.set_listen_cache_limit(limit_mb))),
        A::ForgetListenCache => value(serde_json::to_value(listening.forget_listen_cache())),
        A::ReadTrackSamples(request) => value(serde_json::to_value(listening.track_samples(request)?)),
        A::ReadTrackPeaks(request) => value(serde_json::to_value(listening.track_peaks(request)?)),
        A::AnalyzeSong(request) => value(serde_json::to_value(listening.analyze_song(request)?)),
        A::StartRender(request) => value(serde_json::to_value(listening.start_render(request)?)),
        A::ReadRender { id, series, file } => value(serde_json::to_value(listening.read_render(id, series, file)?)),
        A::CancelRender { id } => serde_json::Value::Bool(listening.cancel_render(id)),
        A::ListRenders => value(serde_json::to_value(listening.list_renders())),
        A::OpenRender { path } => value(serde_json::to_value(listening.open_render(path)?)),
        A::ExportRenderPage { id, path } => serde_json::Value::String(listening.export_render_page(id, path)?),
        A::Album { .. } | A::Audition { .. } | A::AnalyzeSetlist { .. } | A::StartBounce(_) | A::ReadBounce { .. } => {
            return Err(render::ListenError::NotYet {
                why: "several songs are analysed or bounced by the engine's run, not the listening service".into(),
            });
        }
    })
}
