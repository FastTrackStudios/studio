//! The computer's default sound card, through cpal.
//!
//! cpal calls back on its own real-time thread with a buffer of whatever
//! length the driver chose; this splits it into blocks no longer than the
//! config says, has the engine fill each, and interleaves them into the
//! driver's buffer. How late each buffer was woken is measured against when
//! it was due by the device's own count of frames, after what that clock
//! has slipped: a stall is late once, not every buffer after it, and a
//! device clock slower than the system's never adds up to a late block. Every error the driver
//! reports while running counts as an xrun.
//!
//! Inputs (`Config::inputs` above 0) are the default input device, opened
//! beside the output at the same rate (none, or one that can't run at that
//! rate, leaves them silent and unnamed; the output plays regardless): its callback pushes what it hears
//! into a lock-free ring ([`Inlet`]), and each block takes its frames from
//! there before the engine is called, deinterleaved. A frame missing when a
//! block is due is handed over silent, and one that finds the ring full is
//! dropped; both are counted ([`Status::input_dropped`]), never hidden.
//! The latencies are measured from cpal's timestamps: output, from the
//! callback to when its buffer is played; input, from when the sound was
//! captured to when its callback ran, plus what waits in the ring.
//!
//! A cpal stream can't move between threads on every platform, so it lives
//! on a thread of its own, which closes it when the [`SoundCard`] is
//! dropped. [`SoundCard::reopen`] closes the streams and opens them again
//! on another device or buffer while the engine runs: the stream hands the
//! engine's callback back as it closes ([`Handback`]), the new stream goes
//! on from the same frame, and a device that refuses the new choice leaves
//! the one before playing. No test opens a real device: the parts that
//! don't need one ([`Interleaver`], [`Inlet`], [`Handback`]) are tested by
//! hand.

mod permission;

pub use self::permission::{ask_for_input, input_access};

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::Instant,
};

use audio::AudioBuffer;
use audio_device::{AudioDevice, Callback, Config, DeviceError, Latency, SYSTEM_DEFAULT, Status, is_the_systems};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use time::Block;

/// Which device a sound card opens, when not the system's defaults: a rig's
/// interface (old Signal's Setup: the device, the instrument's input, the
/// house outputs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// Part of the device's name, any case; empty: the default output.
    pub output: String,
    /// Part of the input device's name, or the system's default said
    /// outright ([`audio_device::is_the_systems`]); empty: the
    /// output's device when it has inputs, else the default input.
    pub input: String,
    /// The device's channel the engine's input 1 is (0-based).
    pub input_from: u16,
    /// The device's channel the engine's output 1 plays on (0-based).
    pub output_at: u16,
    /// The device's buffer, frames, split into the engine's blocks as it's
    /// filled. 0: the engine's block.
    pub buffer: u32,
}

impl Choice {
    /// Whether what it plays on is the system's default.
    fn is_default_output(&self) -> bool {
        self.output.trim().is_empty()
    }

    /// Whether what it records from is the system's default: said outright,
    /// or nothing chosen at all (beside an output it's that one's own).
    fn is_default_input(&self) -> bool {
        is_the_systems(&self.input) || (self.input.trim().is_empty() && self.is_default_output())
    }

    /// The buffer the device is asked for, for an engine of `block` frames.
    fn buffer_for(&self, block: u32) -> u32 {
        if self.buffer == 0 { block } else { self.buffer }
    }
}

/// The first device of the default host whose name holds `part`, any case,
/// spaces aside (a setup's "Galaxy32" is PipeWire's "Galaxy 32").
fn named(part: &str, input: bool) -> Option<cpal::Device> {
    let host = cpal::default_host();
    let monitors = host.id().name().eq_ignore_ascii_case("pipewire");
    let devices = if input {
        host.input_devices().ok()?.collect::<Vec<_>>()
    } else {
        host.output_devices().ok()?.collect()
    };
    let mut matching: Vec<(cpal::DeviceDirection, bool, cpal::Device)> = devices
        .into_iter()
        .filter_map(|device| {
            let about = device.description().ok()?;
            let whole = is_whole(&about.to_string(), part);
            (whole || matches_name(about.name(), part)).then(|| (about.direction(), whole, device))
        })
        .collect();
    // The one called just that (as `device_names` lists it, with how it's
    // connected) before one whose name only holds it.
    matching.sort_by_key(|(_, whole, _)| !whole);
    let at = if input {
        capturing(&matching.iter().map(|(direction, ..)| *direction).collect::<Vec<_>>(), monitors)?
    } else {
        0
    };
    matching.into_iter().nth(at).map(|(.., device)| device)
}

/// Whether `listed`, a device as [`device_names`] lists it, is what `part`
/// says in full.
fn is_whole(listed: &str, part: &str) -> bool {
    loose(listed) == loose(part)
}

/// Which of the inputs an interface's name matched is its inputs: one that
/// only captures first. `monitors`: the host offers each output as an input
/// as well (what it plays), under the interface's name and both ways, which
/// is never the inputs: they come a moment after the outputs when it's
/// plugged in, and the rig would play back into itself meanwhile.
fn capturing(directions: &[cpal::DeviceDirection], monitors: bool) -> Option<usize> {
    let only = directions.iter().position(|each| *each == cpal::DeviceDirection::Input);
    only.or_else(|| (!monitors && !directions.is_empty()).then_some(0))
}

/// Whether device `name` is the one `part` names, as a [`Choice`] matches:
/// any case, spaces aside.
#[must_use]
pub fn matches_name(name: &str, part: &str) -> bool {
    loose(name).contains(&loose(part))
}

/// `name` as device names are compared: lower case, without whitespace.
fn loose(name: &str) -> String {
    name.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// The output device `choice` names (the default when it names none).
fn output_device(choice: &Choice) -> Option<cpal::Device> {
    if choice.output.trim().is_empty() {
        return cpal::default_host().default_output_device();
    }
    named(&choice.output, false)
}

/// The input device `choice` names: its own, else the output's, else the
/// default input. Asked for `again`, an output with no inputs of its own
/// takes the default: a while after it opened, they'd be there.
fn input_device(choice: &Choice, again: bool) -> Option<cpal::Device> {
    if is_the_systems(&choice.input) {
        return cpal::default_host().default_input_device();
    }
    if !choice.input.trim().is_empty() {
        return named(&choice.input, true);
    }
    if !choice.output.trim().is_empty() {
        return named(&choice.output, true).or_else(|| cpal::default_host().default_input_device().filter(|_| again));
    }
    cpal::default_host().default_input_device()
}

/// The default output device of the default host, or the one a [`Choice`]
/// names.
#[derive(Default)]
pub struct SoundCard {
    all_outputs: bool,
    opened_channels: u16,
    choice: Choice,
    /// Its input is played through live ([`SoundCard::live`]).
    live: bool,
    /// Its input stays shut while the system would ask about it
    /// ([`SoundCard::asks_first`]).
    asks_first: bool,
    config: Option<Config>,
    frames: Arc<AtomicU64>,
    xruns: Arc<AtomicU64>,
    measured: Arc<Measured>,
    /// The input device's name and how many channels it has, once open
    /// (after the output: see [`SoundCard::open`]).
    input: Arc<Mutex<Option<(String, u16)>>>,
    /// Dropping it ends the thread that holds the stream, which closes it.
    close: Option<mpsc::Sender<()>>,
    /// Where the stream hands the engine's callback back once it's closed.
    back: Option<mpsc::Receiver<Interleaver>>,
    /// The thread holding the streams, joined when they're closed.
    holder: Option<thread::JoinHandle<()>>,
    /// The engine's callback, kept while the card rests.
    resting: Option<Interleaver>,
    /// The streams open now, each lost by its device or not: new ones for
    /// every opening, so a stream closed says nothing of the next.
    lost: Lost,
    /// The input wanted, last looked for: when, and whether it was away.
    input_looked: Option<(Instant, bool)>,
    /// Opened again after its output was lost, its input not looked for since.
    woke_without: bool,
    /// Not opened since [`open_or_wait`](SoundCard::open_or_wait): a thread
    /// calls the engine in time meanwhile.
    stands_in: bool,
}

/// How often an input that's away is looked for: listing the devices asks
/// the system about each.
const INPUT_LOOKED_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// Whether each stream's device has gone from under it.
#[derive(Debug, Clone, Default)]
struct Lost {
    output: Arc<AtomicBool>,
    input: Arc<AtomicBool>,
    /// The input asked for that didn't open with the output.
    no_input: Arc<AtomicBool>,
    /// The input opened, however it fared since.
    input_open: Arc<AtomicBool>,
}

/// What a driver's error while running means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trouble {
    /// The stream plays no more: it must be opened again.
    Lost,
    /// A buffer missed.
    Glitch,
    /// The stream goes on as it was (moved to the new default device).
    Nothing,
}

