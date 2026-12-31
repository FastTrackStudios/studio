use clip_grid::{ClipGridAction, Follow};
use item::Item;
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::{Parts, ProjectAction};
use tempo_map::{TempoPoint, TimeSignature};
use track::Track;

use super::*;

const DRUMS: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);
const ONE: SceneId = SceneId(1);
const TWO: SceneId = SceneId(2);

/// 120 bpm, 4/4: a beat is half a second. The drums play item 1, 16 bars
/// from the start; items 2 (two bars) and 3 (three beats) lie after it. The
/// bass plays item 4.
fn song() -> ProjectState {
    let audio = |id, track, position, length| Item::new(ItemId(id), track, "audio", position, length);
    let project = ProjectState::from(Parts {
        tracks: vec![Track::new(DRUMS, "Drums").into(), Track::new(BASS, "Bass").into()],
        items: vec![
            audio(1, DRUMS, 0.0, 32.0),
            audio(2, DRUMS, 40.0, 4.0),
            audio(3, DRUMS, 50.0, 1.5),
            audio(4, BASS, 0.0, 32.0),
        ],
        ..Parts::default()
    });
    let scene = |id| ClipGridAction::AddScene {
        id,
        name: String::new(),
        at: None,
    };
    let clip = |scene, item| ClipGridAction::SetClip {
        clip: Clip::new(DRUMS, scene, ItemId(item)),
    };
    with(project, [scene(ONE), scene(TWO), clip(ONE, 2), clip(TWO, 3)])
}

fn with(project: ProjectState, actions: impl IntoIterator<Item = ClipGridAction>) -> ProjectState {
    actions.into_iter().fold(project, |project, action| {
        project.apply(&ProjectAction::ClipGrid(action)).expect("allowed")
    })
}

fn follow(project: ProjectState, scene: SceneId, after_bars: Option<u32>, to: FollowTo) -> ProjectState {
    let follow = Some(Follow { after_bars, to });
    with(
        project,
        [ClipGridAction::SetClipFollow {
            track: DRUMS,
            scene,
            follow,
        }],
    )
}

fn at(at: f64) -> Here {
    Here {
        at,
        playing: true,
        round: None,
        lead: 0.1,
    }
}

fn clip(scene: SceneId) -> ClipLaunchAction {
    ClipLaunchAction::LaunchClip { track: DRUMS, scene }
}

/// What sounds on `track` at `beat`: the item's own content, in beats of it
/// from where it lies, and which item. Two at once is a mistake.
fn sounds(project: &ProjectState, heard: &ProjectState, track: TrackId, beat: f64) -> Option<(f64, f64)> {
    let seconds = project.tempo.seconds_at(Beats(beat)).0;
    let mut there = heard
        .items
        .on(track)
        .filter(|item| !item.muted && item.position <= seconds + 1e-9 && seconds < item.end() - 1e-9);
    let item = there.next()?;
    assert_eq!(there.next(), None, "two at once at {beat}");
    Some((item.content_time(seconds) * 2.0, item.rate))
}

/// The song played from `here`, the launcher asked every quarter of a beat:
/// what the drums play at each eighth of a beat, by the beats gone by.
fn played(launcher: &mut Launcher, project: &ProjectState, mut here: Here, beats: f64) -> Vec<Option<f64>> {
    let mut out = Vec::new();
    let mut heard = launcher.heard(project);
    for n in 0..(beats * 8.0) as usize {
        // A sound as it was laid before the launcher is asked again.
        out.push(
            sounds(project, heard.as_ref().unwrap_or(project), DRUMS, here.at + 0.01).map(|(at, _)| ((at - 0.01) * 1e6).round() / 1e6),
        );
        here.at += 0.125;
        if let Some((start, end)) = here.round.filter(|(_, end)| here.at >= *end) {
            here.at += start - end;
        }
        if n % 2 == 1 && launcher.advance(project, &here) {
            heard = launcher.heard(project);
        }
    }
    out
}

