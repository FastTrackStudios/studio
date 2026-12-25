//! Keyflow's sound on this computer: the chart played on a piano through
//! the sound card. Signal's lightest way to play: no engine and no session,
//! three processors run a block at a time on the device's thread, each
//! feeding the next:
//!
//! - the transport (`transport-engine`): where playback is, and play, stop
//!   and seek; its timeline goes to
//! - the chart's MIDI (`midi-item-player`): the chart's item, voiced for the
//!   piano, every note on its frame; its MIDI goes to
//! - the piano (`sampler-engine`): the Salamander Grand, a `.signalpack`
//!   (`KEYFLOW_PIANO`, else `<data>/FastTrackStudio/content/Salamander
//!   Grand.signalpack`), loaded and decoded on a thread of its own;
//! - beside it, the reference recordings (`audio-item-player`), decoded on
//!   a thread of their own, the two mixed by [`Mix`];
//! - and a click on the count-in's beats (`metronome`).
//!
//! The chain of them is `chain.rs`, which a browser's worklet compiles too.
//!
//! [`piano`] makes it; it's Keyflow's [`Playback`].
//!
//! And each chart's shared document ([`live`]): its copy and session host
//! on the user's own carrier, hosted or joined.
//!
//! And the MIDI keyboards plugged in ([`keyboards`](fn@keyboards)), heard
//! for note input.
//!
//! And the chart as a file or on paper ([`paper`]).

mod awake;
mod chain;
mod keyboards;
pub mod live;
pub mod memory;
pub mod paper;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use audio_item_player::{AudioItemPlayer, AudioItemPlayerController};
use keyflow_pages::playback::Reference;
use media::Decoded;

use audio::AudioBuffer;
use audio_device::{AudioDevice as _, Config};
use item::Song;
use keyflow_pages::playback::{Heard, Playback};
use midi_item_player::{MidiItemPlayer, MidiItemPlayerController};
use sampler_bank::SamplerBank;
use sampler_engine::{Sampler, SamplerController};
use sound_card::SoundCard;
use time::{Block, SampleRate, Seconds};
use timebase::Timebases;
use transport::{TransportAction, TransportState};
use transport_engine::TransportController;

use awake::Awake;
pub use chain::Mix;
use chain::{Chain, MAX_FRAMES, PIANO};
pub use keyboards::keyboards;

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

/// The setlists and their songs, in the folders every Studio app reads.
#[must_use]
pub fn setlists(songs: PathBuf, setlists: PathBuf) -> setlist::SetlistStoreRef {
    std::sync::Arc::new(setlist_files::FolderStore::new(setlist_files::Folders { songs, setlists }))
}

/// Where the piano is: `KEYFLOW_PIANO`, else the content folder's; in a
/// phone's app, beside the program (scripts/bundle/ios.sh puts it there).
#[must_use]
pub fn piano_pack() -> PathBuf {
    std::env::var_os("KEYFLOW_PIANO").map_or_else(
        || {
            if cfg!(target_os = "ios") {
                let program = std::env::current_exe().unwrap_or_default();
                return program.with_file_name("piano").join("Salamander Grand.signalpack");
            }
            dirs::data_dir()
                .unwrap_or_default()
                .join("FastTrackStudio/content/Salamander Grand.signalpack")
        },
        PathBuf::from,
    )
}

/// The piano on the sound card, playing the chart.
pub struct Piano {
    transport: TransportController,
    items: MidiItemPlayerController,
    references: AudioItemPlayerController,
    metronome: metronome::MetronomeController,
    mix: Arc<Mix>,
    strikes: Arc<chain::Strikes>,
    /// The recordings decoded, by file: each read once.
    decoded: Arc<Mutex<HashMap<PathBuf, Arc<Decoded>>>>,
    /// The references last followed: a recording is decoded again only
    /// when they change, not at every edit.
    followed: Mutex<Vec<Reference>>,
    rate: SampleRate,
    /// Why it's silent: still loading, no pack, no sound card.
    silent: Arc<Mutex<Option<String>>>,
    /// The open device: playing while it's held.
    card: Option<Arc<Mutex<Awake>>>,
}

impl Piano {
    /// On a phone: the app came to the front, or went behind the others. What
    /// plays goes on playing there; with nothing playing the sound card rests.
    pub fn front(&self, front: bool) {
        if let Some(card) = &self.card {
            let mut card = card.lock().unwrap_or_else(PoisonError::into_inner);
            card.front = front;
            // Behind, it's looked at in its turn.
            if front && !card.running {
                card.tend(self.transport.state().playing);
            }
        }
    }
}

/// Looks after `card` on a phone, on a thread of its own.
fn tended(card: Arc<Mutex<Awake>>, transport: TransportController) {
    let spawned = std::thread::Builder::new().name("keyflow-card".into()).spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            card.lock().unwrap_or_else(PoisonError::into_inner).tend(transport.state().playing);
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the sound card's thread didn't start");
    }
}

