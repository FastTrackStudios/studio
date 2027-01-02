//! Window-local view of the job board, device and song. Only the footer
//! subscribes to progress. Window descriptions use the same snapshot.
use crate::screen::Screen;
use dioxus::prelude::*;
use jobs::{Job, Jobs as _};

#[derive(Clone, Copy, Default)]
pub(crate) struct Status {
    /// The list over the bar, by a press alone: however bad the news, it
    /// would lie over what somebody is about to press.
    pub open: Signal<bool>,
    /// Where across the window it was last asked for, px: it opens over there.
    at: Signal<f64>,
    jobs: Signal<Vec<Job>>,
    /// Somebody listens: background work waits, and agents don't edit.
    listening: Signal<bool>,
    pub(crate) standstill: Signal<Option<String>>,
    device: Signal<Device>,
    /// The dropouts, and the samples read too late.
    counts: Signal<[Counted; 2]>,
    pub overload: Signal<Option<(track::TrackId, u32)>>,
    /// The recorded parts that play late while somebody plays live.
    pub late_parts: Signal<Vec<crate::late_parts::LatePart>>,
    pub read_until: Signal<Option<f64>>,
    pub saving: Signal<bool>,
    /// Who did what to the song ([`crate::steps`]), and whether it's listed.
    pub steps: Signal<crate::steps::Shown>,
    pub steps_open: Signal<bool>,
    /// The agents at work here.
    pub agents: Signal<Vec<crate::steps::AgentShown>>,
    /// The workflow an agent is in the middle of ([`crate::guided`]).
    pub guided: Signal<Option<crate::guided::Shown>>,
    /// Everyone's, beside them.
    pub everyones: Signal<crate::steps::Everyones>,
    pub save_error: Signal<Option<String>>,
    pub came_back: crate::came_back::Shown,
    /// Another copy of the song, looked at to be brought in.
    pub copy_merge: crate::copy_merge::Shown,
    /// A song file asked about: it's in another song's folder.
    pub own_song: Signal<Option<crate::own_song::Asked>>,
    /// The song joined from another app was closed there ([`crate::closed_there`]).
    pub closed_there: Signal<Option<crate::closed_there::Closed>>,
}

#[derive(Clone, Default, PartialEq, serde::Serialize)]
struct Device {
    recording_seconds_left: Option<u64>,
    lost: bool,
    /// A dropout, or a sample read too late, in the last minute.
    dropping: bool,
    /// The readings in a line: the list's, and what a script reads.
    text: String,
    readings: Vec<Reading>,
}

/// One of the bar's readings, and the room kept for it (px), so a number
/// that grows moves none of its neighbours.
#[derive(Clone, PartialEq, serde::Serialize)]
struct Reading {
    text: String,
    room: u16,
    /// In a window too narrow for the others too: whether the song's saved.
    stays: bool,
    /// Grown in the last minute: in amber.
    warns: bool,
}

impl Reading {
    fn new(text: impl Into<String>, room: u16) -> Reading {
        Reading {
            text: text.into(),
            room,
            stays: false,
            warns: false,
        }
    }

    fn saved(text: &str) -> Reading {
        Reading {
            stays: true,
            ..Reading::new(text, SAVED_ROOM)
        }
    }
}

/// [`Reading::room`]: "CPU 100%", "999 dropouts", "Unsaved" at the bar's size.
const LOAD_ROOM: u16 = 62;
const DROPOUTS_ROOM: u16 = 86;
const SAVED_ROOM: u16 = 52;

/// How long a count that grew stands out, seconds.
const FRESH: i64 = 60;

/// A count the engine never takes back, and when it was seen to grow: what
/// goes wrong now is told from what did an hour ago.
#[derive(Clone, Copy, Default)]
struct Counted {
    /// None until it's first looked at: what was counted by then is old.
    seen: Option<u64>,
    grew: Option<i64>,
}

impl Counted {
    /// It's `count` at `now`, seconds. A smaller one is another engine's.
    fn at(self, count: u64, now: i64) -> Counted {
        let grew = match self.seen {
            Some(seen) if count > seen => Some(now),
            Some(seen) if count == seen => self.grew,
            _ => None,
        };
        Counted { seen: Some(count), grew }
    }

    fn fresh(self, now: i64) -> bool {
        self.grew.is_some_and(|grew| now - grew < FRESH)
    }
}