#[test]
fn a_launch_lands_on_the_grids_next_beat() {
    let four = TempoMap::constant(120.0, TimeSignature::COMMON);
    let lands = |quantize, at| beat_after(&four, quantize, at);
    assert_eq!(lands(Quantize::Off, 1.3), 1.3);
    assert_eq!((lands(Quantize::Quarter, 1.3), lands(Quantize::Quarter, 2.0)), (2.0, 2.0));
    assert_eq!((lands(Quantize::Half, 1.3), lands(Quantize::Half, 2.5)), (2.0, 4.0));
    assert_eq!(
        (lands(Quantize::Bar, 0.0), lands(Quantize::Bar, 0.1), lands(Quantize::Bar, 4.0)),
        (0.0, 4.0, 4.0)
    );
    assert_eq!((lands(Quantize::FourBars, 1.0), lands(Quantize::FourBars, 16.1)), (16.0, 32.0));
    assert_eq!(
        (
            beat_before(&four, Quantize::FourBars, 17.0),
            beat_before(&four, Quantize::Quarter, 2.5)
        ),
        (16.0, 2.0)
    );
    let waltz = TempoMap::constant(120.0, TimeSignature::new(3, 4));
    assert_eq!(
        (beat_after(&waltz, Quantize::Bar, 0.5), beat_after(&waltz, Quantize::Half, 2.5)),
        (3.0, 3.0)
    );
}

#[test]
fn a_clip_comes_in_on_the_bar_goes_round_and_the_rest_plays_on() {
    let project = song();
    let mut launcher = Launcher::default();
    assert!(!launcher.advance(&project, &at(1.0)));
    assert_eq!(launcher.heard(&project), None, "nothing launched changes nothing");
    launcher.launch(&clip(ONE), &project, &at(1.0)).unwrap();
    let heard = launcher.heard(&project).expect("something is launched");
    assert_eq!(
        sounds(&project, &heard, DRUMS, 3.99).map(|(at, _)| at),
        Some(3.99),
        "the arrangement until then"
    );
    let out = played(&mut launcher, &project, at(1.0), 40.0);
    for (n, content) in out.iter().enumerate() {
        let beat = 1.0 + n as f64 / 8.0;
        let expected = if beat < 4.0 { beat } else { (beat - 4.0) % 8.0 };
        assert_eq!(*content, Some(expected), "at {beat}");
    }
    let same = |track| heard.items.on(track).eq(project.items.on(track));
    assert!(same(BASS) && !same(DRUMS), "only the launched track is another");
    assert_eq!(project, song(), "the song itself is as it was");
}

#[test]
fn a_clip_plays_on_through_a_loop_that_isnt_its_length() {
    let project = song();
    for (length, round) in [(3.0, (4.0, 8.0)), (3.0, (0.0, 4.0)), (3.0, (8.0, 24.0))] {
        let mut launcher = Launcher::default();
        let here = Here {
            round: Some(round),
            ..at(round.0 + 0.5)
        };
        launcher.launch(&clip(TWO), &project, &here).unwrap();
        let out = played(&mut launcher, &project, here, 60.0);
        for (n, content) in out.iter().enumerate() {
            let gone = 0.5 + n as f64 / 8.0;
            // On the next bar line, which in a loop of a bar is its start.
            let expected = if gone < 4.0 { round.0 + gone } else { (gone - 4.0) % length };
            assert_eq!(*content, Some(expected), "{gone} beats into {round:?}");
        }
    }
}

#[test]
fn a_launch_past_the_loops_end_lands_in_the_next_round() {
    let project = with(
        song(),
        [ClipGridAction::SetQuantize {
            quantize: Quantize::EightBars,
        }],
    );
    let mut launcher = Launcher::default();
    let here = Here {
        round: Some((4.0, 12.0)),
        ..at(11.0)
    };
    launcher.launch(&clip(ONE), &project, &here).unwrap();
    // No eight-bar line is in the loop: its start is the next there is.
    let next = launcher.now(&project, &here).tracks[0].next.unwrap();
    assert_eq!((next.to, next.beats), (Plays::Clip { scene: ONE }, 1.0));
    let out = played(&mut launcher, &project, here, 6.0);
    assert_eq!((out[7], out[8], out[9]), (Some(11.875), Some(0.0), Some(0.125)));
}

