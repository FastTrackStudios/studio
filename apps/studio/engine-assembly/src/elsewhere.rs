//! The song on another machine, home, whose engine plays it, and this one
//! its window and its speakers.
//!
//! The whole app stays as it is: every screen asks this engine, as ever, and
//! this engine answers with what is heard from home. While [`Elsewhere`] is
//! on:
//!
//! - the device plays what the line brings ([`Ears`], in its callback) in
//!   place of this engine's own mix, which is let go of;
//! - the transport is home's as it's heard, and a move of it is sent there
//!   ([`Transport`]);
//! - the meters are home's, with the sound they were read from;
//! - a recording that isn't on this machine is drawn from what home says it
//!   looks like, asked for as it's looked at ([`Peaks`]);
//! - an effect's window shows what the effect shows there, asked for while
//!   it's open.
//!
//! The project needs nothing: it's a copy in home's session, as every
//! window's is. The line itself is the app's to keep ([`Away`]).

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use actions::{Action, ActionError, Refusal};
use audio::AudioBuffer;
use home_machine::{
    desk::{Hand, Listening, News, Say},
    effects::{Feeds, Looks, Question, Reading},
    heard::Far,
};
use media::{Built, MediaError, MediaId, MediaPeaks};
use parameters::Address;
use project_file::ProjectFileAction;
use sound_stream::{Hearing, Moment, Speaker};
use time::{Block, SampleRate};
use transport::{TransportAction, TransportError, TransportState};

use crate::meters::MixLevels;

mod strips;

/// The way home, as the engine needs it.
pub trait Away: Send + Sync {
    /// Say it to home, in its turn; false when it can't be reached.
    fn say(&self, say: Say) -> bool;
    /// A recording is being looked at, and home hasn't said yet what it looks
    /// like: asked for once. Quick, for a window asks as it draws.
    fn look_at(&self, media: &MediaId);
    /// Effects are being looked at: ask what they show. The answer, or that
    /// there's none, is what
    /// [`home_shows_effects`](crate::Engine::home_shows_effects) is told.
    /// As quick.
    fn look_into(&self, question: Question);
}

/// Shared by whatever of the engine answers for home.
#[derive(Default)]
pub(crate) struct Elsewhere {
    on: AtomicBool,
    now: Mutex<Option<Now>>,
    peaks: RwLock<HashMap<MediaId, Option<Arc<MediaPeaks>>>>,
    version: AtomicU64,
}

struct Now {
    away: Arc<dyn Away>,
    far: Far,
    looks: Looks,
    hearing: Option<Hearing>,
}

impl Now {
    /// Home's frame that's heard now; none while it's silent.
    fn heard(&self) -> Option<u64> {
        let hearing = self.hearing.as_ref()?;
        let moment = hearing.moment()?;
        // Nothing new for a while: it's silent, and so are the meters.
        (hearing.now() < moment.here + SILENT_AFTER).then_some(moment.clock)
    }
}

impl Elsewhere {
    pub(crate) fn is_on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    fn now(&self) -> MutexGuard<'_, Option<Now>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The song is where `away` goes, from now on; or here again.
    fn set(&self, away: Option<Arc<dyn Away>>) {
        let on = away.is_some();
        *self.now() = away.map(|away| Now {
            away,
            far: Far::default(),
            looks: Looks::default(),
            hearing: None,
        });
        self.on.store(on, Ordering::Release);
        self.forget_peaks();
    }

