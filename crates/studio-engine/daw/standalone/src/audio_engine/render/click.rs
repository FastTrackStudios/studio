//! A song played to a static click, or at its own tempo: the switch
//! (`transport_engine::conform` is what it switches on).
//!
//! The click is the setlist's BPM, or, asked for none, the song's own
//! average over its tempo map. The conform is made from the map as it is
//! when switched on: a tempo edit after that is heard once the click is
//! switched on again.

use crate::sync::{ProjectState, Standalone};
use crate::transport_engine::{Conform, conform};

use super::snapshot::TempoMap;

/// What a switch did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// The song plays at its own tempo.
    Own,
    /// It plays to a click at this BPM.
    At(f64),
}

/// The song's average tempo over its map: its beats over its seconds, from
/// its first tempo point to its last (the last's tempo where there is only
/// one).
#[must_use]
pub fn average_tempo(segments: &[(f64, f64, f64)]) -> Option<f64> {
    let (first, last) = (segments.first()?, segments.last()?);
    let seconds = last.0 - first.0;
    if seconds <= 0.0 {
        return Some(last.2);
    }
    Some((last.1 - first.1) / seconds * 60.0)
}

/// The song's tempo map, as `(start_seconds, start_beat, bpm)`.
fn segments_of(p: &ProjectState) -> Vec<(f64, f64, f64)> {
    TempoMap::from_state(p).segments().collect()
}

/// Play song `guid` to a static click at `bpm` (its average tempo when
/// `None`), or (`on` false) at its own tempo again.
///
/// # Errors
/// No such song, no tempo to play it at, or the engine's maps are all
/// taken (one is made a switch: thousands in a run).
pub fn play_to_click(
    daw: &Standalone,
    guid: &str,
    on: bool,
    bpm: Option<f64>,
) -> Result<Click, String> {
    let shared = daw.transport_engine_for(guid).shared.clone();
    if !on {
        shared.set_conform(None);
        return Ok(Click::Own);
    }
    let segments = daw
        .read_project(guid, segments_of)
        .ok_or_else(|| format!("no song {guid}"))?;
    let bpm = match bpm {
        Some(bpm) if bpm.is_finite() && bpm > 0.0 => bpm,
        Some(_) => return Err("`bpm` is a tempo: more than 0".to_owned()),
        None => average_tempo(&segments).ok_or("the song has no tempo")?,
    };
    let map = Conform::new(bpm, segments, shared.sample_rate()).ok_or("the song has no tempo")?;
    let id = conform::register(map).ok_or("the engine has made all the click maps it can")?;
    shared.set_conform(Some(id));
    Ok(Click::At(bpm))
}

/// Whether song `guid` plays to a click, and at what.
#[must_use]
pub fn click_of(daw: &Standalone, guid: &str) -> Click {
    let id = daw.transport_engine_for(guid).shared.conform_id();
    conform::get(id).map_or(Click::Own, |c| Click::At(c.bpm))
}

#[cfg(test)]
mod tests {
    use super::{Click, average_tempo, click_of, play_to_click};

    /// A song switched to a click and back: the transport's blocks take
    /// the click's speed (the song's tempo is one here: `click / tempo`),
    /// then their own again.
    #[test]
    fn a_song_plays_to_a_click_and_back() {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let _inside = runtime.enter();
        let (daw, guid) = crate::audio_engine::render::folder_routing_tests::split_song(None);
        let shared = daw.transport_engine_for(&guid).shared.clone();
        let tempo = daw
            .read_project(&guid, |p| super::segments_of(p)[0].2)
            .expect("the song");
        assert_eq!(click_of(&daw, &guid), Click::Own);
        assert!((shared.block_rate(0.0, 128, 1.0) - 1.0).abs() < 1e-12);

        assert_eq!(
            play_to_click(&daw, &guid, true, Some(110.0)),
            Ok(Click::At(110.0))
        );
        assert_eq!(click_of(&daw, &guid), Click::At(110.0));
        assert!((shared.block_rate(0.0, 128, 1.0) - 110.0 / tempo).abs() < 1e-12);
        // At a practice speed, on top.
        assert!((shared.block_rate(0.0, 128, 0.5) - 0.5 * 110.0 / tempo).abs() < 1e-12);

        // No BPM: the song's own average, here its one tempo.
        assert_eq!(play_to_click(&daw, &guid, true, None), Ok(Click::At(tempo)));

        assert_eq!(play_to_click(&daw, &guid, false, None), Ok(Click::Own));
        assert!((shared.block_rate(0.0, 128, 1.0) - 1.0).abs() < 1e-12);
        assert!(play_to_click(&daw, &guid, true, Some(-3.0)).is_err());
    }

    #[test]
    fn the_average_is_beats_over_seconds() {
        // 2 s at 120 (4 beats), 2 s at 60 (2 beats): 6 beats in 4 s, 90.
        let map = [(0.0, 0.0, 120.0), (2.0, 4.0, 60.0), (4.0, 6.0, 60.0)];
        assert!((average_tempo(&map).expect("a tempo") - 90.0).abs() < 1e-9);
        assert_eq!(average_tempo(&[(0.0, 0.0, 72.0)]), Some(72.0));
        assert_eq!(average_tempo(&[]), None);
    }
}
