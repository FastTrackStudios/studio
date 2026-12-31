//! A background review renders a copy of the open song. No commands, edits or transport moves on the live mix.
use super::drive::{Home, Render, Result};
use home_machine::desk::{ReviewReport as Report, project_id};
use jobs::Jobs as _;
use mix_review::album::drive::Rights;
use project::Project as _;
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use studio_engine::Engine;

pub(crate) type Slot = Mutex<Option<Job>>;
pub(crate) struct Job {
    pub caller: String,
    pub project: u64,
    status: Arc<Mutex<(Report, Instant)>>,
}

impl Job {
    pub fn report(&self) -> Report {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        if status.1.elapsed() > Duration::from_secs(600) && matches!(status.0, Report::Ready(_)) {
            return Report::Problem("Manage the link in Session on the computer.".into());
        }
        status.0.clone()
    }
    pub fn running(&self) -> bool {
        matches!(self.report(), Report::Working(_))
    }
    pub fn start(
        engine: Arc<Engine>,
        caller: String,
        project: u64,
        title: String,
        consent: Option<String>,
        allowed: impl Fn() -> bool + Send + 'static,
    ) -> Self {
        let status = Arc::new(Mutex::new((Report::Working("Preparing the mix…".into()), Instant::now())));
        let tell = status.clone();
        let task = thread::Builder::new().name("review".into()).spawn(move || {
            lower_priority();
            let update = |report| *tell.lock().unwrap_or_else(PoisonError::into_inner) = (report, Instant::now());
            let outcome = run(engine, project, title, consent, allowed, |s| update(Report::Working(s)));
            update(match outcome {
                Ok(link) => Report::Ready(link),
                Err(error) => {
                    let reason = error.to_string();
                    let text = if [
                        super::agent::MISSING,
                        super::agent::SYMLINK,
                        super::agent::SIGN_IN,
                        super::agent::CONNECT,
                        super::agent::OFFLINE,
                        super::agent::PROTECTION,
                        "End the current review link in Session on the home computer first.",
                        "Select a saved song and enter its title.",
                    ]
                    .contains(&reason.as_str())
                    {
                        reason
                    } else {
                        "Check Drive and the audio encoder on the home computer, then try again.".into()
                    };
                    Report::Problem(text)
                }
            });
        });
        if task.is_err() {
            status.lock().unwrap_or_else(PoisonError::into_inner).0 = Report::Problem("Could not start the render.".into());
        }
        Self { caller, project, status }
    }
}

fn lower_priority() {
    // Linux schedules threads independently. Never renice the audio process.
    #[cfg(target_os = "linux")]
    if let Ok(path) = std::fs::read_link("/proc/thread-self")
        && let Some(tid) = path.file_name()
    {
        let _ = std::process::Command::new("renice").args(["-n", "15", "-p"]).arg(tid).output();
    }
}

