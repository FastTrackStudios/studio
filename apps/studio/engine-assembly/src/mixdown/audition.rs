//! A browser's row heard before it's kept: a file at the song's tempo and
//! key, an instrument playing a phrase, an effect on the selected track's
//! sound. Each is worked out on a copy of the song (a [`SongAsItWas`]) and
//! played by the browser's own monitor, so the song, its history and what
//! anybody else hears stay as they are, and stopping has nothing to put
//! back.

use effect_chains::{EffectsAction, Owner as Chain};
use loop_info::{Fit, LoopInfo};
use media::MediaStore as _;
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use project::{ProjectAction, ProjectState};
use render::{AuditionCommand, AuditionSource, Auditioned, Hears, Mixdown};
use track::{Track, TrackAction, TrackId};

use super::SongAsItWas;
use crate::Engine;

/// The most of a file, or of a loop said over again, that plays.
const LONGEST: usize = 30;
/// How long an effect is heard on a track.
const EFFECT_S: f64 = 8.0;
/// What an instrument rings on for after its phrase.
const TAIL_S: f64 = 1.5;

/// Our own kit: played by notes, though it isn't one of Signal's instruments.
const KIT: &str = "fts:layers";

/// What's tried, found: a block, and whether notes play it.
struct Tried {
    block: signal::Block,
    instrument: bool,
}

impl Engine {
    /// Do `command`: what plays now stops, whichever it is. Off the window's
    /// thread: a file is read and a copy of the song rendered here.
    ///
    /// # Errors
    ///
    /// Said to the person: nothing by that id, a file that isn't audio or
    /// MIDI, no track to hear an effect on, nothing on it there.
    pub fn run_audition(&self, command: &AuditionCommand) -> Result<Auditioned, String> {
        let generation = self.audition.stop();
        self.run_audition_as(generation, command)
    }

    /// [`run_audition`](Self::run_audition) for a press that already stopped
    /// what played: a later press since keeps this one from being heard.
    ///
    /// # Errors
    ///
    /// As it.
    pub fn run_audition_as(&self, generation: u64, command: &AuditionCommand) -> Result<Auditioned, String> {
        let AuditionCommand::Play { source, at, match_song } = command else {
            return Ok(Auditioned::default());
        };
        let song = self.mixdown.as_it_is();
        let master = song.state.mixer.master_mix();
        let (mut samples, fit) = match source {
            AuditionSource::File { path } => self.file_heard(&song.state, path, *at, *match_song)?,
            AuditionSource::Preset { id, track } => (
                self.block_heard(song, self.preset_tried(id)?, Some(id), *track, *at)?,
                Fit::AS_IT_IS,
            ),
            AuditionSource::Plugin { id, track } => (self.block_heard(song, self.plugin_tried(id)?, None, *track, *at)?, Fit::AS_IT_IS),
        };
        // A copy of the song is rendered through its master; a file isn't.
        if matches!(source, AuditionSource::File { .. }) {
            for pair in &mut samples {
                pair[0] *= master.left;
                pair[1] *= master.right;
            }
        }
        self.auditioned(generation, samples, fit)
    }

    fn preset_tried(&self, id: &str) -> Result<Tried, String> {
        let block = self
            .presets()
            .blocks
            .into_iter()
            .find(|preset| preset.id.0 == id)
            .map(|preset| preset.block)
            .ok_or_else(|| format!("No preset {id}"))?;
        let instrument = self.plays_notes(&block.kind);
        Ok(Tried { block, instrument })
    }

    fn plugin_tried(&self, id: &str) -> Result<Tried, String> {
        let parsed = plugin_host::PluginId::parse(id).map_err(|_| format!("No plug-in {id}"))?;
        let found = self.installed_plugins().into_iter().find(|plugin| plugin.id == parsed);
        let name = found.map_or_else(|| parsed.id.clone(), |plugin| plugin.name);
        let block = signal::Block::new("", signal::BlockKind::from_processor(&parsed, name));
        let instrument = self.plays_notes(&block.kind);
        Ok(Tried { block, instrument })
    }

    fn plays_notes(&self, kind: &signal::BlockKind) -> bool {
        let id = kind.processor();
        kind.is_instrument() || id.to_string() == KIT || self.installed_plugins().iter().any(|plugin| plugin.id == id && plugin.instrument)
    }

