//! The show log: a set that plays is written down as it goes, a file a
//! show beside the setlists. What goes in it is [`show_log`]'s; here the
//! engine is looked at, from the loop [`Engine::link_tick`] runs on, and
//! the lines are handed to the file's own thread. Nothing of it is on the
//! audio thread.

use crate::*;

use ::show_log::{
    Bar, Kind, Line, ReadBack, ShowLog, ShowLogAction, ShowLogError, Tempo,
    report::{ShowReport, report},
    watch::{Section, Seen, Watch},
};
use show_log_file::ShowLogFile;

/// The same edit again within this long is one drag, said once.
const ONE_DRAG_MS: i64 = 1_000;

/// The log and what it was last told.
#[derive(Default)]
pub(crate) struct ShowLogging {
    /// Where logs go: beside the setlists.
    folder: Option<PathBuf>,
    file: Option<ShowLogFile>,
    last: Option<PathBuf>,
    /// Stopped by hand, or couldn't be written: the set open isn't logged
    /// again by itself.
    quiet: bool,
    watch: Watch,
    /// The song heard, by its entry, and its title.
    title: Option<(setlist::EntryId, String)>,
    counted: engine_readings::Health,
    short: u64,
    reads: u64,
    /// The last edit said, by whom, and when.
    edited: Option<(String, String, i64)>,
}