fn run(
    engine: Arc<Engine>,
    project: u64,
    title: String,
    consent: Option<String>,
    allowed: impl Fn() -> bool,
    progress: impl Fn(String),
) -> Result<String> {
    let mut home = Home::configured()?;
    let folder = engine.session_folder().ok_or("No saved song")?;
    if project_id(&folder.display().to_string()) != project
        || title.trim().is_empty()
        || title.chars().count() > 120
        || title.chars().any(char::is_control)
    {
        return Err("Select a saved song and enter its title.".into());
    }
    let valid = || allowed() && !engine.is_elsewhere() && engine.session_folder().as_ref() == Some(&folder);
    let wait = || -> Result<()> {
        while engine.recorder_state().recording() {
            if !valid() {
                return Err("No longer connected".into());
            }
            progress("Waiting for recording to finish…".into());
            thread::park_timeout(Duration::from_millis(250));
        }
        if !valid() {
            return Err("No longer connected".into());
        }
        Ok(())
    };
    wait()?;
    progress("Connecting to Drive…".into());
    home.prepare(consent.as_deref())?;
    if home.has_link()? {
        return Err("End the current review link in Session on the home computer first.".into());
    }
    let id = home.song_id(&folder)?;
    let state = engine.project.state();
    let (start, wav, duration) = loop {
        wait()?;
        if engine.project.state() != state {
            return Err("Song changed while waiting".into());
        }
        progress("Rendering…".into());
        let stop = Arc::new(AtomicBool::new(false));
        let cancellation = stop.clone();
        let copy = engine.clone();
        let (tx, rx) = mpsc::channel();
        let render = thread::Builder::new().name("review-render".into()).spawn(move || {
            lower_priority();
            copy.render_range_wav(render::Range::WholeSong, cancellation, |job| {
                let _ = tx.send(job);
            })
        })?;
        let mut job = None;
        while !render.is_finished() {
            if engine.recorder_state().recording() || !valid() {
                stop.store(true, Ordering::Release);
            }
            if let Ok(id) = rx.try_recv() {
                job = Some(id)
            }
            if let Some(j) = engine.jobs.list().iter().find(|j| Some(j.id) == job && j.total > 0) {
                progress(format!("Rendering · {}%", j.done.saturating_mul(100) / j.total));
            }
            thread::park_timeout(Duration::from_millis(80));
        }
        let result = render.join().map_err(|_| "Renderer stopped")?;
        if !valid() {
            return Err("The song changed".into());
        }
        if stop.load(Ordering::Acquire) {
            continue;
        }
        let (start, wav, frames) = result.map_err(|_| "Render failed")?;
        if engine.project.state() != state {
            return Err("Song changed during render".into());
        }
        break (start, wav, frames);
    };
    wait()?;
    progress("Preparing both qualities…".into());
    let path = home.inputs.join(format!("{}.wav", uuid::Uuid::new_v4()));
    let mut file = std::fs::File::create_new(&path)?;
    use std::io::Write as _;
    let result = (|| -> Result<String> {
        file.write_all(&wav)?;
        let mut audio = hound::WavReader::new(std::io::Cursor::new(&wav))?;
        let rate = audio.spec().sample_rate;
        let lufs = integrated(&mut audio)?;
        let seconds = duration as f64 / f64::from(rate);
        let first = state.tempo.bar_at(time::Seconds(start)).bar;
        let bars = (first..first.saturating_add(8192))
            .map(|number| {
                let t = state.tempo.seconds_at_bar(tempo_map::BarPosition::in_bar(number, 0, 1));
                (number, t.0 - start, state.tempo.signature_at(t).numerator)
            })
            .take_while(|(_, t, _)| *t <= seconds)
            .filter(|(_, t, _)| *t >= 0.)
            .collect();
        wait()?;
        home.send_mix(
            Render {
                path: path.clone(),
                id: id.clone(),
                title,
                label: "Mix".into(),
                note: String::new(),
                start,
                bars,
                sections: sections(&state.marks, start, seconds),
                lufs,
            },
            || {
                if !valid() {
                    return Err("No longer connected".into());
                }
                let ready = !engine.recorder_state().recording();
                if !ready {
                    progress("Waiting for recording to finish…".into());
                }
                Ok(ready)
            },
            || {
                wait()?;
                progress("Creating the link…".into());
                let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
                Ok(Rights {
                    songs: vec![id],
                    both: false,
                    comments: true,
                    lossless: false,
                    expires: now + 30 * 86_400_000,
                })
            },
        )
    })();
    drop(file);
    let _ = std::fs::remove_file(path);
    result
}

// The engine renders float WAV. Match the render report's BS.1770 channel
// layout, with a silent right channel for mono, in bounded blocks.
fn integrated(audio: &mut hound::WavReader<impl std::io::Read>) -> Result<Option<f64>> {
    let spec = audio.spec();
    if !(1..=2).contains(&spec.channels) {
        return Err("Choose a mono or stereo WAV".into());
    }
    let mut meter = dsp_core::audio::loudness::LoudnessMeter::new();
    meter.update(f64::from(spec.sample_rate));
    let (mut left, mut right) = ([0.; 1024], [0.; 1024]);
    let mut used = 0;
    let mut samples = audio.samples::<f32>();
    while let Some(sample) = samples.next() {
        left[used] = sample?;
        if spec.channels == 2 {
            right[used] = samples.next().ok_or("Incomplete stereo frame")??;
        }
        used += 1;
        if used == left.len() {
            meter.process_f32(&left, &right);
            used = 0;
        }
    }
    if used != 0 {
        meter.process_f32(&left[..used], &right[..used]);
    }
    let db = meter.integrated();
    Ok((db.is_finite() && db > render::SILENCE).then_some(db))
}