    fn block_heard(
        &self,
        song: SongAsItWas,
        tried: Tried,
        preset: Option<&str>,
        track: Option<TrackId>,
        at: f64,
    ) -> Result<Vec<[f32; 2]>, String> {
        self.wait_for_plugins(crate::parts::hosting::PLUGINS_WAIT)
            .map_err(|why| why.to_string())?;
        if tried.instrument {
            let phrase = phrase_for(&tried.block, song.state.key.key_at(at));
            let (state, seconds) = played_by(&song.state, tried.block, phrase, at)?;
            return song.becoming(state).heard(&Hears::Master, 0.0, seconds + TAIL_S);
        }
        let track = track.ok_or("Select a track to hear an effect on it")?;
        let state = self.with_effect(&song.state, track, tried.block, preset)?;
        song.becoming(state).track_heard(track, at)
    }

    /// `track` heard as it would be after `actions`, which are never run on
    /// the song.
    ///
    /// # Errors
    ///
    /// As [`run_audition`](Self::run_audition)'s.
    pub fn run_edit_audition(&self, generation: u64, track: TrackId, actions: &[ProjectAction], at: f64) -> Result<Auditioned, String> {
        self.wait_for_plugins(crate::parts::hosting::PLUGINS_WAIT)
            .map_err(|why| why.to_string())?;
        let song = self.mixdown.as_it_is();
        let state = song.state.apply_all(actions).map_err(|why| why.to_string())?;
        let samples = song.becoming(state).track_heard(track, at)?;
        self.auditioned(generation, samples, Fit::AS_IT_IS)
    }

    fn auditioned(&self, generation: u64, samples: Vec<[f32; 2]>, fit: Fit) -> Result<Auditioned, String> {
        let seconds = samples.len() as f64 / f64::from(self.audition.rate);
        self.audition.play(generation, samples)?;
        Ok(Auditioned {
            seconds,
            rate: fit.rate,
            semitones: fit.semitones,
        })
    }

    /// The song with `block` on `track`: into the track's own of that
    /// processor when it's a preset of one, else after everything there.
    fn with_effect(&self, song: &ProjectState, track: TrackId, block: signal::Block, preset: Option<&str>) -> Result<ProjectState, String> {
        let owner = Chain::Track(track);
        let own = song.effects.chain(owner).and_then(|chain| {
            let is = |other: &&signal::Block| other.kind.processor() == block.kind.processor();
            chain
                .lanes
                .iter()
                .find_map(|lane| lane.blocks.iter().find(is).map(|own| (lane.name.clone(), own.id.clone())))
        });
        let actions = match (own, preset) {
            (Some((layer, own)), Some(preset)) => {
                let load = signal::PresetAction::LoadBlockPreset {
                    id: signal::PresetId::new(preset),
                    owner: signal::Owner::Track(track.0),
                    layer,
                    block: own,
                };
                self.preset_loaded(song, &load).map_err(|why| why.to_string())?.actions
            }
            _ => vec![added(song, owner, block)],
        };
        song.apply_all(&actions).map_err(|why| why.to_string())
    }

    fn file_heard(&self, song: &ProjectState, path: &str, at: f64, match_song: bool) -> Result<(Vec<[f32; 2]>, Fit), String> {
        let file = std::path::Path::new(path);
        let rate = self.audition.rate as usize;
        if midi_file::is_midi(file) {
            let midi = midi_file::read(&std::fs::read(file).map_err(|why| why.to_string())?)?;
            return Ok((tones(&midi, song.tempo.tempo_at(time::Seconds(at)), rate), Fit::AS_IT_IS));
        }
        let (samples, seconds) = self.file_samples(path, rate)?;
        if !match_song {
            return Ok((samples, Fit::AS_IT_IS));
        }
        let info = info_of(file, seconds);
        let fit = info.fit(song.tempo.tempo_at(time::Seconds(at)), song.key.key_at(at));
        let mut out = loop_info::play(&samples, rate as f64, fit, rate * LONGEST);
        // A loop is one: said over again, as it will be in the song.
        let once = out.len();
        if info.bpm.is_some() && !info.one_shot && once > 0 {
            for _ in 1..(rate * LONGEST / 2 / once) {
                out.extend_from_within(..once);
            }
        }
        Ok((out, fit))
    }