/// The piano of `pack` on the default sound card: the device opened now
/// (silent until the piano is in), the pack loaded on a thread of its own.
#[must_use]
pub fn piano(pack: &Path) -> Piano {
    let rate = SampleRate::new(RATE).expect("48 kHz is a rate");
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
    let (items, items_processor) = MidiItemPlayer::pair();
    let (sampler, sampler_processor) = Sampler::new(MAX_FRAMES);
    let (references, references_processor) = AudioItemPlayer::pair();
    let (metronome, metronome_processor) = chain::click(rate);
    let mix = Arc::new(Mix::default());
    let silent = Arc::new(Mutex::new(Some("The piano is loading".to_owned())));
    let chain = Chain::new(
        transport_processor,
        items_processor,
        sampler_processor,
        references_processor,
        metronome_processor,
        mix.clone(),
    );
    let strikes = chain.strikes();
    awake::session();
    let (card, chain) = match open(chain, rate) {
        Ok(card) => (Some(Arc::new(Mutex::new(Awake::new(card)))), None),
        Err((why, chain)) => {
            *silent.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("No sound card: {why}"));
            (None, Some(chain))
        }
    };
    // No device: the chain kept running at the device's pace, its sound
    // dropped, so the chart still plays and the page follows.
    if let Some(chain) = chain {
        unheard(*chain, rate);
    }
    if let Some(card) = card.clone().filter(|_| cfg!(target_os = "ios")) {
        tended(card, transport.clone());
    }
    load(pack.to_owned(), sampler, silent.clone());
    Piano {
        transport,
        items,
        references,
        metronome,
        mix,
        strikes,
        decoded: Arc::default(),
        followed: Mutex::default(),
        rate,
        silent,
        card,
    }
}

/// The pack loaded and decoded, then handed to the sampler; what went
/// wrong said in `silent`. Its finished voices freed on a timer.
fn load(pack: PathBuf, sampler: SamplerController, silent: Arc<Mutex<Option<String>>>) {
    let spawned = std::thread::Builder::new().name("keyflow-piano".into()).spawn(move || {
        let said = |why: Option<String>| *silent.lock().unwrap_or_else(PoisonError::into_inner) = why;
        if !pack.is_file() {
            return said(Some(format!("No piano: put the Salamander Grand pack at {}", pack.display())));
        }
        let bytes = match std::fs::read(&pack) {
            Ok(bytes) => bytes,
            Err(why) => return said(Some(format!("The piano didn't load: {why}"))),
        };
        let mut bank = SamplerBank::new(RATE);
        let loaded = sampler_dsp::pack_registry::install(&pack.to_string_lossy(), bytes)
            .map_err(Into::into)
            .and_then(|()| bank.load_pack(PIANO, &pack))
            .and_then(|()| bank.preload_instrument(PIANO));
        // Every MIDI channel plays it (a pack loaded isn't the default by itself).
        bank.set_default_instrument(PIANO);
        match loaded {
            Ok(stats) => {
                tracing::info!(keyflow.piano = %pack.display(), loaded = stats.loaded, bytes = stats.bytes, "keyflow: the piano is in")
            }
            Err(why) => return said(Some(format!("The piano didn't load: {why}"))),
        }
        // The sampler takes it at its next block; busy only while banks are
        // still on their way back, which none are yet.
        if sampler.play(bank).is_err() {
            return said(Some("The piano didn't load: the sampler was busy".to_owned()));
        }
        // A silent device (no sound card) never drops the silence it set.
        let mut slot = silent.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_deref().is_some_and(|why| why.starts_with("The piano is loading")) {
            *slot = None;
        }
        drop(slot);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            sampler.collect();
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the piano's thread didn't start");
    }
}

/// `references` decoded (each file once) on a thread of their own, then
/// played.
fn decode(
    references: Vec<Reference>,
    player: AudioItemPlayerController,
    decoded: Arc<Mutex<HashMap<PathBuf, Arc<Decoded>>>>,
    rate: SampleRate,
) {
    let spawned = std::thread::Builder::new()
        .name("keyflow-reference".into())
        .spawn(move || player.play(clips(references, &decoded, rate)));
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the reference's thread didn't start");
    }
}

