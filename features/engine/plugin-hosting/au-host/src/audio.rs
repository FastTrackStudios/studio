//! An Audio Unit's sound: a [`Processor`] that renders the unit on the
//! audio thread.
//!
//! - **A render per run of the timeline** (a locate or a loop wrap starts
//!   one), its host callbacks answering from that run's song position: beat
//!   and tempo, musical time, transport.
//! - **Its input** (an effect's) is pulled by the unit through a render
//!   callback reading the graph's sound.
//! - **Values** set on the control side cross a lock-free queue; automation
//!   lands on its frame. Notes go in as MIDI events on their frames.
//! - **Nothing allocates** in `process`: the buffers, the buffer list and
//!   what the callbacks read are made with the processor.

use std::{cell::Cell, ffi::c_void, ptr::NonNull, sync::Arc};

use audio::Audio;
use midi::Midi;
use objc2_audio_toolbox::{
    AURenderCallbackStruct, AudioUnit, AudioUnitRender, AudioUnitRenderActionFlags, AudioUnitSetParameter, AudioUnitSetProperty,
    HostCallbackInfo, MusicDeviceMIDIEvent, kAudioUnitProperty_HostCallbacks, kAudioUnitProperty_MaximumFramesPerSlice,
    kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Global, kAudioUnitScope_Input,
    kAudioUnitScope_Output,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, AudioTimeStampFlags, kAudioFormatFlagIsFloat,
    kAudioFormatFlagIsNonInterleaved, kAudioFormatFlagIsPacked, kAudioFormatLinearPCM,
};
use plugin_host::SongPosition;
use processor::{Direction, Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Run, Timeline};

use crate::mac::OwnedUnit;

const CHANNELS: usize = 2;
const WAITING: usize = 1024;
const RUNS: usize = 16;

fn stereo_float(rate: u32) -> AudioStreamBasicDescription {
    AudioStreamBasicDescription {
        mSampleRate: f64::from(rate),
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked | kAudioFormatFlagIsNonInterleaved,
        mBytesPerPacket: 4,
        mFramesPerPacket: 1,
        mBytesPerFrame: 4,
        mChannelsPerFrame: CHANNELS as u32,
        mBitsPerChannel: 32,
        mReserved: 0,
    }
}

fn set<T>(unit: AudioUnit, id: u32, scope: u32, value: &T) -> Result<(), i32> {
    // SAFETY: a live unit reading `size_of::<T>()` bytes of ours.
    let said = unsafe { AudioUnitSetProperty(unit, id, scope, 0, (value as *const T).cast(), std::mem::size_of::<T>() as u32) };
    if said == 0 { Ok(()) } else { Err(said) }
}

/// Before it's initialised: stereo float in (an effect) and out, at
/// `rate`, in blocks of at most `max_frames`.
pub(crate) fn prepare(unit: AudioUnit, rate: u32, max_frames: u32, input: bool) -> Result<(), String> {
    let format = stereo_float(rate);
    set(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, &format)
        .map_err(|said| format!("it can't play stereo float ({said})"))?;
    if input {
        set(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Input, &format)
            .map_err(|said| format!("it can't take stereo float ({said})"))?;
    }
    set(unit, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitScope_Global, &max_frames)
        .map_err(|said| format!("it refused the block size ({said})"))
}

/// What the unit's callbacks read during a render: the input, where the
/// render starts in it, and the song position of the run.
struct Shared {
    input: [Vec<f32>; CHANNELS],
    offset: Cell<usize>,
    song: Cell<SongPosition>,
    steady: Cell<f64>,
}

/// A buffer list of two, laid out as AudioToolbox's of one with one more.
#[repr(C)]
struct TwoBuffers {
    count: u32,
    buffers: [AudioBuffer; CHANNELS],
}