fn trouble(kind: cpal::ErrorKind) -> Trouble {
    use cpal::ErrorKind as K;
    match kind {
        K::DeviceNotAvailable | K::StreamInvalidated | K::HostUnavailable | K::UnsupportedConfig => Trouble::Lost,
        K::DeviceChanged | K::RealtimeDenied => Trouble::Nothing,
        _ => Trouble::Glitch,
    }
}

/// What a stream's errors do: a lost stream said in `lost`, a glitch counted.
fn on_error(lost: Arc<AtomicBool>, xruns: Arc<AtomicU64>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |why| match trouble(why.kind()) {
        Trouble::Lost => lost.store(true, Relaxed),
        Trouble::Glitch => {
            xruns.fetch_add(1, Relaxed);
        }
        Trouble::Nothing => {}
    }
}

impl SoundCard {
    pub fn new() -> Self {
        Self::default()
    }

    /// The devices `choice` names.
    pub fn choosing(choice: Choice) -> Self {
        Self { choice, ..Self::default() }
    }

    /// Share the driver's error count with the output callback so
    /// overlapping device and graph failures form a single incident.
    #[must_use]
    pub fn with_xruns(self, xruns: Arc<AtomicU64>) -> Self {
        Self { xruns, ..self }
    }

    /// Negotiate the device width again on every open, including hot swaps.
    #[must_use]
    pub fn all_outputs(self) -> Self {
        Self { all_outputs: true, ..self }
    }

    /// Channels the callback can currently address after the rig offset.
    pub fn output_channels(&self) -> u16 {
        if self.lost() || self.resting.is_some() || self.stands_in {
            0
        } else {
            self.opened_channels
        }
    }

    /// A player hears themselves through it: input left waiting for no
    /// reason (a late output callback leaves some for good) is skipped,
    /// where a recording needs every frame.
    #[must_use]
    pub fn live(self) -> Self {
        Self { live: true, ..self }
    }

    /// The person is told why before the system asks whether the app may
    /// hear an input: while it hasn't asked ([`input_access`]), the input
    /// stays shut and only the output opens. Once it's allowed
    /// ([`ask_for_input`]), [`wake`](Self::wake) opens it.
    #[must_use]
    pub fn asks_first(self) -> Self {
        Self { asks_first: true, ..self }
    }

    /// Whether its input is shut until the system has been asked.
    #[must_use]
    pub fn waits_to_ask(&self) -> bool {
        self.asks_first && input_access() == audio_device::InputAccess::NotAsked
    }

    /// Open it, or, its device not there or refusing, wait for it:
    /// [lost](Self::lost) until [`wake`](Self::wake) opens it, the engine
    /// called in time meanwhile and heard nowhere.
    ///
    /// # Errors
    ///
    /// Open already, or its thread didn't start.
    pub fn open_or_wait(&mut self, config: Config, callback: Box<dyn Callback>) -> Result<(), DeviceError> {
        let Err(why) = self.open(config, callback) else { return Ok(()) };
        if why == DeviceError::AlreadyOpen {
            return Err(why);
        }
        self.config = Some(config);
        self.stands_in = true;
        self.rest_lost()
    }

    /// Whether it has yet to open since [`open_or_wait`](Self::open_or_wait).
    #[must_use]
    pub fn stands_in(&self) -> bool {
        self.stands_in
    }

    /// The devices and buffer it opens.
    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    /// The device it plays on and the one it records from, as [`offered`]
    /// lists them, each while it's open: none for an interface that isn't
    /// there or went, or a machine without one.
    #[must_use]
    pub fn opened(&self) -> (Option<String>, Option<String>) {
        let plays = self.config.is_some() && !self.lost() && !self.stands_in && self.resting.is_none();
        let output = plays.then(|| {
            if self.choice.is_default_output() {
                SYSTEM_DEFAULT.to_owned()
            } else {
                self.name()
            }
        });
        // Its name stays when it goes.
        let is_open = self.resting.is_none() && self.lost.input_open.load(Relaxed) && !self.lost.input.load(Relaxed);
        let input = self.input.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let input = input.filter(|_| is_open).map(|(name, _)| {
            if self.choice.is_default_input() {
                SYSTEM_DEFAULT.to_owned()
            } else {
                name
            }
        });
        (output, input)
    }

    /// Whether the output's device went from under it, or it rests since it
    /// didn't open again: [`wake`](Self::wake) opens it when it's back.
    #[must_use]
    pub fn lost(&self) -> bool {
        self.config.is_some() && self.lost.output.load(Relaxed)
    }

    /// Whether an input that went, or wasn't there when the output opened,
    /// is there now: [`wake`](Self::wake) opens it. Said once each time it
    /// comes, so one that's there and won't open isn't tried for ever.
    /// Looked for every few seconds at most, however often it's asked.
    pub fn input_is_back(&mut self) -> bool {
        let went = self.lost.input.load(Relaxed);
        if self.config.is_none() || !(went || self.lost.no_input.load(Relaxed)) {
            self.input_looked = None;
            return false;
        }
        if self.input_looked.is_some_and(|(at, _)| at.elapsed() < INPUT_LOOKED_EVERY) {
            return false;
        }
        // Its own: the default in its place would be there at once, and the
        // one waited for never opened.
        let there = input_device(&self.choice, false).is_some();
        // Opened again without it (an output on the same hub, back first):
        // there already by the first look counts too.
        let was_away = self.input_looked.map_or(self.woke_without, |(_, away)| away);
        self.woke_without = false;
        self.input_looked = Some((Instant::now(), !there));
        there && (went || was_away)
    }

    /// Whether the output `choice` names is there to open.
    #[must_use]
    pub fn is_there(choice: &Choice) -> bool {
        output_device(choice).is_some()
    }

    /// Close the streams and open them on `choice`, the engine's callback
    /// carried over and its clock going on from where it was. Not open
    /// yet: `choice` is what it opens. A device that refuses `choice` is
    /// said, and the choice before opened again.
    pub fn reopen(&mut self, choice: Choice) -> Result<(), DeviceError> {
        let Some(config) = self.config else {
            self.choice = choice;
            return Ok(());
        };
        let interleaver = self.stopped()?;
        let before = std::mem::replace(&mut self.choice, choice);
        let Err(why) = self.start(config, interleaver) else {
            return Ok(());
        };
        self.choice = before;
        let interleaver = self.take_back()?;
        // The one before gone too (that's often why another is chosen): the
        // engine is kept for whichever comes back.
        if self.start(config, interleaver).is_err() {
            self.rest_lost()?;
        }
        Err(why)
    }

    /// Close the streams and keep the engine's callback: nothing plays, and
    /// a phone's system may put the app to sleep. Resting or not open: nothing.
    pub fn rest(&mut self) -> Result<(), DeviceError> {
        if self.config.is_some() && self.resting.is_none() {
            self.resting = Some(self.close_streams()?);
        }
        Ok(())
    }

    /// Open the streams again after [`rest`](Self::rest), or after the system
    /// stopped them (a phone call), the engine's clock going on from where it
    /// was. Refused, the card rests. Not open yet: nothing.
    pub fn wake(&mut self) -> Result<(), DeviceError> {
        let Some(config) = self.config else { return Ok(()) };
        let lost = self.lost.output.load(Relaxed);
        let interleaver = self.stopped()?;
        if let Err(why) = self.start(config, interleaver) {
            self.rest_lost()?;
            return Err(why);
        }
        if lost {
            self.woke_without = true;
            self.input_looked = None;
        }
        Ok(())
    }

