//! Which moment is where, what a finger does, and how loud the mix is.

use std::sync::Arc;

use audio_item::AudioItem;
use item::ItemId;
use media::{Decoded, MediaId, MediaPeaks};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use track::{Track, TrackId};

use crate::glide::{Finger, View};
use crate::{clock, shape};

/// A minute from 2 s on, on a wave 400 px wide, 8 px a second.
fn view(at: f64) -> View {
    View::new((2.0, 62.0), at, 400.0, 8.0)
}

#[test]
fn the_line_stays_in_the_middle_and_the_song_moves() {
    let now = view(12.0);
    assert_eq!([12.0, 2.0, 22.0].map(|at| now.x(at)), [200.0, 120.0, 280.0]);
    assert_eq!(
        [200.0, 280.0, 0.0].map(|x| now.second(x)),
        [12.0, 22.0, 2.0],
        "never out of the song"
    );
    assert_eq!([view(0.0).at(), view(99.0).at()], [2.0, 62.0]);
    assert_eq!(view(12.001), view(12.002), "what nobody sees draws nothing again");
    assert_eq!(
        [0.0, 32.0, 64.0, 200.0, 368.0, 400.0].map(|x| now.fade(x)),
        [0.0, 0.5, 1.0, 1.0, 0.5, 0.0]
    );
    assert!(now.sees(37.0) && !now.sees(38.0));
}

#[test]
fn the_song_moves_under_the_line_with_a_finger() {
    let mut finger = Finger::new(1, 200.0, 12.0);
    assert_eq!(finger.moved(&view(12.0), 204.0), None, "still a press");
    assert_eq!(finger.moved(&view(13.0), 192.0), Some(13.25), "from where the song is by then");
    assert_eq!(finger.moved(&view(20.0), 114.0), Some(23.0), "to the left, the song goes on");
    assert_eq!(finger.moved(&view(20.0), 994.0), Some(2.0), "and no further than its start");
}

#[test]
fn a_time_is_minutes_and_seconds() {
    assert_eq!([0.4, 72.9, 3_725.9].map(clock), ["0:00", "1:12", "1:02:05"]);
}

/// Two tracks a second long each, one after the other, both as loud.
fn band() -> ProjectState {
    let item = |id, track, at| AudioItem::new("beat.wav").item(ItemId(id), TrackId(track), at, 1.0);
    ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [item(10, 1, 0.0), item(11, 2, 1.0)],
    )
}

fn loud(_: &MediaId) -> Option<Arc<MediaPeaks>> {
    let heard = (0..4_000).map(|n| if n % 2 == 0 { 0.5 } else { -0.5 }).collect();
    Some(Arc::new(MediaPeaks::of(&Decoded::new(4_000, 4_000, vec![heard]))))
}

#[test]
fn the_mix_is_its_recordings_as_their_faders_are() {
    let song = band();
    let drawn = |song: &ProjectState| shape::mix(song, (0.0, 2.0), 20, loud);
    let near = |a: f32, b: f32| (a - b).abs() < 0.05;
    let even = drawn(&song);
    assert_eq!(even.len(), 20);
    assert!(near(even[4], 1.0) && near(even[14], 1.0), "{even:?}");

    let id = mixer::StripId::Track(TrackId(2));
    let quiet = |action: MixerAction| song.apply(&ProjectAction::from(action)).expect("mixed");
    let down = drawn(&quiet(MixerAction::SetVolume { id, gain: 0.5 }));
    assert!(near(down[4], 1.0) && near(down[14], 0.5), "{down:?}");
    let off = drawn(&quiet(MixerAction::SetMute { id, muted: true }));
    assert!(near(off[4], 1.0) && off[14] == 0.0, "{off:?}");

    assert!(shape::mix(&song, (0.0, 2.0), 20, |_| None).is_empty(), "nobody knows yet");
    assert!(shape::mix(&song, (0.0, 0.0), 20, loud).is_empty(), "no song");
}