#[test]
fn a_move_back_keeps_the_bar_and_what_waits() {
    let project = song();
    let mut launcher = Launcher::default();
    launcher.launch(&clip(TWO), &project, &at(21.0)).unwrap();
    assert!(launcher.advance(&project, &at(1.0)), "laid again");
    let next = launcher.now(&project, &at(1.0)).tracks[0].next.unwrap();
    assert_eq!(next.beats, 3.0, "still on the next bar line, wherever that is now");
    launcher.advance(&project, &at(4.5));
    let now = launcher.now(&project, &at(4.5)).tracks[0];
    assert_eq!((now.now, now.next), (Plays::Clip { scene: TWO }, None));
    assert!((now.through - 0.5 / 3.0).abs() < 1e-9);
}

#[test]
fn a_scene_launches_together_and_stopping_is_silence_until_its_back() {
    let project = with(
        song(),
        [ClipGridAction::SetClip {
            clip: Clip::new(BASS, TWO, ItemId(4)),
        }],
    );
    let plays = |launcher: &Launcher, here: &Here| {
        let now = launcher.now(&project, here);
        [DRUMS, BASS].map(|track| now.track(track).map(|now| now.now))
    };
    let mut launcher = Launcher::default();
    launcher
        .launch(&ClipLaunchAction::LaunchScene { scene: TWO }, &project, &at(0.0))
        .unwrap();
    launcher.advance(&project, &at(4.0));
    let two = Some(Plays::Clip { scene: TWO });
    assert_eq!(plays(&launcher, &at(4.0)), [two, two]);
    // The bass has none in the first: it stops.
    launcher
        .launch(&ClipLaunchAction::LaunchScene { scene: ONE }, &project, &at(5.0))
        .unwrap();
    launcher.advance(&project, &at(8.0));
    assert_eq!(plays(&launcher, &at(8.0)), [Some(Plays::Clip { scene: ONE }), Some(Plays::Nothing)]);
    let heard = launcher.heard(&project).unwrap();
    assert_eq!(sounds(&project, &heard, BASS, 9.0), None);
    assert!(heard.items.on(BASS).next().is_some(), "muted, not gone: its player stays");

    launcher.launch(&ClipLaunchAction::StopClips, &project, &at(9.0)).unwrap();
    launcher.advance(&project, &at(12.0));
    assert_eq!(plays(&launcher, &at(12.0)), [Some(Plays::Nothing); 2]);
    let back = |track| ClipLaunchAction::BackToArrangement { track };
    launcher.launch(&back(Some(BASS)), &project, &at(13.0)).unwrap();
    launcher.advance(&project, &at(16.0));
    assert_eq!(plays(&launcher, &at(16.0)), [Some(Plays::Nothing), None]);
    launcher.launch(&back(None), &project, &at(17.0)).unwrap();
    launcher.advance(&project, &at(20.0));
    assert!(launcher.is_idle());
    assert_eq!(launcher.heard(&project), None);
}

#[test]
fn stopping_takes_back_a_launch_that_waits() {
    let project = song();
    let mut launcher = Launcher::default();
    launcher.launch(&clip(ONE), &project, &at(1.0)).unwrap();
    launcher.launch(&ClipLaunchAction::StopClips, &project, &at(1.5)).unwrap();
    assert!(launcher.is_idle(), "the arrangement never stopped");
}

#[test]
fn stopped_a_launch_is_at_once_and_in_time_with_the_bar() {
    let project = song();
    let mut launcher = Launcher::default();
    let here = Here { playing: false, ..at(5.0) };
    launcher.launch(&clip(ONE), &project, &here).unwrap();
    assert_eq!(launcher.now(&project, &here).tracks[0].now, Plays::Clip { scene: ONE });
    let out = played(&mut launcher, &project, at(5.0), 1.0);
    assert_eq!(out[0], Some(1.0));
}