    /// Refused by its device: the engine's callback kept, and the card lost
    /// until it opens.
    fn rest_lost(&mut self) -> Result<(), DeviceError> {
        let interleaver = self.take_back()?;
        self.lost.output.store(true, Relaxed);
        match self.config.filter(|_| self.stands_in) {
            Some(config) => self.stand_in(config, interleaver),
            None => {
                self.resting = Some(interleaver);
                Ok(())
            }
        }
    }

    /// `interleaver` filled in time on a thread of its own, heard nowhere,
    /// until its streams are closed as a card's are.
    fn stand_in(&mut self, config: Config, mut interleaver: Interleaver) -> Result<(), DeviceError> {
        interleaver.resize_output(config.channels);
        let (close, closed) = mpsc::channel::<()>();
        let (back, from_thread) = mpsc::channel();
        self.back = Some(from_thread);
        let mut handback = Handback {
            interleaver: Some(Interleaver {
                inlet: None,
                ..interleaver
            }),
            back,
        };
        let (block, rate) = (u64::from(config.block_frames.max(1)), u64::from(config.rate.hz().max(1)));
        let every = std::time::Duration::from_nanos(block * 1_000_000_000 / rate);
        let mut out = vec![0.0; usize::from(config.channels.max(1)) * block as usize];
        let holder = thread::Builder::new().name("no sound card".into()).spawn(move || {
            let started = Instant::now();
            let mut played = 0;
            while let Some(interleaver) = handback.interleaver.as_mut() {
                let due = (started.elapsed().as_nanos() * u128::from(rate) / 1_000_000_000) as u64;
                // The computer slept: what it slept through isn't played.
                if due > played + rate {
                    played = due;
                }
                while played + block <= due {
                    let now = interleaver.due_nanos();
                    interleaver.fill(&mut out, 0, now);
                    played += block;
                }
                if closed.recv_timeout(every) != Err(mpsc::RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
        match holder {
            Ok(holder) => {
                (self.holder, self.close) = (Some(holder), Some(close));
                Ok(())
            }
            Err(why) => {
                self.resting = Some(self.take_back()?);
                Err(DeviceError::Driver(why.to_string()))
            }
        }
    }

    /// The engine's callback, the streams closed if they weren't.
    fn stopped(&mut self) -> Result<Interleaver, DeviceError> {
        match self.resting.take() {
            Some(interleaver) => Ok(interleaver),
            None => self.close_streams(),
        }
    }

    /// The streams closed, and the engine's callback back from them.
    fn close_streams(&mut self) -> Result<Interleaver, DeviceError> {
        drop(self.close.take());
        if let Some(holder) = self.holder.take() {
            let _ = holder.join();
        }
        self.take_back()
    }

    /// The engine's callback, from a stream closed or refused.
    fn take_back(&mut self) -> Result<Interleaver, DeviceError> {
        let back = self
            .back
            .take()
            .ok_or_else(|| DeviceError::Driver("the sound card holds no stream".into()))?;
        back.recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| DeviceError::Driver("the closed stream didn't hand the engine back".into()))
    }

    /// Open the streams on the choice, `interleaver` filling the output.
    /// Refused, the interleaver comes back through `take_back`.
    fn start(&mut self, config: Config, interleaver: Interleaver) -> Result<(), DeviceError> {
        let (opened, result) = mpsc::channel();
        let (close, closed) = mpsc::channel::<()>();
        let (back, from_stream) = mpsc::channel();
        self.back = Some(from_stream);
        let measured = self.measured.clone();
        let buffer = self.choice.buffer_for(config.block_frames);
        // Room for four buffers of input waiting: what the two streams'
        // callbacks drifting apart can need.
        let (into_ring, inlet) = Inlet::new(config, buffer, measured.clone());
        let inlet = if self.live { inlet.live() } else { inlet };
        let mut handback = Handback {
            interleaver: Some(interleaver.with_inlet(inlet)),
            back,
        };
        self.lost = Lost::default();
        let error = on_error(self.lost.output.clone(), self.xruns.clone());
        let (input_lost, input_xruns) = (self.lost.input.clone(), self.xruns.clone());
        let (no_input, input_open) = (self.lost.no_input.clone(), self.lost.input_open.clone());
        let choice = self.choice.clone();
        let output_at = usize::from(choice.output_at);
        let all_outputs = self.all_outputs;
        let input_opened = self.input.clone();
        let wants_input = config.inputs > 0 && !self.waits_to_ask();
        let holder = thread::Builder::new()
            .name("sound card".into())
            .spawn(move || {
                let device = output_device(&choice).ok_or(DeviceError::NoDevice);
                let stream = device.and_then(|device| {
                    // Outputs past the first: the device opened that wide,
                    // the engine's played from `output_at` on.
                    let requested = config.channels.saturating_add(choice.output_at);
                    let channels = if all_outputs {
                        device
                            .supported_output_configs()
                            .ok()
                            .into_iter()
                            .flatten()
                            .filter(|range| {
                                range.sample_format() == cpal::SampleFormat::F32
                                    && range.min_sample_rate() <= config.rate.hz()
                                    && config.rate.hz() <= range.max_sample_rate()
                                    && range.channels() > choice.output_at
                            })
                            .map(|range| range.channels())
                            .max()
                            .unwrap_or(requested)
                    } else {
                        requested
                    };
                    let width = channels - choice.output_at;
                    if let Some(engine) = handback.interleaver.as_mut() {
                        engine.resize_output(width);
                    }
                    let wanted = cpal::StreamConfig {
                        channels,
                        sample_rate: config.rate.hz(),
                        buffer_size: cpal::BufferSize::Fixed(buffer),
                    };
                    // Frame 0 is due at the first callback, not when the
                    // stream was asked for: CoreAudio takes a few hundred
                    // ms to open one, which would make every buffer after
                    // it that late (every block an xrun). A stream opened
                    // again goes on from the engine's clock: its first
                    // callback is due then.
                    let mut started: Option<(Instant, u64)> = None;
                    let rate = config.rate.hz();
                    let output_latency = measured.clone();
                    let data = move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
                        let stamp = info.timestamp();
                        output_latency
                            .output
                            .store(frames_in(stamp.playback.duration_since(stamp.callback), rate), Relaxed);
                        let Some(interleaver) = handback.interleaver.as_mut() else { return };
                        let (started, from) = *started.get_or_insert_with(|| (Instant::now(), interleaver.due_nanos()));
                        interleaver.fill(out, output_at, from + started.elapsed().as_nanos() as u64);
                    };
                    let stream = device
                        .build_output_stream(wanted, data, error, None)
                        .map_err(|why| match why.kind() {
                            cpal::ErrorKind::UnsupportedConfig => DeviceError::Unsupported {
                                hz: config.rate.hz(),
                                channels,
                            },
                            _ => DeviceError::Driver(why.to_string()),
                        })?;
                    stream.play().map_err(|why| DeviceError::Driver(why.to_string()))?;
                    Ok((stream, width))
                });
                match stream {
                    Ok((stream, width)) => {
                        // The opener waits for this answer, so it's still listening.
                        let _ = opened.send(Ok(width));
                        // The input after the output has answered: on macOS,
                        // opening it waits for the person to allow the
                        // microphone (a first launch from Finder), and the
                        // engine, the window and playback don't wait with it.
                        // Until it opens, inputs are silent (counted as
                        // dropped). No input device, or one that can't run at
                        // the output's rate, leaves them silent (no names).
                        // One that refuses is tried again: an interface that
                        // comes back lists its outputs before its inputs.
                        let (ring_back, ring_from) = mpsc::channel();
                        let mut ring = Some(into_ring);
                        let mut input = None;
                        let mut waits = INPUT_WAITS.iter();
                        if wants_input {
                            while let Some(into_ring) = ring.take().or_else(|| ring_from.try_recv().ok()) {
                                let lent = Lent {
                                    ring: Some(into_ring),
                                    back: ring_back.clone(),
                                };
                                let error = on_error(input_lost.clone(), input_xruns.clone());
                                let again = waits.len() + 1 < INPUT_WAITS.len();
                                input = open_input(config, buffer, (&choice, again), lent, measured.clone(), error).ok();
                                if let Some((_, name, channels)) = &input {
                                    *input_opened.lock().unwrap_or_else(PoisonError::into_inner) = Some((name.clone(), *channels));
                                    input_open.store(true, Relaxed);
                                    break;
                                }
                                let Some(wait) = waits.next() else { break };
                                // Closed meanwhile: no input to wait for.
                                if closed.recv_timeout(std::time::Duration::from_secs(*wait)) != Err(mpsc::RecvTimeoutError::Timeout) {
                                    return;
                                }
                            }
                        }
                        no_input.store(wants_input && input.is_none(), Relaxed);
                        // Hold the streams until the sound card is dropped or
                        // reopened (its sender going away ends the wait, as an
                        // error). The output stream dropped hands the engine back.
                        let _ = closed.recv();
                        drop(input);
                        drop(stream);
                    }
                    // As above: the opener is waiting for this. The refused
                    // stream has dropped its callback: the engine is back.
                    Err(why) => {
                        let _ = opened.send(Err(why));
                    }
                }
            })
            .map_err(|why| DeviceError::Driver(why.to_string()))?;
        self.holder = Some(holder);
        self.opened_channels = result
            .recv()
            .map_err(|_| DeviceError::Driver("the sound card's thread stopped".into()))??;
        self.close = Some(close);
        self.stands_in = false;
        Ok(())
    }
}

/// The engine's half of a stream, held by its callback and handed back when
/// the stream is dropped (closed, or refused by the driver), so the next
/// stream plays the same engine on from the same frame.
struct Handback {
    interleaver: Option<Interleaver>,
    back: mpsc::Sender<Interleaver>,
}

impl Drop for Handback {
    fn drop(&mut self) {
        if let Some(interleaver) = self.interleaver.take() {
            let _ = self.back.send(interleaver);
        }
    }
}

/// The rate the output device `output` names runs at now (part of its
/// name; empty: the default output), Hz: what an engine opened on it must
/// run at when the device won't change (a Mac's built-in speakers held at
/// 44.1 kHz run no blocks for a 48 kHz stream). None: no such device.
pub fn output_rate(output: &str) -> Option<u32> {
    let choice = Choice {
        output: output.to_owned(),
        ..Choice::default()
    };
    output_device(&choice)?
        .default_output_config()
        .ok()
        .map(|config| config.sample_rate())
}

/// The names of the devices with outputs, then of those with inputs: all
/// there are, to find one in ([`offered`] is what a person chooses from).
pub fn device_names() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let names = |devices: Option<Vec<cpal::Device>>| {
        devices
            .unwrap_or_default()
            .iter()
            .filter_map(|device| device.description().ok().map(|about| about.to_string()))
            .collect()
    };
    (
        names(host.output_devices().ok().map(Iterator::collect)),
        names(host.input_devices().ok().map(Iterator::collect)),
    )
}

/// The devices to choose between, by name: those to play on, then those to
/// record from. Each list has the system's default first.
pub fn offered() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let pipewire = host.id().name().eq_ignore_ascii_case("pipewire");
    let named = |device: cpal::Device| {
        let about = device.description().ok()?;
        Some((about.to_string(), about.direction()))
    };
    let listening = |device: &cpal::Device| pipewire && device.id().is_ok_and(|id| listens(id.id()));
    let outputs = host.output_devices().into_iter().flatten().filter_map(named).collect();
    let inputs = host.input_devices().into_iter().flatten().filter(|device| !listening(device));
    let inputs = inputs.filter_map(named).collect();
    if pipewire {
        // A device to play on is listed both ways (what it plays can be
        // heard back): one that only plays is another program's sound.
        (
            to_choose(outputs, |way| way == cpal::DeviceDirection::Duplex),
            to_choose(inputs, |way| way == cpal::DeviceDirection::Input),
        )
    } else {
        (to_choose(outputs, |_| true), to_choose(inputs, |_| true))
    }
}