    /// The first [`LONGEST`] seconds of `path` at `rate`, and how long all of
    /// it is.
    fn file_samples(&self, path: &str, rate: usize) -> Result<(Vec<[f32; 2]>, f64), String> {
        let mut audio = self.media.read(media::MediaId(path.to_owned())).map_err(|why| why.to_string())?;
        let channels = audio.channels();
        let hz = audio.rate() as usize;
        if channels == 0 || channels > 256 || hz == 0 || hz > 768_000 {
            return Err("Unsupported audio format".into());
        }
        let seconds = audio.frames() as f64 / hz as f64;
        let mut samples = Vec::new();
        let mut buf = vec![0f32; 4096 * channels];
        let mut at = 0;
        while samples.len() < rate * LONGEST {
            let read = audio.read(at as u64, &mut buf);
            if read == 0 {
                break;
            }
            while samples.len() * hz / rate < at + read && samples.len() < rate * LONGEST {
                let first = (samples.len() * hz / rate - at) * channels;
                samples.push([buf[first], buf[first + usize::from(channels > 1)]]);
            }
            at += read;
        }
        Ok((samples, seconds))
    }
}

/// What the file says of its tempo and key: in its name, else in its
/// `acid` chunk.
#[must_use]
pub fn info_of(file: &std::path::Path, seconds: f64) -> LoopInfo {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let named = LoopInfo::of_name(&name, seconds);
    let chunk = audio_chunk(file, *b"acid").ok().flatten();
    named.or(chunk.and_then(|chunk| LoopInfo::of_acid(&chunk)).unwrap_or_default())
}

/// The WAVE chunk called `wanted`, its first 64 bytes.
fn audio_chunk(file: &std::path::Path, wanted: [u8; 4]) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(file)?;
    let mut header = [0; 12];
    file.read_exact(&mut header)?;
    if &header[8..] != b"WAVE" {
        return Ok(None);
    }
    let mut chunk = [0; 8];
    while file.read_exact(&mut chunk).is_ok() {
        let size = u32::from_le_bytes(chunk[4..].try_into().expect("four bytes"));
        if chunk[..4] == wanted {
            let mut bytes = Vec::new();
            file.take(u64::from(size.min(64))).read_to_end(&mut bytes)?;
            return Ok(Some(bytes));
        }
        file.seek(SeekFrom::Current(i64::from(size) + i64::from(size % 2)))?;
    }
    Ok(None)
}

/// `block` after everything in `owner`'s chain.
fn added(song: &ProjectState, owner: Chain, mut block: signal::Block) -> ProjectAction {
    block.id = song.next_block().to_string();
    let layer = song
        .effects
        .chain(owner)
        .and_then(|chain| chain.lanes.last())
        .map_or_else(|| signal::MAIN.to_owned(), |lane| lane.name.clone());
    ProjectAction::Effects(EffectsAction {
        owner,
        action: signal::ChainAction::AddBlock { layer, block, at: None },
    })
}

/// A song of one track with `block` on it playing `phrase` at the tempo
/// `song` has at `at`, its master kept, and how long the phrase is.
fn played_by(song: &ProjectState, block: signal::Block, phrase: MidiItem, at: f64) -> Result<(ProjectState, f64), String> {
    const TRACK: TrackId = TrackId(1);
    let mut alone = ProjectState::default();
    alone.tempo.bpm = song.tempo.tempo_at(time::Seconds(at));
    alone.mixer.master = song.mixer.master.clone();
    let seconds = phrase.end() as f64 / TICKS_PER_QUARTER as f64 * 60.0 / alone.tempo.bpm;
    let track = TrackAction::AddTrack {
        track: Track::new(TRACK, block.shown_name()),
    };
    let item = item::ItemAction::AddItem {
        item: phrase.item(item::ItemId(1), TRACK, 0.0, seconds),
    };
    let effect = added(&alone, Chain::Track(TRACK), block);
    let state = alone
        .apply_all(&[track.into(), item.into(), effect])
        .map_err(|why| why.to_string())?;
    Ok((state, seconds))
}

