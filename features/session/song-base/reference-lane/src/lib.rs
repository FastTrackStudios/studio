//! A song's reference audio as one lane of the shared timeline
//! (`timeline-lanes`): every clip of the song base's reference
//! ([`song_base::Reference`]) where it plays, its waveform drawn from its
//! media's peaks, for seeking and listening. Ignition's one audio lane: no
//! other audio, and nothing here edits.

use std::sync::Arc;

use media::MediaPeaks;
use song_base::SongBase;
use timeline_lanes::waveform::PeaksWave;
use timeline_lanes::{Item, Lane};

/// How tall the reference lane is drawn, pixels.
pub const LANE_HEIGHT: f64 = 64.0;

/// The lane's name in the panel.
pub const NAME: &str = "Reference";

/// The reference lane of `base`: each clip a box named by its file, its
/// waveform from `peaks` (asked by the clip's source, as the session names
/// it; none: its box drawn without one until they arrive).
#[must_use]
pub fn lane(base: &SongBase, peaks: &dyn Fn(&str) -> Option<Arc<MediaPeaks>>) -> Lane {
    let items = base
        .reference
        .iter()
        .map(|clip| Item {
            start: clip.at,
            length: clip.length,
            name: file_name(&clip.source).to_owned(),
            colour: None,
            page: "item.audio",
            muted: false,
            fill: None,
            wave: peaks(&clip.source).map(|peaks| {
                Arc::new(PeaksWave {
                    peaks,
                    warp: audio_item::warp::Warp::straight(clip.offset, 1.0),
                    looped: false,
                    length: clip.length,
                }) as Arc<dyn arrangement_canvas::Wave>
            }),
        })
        .collect();
    Lane {
        name: NAME.to_owned(),
        height: LANE_HEIGHT,
        colour: None,
        items,
    }
}

/// A source's file name, without its folders or its extension.
fn file_name(source: &str) -> &str {
    let name = source.rsplit(['/', '\\']).next().unwrap_or(source);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use song_base::Reference;

    fn base() -> SongBase {
        let clip = |source: &str, at: f64| Reference {
            source: source.into(),
            at,
            length: 10.0,
            offset: 1.0,
        };
        SongBase {
            end: 30.0,
            reference: vec![clip("Media/Fire_mastered.wav", 3.8), clip("Media/Outro.wav", 20.0)],
            ..SongBase::default()
        }
    }

    #[test]
    fn each_reference_clip_is_a_box_where_it_plays_named_by_its_file() {
        let made = lane(&base(), &|_| None);
        assert_eq!(made.name, "Reference");
        let shown: Vec<(f64, f64, &str, &str)> = made
            .items
            .iter()
            .map(|item| (item.start, item.length, item.name.as_str(), item.page))
            .collect();
        assert_eq!(
            shown,
            [(3.8, 10.0, "Fire_mastered", "item.audio"), (20.0, 10.0, "Outro", "item.audio")]
        );
        assert!(made.items.iter().all(|item| item.wave.is_none()), "no peaks yet: no waveform");
    }

    #[test]
    fn a_clip_with_peaks_draws_the_part_of_its_media_it_plays() {
        // One second of silence, then loud: a clip from 1 s into it is loud throughout.
        let rate: u32 = 1_000;
        let samples: Vec<f32> = (0..20 * rate as usize)
            .map(|n| {
                if n < rate as usize {
                    0.0
                } else if n % 2 == 0 {
                    0.8
                } else {
                    -0.8
                }
            })
            .collect();
        let peaks = Arc::new(MediaPeaks::of(&media::Decoded::new(rate, rate, vec![samples])));
        let made = lane(&base(), &|source| (source == "Media/Fire_mastered.wav").then(|| peaks.clone()));
        let wave = made.items[0].wave.as_ref().expect("its waveform");
        let mut out = [0.0f32; 8];
        assert!(wave.columns(0.0, 1.0, &mut out));
        assert!(out.iter().all(|amp| (amp - 0.8).abs() < 0.01), "{out:?}");
        assert!(made.items[1].wave.is_none(), "the other's media has none");
    }
}