unsafe extern "C-unwind" fn pull_input(
    refcon: NonNull<c_void>,
    _: NonNull<AudioUnitRenderActionFlags>,
    _: NonNull<AudioTimeStamp>,
    _: u32,
    frames: u32,
    data: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the refcon is the processor's `Shared`, alive while the
    // callback is set (it's unset before `Shared` goes).
    let shared = unsafe { refcon.cast::<Shared>().as_ref() };
    let Some(list) = NonNull::new(data.cast::<TwoBuffers>()) else {
        return 0;
    };
    // SAFETY: the unit's list for this pull, laid out as `TwoBuffers` up to
    // the buffers it says it has (no more than two: the format is stereo).
    let list = unsafe { &mut *list.as_ptr() };
    let offset = shared.offset.get();
    for (buffer, channel) in list.buffers.iter_mut().take(list.count as usize).zip(&shared.input) {
        let wanted = (frames as usize).min(channel.len().saturating_sub(offset));
        let from = channel[offset..offset + wanted].as_ptr();
        if buffer.mData.is_null() {
            buffer.mData = from.cast_mut().cast();
        } else {
            // SAFETY: the unit's buffer holds `frames` samples.
            unsafe { std::ptr::copy_nonoverlapping(from, buffer.mData.cast::<f32>(), wanted) };
        }
        buffer.mDataByteSize = (wanted * 4) as u32;
    }
    0
}

unsafe extern "C-unwind" fn beat_and_tempo(user: *mut c_void, beat: *mut f64, tempo: *mut f64) -> i32 {
    // SAFETY: the user data is the processor's `Shared`, set as above.
    let song = unsafe { &*user.cast::<Shared>() }.song.get();
    // SAFETY: the unit's out-parameters, or null for those it doesn't want.
    unsafe {
        if let Some(beat) = beat.as_mut() {
            *beat = song.beats();
        }
        if let Some(tempo) = tempo.as_mut() {
            *tempo = song.tempo;
        }
    }
    0
}

unsafe extern "C-unwind" fn musical_time(
    user: *mut c_void,
    to_next_beat: *mut u32,
    numerator: *mut f32,
    denominator: *mut u32,
    downbeat: *mut f64,
) -> i32 {
    // SAFETY: the user data is the processor's `Shared`.
    let song = unsafe { &*user.cast::<Shared>() }.song.get();
    let signature = song.meter.map_or(plugin_host::TimeSignature::COMMON, |meter| meter.signature);
    let beats = song.beats();
    let frames_a_beat = if song.tempo > 0.0 { song.rate * 60.0 / song.tempo } else { 0.0 };
    // SAFETY: the unit's out-parameters, or null for those it doesn't want.
    unsafe {
        if let Some(to_next_beat) = to_next_beat.as_mut() {
            *to_next_beat = ((beats.ceil() - beats) * frames_a_beat) as u32;
        }
        if let Some(numerator) = numerator.as_mut() {
            *numerator = f32::from(signature.numerator);
        }
        if let Some(denominator) = denominator.as_mut() {
            *denominator = u32::from(signature.denominator);
        }
        if let Some(downbeat) = downbeat.as_mut() {
            *downbeat = song.bar().map_or(0.0, |bar| bar.start);
        }
    }
    0
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn transport(
    user: *mut c_void,
    playing: *mut u8,
    recording: *mut u8,
    changed: *mut u8,
    sample: *mut f64,
    cycling: *mut u8,
    cycle_start: *mut f64,
    cycle_end: *mut f64,
) -> i32 {
    // SAFETY: the user data is the processor's `Shared`.
    let song = unsafe { &*user.cast::<Shared>() }.song.get();
    // SAFETY: the unit's out-parameters, or null for those it doesn't want.
    unsafe {
        for (out, value) in [
            (playing, song.playing),
            (recording, false),
            (changed, false),
            (cycling, song.looping.is_some()),
        ] {
            if let Some(out) = out.as_mut() {
                *out = u8::from(value);
            }
        }
        if let Some(sample) = sample.as_mut() {
            *sample = song.frame as f64;
        }
        if let Some(start) = cycle_start.as_mut() {
            *start = song.looping.map_or(0.0, |looping| looping.start);
        }
        if let Some(end) = cycle_end.as_mut() {
            *end = song.looping.map_or(0.0, |looping| looping.end);
        }
    }
    0
}

/// A value waiting for its block: clock position, parameter, value.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    at: u64,
    id: u32,
    value: f32,
}