impl Status {
    /// The work the bar shows, when it can be stopped.
    pub(crate) fn stoppable(&self) -> Option<Job> {
        stoppable(&self.jobs.peek()).cloned()
    }

    /// The device as a test has it: its load, its dropouts, and the drive's
    /// time left (told while a track is armed).
    #[cfg(test)]
    pub(crate) fn show_device(mut self, load: u16, dropouts: usize, recording_seconds_left: Option<u64>) {
        self.device.set(Device {
            recording_seconds_left,
            readings: vec![
                Reading::new("48000 Hz · 256 frames", 0),
                Reading::new(format!("CPU {load}%"), LOAD_ROOM),
                Reading::new(dropouts_word(dropouts as u64), DROPOUTS_ROOM),
                Reading::saved("Saved"),
            ],
            ..Device::default()
        });
    }

    /// The device's dropouts as they're counted at `now`, seconds.
    #[cfg(test)]
    pub(crate) fn show_dropouts(mut self, dropouts: u64, now: i64) {
        let (reading, dropping) = self.count_drops(dropouts, 0, now);
        self.device.set(Device {
            dropping,
            readings: vec![reading],
            ..Device::default()
        });
    }

    /// The bar's dropouts, `late_reads` samples having been read too late
    /// by `now` (seconds), and whether either has just grown.
    fn count_drops(mut self, dropouts: u64, late_reads: u64, now: i64) -> (Reading, bool) {
        let [dropped, late] = *self.counts.peek();
        let (dropped, late) = (dropped.at(dropouts, now), late.at(late_reads, now));
        self.counts.set([dropped, late]);
        let reading = Reading {
            warns: dropped.fresh(now),
            ..Reading::new(dropouts_word(dropouts), DROPOUTS_ROOM)
        };
        (reading, dropped.fresh(now) || late.fresh(now))
    }

    /// Whether the title bar's audio icon warns, as the bar here does.
    pub(crate) fn dropping(&self) -> bool {
        self.device.peek().dropping
    }

    /// The steps as they are now, and how old: to ten seconds, so the
    /// line's drawn again only when it reads otherwise.
    fn sample_steps(mut self, screen: &Screen) {
        let studio = screen.platform.studio.borrow();
        if *self.steps_open.peek() && self.everyones.peek().looked_at {
            let at = Some(studio.version());
            if self.everyones.peek().at != at {
                let steps = studio.everyones_steps();
                let others: std::collections::BTreeSet<u64> =
                    steps.iter().filter(|step| !step.yours).map(|step| step.step.author).collect();
                let who = others.into_iter().filter_map(|peer| Some((peer, studio.name_of(peer)?))).collect();
                let mut everyones = self.everyones.write();
                everyones.at = at;
                everyones.steps = steps;
                everyones.who = who;
            }
        }
        let now = studio.clock() / 10 * 10;
        let lines = studio.steps();
        let shown = self.steps.peek();
        if shown.lines == lines && (lines.is_empty() || shown.now == now) {
            return;
        }
        drop(shown);
        let lines = lines.to_vec();
        self.steps.set(crate::steps::Shown { lines, now });
    }