fn sections(marks: &marker::Marks, start: f64, seconds: f64) -> Vec<(String, f64)> {
    song_base::sections(marks)
        .into_iter()
        .filter(|r| r.end > start && r.start < start + seconds && !r.name.trim().is_empty())
        .map(|r| (r.name.clone(), (r.start - start).max(0.0)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_item::AudioItem;
    use item::{ItemAction, ItemId};
    use track::{Track, TrackAction, TrackId};
    use transport::{Transport as _, TransportAction};

    #[test]
    fn review_sections_follow_the_song_lane_and_render_start() {
        let marks: marker::Marks = serde_json::from_value(serde_json::json!({"regions":[
            {"id":1,"name":"Before","start":0.0,"end":2.0},
            {"id":2,"name":"Verse","start":2.0,"end":6.0},
            {"id":3,"name":"Cue","start":4.0,"end":5.0,"lane":1},
            {"id":4,"name":"Chorus","start":6.0,"end":10.0},
            {"id":5,"name":"After","start":10.0,"end":12.0}
        ]}))
        .unwrap();
        assert_eq!(sections(&marks, 3., 7.), [("Verse".into(), 0.), ("Chorus".into(), 3.)]);
    }

    #[test]
    fn review_loudness_measures_the_rendered_channels() {
        let measure = |channels, gain: f32| {
            let mut wav = std::io::Cursor::new(Vec::new());
            let mut writer = hound::WavWriter::new(
                &mut wav,
                hound::WavSpec {
                    channels,
                    sample_rate: 48000,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                },
            )
            .unwrap();
            for frame in 0..48000 {
                let x = gain * (frame as f32 * std::f32::consts::TAU / 48.).sin();
                for _ in 0..channels {
                    writer.write_sample(x).unwrap();
                }
            }
            writer.finalize().unwrap();
            wav.set_position(0);
            integrated(&mut hound::WavReader::new(wav).unwrap()).unwrap()
        };
        let mono = measure(1, 0.1).unwrap();
        assert!((mono + 23.).abs() < 0.2);
        assert!((measure(2, 0.1).unwrap() - mono - 3.).abs() < 0.1);
    }

    fn pulse(path: &std::path::Path) {
        let mut signal = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..48000 * 16 {
            let sample = (0.28 + 0.14 * (i as f32 * 0.0007).cos()) * (i as f32 * 0.036).sin();
            signal.write_sample((sample * 32767.) as i16).unwrap();
        }
        signal.finalize().unwrap();
    }

    /// A synthetic, portable song for a first send, without a live account.
    #[test]
    #[ignore = "creates a new test song in an explicitly selected empty folder"]
    fn prepare_review_song() {
        let folder = std::path::PathBuf::from(std::env::var_os("SESSION_TEST_SONG").unwrap());
        assert!(folder.is_absolute());
        std::fs::create_dir(&folder).unwrap();
        let engine = studio_engine::start(studio_engine::Config {
            output: studio_engine::Output::Null,
            ..Default::default()
        })
        .unwrap();
        engine.new_session(&folder).unwrap();
        let media = folder.join("Media");
        std::fs::create_dir_all(&media).unwrap();
        let path = media.join("Pulse.wav");
        pulse(&path);
        let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0., 16.);
        engine
            .project
            .execute_all(vec![
                TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Pulse"),
                }
                .into(),
                ItemAction::AddItem { item }.into(),
            ])
            .unwrap();
        let song = engine.save().unwrap();
        let copy = tempfile::tempdir().unwrap();
        engine.open_as_its_own_song(&song, &copy.path().join("Playback")).unwrap();
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        engine.transport.execute(TransportAction::Play).unwrap();
        let heard = engine.device_heard().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while heard.loudest() < 0.05 {
            assert!(Instant::now() < deadline, "No test signal");
            thread::park_timeout(Duration::from_millis(10));
        }
    }

    /// Explicit local integration test with a disposable Drive node. Never
    /// points at an installed Session or a user's project.
    #[test]
    #[ignore = "requires local disposable review fixture"]
    fn send_a_mix_while_the_copy_plays() {
        let mut home = Home::configured().unwrap();
        if home.location.is_empty() {
            assert!(home.prepare(Some("another")).is_err());
            home.prepare(Some("fixture")).unwrap();
            let registered = home.location.clone();
            // Forgetting consent must leave the provider registration intact.
            std::fs::remove_file(home.inputs.join("location")).unwrap();
            home.location.clear();
            home.prepare(Some("fixture")).unwrap();
            assert_eq!(home.location, registered);
            eprintln!("confirmed the same folder after renewing consent");
        } else {
            home.prepare(None).unwrap();
        }
        assert_eq!(home.space, "fixture");
        assert!(!home.has_link().unwrap());
        let temp = tempfile::tempdir_in(&home.inputs).unwrap();
        let path = temp.path().join("pulse.wav");
        pulse(&path);
        let cancelled = uuid::Uuid::new_v4().simple().to_string();
        let aborted = home.send_mix(
            Render {
                path: path.clone(),
                id: cancelled.clone(),
                title: "Cancelled".into(),
                label: "Mix".into(),
                note: String::new(),
                start: 0.,
                bars: vec![],
                sections: vec![],
                lufs: None,
            },
            || Err("Disconnected".into()),
            || panic!("Cancelled before link creation"),
        );
        assert!(aborted.is_err());
        assert_eq!(home.root.join("reviews").join(cancelled).read_dir().unwrap().count(), 0);
        eprintln!("cancelled send left no version files");
        let engine = Arc::new(
            studio_engine::start(studio_engine::Config {
                output: studio_engine::Output::Null,
                block_frames: 512,
                tape_frames: 48000 * 120,
                ..Default::default()
            })
            .unwrap(),
        );
        engine.new_session(&temp.path().join("Original")).unwrap();
        let add = |n| TrackAction::AddTrack {
            track: Track::new(TrackId(n), "Signal"),
        };
        let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0., 16.);
        engine
            .project
            .execute_all(vec![add(1).into(), ItemAction::AddItem { item }.into()])
            .unwrap();
        let saved = engine.save().unwrap();
        let original = std::fs::read(&saved).unwrap();
        let folder = temp.path().join("Copy");
        engine.open_as_its_own_song(&saved, &folder).unwrap();
        let baseline = engine.project.state();
        engine.project.execute(add(2).into()).unwrap();
        let before = engine.project.state();
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        engine.transport.execute(TransportAction::Play).unwrap();
        let heard = engine.device_heard().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while heard.loudest() < 0.05 {
            assert!(Instant::now() < deadline, "No playback");
            thread::park_timeout(Duration::from_millis(10));
        }
        let from = heard.frames();
        let late = heard.late_audio();
        let number = project_id(&folder.display().to_string());
        let job = Job::start(engine.clone(), "phone".into(), number, "Trial".into(), None, || true);
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut last = String::new();
        let link = loop {
            match job.report() {
                Report::Folder(_) => panic!("already registered"),
                Report::Ready(link) => break link,
                Report::Problem(why) => panic!("{why}"),
                Report::Working(stage) => {
                    if last != stage {
                        eprintln!("{stage}");
                        last = stage;
                    }
                }
            }
            assert!(Instant::now() < deadline, "Mix did not finish during playback");
            thread::park_timeout(Duration::from_millis(10));
        };
        assert!(link.starts_with("https://localhost:4799/review/fixture/"));
        let to = heard.frames();
        let (channels, tape) = heard.tape().unwrap();
        assert!(to as usize * channels <= tape.len(), "Startup exceeded the audio capture buffer");
        let gap = tape[from as usize * channels..to as usize * channels]
            .chunks_exact(channels * 512)
            .filter(|block| !block.iter().any(|x| x.abs() > 0.001))
            .count();
        eprintln!(
            "{} concurrent frames, {} silent blocks, {} late",
            to - from,
            gap,
            heard.late_audio() - late
        );
        assert!(to > from + 512);
        assert_eq!(gap, 0);
        assert_eq!(heard.late_audio(), late);
        assert!(engine.transport.sent().playing);
        assert!(before == engine.project.state());
        assert!(std::fs::read(&saved).unwrap() == original);
        engine
            .project
            .execute(project::ProjectAction::History(project::HistoryAction::Undo))
            .unwrap();
        assert!(baseline == engine.project.state(), "undo still points to our last edit");
        // Only after checking playback, saved bytes and undo, add a real
        // review note. No review window is mounted in this process.
        let inbox = Inbox::start(&engine).unwrap();
        let id = home.known_song(&folder).unwrap();
        let (_, manifest) = home.read().unwrap();
        let song = manifest.songs.iter().find(|song| song.id == id).unwrap();
        home.reply(mix_review::album::drive::Post {
            song: id,
            version: song.versions[0].id.clone(),
            at: 48000,
            until: None,
            by: "Tester".into(),
            body: "A note with the sheet closed".into(),
            parent: None,
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        while engine.project.state().comments == baseline.comments {
            inbox.apply(&engine);
            assert!(Instant::now() < deadline, "No review note");
            thread::park_timeout(Duration::from_millis(25));
        }
        eprintln!("note arrived with no review window");
        let handoff = home.inputs.join("link");
        std::fs::write(&handoff, &link).unwrap();
        let deadline = Instant::now() + Duration::from_secs(90);
        while handoff.exists() && Instant::now() < deadline {
            thread::park_timeout(Duration::from_millis(200));
        }
        let ending = Instant::now();
        home.end().unwrap();
        eprintln!("end confirmed in {:?}", ending.elapsed());
    }
}

/// Read on a worker. Apply on the window's normal session step so an open
/// cannot race an import. Never interpret guest text as a command or edit.
pub(crate) struct Inbox {
    receive: Mutex<mpsc::Receiver<(u64, Vec<comment::CommentAction>)>>,
}

impl Inbox {
    pub fn start(engine: &Arc<Engine>) -> Option<Inbox> {
        let mut current = None::<Home>;
        let engine = Arc::downgrade(engine);
        let (send, receive) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("review-comments".into())
            .spawn(move || {
                lower_priority();
                loop {
                    thread::park_timeout(Duration::from_secs(2));
                    let Some(engine) = engine.upgrade() else { break };
                    if current.is_none() {
                        current = Home::configured().ok();
                    }
                    let Some(home) = current.as_ref() else { continue };
                    let document = engine.document();
                    if engine.is_elsewhere() || engine.recorder_state().recording() || !matches!(home.has_link(), Ok(true)) {
                        continue;
                    }
                    let Some(folder) = engine.session_folder() else { continue };
                    let Ok(song) = home.known_song(&folder) else { continue };
                    let Ok((grant, data)) = home.read() else {
                        current = None;
                        continue;
                    };
                    if grant.is_empty() || data.threads.is_empty() || engine.document() != document {
                        continue;
                    }
                    let local = engine.project.state().comments;
                    if let Ok(next) = data.project(&grant, &song, &local) {
                        let actions = local.actions_to(&next);
                        if !actions.is_empty() && send.send((document, actions)).is_err() {
                            break;
                        }
                    }
                }
            })
            .ok()?;
        Some(Inbox {
            receive: Mutex::new(receive),
        })
    }

    pub fn apply(&self, engine: &Engine) {
        if engine.is_elsewhere() || engine.recorder_state().recording() {
            return;
        }
        let Ok((document, actions)) = self.receive.lock().unwrap_or_else(PoisonError::into_inner).try_recv() else {
            return;
        };
        if engine.document() != document {
            return;
        }
        let by = session::Author {
            person: session::PersonId(0),
            device: session::DeviceId(0x726576696577),
        };
        for action in actions {
            let _ = engine.run(actions::Request {
                by,
                action: actions::Action::Comments(action),
            });
        }
    }
}