/// An Audio Unit's sound.
pub struct AuProcessor {
    unit: Arc<OwnedUnit>,
    shared: Box<Shared>,
    output: [Vec<f32>; CHANNELS],
    list: TwoBuffers,
    ports: &'static [Port],
    wiring: (Option<usize>, Option<usize>, Option<usize>),
    instrument: bool,
    values: rtrb::Consumer<(u32, f32)>,
    waiting: Vec<Waiting>,
    /// Each parameter by its number (a slot's): its AU id and range.
    parameters: Vec<(u32, parameters::Parameter)>,
    follow: Follow,
    runs: Vec<Run>,
    max_frames: usize,
    rate: f64,
    latency: u32,
}

// SAFETY: the unit renders on the one thread that holds this at a time;
// `Shared` (its callbacks' data) and the buffer list are this processor's
// own, read by the unit only inside the render this processor makes.
unsafe impl Send for AuProcessor {}

pub(crate) struct Making {
    pub unit: Arc<OwnedUnit>,
    pub instrument: bool,
    pub parameters: Vec<(u32, parameters::Parameter)>,
    pub values: rtrb::Consumer<(u32, f32)>,
    pub max_frames: u32,
    pub rate: f64,
    pub latency: u32,
}

impl AuProcessor {
    pub(crate) fn new(making: Making) -> Result<AuProcessor, String> {
        let frames = making.max_frames as usize;
        let shared = Box::new(Shared {
            input: [vec![0.0; frames], vec![0.0; frames]],
            offset: Cell::new(0),
            song: Cell::new(SongPosition::default()),
            steady: Cell::new(0.0),
        });
        let user: *mut c_void = (&*shared as *const Shared).cast_mut().cast();
        if !making.instrument {
            let callback = AURenderCallbackStruct {
                inputProc: Some(pull_input),
                inputProcRefCon: user,
            };
            set(
                making.unit.0,
                kAudioUnitProperty_SetRenderCallback,
                kAudioUnitScope_Input,
                &callback,
            )
            .map_err(|said| format!("it takes no input callback ({said})"))?;
        }
        let callbacks = HostCallbackInfo {
            hostUserData: user,
            beatAndTempoProc: Some(beat_and_tempo),
            musicalTimeLocationProc: Some(musical_time),
            transportStateProc: None,
            transportStateProc2: Some(transport),
        };
        // An AU that doesn't ask the host for the time refuses these: fine.
        let _ = set(making.unit.0, kAudioUnitProperty_HostCallbacks, kAudioUnitScope_Global, &callbacks);
        let ports = plugin_audio::ports_for(&plugin_host::Ports {
            audio_in: if making.instrument {
                Vec::new()
            } else {
                vec![plugin_host::AudioPort {
                    name: "in".into(),
                    channels: 2,
                    main: true,
                }]
            },
            audio_out: Vec::new(),
            midi_in: making.instrument,
            midi_out: false,
        });
        let input = |name: &str| {
            ports
                .iter()
                .filter(|port| port.direction == Direction::Input)
                .position(|port| port.name == name)
        };
        let empty = AudioBuffer {
            mNumberChannels: 1,
            mDataByteSize: 0,
            mData: std::ptr::null_mut(),
        };
        Ok(AuProcessor {
            unit: making.unit,
            shared,
            output: [vec![0.0; frames], vec![0.0; frames]],
            list: TwoBuffers {
                count: CHANNELS as u32,
                buffers: [empty; CHANNELS],
            },
            wiring: (
                input(plugin_audio::SOUND_IN),
                input(plugin_audio::NOTES),
                input(plugin_audio::TIMELINE),
            ),
            ports,
            instrument: making.instrument,
            values: making.values,
            waiting: Vec::with_capacity(WAITING),
            parameters: making.parameters,
            follow: Follow::default(),
            runs: Vec::with_capacity(RUNS),
            max_frames: frames,
            rate: making.rate,
            latency: making.latency,
        })
    }

