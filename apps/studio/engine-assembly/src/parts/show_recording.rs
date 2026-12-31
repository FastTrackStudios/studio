//! A whole show recorded: [`recorder::show`] runs beside the graph in the
//! device's callback, and here it's begun, looked at from the loop
//! [`Engine::link_tick`] runs on, and ended; and one recorded is made a
//! song of ([`Engine::import_show`]).

use crate::*;

use recorder::show::{ShowRecorder, ShowStart, read_show};
use show_recording::{Context, FOLDER, LEAST_MINUTES, ShowRecordingAction, ShowRecordingError, ShowRecordingNow, Step};
use std::time::{Duration, Instant};

/// How often the disk is asked how much is left while a show is recorded.
const ASK_THE_DISK: Duration = Duration::from_secs(30);
/// The show's log in its recording's folder.
const LOG: &str = "show.showlog";

pub(crate) struct ShowRecordingHere {
    recorder: ShowRecorder,
    about: Mutex<About>,
}

#[derive(Default)]
struct About {
    /// Beside the setlists.
    folder: Option<PathBuf>,
    /// Begun by show mode, which ends it.
    by_show: bool,
    /// The log begun for it, which ends with it.
    own_log: bool,
    log: Option<PathBuf>,
    trouble: Option<String>,
    last: Option<PathBuf>,
    asked: Option<Instant>,
    said_full: bool,
}

impl ShowRecordingHere {
    pub(crate) fn over(recorder: ShowRecorder) -> ShowRecordingHere {
        ShowRecordingHere {
            recorder,
            about: Mutex::default(),
        }
    }

    pub(crate) fn keep_in(&self, folder: Option<PathBuf>) {
        self.about().folder = folder;
    }

    pub(crate) fn rolls(&self) -> bool {
        self.recorder.rolling().is_some()
    }