    pub fn sample(mut self, screen: &Screen, slow: bool) {
        self.sample_steps(screen);
        let agents = screen.agents_shown();
        if *self.agents.peek() != agents {
            self.agents.set(agents);
        }
        if slow {
            let guided = crate::guided::here(screen);
            if *self.guided.peek() != guided {
                self.guided.set(guided);
            }
        }
        let Some(hub) = &screen.platform.hub else { return };
        let engine = hub.borrow().engine().clone();
        let jobs = engine.jobs.list();
        let warning = engine.sound_warning(&jobs);
        if *self.standstill.peek() != warning {
            self.standstill.set(warning);
        }
        if *self.jobs.peek() != jobs {
            self.jobs.set(jobs);
        }
        let listening = engine.show_mode().listening.is_some();
        if *self.listening.peek() != listening {
            self.listening.set(listening);
        }
        if !slow {
            return;
        }
        // While the mix is being changed, what was said last stays.
        if let Ok(late) = engine.parts_late() {
            let now = crate::late_parts::of_the_song(&screen.project.peek(), &late, engine.config.rate.hz());
            if *self.late_parts.peek() != now {
                self.late_parts.set(now);
            }
        }
        let status = engine.device_status();
        let mut parts = Vec::new();
        if let Some(config) = status.config {
            parts.push(Reading::new(format!("{} Hz · {} frames", config.rate.hz(), config.block_frames), 0));
        }
        if let Some(cpu) = engine.audio_load() {
            parts.push(Reading::new(format!("CPU {cpu:.0}%"), LOAD_ROOM));
        }
        let dropouts = engine.dropouts();
        let clock = screen.platform.studio.borrow().clock();
        let (dropped, dropping) = self.count_drops(dropouts, engine.sampler_late_reads(), clock);
        parts.push(dropped);
        tracing::trace!(target:"studio::device_clock",frames=status.frames,late=status.xruns,dropouts,playing=screen.transport.peek().playing,guard=engine.device_settings().render_ahead.on,"device clock");
        let waiting = engine.saving_for();
        if screen.slow_save() || waiting.is_some_and(|age| age.as_secs() >= 3) {
            parts.push(Reading::saved("Saving… Waiting for the drive"));
        } else if *self.saving.peek() || waiting.is_some() {
            parts.push(Reading::saved("Saving…"));
        } else if let Some(saved) = engine.song_saved() {
            let kept = saved && screen.unwritten.peek().is_none() && self.save_error.peek().is_none();
            // "Unsaved changes from …" is in the bar already, with the way back.
            let told = self.came_back.said.peek().as_ref().is_some_and(|back| back.unsaved.is_some());
            if kept || !told {
                parts.push(Reading::saved(if kept { "Saved" } else { "Unsaved" }));
            }
        }
        let now = Device {
            recording_seconds_left: engine.recording_seconds_left(),
            lost: status.lost || matches!(engine.device_name().as_str(), "" | "offline"),
            dropping,
            text: parts
                .iter()
                .map(|reading| reading.text.as_str())
                .collect::<Vec<_>>()
                .join("   ·   "),
            readings: parts,
        };
        if *self.device.peek() != now {
            self.device.set(now);
        }
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The device's dropouts, wherever they're said.
pub(crate) fn dropouts_word(n: u64) -> String {
    count(n as usize, "dropout", "dropouts")
}

/// Whether `job` stands still while somebody listens: what can be stopped
/// asks for its turn, and says so itself when that's all it does.
fn waits(job: &Job, listening: bool) -> bool {
    listening && job.cancellable && !job.cancelled && !job.label.starts_with("Waiting")
}

fn job_text(job: &Job) -> String {
    if job.cancelled {
        return format!("Stopping {}", job.label);
    }
    if job.total == 0 {
        return job.label.clone();
    }
    if job.label == "Loading waveforms" {
        return format!("Waveforms {} of {}", job.done, job.total);
    }
    if job.label == studio_engine::LOADING_AUDIO {
        return format!("{} {} of {}", job.label, job.done, job.total);
    }
    format!("{}  {:.0}%", job.label, 100. * job.done as f64 / job.total as f64)
}

fn measurement(jobs: &[Job]) -> Option<&Job> {
    jobs.iter()
        .rev()
        .find(|job| matches!(job.label.as_str(), "Analysing audio" | "Measuring loudness"))
}

/// The work the bar shows, the newest, and how many more there are.
fn shown(jobs: &[Job]) -> Option<(&Job, usize)> {
    if let Some(job) = measurement(jobs) {
        return Some((job, 0));
    }
    // Each uncached file also has its own cancel button inside the list.
    let batch = jobs.iter().any(|j| j.label == "Loading waveforms");
    let mut visible = jobs.iter().rev().filter(|j| !batch || !j.label.starts_with(PEAKS));
    let job = visible.next()?;
    Some((job, visible.count()))
}

/// What a recording's waveform is called while it's read.
const PEAKS: &str = "Peaks for ";

/// The newest work and how many more there are; empty with none.
fn newest(jobs: &[Job]) -> String {
    match shown(jobs) {
        None => String::new(),
        Some((job, 0)) => job_text(job),
        Some((job, more)) => format!("{}   +{more}", job_text(job)),
    }
}

/// The work the bar shows, when it's one a person asked for and can stop.
fn stoppable(jobs: &[Job]) -> Option<&Job> {
    let (job, _) = shown(jobs)?;
    (job.cancellable && !job.cancelled && !job.label.starts_with(PEAKS)).then_some(job)
}

#[derive(Default, Clone, PartialEq, serde::Serialize)]
struct Notices {
    lost: bool,
    following: bool,
    /// The line that answers the last press is shown on a stage too.
    save_refused: bool,
    urgent: Vec<String>,
    other: Vec<String>,
}

/// What can't wait, in a word or two: in amber, on a phone too.
pub(crate) fn urgent_message(message: &str) -> Option<&'static str> {
    if message.starts_with("Recording stopped") {
        Some("Recording stopped")
    } else if message.contains("couldn't be saved") || message.contains("wasn't kept") {
        Some("Changes not saved")
    } else if [
        studio_engine::NOT_OF_THE_SONG,
        studio_engine::NOT_IN_THE_SONG,
        studio_engine::CAME_LATE,
        studio_engine::NOT_THERE_IN_TIME,
    ]
    .iter()
    .any(|begins| message.starts_with(begins))
    {
        Some("Changes not taken")
    } else if message.starts_with(studio_engine::ANOTHER_SONG_IN_IT) {
        Some("Two songs mixed")
    } else {
        None
    }
}

fn notices(screen: &Screen) -> Notices {
    let mut list = Notices {
        lost: screen.status.device.read().lost,
        following: screen.link.read().lock.is_some() && !screen.link.read().detached,
        ..Default::default()
    };
    if let Some(standstill) = screen.status.standstill.read().as_ref() {
        list.urgent.push(standstill.clone());
    }
    if screen
        .status
        .device
        .read()
        .recording_seconds_left
        .is_some_and(|seconds| seconds < 300)
    {
        list.urgent.push("Recording drive almost full".into());
    }
    if list.lost {
        list.urgent.push("No audio device".into());
    }
    if screen.unwritten.read().is_some() {
        list.urgent.push("Edits not saved".into());
    }
    if screen.status.save_error.read().is_some() {
        list.urgent.push("Save failed".into());
    }
    if let Some(told) = screen.told.read().as_deref() {
        match urgent_message(told) {
            Some(short) => list.urgent.push(short.into()),
            None => list.other.push("Song notice".into()),
        }
    }
    if let Some(finding) = crate::missing_media::current(screen) {
        let n = finding.missing.len();
        if n > 0 {
            list.other.push(count(n, "file missing", "files missing"));
        } else if !finding.found.is_empty() {
            list.other.push(count(finding.found.len(), "file found", "files found"));
        }
    }
    if *screen.status.listening.read() {
        list.other.push("Listening".into());
    }
    let off = screen.effects_not_running.read().iter().map(|one| one.on.len()).sum();
    if off > 0 {
        list.other.push(count(off, "effect off", "effects off"));
    }
    let late = screen.status.late_parts.read().len();
    if late > 0 {
        list.other.push(count(late, "recorded part late", "recorded parts late"));
    }
    let skipped = screen.not_imported.read().len();
    if skipped > 0 {
        list.other.push(format!("{skipped} not imported"));
    }
    if let Some(why) = screen.refused.read().as_deref() {
        if why.starts_with("Save failed:") {
            list.save_refused = true;
            list.urgent.push("Save failed".into());
        } else if cfg!(feature = "phone") && why != "Locked" {
            // A phone has no other place that says so: a press that did nothing.
            list.save_refused = true;
            list.urgent.insert(0, why.into());
        } else {
            // The answer to the last press, before what was so already.
            list.other.insert(0, why.into());
        }
    }
    if let Some(kept) = screen.kept.read().as_ref() {
        if cfg!(feature = "phone") {
            list.save_refused = true;
            list.urgent.insert(0, kept.clone());
        } else {
            list.other.insert(0, kept.clone());
        }
    }
    if let Some((track, _)) = *screen.status.overload.read()
        && screen.project.read().tracks.get(track).is_some()
        && studio_engine::freeze::frozen(&screen.project.read(), track).is_none()
    {
        list.other.push("High effect load".into());
    }
    if list.following {
        list.other.push("Following".into());
    }
    list
}

pub(crate) fn describe(screen: &Screen) -> serde_json::Value {
    serde_json::json!({
        "jobs": &*screen.status.jobs.peek(), "device": &*screen.status.device.peek(),
        "notices":notices(screen), "missing_media":crate::missing_media::current(screen),
        "effects_off":screen.effects_not_running.peek().iter().map(crate::effects_not_running::row).collect::<Vec<_>>(),
        "not_imported":&**screen.not_imported.peek(), "unwritten":&*screen.unwritten.peek(),
        "came_back":&*screen.status.came_back.said.peek(),
        "message":&*screen.told.peek(),"refused":&*screen.refused.peek(),"kept":&*screen.kept.peek(),"saving":*screen.status.saving.peek(),"save_error":&*screen.status.save_error.peek(),
        "overload":&*screen.status.overload.peek(),"late_parts":&*screen.status.late_parts.peek()
    })
}

#[component]
fn JobsList() -> Element {
    let screen: Screen = use_context();
    let jobs = (screen.status.jobs)();
    let listening = (screen.status.listening)();
    rsx! {
        for job in jobs.into_iter().rev(){
            div{key:"{job.id.0}",style:"flex:none;display:flex;align-items:center;gap:8px;padding:5px 12px;",
                span{style:"flex:1;min-width:0;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;",title:"{job.label}",
                    if waits(&job, listening) { "Waits while you listen · " }
                    "{job_text(&job)}"
                }
                if job.cancellable&&!job.cancelled{
                    button{"data-testid":"cancel-job-{job.id.0}",style:"padding:4px 8px;color:inherit;",onclick:{
                        let screen=screen.clone();
                        move |_|screen.run_action(actions::Action::Jobs(jobs::JobsAction::CancelJob{id:job.id}))
                    },"Cancel"}
                }
            }
        }
    }
}

/// Somebody listens, or no more: the one press that says so.
#[component]
fn ListeningHere() -> Element {
    let screen: Screen = use_context();
    let on = (screen.status.listening)();
    // A window with no engine of its own has nothing to hold.
    let Some(hub) = screen.platform.hub.clone() else { return rsx! {} };
    let said = if on {
        "Listening · renders wait, agents don't edit"
    } else {
        "Keep the sound undisturbed while I listen"
    };
    rsx! {
        button {
            "data-testid": "status-listening",
            aria_pressed: on,
            title: "Renders, measurements and agents' edits wait while this is on. Playing and your own edits go on.",
            style: "flex:none; display:flex; align-items:center; justify-content:space-between; gap:8px; padding:5px 12px; \
                    text-align:left; color:inherit; background:transparent; cursor:pointer;",
            onclick: move |_| {
                hub.borrow().engine().listening_now(!on);
            },
            span { "{said}" }
            span { if on { "Done listening" } else { "Turn on" } }
        }
    }
}

/// What's being done; with nothing to do and nothing wrong (`quiet`), that
/// it's ready.
#[component]
fn Activity(quiet: bool) -> Element {
    let screen: Screen = use_context();
    let opening = use_hook(|| {
        let hub = screen.platform.hub.as_ref()?;
        let jobs = hub.borrow().engine().jobs.list();
        jobs.iter().find(|job| job.label == "Loading waveforms").map(|job| job.id)
    });
    let jobs = screen.status.jobs.read();
    let text = if let Some(job) = measurement(&jobs) {
        job_text(job)
    } else if screen.status.read_until.read().is_some() {
        "Read · returns to the curve on release".into()
    } else {
        let title = newest(&jobs);
        if jobs.iter().any(|job| Some(job.id) == opening) {
            format!("Opening song…  {title}")
        } else {
            title
        }
    };
    if text.is_empty() {
        return if quiet {
            rsx! { Ready {} }
        } else {
            rsx! {}
        };
    }
    let stop = stoppable(&jobs).map(|job| (job.clone(), format!("Stop {}", job.label)));
    let stopping = screen.clone();
    rsx! {
        div { style:"flex:1;min-width:0;display:flex;align-items:center;",
            span { style:"min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;text-align:left;", "{text}" }
            if let Some((job, stops)) = stop {
                div {
                    key: "{job.id.0}",
                    "data-testid": "stop-job",
                    role: "button",
                    title: "{stops}",
                    aria_label: "{stops}",
                    style: "flex:none;width:32px;height:22px;line-height:22px;text-align:center;font-size:15px;cursor:pointer;",
                    onclick: move |event| {
                        event.stop_propagation();
                        if !stopping.stop_job(&job) {
                            stopping.run_action(jobs::JobsAction::CancelJob { id: job.id }.into());
                        }
                    },
                    "×"
                }
            }
        }
    }
}

/// "Ready", whole or not at all: with no room beside the notices it wraps to
/// a line under the bar's, instead of a part of its first letter staying.
/// Its room is a little wider than the word, or a rounding would wrap it.
#[component]
fn Ready() -> Element {
    rsx! {
        span { "data-testid":"status-ready-room", style:"flex:0 1 48px;min-width:0;height:18px;line-height:18px;display:flex;flex-wrap:wrap;overflow:hidden;",
            span { style:"width:0;height:18px;" }
            span { "data-testid":"status-ready", style:"flex:none;", "Ready" }
        }
    }
}

/// The device's readings in the list, for a window too narrow for them in
/// the bar.
#[component]
fn Details() -> Element {
    let screen: Screen = use_context();
    let device = (screen.status.device)();
    rsx! {
        if let Some(seconds) = device.recording_seconds_left.filter(|left| *left >= 300) {
            crate::record_space::TimeLeft { seconds }
        }
        span { class: "studio-details", "{device.text}" }
    }
}

/// The device's readings at the bar's right end, each in room of its own:
/// what comes and goes in the bar does so to the left of them.
#[component]
fn Readings() -> Element {
    let screen: Screen = use_context();
    let (mut open, mut from) = (screen.status.open, screen.status.at);
    let device = screen.status.device.read();
    let look = theme::current::use_look();
    let ink = |warns: bool| {
        let tone = if warns { look.meters.warn } else { look.chrome.text_dim };
        tone.css()
    };
    rsx! {
        button {
            "data-testid": "status-readings",
            title: "Status (F8)",
            style: "flex:none; display:flex; align-items:center; gap:14px; padding:0 10px; white-space:nowrap; font-size:12px; \
                    font-variant-numeric:tabular-nums; background:transparent; cursor:pointer;",
            onclick: move |evt| {
                from.set(evt.client_coordinates().x);
                open.toggle();
            },
            for (at, reading) in device.readings.iter().enumerate() {
                span {
                    key: "{at}",
                    class: if reading.stays { "" } else { "studio-machine" },
                    "data-warns": "{reading.warns}",
                    style: "min-width:{reading.room}px; text-align:left; color:{ink(reading.warns)};",
                    "{reading.text}"
                }
            }
        }
    }
}

#[component]
pub(crate) fn Bar() -> Element {
    let screen: Screen = use_context();
    let (mut open, mut from) = (screen.status.open, screen.status.at);
    let look = theme::current::use_look();
    let chrome = look.chrome;
    let watch = screen.clone();
    let list = use_memo(move || notices(&watch));
    let mut refused = screen.refused;
    use_effect(move || {
        if refused.read().as_deref() == Some("Locked") {
            spawn(async move {
                futures_timer::Delay::new(std::time::Duration::from_millis(1500)).await;
                if refused.peek().as_deref() == Some("Locked") {
                    refused.set(None);
                }
            });
        }
    });
    let watch = screen.clone();
    // A phone's pages keep their height, as a stage screen's do: only what
    // can't wait is said there.
    let phone = cfg!(feature = "phone");
    let stage = use_memo(move || {
        phone
            || *watch.mode.read() == workspace::WindowMode::Live
            || matches!(
                watch.screenset_read().as_deref(),
                Some(crate::studio::STAGE | crate::studio::MUSIC_STAND | crate::studio::SIGNAL_LIVE)
            )
    })();
    let list = list();
    let urgent = !list.urgent.is_empty();
    let labels = list.urgent.iter().chain(list.other.iter().filter(|_| !stage)).collect::<Vec<_>>();
    let mut summary = labels.iter().take(2).map(|s| s.as_str()).collect::<Vec<_>>().join("   ·   ");
    if labels.len() > 2 {
        summary.push_str(&format!("   +{}", labels.len() - 2));
    }
    let device = screen.status.device;
    let left = use_memo(move || device.read().recording_seconds_left)();
    // The last step has what the rest of the bar leaves; with none said, the
    // press for the list is as wide as that.
    let (steps, back) = (screen.status.steps, screen.status.came_back);
    let others = screen.others;
    let stepped = use_memo(move || (steps.read().last().is_some() || !others.read().is_empty()) && !back.went_back())() && !stage;
    let grows = u8::from(!stepped);
    let tone = if urgent { look.meters.warn } else { chrome.text };
    let visible = if open() && (!stage || urgent) { "flex" } else { "none" };
    let mut menu = screen.status_menu;
    let mut failure = screen.status.save_error;
    let retry = screen.clone();
    let review = use_signal(|| None::<crate::replace::Choice>);
    rsx! {
        style { {CSS} }
        if !phone || urgent {
            div {
                "data-testid": "status-bar",
                style: "flex:0 0 22px; height:22px; box-sizing:border-box; display:flex; z-index:65; \
                        background:{chrome.surface_sunken.css()}; border-top:1px solid {chrome.border.css()};",
                if !stage || urgent {
                    button {
                        "data-testid": "status-toggle",
                        title: "Status (F8)",
                        aria_expanded: open(),
                        style: "flex:{grows} 1 auto; min-width:0; overflow:hidden; display:flex; align-items:center; gap:18px; \
                                padding:0 10px; white-space:nowrap; font-size:12px; color:{chrome.text_dim.css()}; background:transparent; cursor:pointer;",
                        onclick: move |evt| {
                            from.set(evt.client_coordinates().x);
                            open.toggle();
                        },
                        if !summary.is_empty() {
                            span { "data-testid":"status-notices", style: "flex:none; color:{tone.css()};", "●   {summary}" }
                        }
                        if !stage && let Some(seconds) = left {
                            crate::record_space::TimeLeft { seconds }
                        }
                        if !stage { Activity { quiet: !urgent } }
                    }
                    if stepped { crate::steps::LastStep {} }
                    if !stage {
                        crate::came_back::InBar {}
                        crate::copy_merge::InBar {}
                        Readings {}
                        crate::machines::EngineChip {}
                    }
                }
            }
        }
        div {
            "data-testid": "status-list",
            style: "display:{visible}; position:absolute; bottom:22px; left:clamp(0px,{from() - LIST_W / 2.0}px,100vw - {LIST_W}px); \
                    width:min({LIST_W}px,100%); max-height:65%; \
                    overflow-y:auto; flex-direction:column; z-index:66; background:{chrome.surface_raised.css()}; \
                    color:{chrome.text.css()}; border:1px solid {chrome.border.css()}; font-size:13px;",
            div { style:"display:flex; align-items:center; justify-content:space-between; flex:none; padding:4px 12px;",
                "Status"
                button {
                    title: "Close (Escape)", style:"color:inherit; padding:4px 8px;",
                    onclick: move |_| open.set(false),
                    "×"
                }
            }
            if let Some(standstill) = (screen.status.standstill)() {
                div { "data-testid":"sound-standstill", style:"padding:8px; color:{tone.css()};", "{standstill}" }
            }
            if let Some(seconds @ 0..300)=screen.status.device.read().recording_seconds_left {
                div { style:"padding:8px; color:{look.meters.danger.css()};",
                    "Recording drive · " crate::record_space::TimeLeft {seconds}
                }
            }
            if list.lost {
                button {
                    style:"color:{tone.css()}; padding:8px;",
                    onclick: move |_| {
                        open.set(false);
                        menu.set(Some(crate::status_icons::Panel::Audio));
                    },
                    "No audio device · Audio settings"
                }
            }
            crate::unwritten::UnwrittenHere {}
            if let Some(why) = failure() {
                div { style:"padding:8px; color:{tone.css()};",
                    "Save failed · {why} "
                    button {
                        style: "padding:4px 8px; color:inherit;",
                        onclick: move |_| {
                            failure.set(None);
                            retry.run_action(project_file::ProjectFileAction::SaveSession { to:None }.into());
                        },
                        "Retry"
                    }
                }
            }
            if !stage || screen.told.read().as_deref().is_some_and(|told| urgent_message(told).is_some()) {
                crate::unwritten::ToldHere {}
            }
            if !stage || list.save_refused { crate::screen::RefusedLine {} }
            if !stage {
                if open() { JobsList {} }
                ListeningHere {}
                crate::missing_media::MissingMediaHere {}
                crate::effects_not_running::EffectsNotRunningHere { review }
                crate::late_parts::LatePartsHere {}
                crate::listed_line::NotImportedHere {}
                crate::freeze::LoadWarning {}
                if list.following {
                    button {
                        style:"padding:8px; color:inherit;",
                        onclick:move |_| {
                            open.set(false);
                            let mut link=screen.link_menu;
                            link.set(true);
                        },
                        "Following · Sync"
                    }
                }
                Details {}
            }
        }
        if let Some(choice) = review() {
            crate::replace::Dialog { choice, open:review }
        }
    }
}

/// The list's width, px, in a window that has it.
const LIST_W: f64 = 560.0;

// Narrow windows keep the device's readings inside the list.
const CSS: &str = "
.studio-details { padding:6px 12px; font-size:12px; }
@media (max-width:1199px) { .studio-machine { display:none; } }
@media (min-width:1200px) { .studio-details { display:none; } }
";

#[cfg(test)]
mod tests {
    use super::*;