    fn forget_peaks(&self) {
        self.peaks.write().unwrap_or_else(PoisonError::into_inner).clear();
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    /// What `with` makes of it; none while the song is here.
    fn with<T>(&self, with: impl FnOnce(&mut Now) -> T) -> Option<T> {
        self.is_on().then(|| self.now().as_mut().map(with)).flatten()
    }

    fn execute(&self, action: TransportAction) -> Result<(), TransportError> {
        let sent = self.with(|now| {
            // Said while it's held: moves go in the order they were made.
            let say = now.far.asks(action);
            let sent = now.away.say(say.clone());
            if let (false, Say::Move { number, .. }) = (sent, say) {
                let why = String::new();
                now.far.hear(News::Refused { number, why });
            }
            sent
        });
        if sent == Some(true) {
            Ok(())
        } else {
            Err(TransportError::HomeAway)
        }
    }

    /// What home's meters read as the frame that's heard was made.
    pub(crate) fn levels(&self) -> Option<MixLevels> {
        self.meters(|meters| MixLevels {
            master: meters.master,
            tracks: meters.tracks.iter().map(|(track, levels)| (*track, *levels)).collect(),
        })
    }

    pub(crate) fn meters<T>(&self, read: impl FnOnce(&home_machine::heard::Meters) -> T) -> Option<T> {
        self.with(|now| {
            let heard = now.heard();
            read(now.far.meters(heard))
        })
    }

    /// What the effect of `slot` shows of itself at home, as it's heard: none
    /// while the song is here. Asking is what has home asked.
    pub(crate) fn effect_feeds(&self, slot: u64) -> Option<Option<Feeds>> {
        self.with(|now| {
            let clock = now.hearing.as_ref()?.now();
            if let Some(question) = now.looks.look(slot, clock) {
                now.away.look_into(question);
            }
            let heard = now.heard();
            now.looks.shown(slot, heard)
        })
    }

    /// A hand on a control of the song: true when that's elsewhere, and home
    /// is told.
    pub(crate) fn hand(&self, on: &Address, does: Hand) -> bool {
        // Not reached: home lets go of it by itself.
        self.with(|now| now.away.say(Say::Hand { on: on.clone(), does })).is_some()
    }

    pub(crate) fn measure_afresh(&self) {
        self.with(|now| now.away.say(Say::MeasureAfresh));
    }

    /// Whether somebody listens at home: none while the song is here, and
    /// until home says.
    fn listening(&self) -> Option<Listening> {
        self.with(|now| now.far.listening()).flatten()
    }

    /// The owner listens at home, or no more, as home is told from here; none
    /// only asks how it is. True when the song is there.
    fn listens(&self, on: Option<bool>) -> bool {
        // Not reached: it's as it was there, and home says so once it's back.
        self.with(|now| now.away.say(Say::Listening { on })).is_some()
    }
}

/// Frames: a quarter of a second or less, at any rate.
const SILENT_AFTER: u64 = 11_025;

/// The transport a window asks: the engine's own, or home's as it's heard.
pub(crate) struct Transport<T> {
    pub(crate) here: T,
    pub(crate) elsewhere: Arc<Elsewhere>,
}

impl<T: transport::Transport> Transport<T> {
    fn heard(&self, of: impl FnOnce(&Far, Option<Moment>, u64, SampleRate) -> TransportState) -> Option<TransportState> {
        self.elsewhere.with(|now| {
            let moment = now.hearing.as_ref().and_then(Hearing::moment);
            let rate = self.here.state().rate;
            of(&now.far, moment, now.far.clock(self.here.now(), rate), rate)
        })
    }
}

impl<T: transport::Transport> transport::Transport for Transport<T> {
    fn execute(&self, action: TransportAction) -> Result<(), TransportError> {
        if self.elsewhere.is_on() {
            self.elsewhere.execute(action)
        } else {
            self.here.execute(action)
        }
    }

    fn state(&self) -> TransportState {
        self.heard(Far::state).unwrap_or_else(|| self.here.state())
    }

    fn sent(&self) -> TransportState {
        self.heard(Far::sent).unwrap_or_else(|| self.here.sent())
    }

    fn now(&self) -> u64 {
        let there = self.elsewhere.with(|now| now.far.clock(self.here.now(), self.here.state().rate));
        there.unwrap_or_else(|| self.here.now())
    }

    fn states(&self) -> architect::Subscription<TransportState> {
        self.here.states()
    }
}

/// The peaks a window asks for: of files here, or what home has said.
pub(crate) struct Peaks<P> {
    pub(crate) here: P,
    pub(crate) elsewhere: Arc<Elsewhere>,
}

impl<P: media::PeakStore> media::PeakStore for Peaks<P> {
    fn peaks(&self, id: MediaId) -> Option<Arc<MediaPeaks>> {
        if !self.elsewhere.is_on() {
            return self.here.peaks(id);
        }
        let told = &self.elsewhere.peaks;
        if let Some(asked) = told.read().unwrap_or_else(PoisonError::into_inner).get(&id) {
            return asked.clone();
        }
        told.write().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), None);
        self.elsewhere.with(|now| now.away.look_at(&id));
        None
    }

    fn build(&self, id: MediaId) -> Result<Built, MediaError> {
        self.here.build(id)
    }

    fn build_beside(&self, id: MediaId) -> Result<Built, MediaError> {
        self.here.build_beside(id)
    }

    fn set_folder(&self, folder: String) {
        self.here.set_folder(folder);
    }

    fn version(&self) -> u64 {
        self.here.version() + self.elsewhere.version.load(Ordering::Acquire)
    }
}