    fn wait(&mut self, waiting: Waiting) {
        if self.waiting.len() < self.waiting.capacity() {
            let place = self.waiting.partition_point(|already| already.at <= waiting.at);
            self.waiting.insert(place, waiting);
        }
    }

    /// Render frames `from..from + frames` of the block.
    fn render(&mut self, block: &Block, inputs: &Inputs<'_>, from: usize, frames: usize, run: Option<&Run>) {
        let unit = self.unit.0;
        self.shared.offset.set(from);
        self.shared
            .song
            .set(run.map_or_else(SongPosition::default, |run| plugin_audio::song_position(run, self.rate)));
        let end = block.start + (from + frames) as u64;
        let taken = self.waiting.iter().take_while(|waiting| waiting.at < end).count();
        for waiting in &self.waiting[..taken] {
            let offset = waiting.at.saturating_sub(block.start + from as u64) as u32;
            // SAFETY: a live, initialised unit; its own parameter.
            unsafe { AudioUnitSetParameter(unit, waiting.id, kAudioUnitScope_Global, 0, waiting.value, offset) };
        }
        self.waiting.drain(..taken);
        if self.instrument
            && let Some(notes) = self.wiring.1.and_then(|port| inputs.get::<Midi>(port))
        {
            for note in notes.iter().filter(|note| (from..from + frames).contains(&(note.offset as usize))) {
                let [status, one, two] = note.bytes;
                // SAFETY: a live instrument; a MIDI message on its frame.
                unsafe { MusicDeviceMIDIEvent(unit, u32::from(status), u32::from(one), u32::from(two), note.offset - from as u32) };
            }
        }
        for (buffer, channel) in self.list.buffers.iter_mut().zip(&mut self.output) {
            buffer.mNumberChannels = 1;
            buffer.mDataByteSize = (frames * 4) as u32;
            buffer.mData = channel[from..].as_mut_ptr().cast();
        }
        self.list.count = CHANNELS as u32;
        let mut stamp: AudioTimeStamp = {
            // SAFETY: zeroed is a valid `AudioTimeStamp` (plain data).
            let mut stamp: AudioTimeStamp = unsafe { std::mem::zeroed() };
            stamp.mSampleTime = self.shared.steady.get();
            stamp.mFlags = AudioTimeStampFlags::SampleTimeValid;
            stamp
        };
        let mut flags = AudioUnitRenderActionFlags(0);
        // SAFETY: a live, initialised unit rendering `frames` (no more than
        // its longest) into our two buffers, pointed `from` frames in; the
        // input callback reads `Shared` meanwhile, on this thread.
        let said = unsafe {
            AudioUnitRender(
                unit,
                &mut flags,
                NonNull::from(&mut stamp),
                0,
                frames as u32,
                NonNull::from(&mut self.list).cast(),
            )
        };
        if said != 0 {
            for channel in &mut self.output {
                channel[from..from + frames].fill(0.0);
            }
        }
        self.shared.steady.set(self.shared.steady.get() + frames as f64);
    }
}