    const ROOMS: [u32; 5] = [8, 20, 28, 60, 200];

    fn rooms() -> Element {
        rsx! {
            for width in ROOMS {
                div { key:"{width}", "data-room":"{width}",
                    style:"width:{width}px;height:21px;display:flex;align-items:center;white-space:nowrap;font-size:12px;",
                    Ready {}
                }
            }
        }
    }

    /// Beside a full line of notices it was cut down to a part of its "R".
    #[test]
    fn ready_is_shown_whole_or_not_at_all() {
        let mut window = headless_window::Headless::new(VirtualDom::new(rooms), (400, 200), 0.0);
        window.settle(20.0);
        let whole = ROOMS.map(|width| {
            let at = |mark: &str| window.find(&format!("[data-room={width}] [data-testid={mark}]"));
            let room = at("status-ready-room").expect("its room");
            // Found only where it can be seen.
            at("status-ready").is_some_and(|ready| {
                let inside = ready.0 + ready.2 <= room.0 + room.2 && ready.1 + ready.3 <= room.1 + room.3;
                assert!(inside, "a part of it at {width}: {ready:?} in {room:?}");
                inside
            })
        });
        assert_eq!(whole, [false, false, false, true, true]);
    }

    #[test]
    fn a_count_is_fresh_for_a_minute_after_it_grows() {
        let first = Counted::default().at(4, 10);
        assert!(!first.fresh(10), "counted before this window looked");
        let grown = first.at(5, 20).at(5, 79);
        assert!(grown.fresh(79) && !grown.fresh(80));
        assert!(!grown.at(0, 81).fresh(81), "another engine's");
        assert!(grown.at(6, 200).fresh(200));
    }