enum Word {
    /// The song is here: this engine's own mix.
    Here,
    /// It's elsewhere, and this is what's heard of it; nothing until there is.
    There(Option<Box<Speaker>>),
}

/// The callback's end: what it plays in place of this engine's mix. It never
/// allocates, frees or waits.
pub(crate) struct Ears {
    words: rtrb::Consumer<Word>,
    spent: rtrb::Producer<Box<Speaker>>,
    there: bool,
    speaker: Option<Box<Speaker>>,
    sound: Vec<f32>,
}

/// And the control side's.
pub(crate) struct Mouth {
    words: rtrb::Producer<Word>,
    spent: rtrb::Consumer<Box<Speaker>>,
}

/// Changes of speaker on the way at once: a line that comes back brings one.
const CHANGES: usize = 16;

pub(crate) fn ears(block_frames: u32) -> (Mouth, Ears) {
    let (words, heard) = rtrb::RingBuffer::new(CHANGES);
    // Room for each that went in, and the one it had.
    let (done, spent) = rtrb::RingBuffer::new(CHANGES * 2);
    (
        Mouth { words, spent },
        Ears {
            words: heard,
            spent: done,
            there: false,
            speaker: None,
            sound: vec![0.0; block_frames as usize * 2],
        },
    )
}

impl Mouth {
    fn say(&mut self, word: Word) {
        while self.spent.pop().is_ok() {}
        // A device that has stopped takes none: it's silent all the same.
        if self.words.push(word).is_err() {
            tracing::warn!("the sound device isn't running: it hasn't been told where the song is");
        }
    }
}

impl Ears {
    /// Real-time safe.
    pub(crate) fn process(&mut self, block: &Block, out: &mut AudioBuffer) {
        while !self.spent.is_full()
            && let Ok(word) = self.words.pop()
        {
            let (there, speaker) = match word {
                Word::Here => (false, None),
                Word::There(speaker) => (true, speaker),
            };
            self.there = there;
            if let Some(old) = std::mem::replace(&mut self.speaker, speaker) {
                // There's room: it was looked for above.
                let _: Result<(), _> = self.spent.push(old);
            }
        }
        if !self.there {
            return;
        }
        let frames = (block.frames as usize).min(self.sound.len() / 2);
        let sound = &mut self.sound[..frames * 2];
        match &mut self.speaker {
            Some(speaker) => speaker.fill(block.start, sound),
            None => sound.fill(0.0),
        }
        for (side, channel) in out.channels_mut().enumerate() {
            let channel = &mut channel[..frames];
            match side {
                0 | 1 => channel
                    .iter_mut()
                    .zip(sound.as_chunks::<2>().0)
                    .for_each(|(out, frame)| *out = frame[side]),
                _ => channel.fill(0.0),
            }
        }
    }
}