/// Milliseconds since 1970, UTC.
fn wall() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// `name` as part of a file's.
pub(crate) fn in_a_file(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|letter| {
            if letter.is_alphanumeric() || " -_".contains(letter) {
                letter
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    plain.trim().to_owned()
}

fn by_whom(by: session::Author) -> String {
    match by {
        session::Author::LOCAL => String::new(),
        by => format!("{:x}/{:x}", by.person.0, by.device.0),
    }
}

impl ShowLogging {
    pub(crate) fn keep_in(&mut self, folder: Option<PathBuf>) {
        self.folder = folder;
    }

    fn say(&mut self, frame: u64, kind: Kind) {
        if let Some(file) = &mut self.file {
            file.say(Line { frame, wall: wall(), kind });
        }
    }

    fn end(&mut self, frame: u64) {
        if let Some(file) = self.file.take() {
            self.last = Some(file.path().to_owned());
            file.end(frame, wall());
        }
    }

    /// The log being written, the last one of this run, or the newest there
    /// is.
    fn path(&self) -> Option<PathBuf> {
        let newest = || {
            let logs = std::fs::read_dir(self.folder.as_ref()?).ok()?.flatten();
            let logs = logs.filter(|file| file.path().extension().is_some_and(|extension| extension == "showlog"));
            let newest = logs.max_by_key(|file| file.metadata().and_then(|about| about.modified()).ok())?;
            Some(newest.path())
        };
        let open = self.file.as_ref().map(|file| file.path().to_owned());
        open.or_else(|| self.last.clone()).or_else(newest)
    }
}

impl Engine {
    fn show_logging(&self) -> std::sync::MutexGuard<'_, ShowLogging> {
        self.show_log.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn run_show_log(&self, action: &actions::Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            Action::ShowLog(ShowLogAction::StartLog { folder }) => self.start_show_log(folder.as_deref().map(Path::new)).map(|()| None),
            Action::ShowLog(ShowLogAction::StopLog) => self.stop_show_log().map(|()| None),
            Action::Read(ReadAction::GetShowLog { from_line }) => self.show_log(*from_line).map(|log| answer(serde_json::to_value(log))),
            Action::Read(ReadAction::GetShowReport) => self.show_report().map(|report| answer(serde_json::to_value(report))),
            _ => unreachable!("routed here by `run`"),
        }
        .map_err(actions::Refusal::ShowLog)
    }

    /// Write what happens from now on down, in `folder` or beside the
    /// setlists.
    ///
    /// # Errors
    /// It's written already, nobody said where, or the file can't be made.
    pub fn start_show_log(&self, folder: Option<&Path>) -> Result<(), ShowLogError> {
        let set = self.set_name();
        let mut logging = self.show_logging();
        if let Some(file) = &logging.file {
            return Err(ShowLogError::AlreadyLogging {
                file: file.path().display().to_string(),
            });
        }
        let folder = folder
            .map(Path::to_owned)
            .or_else(|| logging.folder.clone())
            .ok_or(ShowLogError::NoFolder)?;
        let when = jiff::Zoned::now().strftime("%Y-%m-%d %H-%M").to_string();
        let name = format!("{when} {}", in_a_file(set.as_deref().unwrap_or("Show")));
        logging.file = Some(ShowLogFile::create(&folder, name.trim())?);
        logging.watch = Watch::default();
        logging.title = None;
        logging.edited = None;
        logging.quiet = false;
        self.health_since(&mut logging);
        logging.say(
            self.device_frame(),
            Kind::Set {
                name: set.unwrap_or_default(),
            },
        );
        Ok(())
    }

    /// The log ended: whole, and on the disk.
    ///
    /// # Errors
    /// None is being written.
    pub fn stop_show_log(&self) -> Result<(), ShowLogError> {
        let frame = self.device_frame();
        let mut logging = self.show_logging();
        if logging.file.is_none() {
            return Err(ShowLogError::NotLogging);
        }
        logging.end(frame);
        logging.quiet = true;
        Ok(())
    }

    /// The engine's clock, frames.
    pub(crate) fn device_frame(&self) -> u64 {
        use transport::Transport as _;
        self.transport.now()
    }

    pub(crate) fn set_name(&self) -> Option<String> {
        use setlist::SetPerformer as _;
        let set = self.set()?;
        let open = set.performer.performance()?.setlist;
        Some(set.performer.set_name().unwrap_or(open.0))
    }

    /// The log's lines from line `from_line` on.
    ///
    /// # Errors
    /// There's no log, or it can't be read.
    pub fn show_log(&self, from_line: u32) -> Result<ShowLog, ShowLogError> {
        let (on, path, read) = self.read_log()?;
        let next = u32::try_from(read.lines.len()).unwrap_or(u32::MAX);
        Ok(ShowLog {
            on,
            file: path.display().to_string(),
            lines: read.lines.into_iter().skip(from_line as usize).collect(),
            next,
        })
    }

    /// What the show came to: the one going on, or the last there was.
    ///
    /// # Errors
    /// There's no log, or it can't be read.
    pub fn show_report(&self) -> Result<ShowReport, ShowLogError> {
        Ok(report(&self.read_log()?.2.lines))
    }

    fn read_log(&self) -> Result<(bool, PathBuf, ReadBack), ShowLogError> {
        let (on, path) = {
            let logging = self.show_logging();
            (logging.file.is_some(), logging.path().ok_or(ShowLogError::NotLogging)?)
        };
        let read = show_log_file::read(&path)?;
        Ok((on, path, read))
    }

    /// `kind` said of now, while the show is logged.
    pub(crate) fn say_in_log(&self, kind: Kind) {
        self.say_in_log_at(self.device_frame(), kind);
    }

    /// `kind` said of `frame` of the engine's clock, while the show is logged.
    pub(crate) fn say_in_log_at(&self, frame: u64, kind: Kind) {
        self.show_logging().say(frame, kind);
    }

    /// The log being written, all of it so far in its file (or two seconds
    /// gone by).
    pub(crate) fn catch_up_show_log(&self) {
        if let Some(file) = &self.show_logging().file {
            file.catch_up(std::time::Duration::from_secs(2));
        }
    }

    /// The file of the log being written.
    pub(crate) fn show_log_file(&self) -> Option<PathBuf> {
        self.show_logging().file.as_ref().map(|file| file.path().to_owned())
    }

    /// `name` done by `by`, or refused: a drag's edits are one line.
    pub(crate) fn log_action(&self, name: &str, by: session::Author, refused: Option<&actions::Refusal>, edit: bool) {
        let mut logging = self.show_logging();
        if logging.file.is_none() {
            return;
        }
        let by = by_whom(by);
        if edit && refused.is_none() {
            let now = wall();
            let again = logging
                .edited
                .as_ref()
                .is_some_and(|(last, whose, when)| (last.as_str(), whose) == (name, &by) && now - when < ONE_DRAG_MS);
            logging.edited = Some((name.to_owned(), by.clone(), now));
            if again {
                return;
            }
        }
        logging.say(
            self.device_frame(),
            Kind::Action {
                name: name.to_owned(),
                by,
                refused: refused.map(ToString::to_string),
            },
        );
    }

    /// How the computer was since the last time this was asked.
    fn health_since(&self, logging: &mut ShowLogging) -> Option<Bar> {
        let workers = self.worker_reading();
        let (health, next) = logging.counted.read_with(&self.readings(), self.reading_device(), &workers);
        logging.counted = next;
        let short = self
            .guard
            .as_ref()
            .map_or(0, |guard| guard.counters.underruns.load(std::sync::atomic::Ordering::Relaxed));
        let reads = self.sampler_late_reads();
        let since = |now: u64, last: &mut u64| now.saturating_sub(std::mem::replace(last, now));
        let (short, reads) = (since(short, &mut logging.short), since(reads, &mut logging.reads));
        let health = health?;
        Some(Bar {
            load: (100.0 * health.mean_ms / health.budget_ms.max(f64::EPSILON)).round(),
            over: health.over_budget + short,
            late: health.xruns,
            waited: health.worker_waits,
            reads,
        })
    }

    /// The set looked at, a few times in a block's length: what changed is
    /// said. A set that starts to play starts its log, and one closed ends it.
    pub(crate) fn log_show(&self) {
        if self.set().is_none() {
            return;
        }
        let heard = self.heard_now();
        // The song that plays out isn't the project any more: what its
        // sections are isn't known, and it goes on as it was said to.
        if heard.plays_out {
            return;
        }
        let Some(performance) = heard.performance else {
            let mut logging = self.show_logging();
            logging.quiet = false;
            // A show being recorded goes on to its next set.
            if logging.title.is_some() && !self.show_recording.rolls() {
                logging.end(self.device_frame());
                logging.title = None;
            }
            return;
        };
        let wanted = {
            let logging = self.show_logging();
            logging.file.is_none() && !logging.quiet && logging.folder.is_some() && heard.playing
        };
        if wanted && let Err(why) = self.start_show_log(None) {
            tracing::error!(%why, "this show isn't logged");
            self.tell(format!("This show isn't logged: {why}."));
            self.show_logging().quiet = true;
        }
        let mut logging = self.show_logging();
        if logging.file.is_none() {
            return;
        }
        let entry = performance.current;
        if logging.title.as_ref().is_none_or(|(known, _)| *known != entry) {
            logging.title = Some((entry, self.song_title()));
        }
        let title = logging.title.as_ref().map(|(_, title)| title.clone()).unwrap_or_default();
        let status = self.device_status();
        let project = self.project.state();
        let at = project.tempo.bar_at(time::Seconds(heard.seconds));
        let bar = project.tempo.seconds_at_bar(tempo_map::BarPosition {
            beat: 1,
            fraction: 0.0,
            ..at
        });
        let meter = project.tempo.signature_at(bar);
        let seen = Seen {
            frame: self.device_frame(),
            rate: self.config.rate.hz(),
            song: (entry.0, &title),
            at: heard.seconds,
            speed: if heard.playing {
                use transport::Transport as _;
                self.transport.sent().play_rate
            } else {
                0.0
            },
            bar: at.bar.max(0) as u32,
            tempo: Tempo {
                bar: bar.0,
                bpm: project.tempo.tempo_at(time::Seconds(heard.seconds)),
                beats: meter.numerator,
                unit: meter.denominator,
            },
            lost: status.lost,
            gaps: self.dropouts(),
        };
        let mut watch = std::mem::take(&mut logging.watch);
        let sections = || {
            let sections = song_base::sections(&project.marks).into_iter();
            let section = |region: &marker::Region| Section {
                start: region.start,
                end: region.end,
                name: region.name.clone(),
            };
            sections.map(section).collect()
        };
        let new = watch.look(&seen, sections, || self.health_since(&mut logging));
        logging.watch = watch;
        for kind in new {
            logging.say(seen.frame, kind);
        }
    }
}