#[test]
fn a_clip_goes_on_by_itself() {
    let scenes = |project: &ProjectState, first: SceneId, beats: &[f64]| {
        let mut launcher = Launcher::default();
        launcher.launch(&clip(first), project, &at(0.0)).unwrap();
        beats
            .iter()
            .map(|beat| {
                launcher.advance(project, &at(*beat));
                launcher.now(project, &at(*beat)).track(DRUMS).map(|now| now.now)
            })
            .collect::<Vec<_>>()
    };
    let (one, two) = (Some(Plays::Clip { scene: ONE }), Some(Plays::Clip { scene: TWO }));
    // Two bars of the first, once through the second (three beats), round.
    let project = follow(follow(song(), ONE, Some(2), FollowTo::Next), TWO, None, FollowTo::Next);
    assert_eq!(
        scenes(&project, ONE, &[4.0, 11.9, 12.0, 14.9, 15.0, 23.0]),
        [one, one, two, two, one, two]
    );
    let project = follow(song(), ONE, Some(1), FollowTo::Stop);
    assert_eq!(
        scenes(&project, ONE, &[4.0, 8.0, 40.0]),
        [one, Some(Plays::Nothing), Some(Plays::Nothing)]
    );
    let project = follow(song(), ONE, Some(1), FollowTo::Arrangement);
    assert_eq!(scenes(&project, ONE, &[4.0, 8.0]), [one, None]);
    let project = follow(song(), ONE, Some(1), FollowTo::Other);
    assert_eq!(scenes(&project, ONE, &[4.0, 8.0]), [one, two], "of two, the other");
    let project = follow(song(), ONE, Some(1), FollowTo::Again);
    assert_eq!(scenes(&project, ONE, &[4.0, 8.0]), [one, one]);
}

#[test]
fn which_neighbour_is_next() {
    let project = with(
        song(),
        [
            ClipGridAction::AddScene {
                id: SceneId(3),
                name: String::new(),
                at: None,
            },
            ClipGridAction::SetClip {
                clip: Clip::new(DRUMS, SceneId(3), ItemId(1)),
            },
        ],
    );
    let to = |from, to, seed| neighbour(&project.clip_grid, DRUMS, SceneId(from), to, seed).map(|scene| scene.0);
    assert_eq!((to(3, FollowTo::Next, 0), to(1, FollowTo::Previous, 0)), (Some(1), Some(3)));
    assert_eq!((to(2, FollowTo::First, 0), to(2, FollowTo::Last, 0)), (Some(1), Some(3)));
    assert_eq!([0, 1].map(|seed| to(2, FollowTo::Other, seed)), [Some(3), Some(1)], "never itself");
}

#[test]
fn a_recording_keeps_the_songs_tempo_and_notes_their_beats() {
    let mut notes = MidiItem::new();
    for (id, beat) in (1..).zip([0, 2]) {
        notes.notes.insert(NoteId(id), Note::new(beat * Q, Q, 60, 100));
    }
    let base = song();
    let mut items: Vec<Item> = base.items.all().iter().cloned().collect();
    // Four beats of notes at 120, after everything.
    items.push(notes.item(ItemId(9), BASS, 60.0, 2.0));
    let project = ProjectState::from(Parts {
        tracks: vec![Track::new(DRUMS, "Drums").into(), Track::new(BASS, "Bass").into()],
        items,
        // Twice as slow for the first eight beats.
        tempo: TempoMap::from_points(60.0, TimeSignature::COMMON, [TempoPoint::new(8.0, 120.0)]),
        ..Parts::default()
    });
    let scene = ClipGridAction::AddScene {
        id: ONE,
        name: String::new(),
        at: None,
    };
    let set = |track, item| ClipGridAction::SetClip {
        clip: Clip::new(track, ONE, ItemId(item)),
    };
    let project = with(project, [scene, set(DRUMS, 2), set(BASS, 9)]);
    let mut launcher = Launcher::default();
    let here = Here { playing: false, ..at(0.0) };
    launcher
        .launch(&ClipLaunchAction::LaunchScene { scene: ONE }, &project, &here)
        .unwrap();
    let heard = launcher.heard(&project).unwrap();
    let first = |track| {
        let playing = heard.items.on(track).filter(|item| !item.muted);
        playing.min_by(|a, b| a.position.total_cmp(&b.position)).expect("plays").clone()
    };
    let (drums, bass) = (first(DRUMS), first(BASS));
    assert_eq!(
        (drums.position, drums.length, drums.rate),
        (0.0, 8.0, 0.5),
        "eight beats of it, at 60"
    );
    assert_eq!(
        (bass.position, bass.length, bass.rate),
        (0.0, 4.0, 1.0),
        "the notes go by beats already"
    );
}