/// What `block`, an instrument, plays, by what it's called: a bar and a half of kit for
/// drums, a low line for a bass, else a chord walked up and held, in `key`.
fn phrase_for(block: &signal::Block, key: Option<song_key::Key>) -> MidiItem {
    let kit = block.kind.processor().to_string() == KIT;
    let name = block.shown_name().to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| name.contains(word));
    let (root, third) = key.map_or((0, 4), |key| (key.root, if key.minor { 3 } else { 4 }));
    // The root nearest middle C, never more than half an octave off it.
    let root = 60 + root - if root > 6 { 12 } else { 0 };
    // In eighths: when, how long, which, how hard.
    let notes: Vec<(i64, i64, u8, u8)> = if kit || says(&["drum", "kit", "perc"]) {
        let hats = (0..8).map(|at| (at, 1, 42, if at % 2 == 0 { 90 } else { 60 }));
        let rest = [
            (0, 1, 36, 110),
            (2, 1, 38, 105),
            (5, 1, 36, 95),
            (6, 1, 38, 110),
            (8, 2, 36, 115),
            (8, 2, 49, 100),
        ];
        hats.chain(rest).collect()
    } else if says(&["bass", "sub"]) {
        let low = root - 24;
        vec![
            (0, 3, low, 105),
            (3, 1, low, 80),
            (4, 2, low + 7, 95),
            (6, 2, low + 12, 90),
            (8, 4, low, 110),
        ]
    } else {
        let chord = [root, root + third, root + 7, root + 12];
        let walk = chord
            .iter()
            .enumerate()
            .map(|(at, pitch)| (at as i64, 1, *pitch, 80 + 6 * at as u8));
        walk.chain(chord.iter().map(|pitch| (4, 8, *pitch, 92))).collect()
    };
    let mut phrase = MidiItem::new();
    let eighth = TICKS_PER_QUARTER / 2;
    for (at, (start, length, pitch, velocity)) in notes.into_iter().enumerate() {
        phrase
            .notes
            .insert(NoteId(at as u64 + 1), Note::new(start * eighth, length * eighth, pitch, velocity));
    }
    phrase.length = phrase.end();
    phrase
}

/// A MIDI file's notes as plain tones at `bpm`: it has no sound of its own.
fn tones(midi: &MidiItem, bpm: f64, rate: usize) -> Vec<[f32; 2]> {
    let frame = |ticks: i64| (ticks as f64 / TICKS_PER_QUARTER as f64 * 60.0 / bpm * rate as f64) as usize;
    let mut samples = vec![[0f32; 2]; frame(midi.end()).min(rate * LONGEST)];
    for note in midi.notes.values() {
        let start = frame(note.start);
        let end = frame(note.end()).min(samples.len());
        if start >= end {
            continue;
        }
        let step = std::f32::consts::TAU * 440. * 2f32.powf((f32::from(note.pitch) - 69.) / 12.) / rate as f32;
        for (i, pair) in samples[start..end].iter_mut().enumerate() {
            let envelope = (i.min(end - start - i) as f32 / (rate as f32 * 0.005)).min(1.);
            let sample = (step * i as f32).sin() * envelope * f32::from(note.velocity) / 1024.;
            pair[0] += sample;
            pair[1] += sample;
        }
    }
    samples
}

impl SongAsItWas {
    /// It playing `state` instead. What a live plug-in holds is loaded only
    /// where its block is the one it was: never over a changed setting.
    pub(super) fn becoming(mut self, state: ProjectState) -> SongAsItWas {
        self.plugins.retain(|(effect, _)| match effect {
            crate::Effect::Block(id) => self.state.effects.block(*id) == state.effects.block(*id),
            crate::Effect::Chain(owner) => self.state.effects.chain(*owner) == state.effects.chain(*owner),
        });
        self.state = state;
        self
    }

    /// `track` alone from `at`, through everything after it.
    fn track_heard(&self, track: TrackId, at: f64) -> Result<Vec<[f32; 2]>, String> {
        let end = self.state.items.all().iter().map(item::Item::end).fold(0.0, f64::max);
        if at >= end {
            return Err("Move the cursor to where the track plays, to hear an effect on it".into());
        }
        let samples = self.heard(&Hears::Solo { tracks: [track].into() }, at, at + EFFECT_S)?;
        if samples.iter().flatten().all(|sample| sample.abs() < 1e-5) {
            return Err("Nothing plays on the track here: move the cursor to where it does".into());
        }
        Ok(samples)
    }

    fn heard(&self, hears: &Hears, from: f64, to: f64) -> Result<Vec<[f32; 2]>, String> {
        let mut copy = self.start(hears, from, to)?;
        let mut audio = Vec::new();
        copy.render(((to - from) * f64::from(self.rate())).round() as u64, &mut audio)?;
        if let Some(why) = copy.losses().first() {
            return Err(why.clone());
        }
        Ok(audio.as_chunks().0.to_vec())
    }
}