impl crate::Engine {
    /// The song is on the machine `away` goes to: everything this engine is
    /// asked is answered with what's heard from there, until
    /// [`come_home`](Self::come_home).
    pub fn go_elsewhere(&self, away: Arc<dyn Away>) {
        self.elsewhere.set(Some(away));
        self.elsewhere.listens(None);
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).go_elsewhere();
        self.say_to_device(Word::There(None));
    }

    /// Songs are played on this machine again, from the next one opened:
    /// the one open is the other's, whose recordings aren't here.
    pub fn come_home(&self) {
        if !self.is_elsewhere() {
            return;
        }
        self.elsewhere.set(None);
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).come_home();
        self.say_to_device(Word::Here);
    }

    /// Whether the song is on another machine.
    #[must_use]
    pub fn is_elsewhere(&self) -> bool {
        self.elsewhere.is_on()
    }

    /// What's heard from home from now on comes from `speaker`.
    pub fn hear_home(&self, speaker: Speaker, hearing: Hearing) {
        self.elsewhere.with(|now| now.hearing = Some(hearing));
        self.say_to_device(Word::There(Some(Box::new(speaker))));
    }

    fn say_to_device(&self, word: Word) {
        self.mouth.lock().unwrap_or_else(PoisonError::into_inner).say(word);
    }

    /// Refused when `action` listens to files that are on the machine the
    /// song is on, and that's another.
    ///
    /// # Errors
    /// The song is elsewhere.
    pub fn listens_here(&self, action: &Action) -> Result<(), Refusal> {
        match self.not_here(action) {
            Some(Err(why)) => Err(why),
            _ => Ok(()),
        }
    }

    /// `action`, when it's one that works with files, inputs or a whole mix
    /// this machine hasn't got while the song is on another: saving is asked
    /// of that one, the rest is refused.
    pub(crate) fn not_here(&self, action: &Action) -> Option<Result<Option<serde_json::Value>, Refusal>> {
        if !self.is_elsewhere() {
            return None;
        }
        let refused = || {
            let name = action.name().to_string();
            Some(Err(Refusal::Action(ActionError::SongElsewhere { name })))
        };
        match action {
            Action::ProjectFile(ProjectFileAction::SaveSession { to: None }) => {
                // It goes another way than the edits do, and home saves what
                // it has: asked once that's all of them.
                self.take_in_windows(std::time::Duration::ZERO);
                self.session_host.announce();
                let away = self.elsewhere.with(|now| now.away.clone())?;
                let said = self.session_host.once_heard(move || away.say(Say::Save));
                Some(if said {
                    Ok(None)
                } else {
                    Err(Refusal::Transport(TransportError::HomeAway))
                })
            }
            Action::Recorder(_)
            | Action::VideoCapture(_)
            | Action::Analysis(_)
            | Action::Listen(_)
            | Action::Streaming(_)
            | Action::MediaFinding(_)
            | Action::ProjectFile(_)
            | Action::ProjectExport(_)
            | Action::GainStaging(_)
            | Action::MixCheck(mix_check::MixCheckQuery::CheckMix { listen: Some(_), .. })
            | Action::CompAnalysis(_)
            | Action::Reference(_)
            | Action::Mastering(_)
            | Action::Perform(_) => refused(),
            _ => None,
        }
    }

    /// The line home is new: what was said on the last one is settled.
    pub fn home_is_back(&self) {
        self.elsewhere.with(|now| {
            now.far.starts_again();
            now.looks.starts_again();
        });
        self.elsewhere.listens(None);
    }

    /// Whether somebody listens where the song plays, here or at home, and
    /// whether that's this device's to switch; none until home says.
    #[must_use]
    pub fn listening(&self) -> Option<Listening> {
        if self.is_elsewhere() {
            self.elsewhere.listening()
        } else {
            let on = self.show_mode().listening.is_some();
            Some(Listening { on, may: true })
        }
    }

    /// The person at this device listens, or no more, wherever the song plays.
    pub fn listen_undisturbed(&self, on: bool) {
        if !self.elsewhere.listens(Some(on)) {
            self.listening_now(on);
        }
    }

    /// Home says how things are there.
    pub fn home_says(&self, news: News) {
        self.elsewhere.with(|now| now.far.hear(news));
    }

    /// What the recording `media` looks like, home says; `None` that it
    /// can't say yet, to be asked again when it's next looked at.
    pub fn home_shows(&self, media: MediaId, peaks: Option<MediaPeaks>) {
        let mut told = self.elsewhere.peaks.write().unwrap_or_else(PoisonError::into_inner);
        match peaks {
            Some(peaks) => _ = told.insert(media, Some(Arc::new(peaks))),
            None => _ = told.remove(&media),
        }
        drop(told);
        self.elsewhere.version.fetch_add(1, Ordering::AcqRel);
    }

    /// What the effects asked about in question `number` show, home says;
    /// none that it doesn't.
    pub fn home_shows_effects(&self, number: u64, reading: Option<Reading>) {
        self.elsewhere.with(|now| now.looks.hear(number, reading));
    }

    /// Another song is open at home: its recordings may have the last one's names.
    pub fn home_opened_another(&self) {
        self.elsewhere.forget_peaks();
    }

    /// This room is silent while its sound is heard elsewhere: only what's
    /// sent on goes on as before.
    pub fn quiet_here(&self, quiet: bool) {
        self.monitor_pair.quiet(quiet);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use automation_writing::WritingAction;
    use home_machine::effects::Packed;
    use sound_stream::{Buffer, Packet, Place, speaker};

    fn packet(clock: u64) -> Packet {
        Packet {
            clock,
            places: vec![Place {
                clock,
                position: clock as f64,
                rate: 1.0,
            }],
            samples: [0.25, -0.5].repeat(64),
        }
    }

    #[test]
    fn the_device_plays_home_in_place_of_its_own_and_never_allocates() {
        let (mut mouth, mut ears) = ears(64);
        let mut out = AudioBuffer::new(4, 64);
        let mut heard = |ears: &mut Ears, start: u64| {
            out.channels_mut().for_each(|channel| channel.fill(1.0));
            let block = Block {
                start,
                frames: 64,
                rate: SampleRate::constant(48_000),
            };
            architect::rt::assert_no_alloc(|| ears.process(&block, &mut out));
            [0, 1, 2].map(|channel| out.channel(channel)[63])
        };
        assert_eq!(heard(&mut ears, 0), [1.0, 1.0, 1.0], "its own mix");
        mouth.say(Word::There(None));
        assert_eq!(heard(&mut ears, 64), [0.0; 3], "nothing from home yet");
        let least = Buffer {
            least: 64,
            begins: 64,
            most: 4_800,
            catches_up: false,
        };
        let (mut feed, first, hearing) = speaker(48_000, least);
        (0..4).for_each(|n| feed.give(packet(9_000 + n * 64)));
        mouth.say(Word::There(Some(Box::new(first))));
        assert_eq!(heard(&mut ears, 128), [0.25, -0.5, 0.0]);
        let moment = hearing.moment().unwrap();
        assert_eq!((moment.here, moment.clock), (191, 9_063));
        let (_feed, second, _) = speaker(48_000, least);
        mouth.say(Word::There(Some(Box::new(second))));
        assert_eq!(heard(&mut ears, 192), [0.0; 3]);
        mouth.say(Word::Here);
        assert_eq!(heard(&mut ears, 256), [1.0, 1.0, 1.0]);
        assert_eq!(
            mouth.spent.slots(),
            1,
            "the first was let go of as more was said, the second waits here"
        );
    }

    #[derive(Default)]
    struct Line {
        down: AtomicBool,
        said: Mutex<Vec<Say>>,
        looked: Mutex<BTreeMap<String, u32>>,
        into: Mutex<Vec<Question>>,
    }

    impl Away for Line {
        fn say(&self, say: Say) -> bool {
            self.said.lock().unwrap().push(say);
            !self.down.load(Ordering::Relaxed)
        }
        fn look_at(&self, media: &MediaId) {
            *self.looked.lock().unwrap().entry(media.0.clone()).or_default() += 1;
        }
        fn look_into(&self, question: Question) {
            self.into.lock().unwrap().push(question);
        }
    }

    #[test]
    fn a_window_asks_as_ever_and_home_answers() {
        use transport::Transport as _;
        let engine = crate::start(crate::Config {
            output: crate::Output::Offline,
            ..crate::Config::default()
        })
        .unwrap();
        let line = Arc::new(Line::default());
        engine.go_elsewhere(line.clone());
        assert!(engine.is_elsewhere());
        engine.transport.execute(TransportAction::Play).unwrap();
        assert!(engine.transport.sent().playing && !engine.transport.state().playing);
        assert!(!engine.mix.lock().unwrap().transport_clock.sent().playing, "nothing plays here");
        line.down.store(true, Ordering::Relaxed);
        assert_eq!(engine.transport.execute(TransportAction::Stop), Err(TransportError::HomeAway));
        assert!(engine.transport.sent().playing, "a move that couldn't be sent wasn't made");

        let bass = MediaId("bass.wav".into());
        let peaks = || media::PeakStore::peaks(&*engine.peaks, bass.clone());
        assert!(peaks().is_none() && peaks().is_none());
        assert_eq!(line.looked.lock().unwrap()["bass.wav"], 1, "asked for once");
        let before = media::PeakStore::version(&*engine.peaks);
        engine.home_shows(
            bass.clone(),
            Some(MediaPeaks {
                rate: 48_000,
                levels: vec![],
            }),
        );
        assert!(peaks().is_some() && media::PeakStore::version(&*engine.peaks) != before);

        // What an effect shows comes with the sound it was read from.
        assert_eq!(engine.effect_feeds(7), Ok(None), "nothing is heard from there yet");
        assert!(line.into.lock().unwrap().is_empty());
        let (mut feed, mut heard, hearing) = speaker(
            48_000,
            Buffer {
                least: 64,
                begins: 64,
                most: 4_800,
                catches_up: false,
            },
        );
        let (_unheard, spare, _) = speaker(
            48_000,
            Buffer {
                least: 64,
                begins: 64,
                most: 4_800,
                catches_up: false,
            },
        );
        engine.hear_home(spare, hearing);
        let read = || engine.effect_feeds(7).unwrap();
        assert!(read().is_none() && read().is_none());
        let asked = Question { number: 1, slots: vec![7] };
        assert_eq!(*line.into.lock().unwrap(), [asked], "one question till home has answered");
        let shows = |clock: u64, level: f64| {
            let feeds = Packed::of(&[("input".to_owned(), vec![level])]);
            engine.home_shows_effects(
                1,
                Some(Reading {
                    clock,
                    effects: vec![(7, Some(feeds))],
                }),
            );
        };
        (0..4).for_each(|n| feed.give(packet(9_000 + n * 64)));
        heard.fill(0, &mut [0.0; 128]);
        shows(9_100, -12.0);
        assert!(read().is_none(), "its frame isn't heard yet");
        heard.fill(64, &mut [0.0; 128]);
        assert_eq!(read(), Some(vec![("input".to_owned(), vec![-12.0])]));

        let run = |action: Action| {
            engine.run(actions::Request {
                by: session::Author::LOCAL,
                action,
            })
        };
        let refused = run(recording::RecorderAction::ToggleRecording.into());
        assert!(matches!(refused, Err(Refusal::Action(ActionError::SongElsewhere { .. }))));
        // A window's own way to it: a track is armed, and still no take of it.
        let id = track::TrackId(1);
        let track = track::Track::new(id, "Voice");
        run(track::TrackAction::AddTrack { track }.into()).unwrap();
        run(mixer::MixerAction::SetRecordArm { id, armed: true }.into()).unwrap();
        let moves = line.said.lock().unwrap().len();
        let refused = engine.start_recording(recording::RecordMode::Normal, session::Author::LOCAL, true);
        assert!(matches!(refused, Err(recording::RecordingError::NoRecorder { .. })), "{refused:?}");
        assert!(!engine.recorder.state().recording());
        assert_eq!(line.said.lock().unwrap().len(), moves, "and nothing is asked of the other computer");
        line.down.store(false, Ordering::Relaxed);
        run(ProjectFileAction::SaveSession { to: None }.into()).unwrap();
        assert_eq!(line.said.lock().unwrap().last(), Some(&Say::Save));

        let volume = Address::new(parameters::Holder::Master, parameters::strip::VOLUME);
        let write = |action: WritingAction| run(action.into()).unwrap();
        let begin = WritingAction::BeginTouch {
            address: volume.clone(),
            at: None,
        };
        let touch = serde_json::from_value(write(begin).unwrap()).unwrap();
        for value in [0.5, 0.25] {
            write(WritingAction::TouchValue { touch, value, at: None });
        }
        write(WritingAction::EndTouch { touch, at: None });
        let said = std::mem::take(&mut *line.said.lock().unwrap());
        let hands: Vec<Hand> = said
            .iter()
            .filter_map(|say| match say {
                Say::Hand { on, does } if *on == volume => Some(*does),
                _ => None,
            })
            .collect();
        assert_eq!(
            hands,
            [Hand::Holds(0.5), Hand::Holds(0.25), Hand::LetsGo],
            "heard there as it moves"
        );

        engine.come_home();
        assert!(peaks().is_none() && !engine.transport.sent().playing);
    }
}