    fn about(&self) -> std::sync::MutexGuard<'_, About> {
        self.about.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn file(why: &recorder::RecorderError) -> ShowRecordingError {
    match why {
        recorder::RecorderError::Create { path, why } => ShowRecordingError::File {
            path: path.clone(),
            why: why.clone(),
        },
        other => ShowRecordingError::File {
            path: String::new(),
            why: other.to_string(),
        },
    }
}

impl Engine {
    pub(crate) fn run_show_recording(
        &self,
        action: &actions::Action,
        by: session::Author,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        match action {
            Action::ShowRecording(action) => self
                .do_show_recording(action, by)
                .map(|()| None)
                .map_err(actions::Refusal::ShowRecording),
            Action::Read(ReadAction::GetShowRecording) => {
                let now = serde_json::to_value(self.show_recording());
                Ok(Some(now.expect("our own values serialize")))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// `action` on the show's recording, asked for by `by`.
    ///
    /// # Errors
    /// It isn't done now: why.
    pub fn do_show_recording(&self, action: &ShowRecordingAction, by: session::Author) -> Result<(), ShowRecordingError> {
        let settings = self.device_settings().show_recording;
        let rolling = self.show_recording.recorder.rolling().map(|rolling| rolling.folder);
        let step = settings.apply(
            action,
            Context {
                rolling: rolling.as_deref(),
                playing: self.heard_now().playing,
                inputs: self.shows_inputs(),
                minutes_left: self.show_minutes_left(&settings),
            },
        )?;
        match step {
            Step::Start { folder } => self.start_show_recording(folder.as_deref().map(Path::new), &settings),
            Step::Stop => self.stop_show_recording(),
            Step::Keep(settings) => {
                let kept = self.change_settings(device_settings::DeviceAction::ShowRecording(settings));
                kept.map(|_| ()).map_err(|why| ShowRecordingError::File {
                    path: "the device's settings".into(),
                    why: why.to_string(),
                })
            }
            Step::Mark { name, color } => {
                self.drop_marker(name.unwrap_or_else(|| "Marker".into()), color, by);
                Ok(())
            }
        }
    }

    /// What is recorded, what goes on, and how long the disk lasts.
    pub fn show_recording(&self) -> ShowRecordingNow {
        let settings = self.device_settings().show_recording;
        let minutes_left = self.show_minutes_left(&settings);
        let about = self.show_recording.about();
        ShowRecordingNow {
            rolling: self.show_recording.recorder.rolling(),
            minutes_left,
            trouble: about.trouble.clone(),
            last: about.last.as_ref().map(|folder| folder.display().to_string()),
            settings,
        }
    }

    /// How many inputs the sound card has open.
    fn shows_inputs(&self) -> u16 {
        match self.physical_input_names().len() {
            0 => self.config.inputs,
            inputs => u16::try_from(inputs).unwrap_or(u16::MAX),
        }
    }

    /// Where shows are recorded: beside the setlists.
    fn show_minutes_left(&self, settings: &show_recording::ShowRecordingSettings) -> Option<u64> {
        let folder = self.show_recording.about().folder.clone()?;
        let left = crate::parts::recording::available_bytes(&folder)?;
        let depth = crate::parts::recording::depth_of(&self.device_settings().recording);
        let seconds = recording::take_seconds_left(left, self.config.rate.hz(), settings.channels(self.shows_inputs()), depth)?;
        Some(seconds / 60)
    }

    fn start_show_recording(
        &self,
        folder: Option<&Path>,
        settings: &show_recording::ShowRecordingSettings,
    ) -> Result<(), ShowRecordingError> {
        let folder = folder
            .map(Path::to_owned)
            .or_else(|| self.show_recording.about().folder.clone())
            .ok_or(ShowRecordingError::NoFolder)?;
        let device = self.device_settings();
        let names = self.input_names();
        let inputs = settings.inputs_of(self.shows_inputs()).into_iter().map(|channel| {
            let name = names.get(usize::from(channel)).cloned();
            (channel, name.unwrap_or_else(|| format!("Input {}", channel + 1)))
        });
        let set = self.set_name().unwrap_or_default();
        // What happens in it is written down with it.
        let own_log = self.show_log_file().is_none()
            && self
                .start_show_log(None)
                .or_else(|_| self.start_show_log(Some(&folder.join("Logs"))))
                .is_ok();
        let log = self.show_log_file();
        let title = crate::parts::show_log::in_a_file(if set.is_empty() { "Show" } else { &set });
        let when = jiff::Zoned::now().strftime("%Y-%m-%d").to_string();
        let started = self.show_recording.recorder.start(
            ShowStart {
                folder: &folder,
                name: format!("{when} {title}").trim(),
                set,
                began: jiff::Timestamp::now().as_millisecond(),
                log: log.as_ref().map(|log| log.display().to_string()),
                inputs: inputs.collect(),
                prints: settings.prints.clone(),
                depth: crate::parts::recording::depth_of(&device.recording),
            },
            Instant::now(),
        );
        let made = started.map_err(|why| {
            if own_log {
                let _ = self.stop_show_log();
            }
            file(&why)
        })?;
        let mut about = self.show_recording.about();
        *about = About {
            folder: about.folder.take(),
            log,
            own_log,
            last: Some(made),
            asked: Some(Instant::now()),
            ..About::default()
        };
        Ok(())
    }

    /// End it, every file whole.
    ///
    /// # Errors
    /// None goes on, or its files hold only what could be written.
    fn stop_show_recording(&self) -> Result<(), ShowRecordingError> {
        let ended = self.show_recording.recorder.stop().ok_or(ShowRecordingError::NotRolling)?;
        self.show_recording_over();
        ended.map(|_| ()).map_err(|why| {
            let why = file(&why);
            self.show_recording.about().trouble = Some(why.to_string());
            why
        })
    }

    /// What's left to do once one ended: its log beside its files, so the
    /// folder is all there is to take along.
    fn show_recording_over(&self) {
        let (own_log, log, folder) = {
            let mut about = self.show_recording.about();
            about.by_show = false;
            (std::mem::take(&mut about.own_log), about.log.take(), about.last.clone())
        };
        // The set's log goes on as long as the set does.
        if own_log && self.set_name().is_none() {
            // Ended by hand meanwhile: it's whole then.
            let _ = self.stop_show_log();
        }
        self.catch_up_show_log();
        if let (Some(log), Some(folder)) = (log, folder)
            && let Err(why) = std::fs::copy(&log, folder.join(LOG))
        {
            tracing::warn!(%why, log = %log.display(), "the show's log stays where it is");
        }
    }

    /// Show mode is entered: a recording begins with it, when it's to.
    pub(crate) fn show_recording_with_show(&self) {
        if !self.device_settings().show_recording.with_show || self.show_recording.rolls() {
            return;
        }
        match self.do_show_recording(&ShowRecordingAction::StartShowRecording { folder: None }, session::Author::LOCAL) {
            Ok(()) => self.show_recording.about().by_show = true,
            Err(why) => {
                tracing::error!(%why, "this show isn't recorded");
                self.tell(format!("This show isn't recorded: {why}."));
                self.show_recording.about().trouble = Some(why.to_string());
            }
        }
    }

    /// Show mode is left: the recording it began ends.
    pub(crate) fn show_recording_after_show(&self) {
        if self.show_recording.about().by_show
            && let Err(why) = self.stop_show_recording()
        {
            tracing::error!(%why, "the show's recording didn't end whole");
            self.tell(format!("The show's recording: {why}."));
        }
    }

    /// The recording looked at, a few times in a block's length.
    pub(crate) fn watch_show_recording(&self) {
        let here = &self.show_recording;
        if !here.rolls() {
            return;
        }
        if let Some(why) = here.recorder.look(self.device_status().lost, Instant::now()) {
            tracing::error!(%why, "the show's recording ended by itself");
            self.tell(format!("The show's recording ended: {why}."));
            here.about().trouble = Some(why);
            self.show_recording_over();
            return;
        }
        let ask = {
            let mut about = here.about();
            let ask = !about.said_full && about.asked.is_none_or(|asked| asked.elapsed() > ASK_THE_DISK);
            if ask {
                about.asked = Some(Instant::now());
            }
            ask
        };
        let left = ask
            .then(|| self.show_minutes_left(&self.device_settings().show_recording))
            .flatten();
        if let Some(minutes) = left.filter(|minutes| *minutes < LEAST_MINUTES) {
            here.about().said_full = true;
            self.tell(format!("The disk has room for {minutes} more minutes of this show's recording."));
        }
    }

    /// `name` put where what is heard now was played: in the show's log, and
    /// in the song open unless show mode has it locked.
    fn drop_marker(&self, name: String, color: Option<u32>, by: session::Author) {
        let heard = self.heard_now();
        let graph = self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.latency();
        let later = u64::from(self.device_status().latency.output_frames.saturating_add(graph));
        let marks = self.project.state().marks;
        let taken = marks
            .markers()
            .iter()
            .map(|marker| marker.id.0)
            .chain(marks.regions().iter().map(|region| region.id.0));
        let id = marker::MarkId(taken.max().map_or(1, |most| most + 1));
        self.say_in_log_at(
            self.device_frame().saturating_sub(later),
            show_log::Kind::Marker {
                id: id.0,
                name: name.clone(),
            },
        );
        // A song that plays out isn't the one open any more.
        if !heard.playing || heard.plays_out || self.show_mode().mode.is_show() {
            return;
        }
        use transport::Transport as _;
        let behind = later as f64 / f64::from(self.config.rate.hz()) * self.transport.sent().play_rate;
        let marker = marker::Marker {
            color,
            ..marker::Marker::new(id, (heard.seconds - behind).max(0.0), name)
        };
        let added = self.run(actions::Request {
            by,
            action: marker::MarkerAction::AddMarker { marker }.into(),
        });
        if let Err(why) = added {
            tracing::warn!(%why, "the marker is only in the show's log");
        }
    }

    /// The show recorded in `from` made a new song at `to`: its files on
    /// tracks where they were recorded (played from where they are), its
    /// songs, sections and tempo as they were played, and its markers.
    ///
    /// # Errors
    /// There's no show there, or `to` holds a song.
    pub fn import_show(&self, from: &Path, to: &Path) -> Result<project_file::ImportReport, OpenError> {
        let unread = |why: String| OpenError::ShowUnread {
            path: from.display().to_string(),
            why,
        };
        let from = &std::path::absolute(from).map_err(|why| unread(why.to_string()))?;
        let show = read_show(from).map_err(|why| unread(why.to_string()))?;
        let mut not_carried = Vec::new();
        let beside = from.join(LOG);
        let log = if beside.is_file() {
            Some(beside)
        } else {
            show.log.as_ref().map(PathBuf::from)
        };
        let lines = match log.map(|log| show_log_file::read(&log)) {
            Some(Ok(read)) => read.lines,
            missing => {
                not_carried.push(project_file::NotCarriedNote {
                    place: from.display().to_string(),
                    what: "log".into(),
                    said: match missing {
                        Some(Err(why)) => format!("the songs, sections and tempo: the show's log doesn't read ({why})"),
                        _ => "the songs, sections and tempo: the show has no log".into(),
                    },
                });
                Vec::new()
            }
        };
        let steps = show_recording_import::laid_out(&show, &lines, from);
        project::ProjectState::default().apply_all(&steps)?;
        self.leave_song()?;
        let actions = steps.len();
        let file = self.new_song_of(to, || steps)?;
        Ok(project_file::ImportReport {
            format: "show_recording".into(),
            title: show.set,
            folder: to.display().to_string(),
            file: file.display().to_string(),
            actions: u32::try_from(actions).unwrap_or(u32::MAX),
            not_carried,
            ..project_file::ImportReport::default()
        })
    }
}
