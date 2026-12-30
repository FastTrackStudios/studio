//! The whole mix's shape: how loud the recordings are together at each
//! step of the song, as their faders are. What's read are their peaks, so
//! no effect is in it.

use std::sync::Arc;

use audio_item::{AudioItem, warp::Warp};
use media::{MediaId, MediaPeaks};
use mixer::Pass;
use project::ProjectState;
use timeline_view_model::level::Level;
use track::TrackId;

/// How loud the mix of `song` is (0 to 1, its loudest 1) in each of `points` steps
/// from `from` to `to`; empty while no recording's peaks are known.
pub fn mix(song: &ProjectState, (from, to): (f64, f64), points: usize, peaks: impl Fn(&MediaId) -> Option<Arc<MediaPeaks>>) -> Vec<f32> {
    let step = (to - from) / points as f64;
    if points == 0 || step <= 0.0 {
        return Vec::new();
    }
    let mut all = Vec::new();
    let mut one = Vec::new();
    for (track, gain) in heard(song) {
        for item in song.items.on(track).filter(|item| !item.muted && song.is_heard(item)) {
            let Some(audio) = AudioItem::from_data(&item.data).filter(|_| item.kind == audio_item::KIND) else {
                continue;
            };
            // The steps it sounds in, a part of one too.
            let first = ((item.position - from) / step).floor().max(0.0) as usize;
            let last = ((item.end() - from) / step).ceil().max(0.0) as usize;
            let Some(count) = last.min(points).checked_sub(first).filter(|count| *count > 0) else {
                continue;
            };
            let Some(peaks) = peaks(&audio.source) else { continue };
            let into = from + first as f64 * step - item.position;
            one.clear();
            one.resize(count, 0.0);
            timeline_lanes::waveform::columns(&peaks, (&Warp::of(item), item.loop_source), into, step, &mut one);
            all.resize(points, 0.0_f64);
            let level = Level::of(item, Some(audio.gain));
            for (n, (all, here)) in all[first..].iter_mut().zip(&one).enumerate() {
                let at = (into + (n as f64 + 0.5) * step).clamp(0.0, item.length);
                // Many together add as their powers do.
                *all += (f64::from(*here) * level.at(at, item.length) * gain).powi(2);
            }
        }
    }
    let loudest = all.iter().copied().fold(0.0, f64::max);
    let share = |loud: f64| if loudest > 0.0 { (loud / loudest).sqrt() as f32 } else { 0.0 };
    all.into_iter().map(share).collect()
}

/// The tracks the mix lets through, each with its fader and those of the
/// folders it's in.
fn heard(song: &ProjectState) -> Vec<(TrackId, f64)> {
    let tracks = song.tracks.all();
    let passes = song.solo_mix().passes(&song.tracks, &song.routing);
    let parent = |id: TrackId| song.tracks.get(id).and_then(|track| track.parent);
    let on = |n: usize| passes.as_ref().is_none_or(|passes| passes.get(n) != Some(&Pass::Off));
    tracks
        .iter()
        .enumerate()
        .filter(|(n, track)| on(*n) && !song.mixer.strip(track.id).muted)
        .map(|(_, track)| {
            // At most as deep as there are tracks, whatever a merge left.
            let up = std::iter::successors(Some(track.id), |id| parent(*id)).take(tracks.len());
            (track.id, up.map(|id| song.mixer.strip(id).gain).product())
        })
        .collect()
}
