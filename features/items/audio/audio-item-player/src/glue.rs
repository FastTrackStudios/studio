//! Offline item playback, before the channel strip.

use crate::{AudioItemPlayer, clip_with};
use audio::Audio;
use item::{Item, ItemEnvelopes};
use media::{MediaStore as _, MediaStoreRef};
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples, Seconds};
use transport::{Timeline, TimelineEvent};

/// Render a single lane through the normal stereo player, streaming blocks
/// so even a song-length glue doesn't need a second copy in memory.
///
/// # Errors
/// Missing or unplayable media, or an output that couldn't be written.
pub fn render(
    media: &MediaStoreRef,
    rate: SampleRate,
    items: &[Item],
    curves: &ItemEnvelopes,
    write: &mut dyn FnMut(&[f32], &[f32]) -> Result<(), String>,
) -> Result<(), String> {
    let mut clips = Vec::new();
    for item in items {
        let audio = audio_item::AudioItem::from_data(&item.data).ok_or("Glue needs audio items")?;
        media.load(audio.source.clone()).map_err(|why| why.to_string())?;
        let clip = clip_with(item, rate, |audio| media.audio(audio.source.clone()), None, curves.get(&item.id))
            .ok_or_else(|| format!("Cannot play {}", audio.source.0))?;
        clips.push(clip);
    }
    let start = items.iter().map(|i| rate.samples(Seconds(i.position)).0).min().ok_or("No items")?;
    let end = items.iter().map(|i| rate.samples(Seconds(i.end())).0).max().ok_or("No items")?;
    play(clips, rate, start, end, write)
}

pub(crate) fn play(
    clips: Vec<crate::Clip>,
    rate: SampleRate,
    mut at: i64,
    end: i64,
    write: &mut dyn FnMut(&[f32], &[f32]) -> Result<(), String>,
) -> Result<(), String> {
    const FRAMES: u32 = 256;
    let (controller, mut processor) = AudioItemPlayer::pair();
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 8,
        },
    );
    controller.play(clips);
    let mut block = Block::new(0, FRAMES, rate);
    while at < end {
        rig.clear_inputs(FRAMES);
        let event = TimelineEvent {
            offset: 0,
            position: Samples(at),
            playing: true,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        };
        if !rig.input::<Timeline>(0).ok_or("Missing timeline")?.push(event) {
            return Err("Timeline full".into());
        }
        rig.run(&mut processor, &block);
        let out = rig.output::<Audio>(0).ok_or("Missing output")?;
        let n = (end - at).min(i64::from(FRAMES)) as usize;
        write(&out.channel(0)[..n], &out.channel(1)[..n])?;
        at += i64::from(FRAMES);
        block = block.next();
    }
    Ok(())
}