impl Processor for AuProcessor {
    fn name(&self) -> &'static str {
        "hosted Audio Unit"
    }

    fn ports(&self) -> &[Port] {
        self.ports
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::Steps(processor::HOSTED_STEP)
    }

    fn automate(&mut self, at: u64, index: u32, value: f64) {
        let Some((id, described)) = self.parameters.get(index as usize) else {
            return;
        };
        let value = described.plain(parameters::Normalized::new(value)) as f32;
        let id = *id;
        self.wait(Waiting { at, id, value });
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = (block.frames as usize).min(self.max_frames);
        while let Ok((id, value)) = self.values.pop() {
            self.wait(Waiting { at: 0, id, value });
        }
        let sound = self.wiring.0.and_then(|port| inputs.get::<Audio>(port));
        for (channel, buffer) in self.shared.input.iter_mut().enumerate() {
            match sound.filter(|sound| sound.channels() > 0) {
                Some(sound) => buffer[..frames].copy_from_slice(&sound.channel(channel.min(sound.channels() - 1))[..frames]),
                None => buffer[..frames].fill(0.0),
            }
        }
        self.runs.clear();
        if let Some(timeline) = self.wiring.2.and_then(|port| inputs.get::<Timeline>(port)) {
            let runs = &mut self.runs;
            self.follow.block(timeline, frames as u32, |run| {
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }
        if self.runs.is_empty() {
            self.render(block, inputs, 0, frames, None);
        } else {
            for index in 0..self.runs.len() {
                let run = self.runs[index];
                self.render(block, inputs, run.offset as usize, run.frames as usize, Some(&run));
            }
        }
        if let Some(out) = outputs.get_mut::<Audio>(0) {
            for (channel, buffer) in out.channels_mut().enumerate() {
                let frames = frames.min(buffer.len());
                buffer[..frames].copy_from_slice(&self.output[channel.min(CHANNELS - 1)][..frames]);
            }
        }
    }
}

impl Drop for AuProcessor {
    /// The unit's callbacks unset before what they read goes.
    fn drop(&mut self) {
        let none = AURenderCallbackStruct {
            inputProc: None,
            inputProcRefCon: std::ptr::null_mut(),
        };
        if !self.instrument {
            let _ = set(self.unit.0, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, &none);
        }
        // SAFETY: zeroed host callbacks are "none" (null data, no procs).
        let callbacks: HostCallbackInfo = unsafe { std::mem::zeroed() };
        let _ = set(self.unit.0, kAudioUnitProperty_HostCallbacks, kAudioUnitScope_Global, &callbacks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(song: SongPosition) -> Box<Shared> {
        Box::new(Shared {
            input: [Vec::new(), Vec::new()],
            offset: Cell::new(0),
            song: Cell::new(song),
            steady: Cell::new(0.0),
        })
    }

    #[test]
    fn the_host_callbacks_answer_from_the_runs_song_position() {
        let song = SongPosition {
            frame: 96_000,
            rate: 48_000.0,
            tempo: 90.0,
            quarters_past: 0.0,
            playing: true,
            meter: Some(plugin_host::Meter {
                signature: plugin_host::TimeSignature {
                    numerator: 6,
                    denominator: 8,
                },
                origin: 0.0,
            }),
            looping: Some(plugin_host::LoopRange { start: 4.0, end: 8.0 }),
        };
        let shared = shared(song);
        let user: *mut c_void = (&*shared as *const Shared).cast_mut().cast();
        let (mut beat, mut tempo) = (0.0, 0.0);
        // SAFETY: our own shared data and outs.
        unsafe { beat_and_tempo(user, &mut beat, &mut tempo) };
        assert_eq!((beat, tempo), (3.0, 90.0));
        let (mut to_next, mut numerator, mut denominator, mut downbeat) = (1, 0.0, 0, -1.0);
        // SAFETY: as above.
        unsafe { musical_time(user, &mut to_next, &mut numerator, &mut denominator, &mut downbeat) };
        assert_eq!(
            (to_next, numerator, denominator, downbeat),
            (0, 6.0, 8, 3.0),
            "on a beat, in bar 1 of 6/8"
        );
        let (mut playing, mut recording, mut changed, mut cycling) = (0, 1, 1, 0);
        let (mut sample, mut start, mut end) = (0.0, 0.0, 0.0);
        // SAFETY: as above.
        unsafe {
            transport(
                user,
                &mut playing,
                &mut recording,
                &mut changed,
                &mut sample,
                &mut cycling,
                &mut start,
                &mut end,
            )
        };
        assert_eq!((playing, recording, changed, cycling), (1, 0, 0, 1));
        assert_eq!((sample, start, end), (96_000.0, 4.0, 8.0));
    }
}