    #[test]
    fn newest_counts_work_and_groups_waveforms() {
        assert_eq!(newest(&[]), "", "nothing being done says nothing");
        let (board, batch) = jobs::JobBoard::default().start("Loading waveforms", 12, false);
        let board = board.progress(batch, 3, 12).unwrap();
        let (board, _) = board.start("Peaks for Kick", 20, true);
        assert_eq!(newest(board.jobs()), "Waveforms 3 of 12");
        let (board, _) = board.start("Scanning plug-ins", 0, false);
        let (board, id) = board.start("Exporting", 100, true);
        let board = board.progress(id, 25, 100).unwrap();
        assert_eq!(newest(board.jobs()), "Exporting  25%   +2");
        let (board, audio) = board.start(studio_engine::LOADING_AUDIO, 0, false);
        assert_eq!(newest(board.jobs()), "Loading audio   +3");
        let board = board.progress(audio, 66, 228).unwrap();
        assert_eq!(newest(board.jobs()), "Loading audio 66 of 228   +3");
        let board = board.finish(audio);
        assert!(newest(board.cancel(id).unwrap().jobs()).starts_with("Stopping"));
    }

    #[test]
    fn what_the_bar_shows_is_stopped_there_unless_nobody_asked_for_it() {
        let label = |board: &jobs::JobBoard| stoppable(board.jobs()).map(|job| job.label.clone());
        let (board, _) = jobs::JobBoard::default().start("Peaks for Kick", 20, true);
        assert_eq!(label(&board), None, "a waveform would stay unread");
        let (board, comp) = board.start("Best comp, Bass", 100, true);
        assert_eq!(label(&board).as_deref(), Some("Best comp, Bass"));
        assert_eq!(label(&board.cancel(comp).unwrap()), None, "it's stopping already");
        let (board, _) = board.start("Scanning plug-ins", 0, false);
        assert_eq!(label(&board), None, "not one behind it: that isn't what it says");
    }
}