/// The clips `references` play: each file decoded once (kept in
/// `decoded`), each item cut to its recording's own length. One that
/// doesn't decode is left out, and said.
fn clips(references: Vec<Reference>, decoded: &Mutex<HashMap<PathBuf, Arc<Decoded>>>, rate: SampleRate) -> Vec<audio_item_player::Clip> {
    references
        .into_iter()
        .filter_map(|reference| {
            let known = decoded.lock().unwrap_or_else(PoisonError::into_inner).get(&reference.file).cloned();
            let media = match known {
                Some(media) => media,
                None => {
                    let loaded = audio_files::load_planar_f32(&reference.file, Some(RATE), audio_files::ResampleQuality::default());
                    let loaded = match loaded {
                        Ok(loaded) => loaded,
                        Err(why) => {
                            tracing::warn!(keyflow.reference = %reference.file.display(), %why, "keyflow: a reference recording didn't decode");
                            return None;
                        }
                    };
                    let media = Arc::new(Decoded::new(loaded.sample_rate, RATE, loaded.channels));
                    decoded.lock().unwrap_or_else(PoisonError::into_inner).insert(reference.file.clone(), media.clone());
                    media
                }
            };
            chain::clip_of(&reference.item, &media, rate)
        })
        .collect()
}

/// The default sound card, running `chain`; the chain back with why, when
/// none opens.
fn open(chain: Chain, rate: SampleRate) -> Result<SoundCard, (String, Box<Chain>)> {
    let mut card = SoundCard::new();
    let config = Config {
        rate,
        block_frames: BLOCK,
        channels: 2,
        inputs: 0,
    };
    // The callback holds the chain, and gives it back when it's dropped: a
    // device that didn't open drops it at once.
    let (back, returned) = std::sync::mpsc::channel();
    let mut held = Held { chain: Some(chain), back };
    let opened = card.open(
        config,
        Box::new(move |block: &Block, _late: u64, _input: &AudioBuffer, out: &mut AudioBuffer| {
            let frames = block.frames as usize;
            let mut channels = out.channels_mut();
            let (Some(left), Some(right), Some(chain)) = (channels.next(), channels.next(), held.chain.as_mut()) else {
                return;
            };
            chain.process(block, &mut left[..frames], &mut right[..frames]);
        }),
    );
    match opened {
        Ok(()) => Ok(card),
        Err(why) => {
            drop(card);
            let chain = returned.recv().expect("the callback, dropped, gives the chain back");
            Err((why.to_string(), Box::new(chain)))
        }
    }
}

/// The chain in a device's callback, given back when the callback goes.
struct Held {
    chain: Option<Chain>,
    back: std::sync::mpsc::Sender<Chain>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(chain) = self.chain.take() {
            // Nobody waiting (the app closing): the chain goes with it.
            let _ = self.back.send(chain);
        }
    }
}

/// `chain` run on a thread of its own at the device's pace, its sound
/// dropped: playback with no sound card.
fn unheard(mut chain: Chain, rate: SampleRate) {
    let spawned = std::thread::Builder::new().name("keyflow-unheard".into()).spawn(move || {
        let started = std::time::Instant::now();
        let mut block = Block::new(0, BLOCK, rate);
        let (mut left, mut right) = (vec![0.0; BLOCK as usize], vec![0.0; BLOCK as usize]);
        loop {
            chain.process(&block, &mut left, &mut right);
            block = block.next();
            // On the clock, not behind it: the next block's time from the start.
            let due = std::time::Duration::from_secs_f64(block.start as f64 / f64::from(RATE));
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the silent clock didn't start");
    }
}

impl Playback for Piano {
    fn follow(&self, heard: &Heard) {
        let timebases = Timebases::default();
        self.items.play(midi_item_player::schedule(
            &[&heard.item],
            &Song::new(&heard.tempo, &timebases),
            self.rate,
        ));
        chain::count_in(&self.metronome, &heard.tempo, heard.count_in);
        if heard.click {
            self.metronome.only_between(None);
        }
        chain::go_round(&self.transport, heard.looped);
        let mut followed = self.followed.lock().unwrap_or_else(PoisonError::into_inner);
        if *followed != heard.references {
            *followed = heard.references.clone();
            decode(heard.references.clone(), self.references.clone(), self.decoded.clone(), self.rate);
        }
    }

    fn mix(&self, piano: f32) {
        self.mix.set(piano);
    }

    fn play(&self, seconds: f64) {
        // Refused only for a seek past the timeline's range, which a bar's time isn't.
        let _ = self.transport.execute(TransportAction::Seek { seconds: seconds.max(0.0) });
        let _ = self.transport.execute(TransportAction::Play);
    }

    fn stop(&self) {
        // Stopping a stopped transport is refused: nothing to do either way.
        let _ = self.transport.execute(TransportAction::Stop);
    }

    fn position(&self) -> Option<f64> {
        let state = self.transport.state();
        state.playing.then(|| {
            let Seconds(seconds) = self.rate.seconds(state.position_at(self.transport.now()));
            seconds
        })
    }

    fn strike(&self, pitches: &[u8]) {
        self.strikes.strike(pitches);
    }

    fn silent(&self) -> Option<String> {
        self.silent.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[cfg(test)]
mod tests;
