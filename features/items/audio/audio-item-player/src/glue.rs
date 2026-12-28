//! Offline item playback, before the channel strip.

use crate::{AudioItemPlayer, clip_with};
use audio::Audio;
use item::{Item, ItemEnvelopes};
use media::{MediaStore as _, MediaStoreRef};
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples, Seconds};
use transport::{Timeline, TimelineEvent};

type WriteBlock<'a> = dyn FnMut(&[f32], &[f32]) -> Result<(), String> + 'a;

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
    write: &mut WriteBlock<'_>,
) -> Result<(), String> {
    let clips = match bounded(media, rate, items, curves) {
        Some(clips) => clips,
        None => whole(media, rate, items, curves)?,
    };
    lane(clips, rate, items, write)
}

/// Measure with resident audio and bounded reads only. Decline a complex
/// print before writing any samples so the caller can use the full mix.
///
/// # Errors
/// The lane requires a full decode, or the consumer stopped the render.
pub fn ranges(
    media: &MediaStoreRef,
    rate: SampleRate,
    items: &[Item],
    curves: &ItemEnvelopes,
    write: &mut WriteBlock<'_>,
) -> Result<(), String> {
    let clips = bounded(media, rate, items, curves).ok_or("Not a bounded lane")?;
    lane(clips, rate, items, write)
}

fn whole(media: &MediaStoreRef, rate: SampleRate, items: &[Item], curves: &ItemEnvelopes) -> Result<Vec<crate::Clip>, String> {
    let mut clips = Vec::new();
    for item in items {
        let audio = audio_item::AudioItem::from_data(&item.data).ok_or("Glue needs audio items")?;
        media.load(audio.source.clone()).map_err(|why| why.to_string())?;
        let clip = clip_with(item, rate, |audio| media.audio(audio.source.clone()), None, curves.get(&item.id))
            .ok_or_else(|| format!("Cannot play {}", audio.source.0))?;
        clips.push(clip);
    }
    Ok(clips)
}

fn bounded(media: &MediaStoreRef, rate: SampleRate, items: &[Item], curves: &ItemEnvelopes) -> Option<Vec<crate::Clip>> {
    let mut left = 2 * 1024 * 1024; // 8 MiB of f32 samples
    let mut held = std::collections::BTreeMap::new();
    let mut clips = Vec::with_capacity(items.len());
    for item in items {
        let ride = curves.get(&item.id);
        let audio = audio_item::AudioItem::from_data(&item.data)?;
        if audio.guide.is_some() {
            return None;
        }
        if let Some(data) = media.audio(audio.source.clone()) {
            clips.push(clip_with(item, rate, |_| Some(data.clone()), None, ride)?);
            continue;
        }
        let start = crate::first_frame(item, rate);
        let count = rate.samples(Seconds(item.end())).0 - rate.samples(Seconds(item.position)).0;
        if start < 0 || count <= 0 || item.reversed || !item.stretch_markers.is_empty() || item.rate != 1. || item.pitch != 0. {
            return None;
        }
        let key = (audio.source.clone(), start, count);
        let data = match held.entry(key) {
            std::collections::btree_map::Entry::Occupied(hit) => hit.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let mut file = media.read(audio.source).ok()?;
                let data = excerpt(&mut file, rate, start as u64, count as usize, &mut left)?;
                slot.insert(data)
            }
        };
        let mut clip = clip_with(item, rate, |_| Some(data.clone()), None, ride)?;
        if !matches!(clip.how, crate::How::Straight) {
            return None;
        }
        clip.looped = false;
        clip.from = 0;
        clips.push(clip);
    }
    Some(clips)
}

fn excerpt(
    file: &mut dyn media::Frames,
    rate: SampleRate,
    start: u64,
    count: usize,
    left: &mut usize,
) -> Option<std::sync::Arc<media::Decoded>> {
    let channels = file.channels();
    if !(1..=32).contains(&channels) || file.rate() != rate.hz() || start.checked_add(count as u64)? > file.frames() {
        return None;
    }
    *left = left.checked_sub(count.checked_mul(channels)?)?;
    let mut samples = vec![vec![0.; count]; channels];
    let mut block = vec![0.; 1024 * channels];
    let mut at = 0;
    while at < count {
        let n = (count - at).min(1024);
        let read = file.read(start + at as u64, &mut block[..n * channels]);
        if read == 0 || read > n {
            return None;
        }
        for (frame, row) in block.chunks_exact(channels).take(read).enumerate() {
            for (to, value) in samples.iter_mut().zip(row) {
                to[at + frame] = *value;
            }
        }
        at += read;
    }
    Some(std::sync::Arc::new(media::Decoded::new(rate.hz(), rate.hz(), samples)))
}

#[test]
fn glue_reads_only_the_range_at_native_rate_and_within_budget() {
    let mut file = media::Planar {
        rate: 48000,
        channels: vec![(0..5000).map(|f| f as f32).collect(), vec![0.5; 5000]],
    };
    let rate = SampleRate::constant(48000);
    let mut left = 4098;
    assert!(excerpt(&mut file, SampleRate::constant(44100), 3, 2049, &mut left).is_none());
    assert!(excerpt(&mut file, rate, 3000, 2049, &mut left).is_none());
    let data = excerpt(&mut file, rate, 3, 2049, &mut left).unwrap();
    assert_eq!(data.channel(0), &file.channels[0][3..2052]);
    assert_eq!(data.channel(1), &file.channels[1][3..2052]);
    assert!(excerpt(&mut file, rate, 0, 1, &mut left).is_none());
}

fn lane(clips: Vec<crate::Clip>, rate: SampleRate, items: &[Item], write: &mut WriteBlock<'_>) -> Result<(), String> {
    let start = items.iter().map(|i| rate.samples(Seconds(i.position)).0).min().ok_or("No items")?;
    let end = items.iter().map(|i| rate.samples(Seconds(i.end())).0).max().ok_or("No items")?;
    play(clips, rate, start, end, write)
}

pub(crate) fn play(clips: Vec<crate::Clip>, rate: SampleRate, mut at: i64, end: i64, write: &mut WriteBlock<'_>) -> Result<(), String> {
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