#[test]
fn a_clip_can_be_a_part_of_its_item_and_a_muted_one() {
    let part = Clip {
        start: 2.0,
        length: Some(4.0),
        ..Clip::new(DRUMS, ONE, ItemId(2))
    };
    let mut project = with(song(), [ClipGridAction::SetClip { clip: part }]);
    project.items.update_one(ItemId(2), |item| {
        Some(Item {
            muted: true,
            ..item.clone()
        })
    });
    let mut launcher = Launcher::default();
    launcher.launch(&clip(ONE), &project, &at(1.0)).unwrap();
    let out = played(&mut launcher, &project, at(1.0), 12.0);
    assert_eq!((out[24], out[24 + 31], out[24 + 32]), (Some(2.0), Some(5.875), Some(2.0)));
}

#[test]
fn a_launch_that_cant_be_is_refused_and_a_clip_whose_item_goes_is_silent() {
    let project = song();
    let mut launcher = Launcher::default();
    let refused = |launcher: &mut Launcher, action| launcher.launch(&action, &project, &at(0.0)).unwrap_err();
    let empty = ClipLaunchAction::LaunchClip { track: BASS, scene: ONE };
    assert_eq!(refused(&mut launcher, empty), ClipLaunchError::NoClip { track: BASS, scene: ONE });
    let none = SceneId(9);
    assert_eq!(
        refused(&mut launcher, ClipLaunchAction::LaunchScene { scene: none }),
        ClipLaunchError::NoScene { id: none }
    );
    let filled = ClipLaunchAction::RecordClip { track: DRUMS, scene: ONE };
    assert_eq!(
        refused(&mut launcher, filled),
        ClipLaunchError::SlotFilled { track: DRUMS, scene: ONE }
    );
    assert!(launcher.is_idle());

    launcher.launch(&clip(ONE), &project, &at(0.0)).unwrap();
    launcher.advance(&project, &at(4.0));
    let without = project.apply(&item::ItemAction::RemoveItem { id: ItemId(2) }.into()).unwrap();
    launcher.advance(&without, &at(5.0));
    assert_eq!(sounds(&without, &launcher.heard(&without).unwrap(), DRUMS, 5.5), None);
    let gone = project.apply(&track::TrackAction::RemoveTrack { id: DRUMS }.into()).unwrap();
    launcher.advance(&gone, &at(6.0));
    assert!(launcher.is_idle(), "its track is gone");
}

#[test]
fn a_take_is_a_clip_of_whole_bars() {
    let take = |position, length| {
        let mut project = song();
        project.items.update_one(ItemId(3), |item| {
            Some(Item {
                position,
                length,
                ..item.clone()
            })
        });
        let clip = clip_of_take(&project, TWO, ItemId(3)).unwrap();
        (clip.start, clip.length)
    };
    // From beat 1 to a little past 13: bars two and three.
    assert_eq!(take(0.5, 6.05), (3.0, Some(8.0)));
    assert_eq!(take(2.0, 4.0), (0.0, Some(8.0)));
    assert_eq!(take(2.0, 3.9), (0.0, Some(8.0)), "stopped a little early");
    assert_eq!(take(0.5, 0.6), (0.0, None), "less than a bar");
}