/// Whether PipeWire's node called `node` is where one of its own modules
/// listens (an echo canceller, a loopback, a filter): it has a name, as a
/// device does, and is none. The names are the modules' own.
fn listens(node: &str) -> bool {
    node == "echo-cancel-capture" || node.starts_with("input.")
}

/// The first channel heard of the input `opened` for `choice`. The one a rig
/// counts from is its interface's: the system's default is heard from its
/// first, unless it is that interface.
fn first_channel(choice: &Choice, opened: &str) -> u16 {
    let interface = choice.output.trim();
    let is_the_interface = !interface.is_empty() && matches_name(opened, interface);
    if is_the_systems(&choice.input) && !is_the_interface {
        0
    } else {
        choice.input_from
    }
}

/// An open device's name as a person reads it: PipeWire's stand-in for the
/// default one ("default_input") is the system's default.
fn readable(name: String) -> String {
    if is_the_systems(&name) { SYSTEM_DEFAULT.to_owned() } else { name }
}

/// The names in `listed` a person can choose: the system's default first,
/// then each device that goes `the_way` wanted, once. Without the default's
/// stand-ins, and what has no name (on PipeWire a program playing or
/// recording, never a device; on an iPhone all there is, the default).
fn to_choose(listed: Vec<(String, cpal::DeviceDirection)>, the_way: impl Fn(cpal::DeviceDirection) -> bool) -> Vec<String> {
    let mut names = vec![SYSTEM_DEFAULT.to_owned()];
    for (name, way) in listed {
        let nameless = name.trim().is_empty() || name == "unknown" || (cfg!(target_os = "ios") && name == "Default Device");
        if the_way(way) && !nameless && !is_the_systems(&name) && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

impl SoundCard {
    /// Whether the output's device, and the input's, has gone since they were
    /// opened (unplugged), to be read without the card: until it's opened again.
    #[must_use]
    pub fn losses(&self) -> [Arc<AtomicBool>; 2] {
        [self.lost.output.clone(), self.lost.input.clone()]
    }
}

impl AudioDevice for SoundCard {
    fn name(&self) -> String {
        let device = output_device(&self.choice);
        device
            .and_then(|device| device.description().ok())
            .map_or_else(|| "sound card".into(), |about| readable(about.to_string()))
    }

    fn open(&mut self, config: Config, callback: Box<dyn Callback>) -> Result<(), DeviceError> {
        if self.config.is_some() {
            return Err(DeviceError::AlreadyOpen);
        }
        self.start(config, Interleaver::new(config, callback, self.frames.clone()))?;
        self.config = Some(config);
        Ok(())
    }

    fn status(&self) -> Status {
        Status {
            config: self.config,
            frames: self.frames.load(Relaxed),
            xruns: self.xruns.load(Relaxed),
            latency: Latency {
                input_frames: self.measured.input.load(Relaxed) + self.measured.waiting.load(Relaxed),
                output_frames: self.measured.output.load(Relaxed),
            },
            input_dropped: self.measured.dropped.load(Relaxed),
            lost: self.lost(),
        }
    }

    fn input_names(&self) -> Vec<String> {
        let input = self.input.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((name, channels)) = &*input else { return Vec::new() };
        let opened = self.config.map_or(0, |config| config.inputs).min(*channels);
        (1..=opened).map(|n| format!("{name} {n}")).collect()
    }
}

/// What the streams measure, read by the status.
#[derive(Default)]
struct Measured {
    /// Frames from the callback to playback, last measured.
    output: AtomicU32,
    /// Frames from capture to the input callback, last measured.
    input: AtomicU32,
    /// Frames waiting in the input ring when the last block took its own.
    waiting: AtomicU32,
    /// Input frames dropped or missing.
    dropped: AtomicU64,
}

fn frames_in(duration: std::time::Duration, rate: u32) -> u32 {
    u32::try_from(duration.as_nanos() * u128::from(rate) / 1_000_000_000).unwrap_or(u32::MAX)
}

/// The default input device opened at the output's rate, pushing into
/// `ring`; the stream, its name and its channel count.
fn open_input(
    config: Config,
    buffer: u32,
    (choice, again): (&Choice, bool),
    mut lent: Lent,
    measured: Arc<Measured>,
    error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<(cpal::Stream, String, u16), DeviceError> {
    let device = input_device(choice, again).ok_or(DeviceError::NoInput)?;
    let name = device
        .description()
        .map_or_else(|_| "input".into(), |about| readable(about.to_string()));
    let channels = device
        .default_input_config()
        .map_err(|why| DeviceError::Driver(why.to_string()))?
        .channels();
    let from = usize::from(first_channel(choice, &name));
    let wanted = |buffer_size| cpal::StreamConfig {
        channels,
        sample_rate: config.rate.hz(),
        buffer_size,
    };
    let rate = config.rate.hz();
    let (inputs, device_channels) = (usize::from(config.inputs), usize::from(channels.max(1)));
    let data = move |heard: &[f32], info: &cpal::InputCallbackInfo| {
        let stamp = info.timestamp();
        measured
            .input
            .store(frames_in(stamp.callback.duration_since(stamp.capture), rate), Relaxed);
        let Some(ring) = lent.ring.as_mut() else { return };
        capture(
            ring,
            &measured,
            heard,
            Capture {
                inputs,
                device_channels,
                from,
            },
        );
    };
    // The output's buffer when the device's range holds it, so the input
    // waits no longer than the output's own buffer; else the driver's.
    let fits = device.supported_input_configs().is_ok_and(|mut configs| {
        configs.any(|range| match range.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => (*min..=*max).contains(&buffer),
            cpal::SupportedBufferSize::Unknown => false,
        })
    });
    let buffer = if fits {
        cpal::BufferSize::Fixed(buffer)
    } else {
        cpal::BufferSize::Default
    };
    let stream = device
        .build_input_stream(wanted(buffer), data, error, None)
        .map_err(|why| match why.kind() {
            cpal::ErrorKind::UnsupportedConfig => DeviceError::Unsupported {
                hz: config.rate.hz(),
                channels,
            },
            _ => DeviceError::Driver(why.to_string()),
        })?;
    stream.play().map_err(|why| DeviceError::Driver(why.to_string()))?;
    Ok((stream, name, channels))
}

/// How long after each refusal the input is asked for again, in seconds.
const INPUT_WAITS: [u64; 5] = [1, 2, 4, 8, 16];

/// The input ring's near end, lent to an input stream: one that doesn't
/// open hands it back for the next try.
struct Lent {
    ring: Option<rtrb::Producer<f32>>,
    back: mpsc::Sender<rtrb::Producer<f32>>,
}

impl Drop for Lent {
    fn drop(&mut self) {
        if let Some(ring) = self.ring.take() {
            let _ = self.back.send(ring);
        }
    }
}

/// How the input device's frames are read into the ring.
#[derive(Clone, Copy)]
struct Capture {
    /// The engine's input channels.
    inputs: usize,
    /// The device's channels in each frame of what it heard.
    device_channels: usize,
    /// The device's channel the engine's input 1 is.
    from: usize,
}

/// What the input stream's callback does with what the device `heard`
/// (interleaved): the engine's channels of each frame pushed into the ring,
/// a frame that finds it full dropped and counted. Real-time safe.
fn capture(
    ring: &mut rtrb::Producer<f32>,
    measured: &Measured,
    heard: &[f32],
    Capture {
        inputs,
        device_channels,
        from,
    }: Capture,
) {
    // The ring holds frames of the engine's input channels, interleaved.
    for frame in heard.chunks_exact(device_channels) {
        if ring.slots() < inputs {
            measured.dropped.fetch_add(1, Relaxed);
            continue;
        }
        for channel in 0..inputs {
            let _ = ring.push(frame.get(from + channel).copied().unwrap_or(0.0));
        }
    }
}

/// The real-time end of the input ring: each block's frames taken from it,
/// deinterleaved into the input buffer the engine is handed.
pub struct Inlet {
    ring: rtrb::Consumer<f32>,
    inputs: usize,
    measured: Arc<Measured>,
    /// None: every frame is kept, in its place (it may be recorded).
    spare: Option<Spare>,
    /// The device's buffer, frames, and its rate, Hz.
    buffer: usize,
    rate: usize,
    /// Frames to skip in the next block long enough to fade over.
    skip: usize,
}

/// The shortest block input is skipped in, in frames: the fade is as long.
const FADED_OVER: usize = 32;

/// How much input waits for no reason. A late output callback, or an input
/// clock a little fast, leaves frames in the ring that nothing takes out
/// again: from then on the player hears themselves that much later. What
/// was never needed over a while is skipped, over a fade.
struct Spare {
    /// The device's buffer, in frames: as much is left waiting, for the two
    /// streams' callbacks not coming evenly.
    margin: usize,
    /// How long the ring is watched before a skip, in frames: twice as long
    /// after each, so a pair of streams that needs what was skipped isn't
    /// robbed of it over and over.
    watch: usize,
    longest: usize,
    /// Frames watched so far, and the fewest that waited in them.
    seen: usize,
    fewest: usize,
}

impl Spare {
    fn new(margin: usize, hz: usize) -> Spare {
        Spare {
            margin: margin.max(1),
            watch: hz,
            longest: 60 * hz,
            seen: 0,
            fewest: usize::MAX,
        }
    }

    /// `frames` were taken and `waiting` are left: how many of those to skip.
    fn after(&mut self, frames: usize, waiting: usize) -> usize {
        self.fewest = self.fewest.min(waiting);
        self.seen += frames;
        if self.seen < self.watch {
            return 0;
        }
        let spare = self.fewest;
        (self.seen, self.fewest) = (0, usize::MAX);
        if spare <= 2 * self.margin {
            return 0;
        }
        self.watch = (2 * self.watch).min(self.longest);
        spare - self.margin
    }
}

impl Inlet {
    /// The ring (its producer for the input stream) and its real-time end,
    /// with room for four of the device's buffers (`buffer` frames) or of
    /// the engine's blocks, the longer.
    fn new(config: Config, buffer: u32, measured: Arc<Measured>) -> (rtrb::Producer<f32>, Inlet) {
        let inputs = usize::from(config.inputs);
        let (producer, ring) = rtrb::RingBuffer::new((4 * config.block_frames.max(buffer) as usize * inputs).max(1));
        (
            producer,
            Inlet {
                ring,
                inputs,
                measured,
                spare: None,
                buffer: buffer as usize,
                rate: config.rate.hz() as usize,
                skip: 0,
            },
        )
    }

    /// Played through live: what waits for no reason is skipped.
    fn live(mut self) -> Inlet {
        self.spare = Some(Spare::new(self.buffer, self.rate));
        self
    }

    /// The next `frames` of input into `input`; what isn't there is silent
    /// and counted. Real-time safe.
    pub fn take(&mut self, frames: u32, input: &mut AudioBuffer) {
        let frames = frames as usize;
        for channel in input.channels_mut() {
            channel[..frames].fill(0.0);
        }
        if self.inputs == 0 {
            return;
        }
        let have = (self.ring.slots() / self.inputs).min(frames);
        // From what was next to what is `skip` later, over the block.
        let skip = if have == frames && have >= FADED_OVER {
            std::mem::take(&mut self.skip).min(self.ring.slots() / self.inputs - have)
        } else {
            0
        };
        if let Ok(chunk) = self.ring.read_chunk((have + skip) * self.inputs) {
            let (first, second) = chunk.as_slices();
            let heard = |at: usize| first.get(at).or_else(|| second.get(at - first.len())).copied().unwrap_or(0.0);
            for (channel, to) in input.channels_mut().take(self.inputs).enumerate() {
                for (frame, to) in to[..have].iter_mut().enumerate() {
                    let (now, later) = (heard(frame * self.inputs + channel), heard((frame + skip) * self.inputs + channel));
                    *to = now + (later - now) * (frame + 1) as f32 / have as f32;
                }
            }
            chunk.commit_all();
        }
        let waiting = self.ring.slots() / self.inputs;
        if let Some(spare) = self.spare.as_mut().filter(|_| self.skip == 0) {
            self.skip = spare.after(frames, waiting);
        }
        self.measured.dropped.fetch_add((frames - have) as u64, Relaxed);
        self.measured.waiting.store(waiting as u32, Relaxed);
    }
}

/// The real-time half: splits the driver's interleaved buffer into blocks,
/// has the engine fill each, and interleaves what it played.
pub struct Interleaver {
    config: Config,
    callback: Box<dyn Callback>,
    block: AudioBuffer,
    input: AudioBuffer,
    inlet: Option<Inlet>,
    /// Frames asked for so far: the device's clock, shared with the status.
    frames: Arc<AtomicU64>,
    /// How far the device's clock has slipped behind the system's, ns:
    /// added to when a buffer is due. A stall (a dropout, the device
    /// stopping while an input opens on it) slips it by the stall, so it's
    /// late once, not every buffer after; a device clock a little slower
    /// than the system's slips it a little every buffer, so its drift never
    /// adds up to a block.
    slip: u64,
}

/// The share of each buffer's lateness the clock slips by, as a shift: an
/// eighth. A device clock 100 ppm slow (0.5 us a 256-frame block) then
/// settles 4 us late, and jitter never piles up.
const DRIFT_SHIFT: u32 = 3;

impl Interleaver {
    pub fn new(config: Config, callback: Box<dyn Callback>, frames: Arc<AtomicU64>) -> Self {
        Self {
            config,
            block: AudioBuffer::new(config.channels, config.block_frames),
            input: AudioBuffer::new(config.inputs, config.block_frames),
            inlet: None,
            callback,
            frames,
            slip: 0,
        }
    }

    fn resize_output(&mut self, channels: u16) {
        if channels != self.config.channels {
            self.block = AudioBuffer::new(channels, self.config.block_frames);
            self.config.channels = channels;
        }
    }

    /// Each block's input taken from `inlet`.
    pub fn with_inlet(self, inlet: Inlet) -> Self {
        Self {
            inlet: Some(inlet),
            ..self
        }
    }

    /// When the next buffer is due, ns after frame 0: where a stream opened
    /// again starts counting.
    fn due_nanos(&self) -> u64 {
        self.frames.load(Relaxed).saturating_mul(1_000_000_000) / u64::from(self.config.rate.hz().max(1)) + self.slip
    }

    /// Fill `out` (interleaved, every channel), woken `now_nanos` after
    /// frame 0 was due. Real-time safe.
    pub fn fill(&mut self, out: &mut [f32], output_at: usize, now_nanos: u64) {
        let channels = usize::from(self.config.channels.max(1)) + output_at;
        let mut clock = self.frames.load(Relaxed);
        // When this buffer was due: the frames played so far, at the rate,
        // after what the device's clock has slipped.
        let due = clock.saturating_mul(1_000_000_000) / u64::from(self.config.rate.hz()) + self.slip;
        let mut late = now_nanos.saturating_sub(due);
        // Later than a block is a dropout, counted once: what comes after
        // it is due from here. Less is jitter, or drift, followed slowly.
        let first = (out.len() / channels).min(self.config.block_frames as usize) as u32;
        self.slip += if late > self.config.rate.nanos(first) {
            late
        } else {
            late >> DRIFT_SHIFT
        };
        for chunk in out.chunks_mut(channels * self.config.block_frames as usize) {
            let frames = (chunk.len() / channels) as u32;
            if let Some(inlet) = &mut self.inlet {
                inlet.take(frames, &mut self.input);
            }
            self.callback
                .block(&Block::new(clock, frames, self.config.rate), late, &self.input, &mut self.block);
            for (n, frame) in chunk.chunks_exact_mut(channels).enumerate() {
                for (channel, sample) in frame.iter_mut().enumerate() {
                    *sample = channel
                        .checked_sub(output_at)
                        .and_then(|channel| self.block.channel(channel).get(n))
                        .copied()
                        .unwrap_or(0.0);
                }
            }
            clock += u64::from(frames);
            late = 0; // the rest of this buffer was asked for at once
        }
        self.frames.store(clock, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    mod conformance;

    use time::SampleRate;

    use super::*;

    architect::rt::count_allocations!();

    const CONFIG: Config = Config {
        rate: SampleRate::constant(48_000),
        block_frames: 4,
        channels: 2,
        inputs: 1,
    };

    /// The interface plugged in, its outputs there before its inputs:
    /// PipeWire's monitor of the outputs isn't the guitar.
    #[test]
    fn what_an_output_plays_is_never_an_interfaces_input() {
        use cpal::DeviceDirection::{Duplex, Input};
        assert_eq!(capturing(&[Duplex], true), None, "wait for the inputs");
        assert_eq!(capturing(&[Duplex, Input], true), Some(1));
        assert_eq!(capturing(&[Duplex], false), Some(0), "one device both ways");
        assert_eq!(capturing(&[], false), None);
    }

    /// What PipeWire lists beside its devices: its stand-ins for the
    /// default ones, and each program that plays or records.
    #[test]
    fn a_person_chooses_between_devices_with_the_systems_default_first() {
        use cpal::DeviceDirection::{Duplex, Input, Output};
        let listed = |devices: &[(&str, cpal::DeviceDirection)]| devices.iter().map(|(name, way)| ((*name).to_owned(), *way)).collect();
        let outputs = listed(&[
            ("default_sink", Duplex),
            ("default_output", Output),
            ("Speakers via PCI", Duplex),
            ("Galaxy 32 via USB", Duplex),
            ("unknown", Output),
            ("A program's sound", Output),
        ]);
        assert_eq!(
            to_choose(outputs, |way| way == Duplex),
            [SYSTEM_DEFAULT, "Speakers via PCI", "Galaxy 32 via USB"]
        );
        let inputs = listed(&[
            ("default_sink", Duplex),
            ("default_input", Input),
            ("Speakers via PCI", Duplex),
            ("Galaxy 32 via USB", Duplex),
            ("Galaxy 32 via USB", Input),
            ("Microphone", Input),
            ("Microphone", Input),
            ("unknown", Input),
        ]);
        assert_eq!(
            to_choose(inputs, |way| way == Input),
            [SYSTEM_DEFAULT, "Galaxy 32 via USB", "Microphone"]
        );
        assert_eq!(to_choose(Vec::new(), |_| true), [SYSTEM_DEFAULT], "none plugged in");
        assert!(listens("echo-cancel-capture") && listens("input.loopback-7-1"));
        assert!(!listens("alsa_input.usb-Galaxy.multichannel-input") && !listens("echo-cancel-source"));
    }

    #[test]
    fn the_input_open_is_the_systems_default_only_when_that_was_chosen_or_nothing_was() {
        let choice = |output: &str, input: &str| Choice {
            output: output.into(),
            input: input.into(),
            ..Default::default()
        };
        assert!(choice("", "").is_default_output() && choice("", "").is_default_input());
        assert!(choice("Galaxy 32", SYSTEM_DEFAULT).is_default_input());
        assert!(!choice("Galaxy 32", "").is_default_input(), "the interface's own");
        assert!(!choice("", "Galaxy 32").is_default_input());
        // The name of one that was open stays with it, and isn't open.
        let mut card = SoundCard::choosing(choice("", "Galaxy 32"));
        assert_eq!(card.opened(), (None, None), "nothing yet");
        card.config = Some(CONFIG);
        card.input = Arc::new(Mutex::new(Some((SYSTEM_DEFAULT.to_owned(), 2))));
        assert_eq!(card.opened(), (Some(SYSTEM_DEFAULT.to_owned()), None), "the interface is off");
        card.input = Arc::new(Mutex::new(Some(("Galaxy 32".to_owned(), 32))));
        card.lost.input_open.store(true, Relaxed);
        assert_eq!(card.opened().1.as_deref(), Some("Galaxy 32"));
        card.lost.input.store(true, Relaxed);
        assert_eq!(card.opened().1, None, "unplugged");
        card.lost.output.store(true, Relaxed);
        assert_eq!(card.opened(), (None, None), "nor is there one to play on");
    }

    #[test]
    fn a_rig_counts_its_channel_on_its_own_interface_only() {
        let choice = |input: &str| Choice {
            output: "Galaxy 32".into(),
            input: input.into(),
            input_from: 4,
            ..Default::default()
        };
        assert_eq!(first_channel(&choice(""), "Galaxy 32 via PCI"), 4, "its own inputs");
        assert_eq!(
            first_channel(&choice(SYSTEM_DEFAULT), "Galaxy 32 via PCI"),
            4,
            "the system's default is the same one"
        );
        assert_eq!(first_channel(&choice(SYSTEM_DEFAULT), "Microphone"), 0);
    }

    #[test]
    fn a_setups_name_finds_the_device_any_case_spaces_aside() {
        assert!(matches_name("Galaxy 32", "Galaxy32"), "PipeWire's name for the setup's interface");
        assert!(matches_name("Galaxy32", "galaxy 32"));
        assert!(matches_name("Arturia MiniFuse 4", "MiniFuse 4"));
        assert!(!matches_name("Galaxy 32", "Galaxy 64"));
        // As the settings list it, with how it's connected.
        assert!(is_whole("Galaxy 32 via PCI", "Galaxy 32 via PCI"));
        assert!(!is_whole("Galaxy 32 via PCI", "Galaxy 32"));
    }

    #[test]
    fn a_stream_whose_device_goes_is_lost_and_a_missed_buffer_is_a_glitch() {
        use cpal::ErrorKind as K;
        let (lost, xruns) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let mut say = on_error(lost.clone(), xruns.clone());
        say(cpal::Error::new(K::Xrun));
        say(cpal::Error::new(K::DeviceChanged));
        assert_eq!((lost.load(Relaxed), xruns.load(Relaxed)), (false, 1), "it plays on");
        say(cpal::Error::new(K::DeviceNotAvailable));
        assert_eq!((lost.load(Relaxed), xruns.load(Relaxed)), (true, 1));
        assert_eq!(trouble(K::StreamInvalidated), Trouble::Lost, "the system changed its rate");
    }

    #[test]
    fn a_card_refused_is_lost_with_the_engine_kept() {
        let mut card = SoundCard::choosing(Choice {
            output: "no device is called this".into(),
            ..Choice::default()
        });
        assert!(!card.lost(), "not open is not lost");
        card.config = Some(CONFIG);
        card.resting = Some(Interleaver::new(CONFIG, ramp(Arc::default()), card.frames.clone()));
        assert_eq!(card.wake(), Err(DeviceError::NoDevice));
        assert!(card.lost() && card.status().lost);
        assert_eq!(card.wake(), Err(DeviceError::NoDevice), "and tried again as often as asked");
        assert!(card.resting.is_some());
    }

    #[test]
    fn a_card_not_there_at_the_start_is_waited_for() {
        let away = Choice {
            output: "no device is called this".into(),
            ..Choice::default()
        };
        let mut card = SoundCard::choosing(away.clone());
        assert_eq!(card.open(CONFIG, ramp(Arc::default())), Err(DeviceError::NoDevice));
        assert!(!card.lost(), "refused, and not waited for");
        let mut card = SoundCard::choosing(away.clone());
        let seen = Arc::default();
        assert_eq!(card.open_or_wait(CONFIG, ramp(Arc::clone(&seen))), Ok(()));
        assert!(card.lost() && card.stands_in() && card.status().config == Some(CONFIG));
        // Time goes on without it, and on from there each time it's tried.
        let plays_on = || {
            let had = seen.lock().unwrap().len();
            let end = Instant::now() + std::time::Duration::from_secs(10);
            while seen.lock().unwrap().len() < had + 8 {
                assert!(Instant::now() < end, "no blocks");
                thread::yield_now();
            }
        };
        plays_on();
        assert_eq!(card.wake(), Err(DeviceError::NoDevice), "looked for as one that went");
        plays_on();
        assert_eq!(card.reopen(away), Err(DeviceError::NoDevice), "another chosen meanwhile");
        plays_on();
        assert!(card.lost() && card.stands_in());
        assert_eq!(card.rest(), Ok(()));
        let seen = seen.lock().unwrap();
        assert!(seen.windows(2).all(|pair| pair[1].0 == pair[0].0 + u64::from(pair[0].1)));
        assert!(seen.iter().all(|(_, _, late)| *late == 0));
    }

    /// Plays frame `n` of the clock as `n` on the left and `-n` on the
    /// right, and records each block's start, length and lateness.
    fn ramp(seen: Arc<std::sync::Mutex<Vec<(u64, u32, u64)>>>) -> Box<dyn Callback> {
        Box::new(move |block: &Block, late: u64, _: &AudioBuffer, out: &mut AudioBuffer| {
            seen.lock().unwrap().push((block.start, block.frames, late));
            for n in 0..block.frames as usize {
                let at = (block.start + n as u64) as f32;
                out.channel_mut(0)[n] = at;
                out.channel_mut(1)[n] = -at;
            }
        })
    }

    #[test]
    fn reopening_resizes_only_the_device_buffer() {
        let callback = |block: &Block, _: u64, _: &AudioBuffer, out: &mut AudioBuffer| {
            for (index, channel) in out.channels_mut().enumerate() {
                channel[..block.frames as usize].fill(index as f32 + 1.);
            }
        };
        let mut io = Interleaver::new(CONFIG, Box::new(callback), Arc::default());
        for width in [25u16, 2, 1] {
            io.resize_output(width);
            let mut samples = vec![0.; (width as usize + 1) * 10];
            io.fill(&mut samples, 1, 0);
            for frame in samples.chunks_exact(width as usize + 1) {
                assert_eq!(frame[0], 0.);
                assert_eq!(frame[width as usize], width as f32);
            }
        }
    }

    #[test]
    fn a_driver_buffer_is_split_into_blocks_and_interleaved() {
        let seen = Arc::default();
        let mut interleaver = Interleaver::new(CONFIG, ramp(Arc::clone(&seen)), Arc::default());
        let mut out = [9.0; 2 * 10]; // ten frames: blocks of 4, 4 and 2
        interleaver.fill(&mut out, 0, 0);
        assert_eq!(*seen.lock().unwrap(), [(0, 4, 0), (4, 4, 0), (8, 2, 0)]);
        assert_eq!(out[..6], [0.0, -0.0, 1.0, -1.0, 2.0, -2.0]);
        assert_eq!(out[18..], [9.0, -9.0]);
        let mut next = [0.0; 2];
        interleaver.fill(&mut next, 0, 1_000_000);
        assert_eq!(next, [10.0, -10.0], "the clock carries on");
    }

    #[test]
    fn input_waiting_in_the_ring_is_handed_over_and_what_is_missing_is_silent_and_counted() {
        let measured = Arc::new(Measured::default());
        let (mut ring, mut inlet) = Inlet::new(CONFIG, 0, measured.clone());
        for sample in [1.0, 2.0, 3.0] {
            ring.push(sample).unwrap();
        }
        let mut input = AudioBuffer::new(1, 4);
        inlet.take(4, &mut input);
        assert_eq!(input.channel(0), [1.0, 2.0, 3.0, 0.0]);
        assert_eq!(measured.dropped.load(Relaxed), 1, "the missing frame is counted");
        for sample in [4.0, 5.0, 6.0, 7.0, 8.0] {
            ring.push(sample).unwrap();
        }
        inlet.take(4, &mut input);
        assert_eq!(input.channel(0), [4.0, 5.0, 6.0, 7.0]);
        assert_eq!(measured.waiting.load(Relaxed), 1, "one frame waits: part of the input latency");
    }

    /// The output's callback came late once: what the input heard meanwhile
    /// waits in the ring from then on, and the player hears themselves that
    /// much later. It's skipped, with no step.
    #[test]
    fn input_left_waiting_by_a_late_callback_is_skipped() {
        let measured = Arc::new(Measured::default());
        let (mut ring, inlet) = Inlet::new(
            Config {
                block_frames: 4096,
                ..CONFIG
            },
            128,
            measured.clone(),
        );
        let mut inlet = inlet.live();
        let mut at = 0u32;
        let mut hear = |ring: &mut rtrb::Producer<f32>, frames: u32| {
            for _ in 0..frames {
                ring.push((at as f32 * 0.01).sin()).unwrap();
                at += 1;
            }
        };
        hear(&mut ring, 2048);
        let mut input = AudioBuffer::new(1, 128);
        let (mut last, mut step) = (0.0f32, 0.0f32);
        for _ in 0..2 * 48_000 / 128 {
            hear(&mut ring, 128);
            inlet.take(128, &mut input);
            for sample in input.channel(0) {
                step = step.max((sample - last).abs());
                last = *sample;
            }
        }
        assert_eq!(measured.waiting.load(Relaxed), 128, "one buffer still waits, for uneven callbacks");
        assert_eq!(measured.dropped.load(Relaxed), 0);
        assert!(step < 0.05, "skipped over a fade: {step}");
    }

    /// An input that doesn't open leaves the ring for the next try.
    #[test]
    fn a_refused_input_hands_the_ring_back() {
        let (ring, _inlet) = Inlet::new(CONFIG, 0, Arc::default());
        let (back, from) = mpsc::channel();
        drop(Lent { ring: Some(ring), back });
        assert!(from.try_recv().is_ok());
    }

    #[test]
    fn lateness_is_measured_against_when_the_buffer_was_due() {
        let seen = Arc::default();
        let mut interleaver = Interleaver::new(CONFIG, ramp(Arc::clone(&seen)), Arc::new(AtomicU64::new(48_000)));
        // Frame 48,000 was due one second in; woken at 1.002 s, it's 2 ms late.
        interleaver.fill(&mut [0.0; 8], 0, 1_002_000_000);
        assert_eq!(seen.lock().unwrap()[0], (48_000, 4, 2_000_000));
        interleaver.fill(&mut [0.0; 8], 0, 0);
        assert_eq!(seen.lock().unwrap()[1].2, 0, "early is not late");
    }

    /// A stream reopened (`SoundCard::reopen`): its callback dropped with
    /// it hands the engine back, and the next stream plays on from the
    /// frame the last one stopped at, its first buffer due then, not late.
    #[test]
    fn a_closed_stream_hands_the_engine_back_to_go_on_from_its_frame() {
        let seen = Arc::default();
        let (back, from_stream) = mpsc::channel();
        let mut handback = Handback {
            interleaver: Some(Interleaver::new(CONFIG, ramp(Arc::clone(&seen)), Arc::default())),
            back,
        };
        handback.interleaver.as_mut().unwrap().fill(&mut [0.0; 2 * 8], 0, 0);
        drop(handback);
        let mut interleaver = from_stream.try_recv().expect("the engine handed back");
        let due = interleaver.due_nanos();
        assert_eq!(due, 8 * 1_000_000_000 / 48_000, "frame 8 is due next");
        interleaver.fill(&mut [0.0; 2 * 4], 0, due);
        assert_eq!(seen.lock().unwrap().last(), Some(&(8, 4, 0)), "on from frame 8, on time");
    }

    /// The blocks reported later than their own length (what the engine
    /// counts as xruns), of callbacks of `frames` each woken at `when(k)`.
    fn late_blocks(config: Config, frames: usize, callbacks: u64, when: impl Fn(u64) -> u64) -> Vec<u64> {
        let seen: Arc<std::sync::Mutex<Vec<(u64, u32, u64)>>> = Arc::default();
        let mut interleaver = Interleaver::new(config, ramp(Arc::clone(&seen)), Arc::default());
        let mut out = vec![0.0; frames * usize::from(config.channels)];
        let mut late = Vec::new();
        for k in 0..callbacks {
            interleaver.fill(&mut out, 0, when(k));
            let mut seen = seen.lock().unwrap();
            late.extend(
                seen.drain(..)
                    .filter(|(_, frames, late)| *late > config.rate.nanos(*frames))
                    .map(|(start, ..)| start),
            );
        }
        late
    }

    /// voyager: AudioHealth's xruns were every block. One stall (the device
    /// stopped a while: a real dropout, or an input opened on it) is one
    /// late block; the buffers after it come on time from there and aren't
    /// late too.
    #[test]
    fn a_stall_is_late_once_not_every_buffer_after() {
        let period = CONFIG.rate.nanos(8);
        let stall = 20_000_000;
        let when = |k: u64| k * period + if k >= 10 { stall } else { 0 };
        assert_eq!(late_blocks(CONFIG, 8, 100, when), [80], "the block after the stall, and no other");
    }

    /// A device clock a little slower than the system's (100 ppm) never
    /// adds up to a late block, however long it plays: 200,000 blocks of
    /// 256 frames (17 minutes; 107 ms of drift all told).
    #[test]
    fn a_device_clock_slower_than_the_systems_is_never_late() {
        let config = Config {
            block_frames: 256,
            ..CONFIG
        };
        let period = config.rate.nanos(256) as f64;
        assert!(late_blocks(config, 256, 200_000, |k| (k as f64 * period * 1.000_1) as u64).is_empty());
    }

    /// Says the other threads are to stop, even when the test panics.
    struct Over<'a>(&'a std::sync::atomic::AtomicBool);

    impl Drop for Over<'_> {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }

    /// What the driver's two threads run, with the status read from a third:
    /// the output's callback filling buffers that don't divide into blocks,
    /// woken on time, a little late and after a stall, and taking the input's
    /// frames from the ring; the input's callback pushing frames into it (it
    /// fills now and then and drops what doesn't fit). Neither thread
    /// allocates or frees.
    #[test]
    fn the_output_and_input_callbacks_allocate_nothing_while_the_status_is_read() {
        let config = Config {
            block_frames: 64,
            inputs: 2,
            ..CONFIG
        };
        let (frames, measured) = (Arc::new(AtomicU64::new(0)), Arc::new(Measured::default()));
        let (mut ring, inlet) = Inlet::new(config, 200, measured.clone());
        let latest = Arc::new(AtomicU64::new(0));
        let seen = latest.clone();
        let callback = Box::new(move |block: &Block, late: u64, input: &AudioBuffer, out: &mut AudioBuffer| {
            seen.fetch_max(late, Relaxed);
            for n in 0..block.frames as usize {
                out.channel_mut(0)[n] = input.channel(0)[n] + input.channel(1)[n];
                out.channel_mut(1)[n] = block.start as f32;
            }
        });
        let mut interleaver = Interleaver::new(config, callback, frames.clone()).with_inlet(inlet);
        let card = SoundCard {
            frames,
            measured,
            ..SoundCard::default()
        };
        let done = std::sync::atomic::AtomicBool::new(false);
        // Three device channels a frame, the engine's inputs the last two.
        let heard = [0.25_f32; 3 * 96];
        let mut out = [0.0_f32; 2 * 200];
        let (callbacks, pushed) = thread::scope(|scope| {
            let input = scope.spawn(|| {
                let capturing = Capture {
                    inputs: 2,
                    device_channels: 3,
                    from: 1,
                };
                architect::rt::assert_no_alloc(|| {
                    let mut pushed = 0_u64;
                    while !done.load(Relaxed) {
                        capture(&mut ring, &card.measured, &heard, capturing);
                        pushed += 1;
                        thread::yield_now();
                    }
                    pushed
                })
            });
            // What `status` reads, from the control side's thread (the card itself isn't `Sync`).
            let reader = scope.spawn(|| {
                let mut reads = 0_u64;
                while !done.load(Relaxed) {
                    reads += u64::from(card.frames.load(Relaxed) > 0)
                        + card.measured.waiting.load(Relaxed) as u64
                        + card.measured.dropped.load(Relaxed) % 2;
                    thread::yield_now();
                }
                reads
            });
            let over = Over(&done);
            let callbacks = architect::rt::assert_no_alloc(|| {
                let mut callbacks = 0_u64;
                for k in 0..20_000_u64 {
                    // On time; every 5th a little late; every 997th after a stall.
                    let late = if k % 997 == 996 {
                        50_000_000
                    } else if k % 5 == 0 {
                        300_000
                    } else {
                        0
                    };
                    let now = interleaver.due_nanos() + late;
                    interleaver.fill(&mut out, usize::from(k % 3 == 0), now);
                    callbacks += 1;
                }
                callbacks
            });
            drop(over);
            reader.join().expect("the status reader finished");
            (callbacks, input.join().expect("the input callback finished"))
        });
        assert!(
            pushed > 0 && callbacks == 20_000,
            "{pushed} input callbacks, {callbacks} output callbacks"
        );
        assert!(latest.load(Relaxed) >= 50_000_000, "the stall was seen");
        assert!(card.status().frames > 0, "the status counts the frames asked for");
    }
}
