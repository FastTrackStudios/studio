//! Comp analysis on generated takes where the best take of each phrase is
//! known by construction: one take in time and loud, one sloppy, one weak
//! (half its strokes missing, quiet).

use super::support;

use crate::EditingEngine;
use comping::{Choice, CompAnalysisAction, CompAnalysisAnswer, Comping, CompingAction, Lane, LaneId, Stretch};
use editing::{Section, Song, Span};
use item::{Item, ItemId, Items, KindData, KindValue};
use support::{Memory, Noise, RATE, silence, strike};
use track::{Track, TrackId, Tracks};

/// Eighth notes (0.25 s at 120) from 0.5 s to 15.5 s; phrase A is 0–8 s,
/// phrase B 8–16 s. `tight` plays them all on the grid and loud; `sloppy`
/// all of them ±12 ms off; `weak` every other one, quiet.
fn take(tight: (f64, f64), seed: u64, phrase_of: impl Fn(usize) -> char) -> Vec<f32> {
    let mut out = silence(16.0, seed);
    let mut noise = Noise::new(seed + 7);
    for n in 0..61 {
        let line = 0.5 + n as f64 * 0.25;
        let phrase = if line < 8.0 { 0 } else { 1 };
        let jitter = f64::from(noise.next()) * 0.012;
        match phrase_of(phrase) {
            't' => strike(&mut out, line, 70.0, 0.8, 0.15, 100 + n as u64),
            's' => strike(&mut out, line + jitter, 70.0, 0.8, 0.15, 100 + n as u64),
            _ => {
                if n % 2 == 0 {
                    strike(&mut out, line, 70.0, 0.25, 0.15, 100 + n as u64);
                }
            }
        }
    }
    let _ = tight;
    out
}

fn lane_item(id: u64, lane: u64, source: &str) -> Item {
    let mut item = Item::new(ItemId(id), TrackId(1), "audio", 0.0, 16.0);
    item.lane = Some(LaneId(lane));
    item.data = KindData::from([("source".to_string(), KindValue::Text(source.to_string()))]);
    item
}

/// One track, takes `1`, `2`, `3` on lanes 1–3, take 1 playing: in phrase A
/// take 2 is the tight one, in B take 3.
fn song() -> (Song, media::MediaStoreRef) {
    let plays = [("t1.wav", ['s', 's']), ("t2.wav", ['t', 'w']), ("t3.wav", ['w', 't'])];
    let media = Memory::with(plays.iter().enumerate().map(|(n, (file, how))| {
        let how = *how;
        (*file, take((0.0, 0.0), n as u64 + 1, move |p| how[p]))
    }));
    let mut comping = Comping::default();
    for lane in 1..=3 {
        comping = comping
            .apply(&CompingAction::AddLane {
                lane: Lane::new(LaneId(lane), lane.to_string()),
                at: None,
            })
            .unwrap();
    }
    comping = comping.apply(&CompingAction::PlayLane { lane: LaneId(1) }).unwrap();
    let song = Song {
        tracks: Tracks::from_tracks([Track::new(TrackId(1), "Kick In")]),
        items: Items::from_items([lane_item(1, 1, "t1.wav"), lane_item(2, 2, "t2.wav"), lane_item(3, 3, "t3.wav")]),
        lanes: [(TrackId(1), comping)].into(),
        sections: vec![
            Section {
                name: "A".into(),
                span: Span { from: 0.0, to: 8.0 },
            },
            Section {
                name: "B".into(),
                span: Span { from: 8.0, to: 16.0 },
            },
        ],
        ..Song::default()
    };
    (song, media)
}

#[test]
fn the_tight_loud_take_ranks_first_for_its_phrase() {
    let (song, media) = song();
    let engine = EditingEngine::new(media);
    let ranked = engine
        .analyse_comps(
            &song,
            None,
            None,
            &CompAnalysisAction::RankTakes {
                stretches: vec![Stretch { start: 0.0, end: 8.0 }, Stretch { start: 8.0, end: 16.0 }],
            },
        )
        .unwrap();
    let CompAnalysisAnswer::Ranking { stretches } = ranked.answer else {
        panic!("a ranking")
    };
    let firsts: Vec<&str> = stretches.iter().map(|s| s.takes[0].take.0.as_str()).collect();
    assert_eq!(firsts, ["2", "3"], "{stretches:#?}");
    assert!(stretches[0].takes.iter().any(|t| t.current && t.take.0 == "1"), "take 1 plays now");
}

/// A kick in a folder of its own inside the kit's is one of the kit's mics.
#[test]
fn a_mic_in_a_folder_inside_the_kits_is_comped_with_it() {
    let (mut song, media) = song();
    let within = |id, name: &str, parent| Track {
        parent: Some(TrackId(parent)),
        ..Track::new(TrackId(id), name)
    };
    song.tracks = Tracks::from_tracks([Track::new(TrackId(8), "Drums"), within(9, "Kick", 8), within(1, "Kick In", 9)]);
    let proposed = EditingEngine::new(media)
        .analyse_comps(
            &song,
            Some(TrackId(8)),
            None,
            &CompAnalysisAction::ProposeBestComp {
                stretches: Vec::new(),
                phrase_bars: 4.0,
                auto: false,
            },
        )
        .unwrap();
    assert!(!proposed.actions.is_empty() && proposed.actions.iter().all(|(track, _)| *track == TrackId(1)));
}

#[test]
fn the_proposal_picks_each_phrase_s_take_cuts_between_hits_and_flattens_to_it() {
    let (song, media) = song();
    let engine = EditingEngine::new(media.clone());
    let proposed = engine
        .analyse_comps(
            &song,
            None,
            None,
            &CompAnalysisAction::ProposeBestComp {
                stretches: Vec::new(),
                phrase_bars: 4.0,
                auto: false,
            },
        )
        .unwrap();
    let CompAnalysisAnswer::Best { phrases, choices } = &proposed.answer else {
        panic!("a proposal")
    };
    assert_eq!(*phrases, 2);
    let picked: Vec<&str> = choices.iter().map(|c| c.take.0.as_str()).collect();
    assert_eq!(picked, ["2", "3"]);
    // The seam between them is clear of every take's strokes: just before them.
    let seam = choices[1].stretch.start;
    assert!((choices[0].stretch.end - seam).abs() < 1e-9);
    assert!(seam < 8.0 && seam > 7.9, "{seam}");
    // Applied (one step) and flattened: each phrase plays its take's own audio.
    let mut comping = song.lanes[&TrackId(1)].clone();
    for (_, action) in &proposed.actions {
        comping = comping.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    assert!(matches!(comping.active(), Some(Choice::Comp(_))));
    let sounding = audio_item::comp::pieces(song.items.all(), Some(&comping), |_| None);
    let flat = crate::audio::hear(&media, &sounding, (0.0, 16.0)).unwrap().samples;
    let own = |lane: u64| {
        crate::audio::hear(&media, &song.on_lane(TrackId(1), Some(LaneId(lane))), (0.0, 16.0))
            .unwrap()
            .samples
    };
    let (two, three) = (own(2), own(3));
    let at = |s: f64| (s * f64::from(RATE)) as usize;
    assert_eq!(flat[at(0.1)..at(7.8)], two[at(0.1)..at(7.8)], "phrase A is take 2");
    assert_eq!(flat[at(8.1)..at(15.9)], three[at(8.1)..at(15.9)], "phrase B is take 3");
}

/// Jobs that ask one to stop at step `at`, and keep how it stood then.
struct StopAt {
    board: jobs_fake::BoardJobs,
    at: u64,
    stood: std::sync::Mutex<Option<jobs::Job>>,
}

impl jobs::Jobs for StopAt {
    fn start(&self, label: String, total: u64, cancellable: bool) -> jobs::JobId {
        self.board.start(label, total, cancellable)
    }
    fn progress(&self, id: jobs::JobId, done: u64, total: u64) -> Result<(), jobs::JobError> {
        self.board.progress(id, done, total)?;
        if done == self.at {
            *self.stood.lock().unwrap() = self.board.list().pop();
            self.board.cancel(id)?;
        }
        Ok(())
    }
    fn finish(&self, id: jobs::JobId) {
        self.board.finish(id);
    }
    fn is_cancelled(&self, id: jobs::JobId) -> bool {
        self.board.is_cancelled(id)
    }
    fn list(&self) -> Vec<jobs::Job> {
        self.board.list()
    }
    fn cancel(&self, id: jobs::JobId) -> Result<(), jobs::JobError> {
        self.board.cancel(id)
    }
}

/// Three takes in two phrases: six times there is something to hear.
#[test]
fn a_best_comp_says_how_far_it_is_and_stops_between_two_takes() {
    let (mut song, media) = song();
    let bass = TrackId(8);
    song.tracks = Tracks::from_tracks([
        Track::new(bass, "Bass"),
        Track {
            parent: Some(bass),
            ..Track::new(TrackId(1), "Bass DI")
        },
    ]);
    let stops_at = |at| {
        let jobs = std::sync::Arc::new(StopAt {
            board: jobs_fake::BoardJobs::new(),
            at,
            stood: Default::default(),
        });
        let best = CompAnalysisAction::ProposeBestComp {
            stretches: Vec::new(),
            phrase_bars: 4.0,
            auto: true,
        };
        let comped = EditingEngine::new(media.clone())
            .with_jobs(jobs.clone())
            .analyse_comps(&song, Some(bass), None, &best);
        assert!(jobs::Jobs::list(&*jobs).is_empty(), "off the board, however it ended");
        let stood = jobs.stood.lock().unwrap().take();
        (comped.map(drop), stood.map(|job| (job.label, job.done, job.total)))
    };
    let stood = Some(("Best comp, Bass".to_owned(), 4, 6));
    assert_eq!(stops_at(4), (Err(editing::RequestError::Cancelled), stood));
    let (stopped, _) = stops_at(6);
    assert_eq!(stopped, Err(editing::RequestError::Cancelled), "the last of them too");
    assert_eq!(stops_at(7), (Ok(()), None), "never more than there are");
}

#[test]
fn the_comp_s_seams_are_surveyed_where_its_takes_meet() {
    let (mut song, media) = song();
    let engine = EditingEngine::new(media);
    let proposed = engine
        .analyse_comps(
            &song,
            None,
            None,
            &CompAnalysisAction::ProposeBestComp {
                stretches: Vec::new(),
                phrase_bars: 4.0,
                auto: false,
            },
        )
        .unwrap();
    let mut comping = song.lanes[&TrackId(1)].clone();
    for (_, action) in &proposed.actions {
        comping = comping.apply(action).unwrap();
    }
    song.lanes.insert(TrackId(1), comping);
    let surveyed = engine
        .analyse_comps(&song, None, None, &CompAnalysisAction::SurveySeams { start: None, end: None })
        .unwrap();
    let CompAnalysisAnswer::Seams { seams } = surveyed.answer else {
        panic!("seams")
    };
    assert_eq!(seams.len(), 1, "{seams:#?}");
    assert_eq!((seams[0].before.0.as_str(), seams[0].after.0.as_str()), ("2", "3"));
    assert!(seams[0].heard.is_finite() && seams[0].heard_best <= seams[0].heard);
}

/// A seam trimmed: the take before ends, and the take after starts, 3 ms
/// ahead of the first attack near it (both takes strike on the line there),
/// each side faded over those 3 ms; no other area of the comp moves.
#[test]
fn a_seam_trimmed_sits_just_ahead_of_the_first_attack_and_nothing_else_moves() {
    let (mut song, media) = song();
    let engine = EditingEngine::new(media);
    let proposed = engine
        .analyse_comps(
            &song,
            None,
            None,
            &CompAnalysisAction::ProposeBestComp {
                stretches: Vec::new(),
                phrase_bars: 4.0,
                auto: false,
            },
        )
        .unwrap();
    let mut comping = song.lanes[&TrackId(1)].clone();
    for (_, action) in &proposed.actions {
        comping = comping.apply(action).unwrap();
    }
    song.lanes.insert(TrackId(1), comping.clone());
    let before = comping.active_comp().expect("the comp").areas.clone();
    let surveyed = engine
        .analyse_comps(&song, None, None, &CompAnalysisAction::SurveySeams { start: None, end: None })
        .unwrap();
    let CompAnalysisAnswer::Seams { seams } = surveyed.answer else {
        panic!("seams")
    };
    let at = seams[0].at;
    let trimmed = engine
        .analyse_comps(
            &song,
            None,
            None,
            &CompAnalysisAction::TrimSeam {
                at: at + 0.02,
                before_ms: 3.0,
            },
        )
        .unwrap();
    let CompAnalysisAnswer::Trimmed { seam: Some(seam) } = trimmed.answer else {
        panic!("a trim: {:?}", trimmed.answer)
    };
    assert_eq!(seam.at, at, "the seam nearest where it was asked");
    assert!((seam.attack - at).abs() <= 0.1, "the attack near it: {} against {at}", seam.attack);
    assert!((seam.to - (seam.attack - 0.003)).abs() < 1e-9, "3 ms ahead of it");
    for (_, action) in &trimmed.actions {
        comping = comping.apply(action).unwrap();
    }
    let after = comping.active_comp().expect("the comp").areas.clone();
    let k = before
        .windows(2)
        .position(|pair| (pair[0].end - at).abs() < 1e-6)
        .expect("the seam's areas");
    assert!(
        (after[k].end - seam.to).abs() < 1e-9 && (after[k + 1].start - seam.to).abs() < 1e-9,
        "{after:?}"
    );
    assert!(
        (after[k].fade_out - 0.003).abs() < 1e-9 && (after[k + 1].fade_in - 0.003).abs() < 1e-9,
        "faded over 3 ms"
    );
    for (n, (a, b)) in before.iter().zip(&after).enumerate() {
        if n != k && n != k + 1 {
            assert_eq!(a, b, "area {n} doesn't move");
        }
    }
    assert_eq!(
        (after[k].start, after[k + 1].end),
        (before[k].start, before[k + 1].end),
        "the far ends stay"
    );
}

/// The best comp made automatically goes into a new comp named "Auto", a
/// copy of the comp that plays, and chosen: the comp that played is left
/// as it was to go back to. Asked again, it's "Auto 2".
#[test]
fn an_auto_best_comp_is_a_new_comp_named_auto_and_the_one_that_played_is_left() {
    let (mut song, media) = song();
    let engine = EditingEngine::new(media);
    let propose = |song: &Song, auto| {
        engine
            .analyse_comps(
                song,
                None,
                None,
                &CompAnalysisAction::ProposeBestComp {
                    stretches: vec![Stretch { start: 0.0, end: 8.0 }],
                    phrase_bars: 4.0,
                    auto,
                },
            )
            .unwrap()
    };
    let applied = |song: &Song, proposed: &crate::comps::CompAnalysis| {
        proposed
            .actions
            .iter()
            .fold(song.lanes[&TrackId(1)].clone(), |comping, (_, action)| {
                comping.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"))
            })
    };
    // A comp of take 1 plays: phrase A only, so phrase B stays take 1's.
    let mine = applied(&song, &propose(&song, false));
    let mine_id = mine.active_comp().expect("a comp plays").id;
    let mine_areas = mine.active_comp().unwrap().areas.clone();
    song.lanes.insert(TrackId(1), mine.clone());
    let auto = applied(&song, &propose(&song, true));
    let made = auto.active_comp().expect("the auto comp is chosen");
    assert_eq!(made.name, "Auto");
    assert_ne!(made.id, mine_id);
    assert_eq!(
        auto.comp(mine_id).unwrap().areas,
        mine_areas,
        "the comp that played is left as it was"
    );
    assert_eq!(made.areas, mine_areas, "nothing better to change: a copy of it");
    song.lanes.insert(TrackId(1), auto.clone());
    let again = applied(&song, &propose(&song, true));
    assert_eq!(again.active_comp().unwrap().name, "Auto 2");
    assert_eq!(again.comps().len(), 3);
    // With a lane playing and no comp: "Auto" is the song from that lane,
    // phrase A from its best take, and the lane is no longer what plays.
    let (fresh, _) = super::comps::song();
    let auto = applied(&fresh, &propose(&fresh, true));
    let made = auto.active_comp().expect("the auto comp is chosen");
    assert_eq!(made.name, "Auto");
    let lanes: Vec<u64> = made.areas.iter().map(|area| area.lane.0).collect();
    assert_eq!(lanes, [2, 1], "phrase A from take 2, the rest take 1's: {:?}", made.areas);
}

#[test]
fn best_comp_on_one_track_without_sections_uses_its_recordings() {
    let (mut song, media) = song();
    song.sections.clear();
    let proposal = EditingEngine::new(media)
        .analyse_comps(
            &song,
            Some(TrackId(1)),
            None,
            &CompAnalysisAction::ProposeBestComp {
                stretches: Vec::new(),
                phrase_bars: 4.0,
                auto: true,
            },
        )
        .unwrap();
    let CompAnalysisAnswer::Best { phrases, choices } = proposal.answer else {
        panic!()
    };
    assert_eq!(phrases, 2);
    assert_eq!(choices.iter().map(|choice| choice.take.0.as_str()).collect::<Vec<_>>(), ["2", "3"]);
}

#[test]
fn best_comp_leaves_the_previous_take_between_punches() {
    let (mut song, _) = song();
    let punch = |id, position, length| Item {
        position,
        length,
        ..lane_item(id, 2, "t2.wav")
    };
    song.items = Items::from_items([
        lane_item(1, 1, "t1.wav"),
        punch(2, 4.0, 3.0),
        punch(3, 1.0, 2.0),
        punch(4, 2.5, 1.0),
    ]);
    let parts = crate::comps::recorded_parts(&song, TrackId(1), LaneId(2), Stretch { start: 2.0, end: 6.0 });
    assert_eq!(parts, [Stretch { start: 2.0, end: 3.5 }, Stretch { start: 4.0, end: 6.0 }]);
}

#[test]
fn ranking_uses_the_cached_attacks_without_opening_the_media() {
    use editing::{ClassLabel, EditGroup, EditGroupId, EditRequest, Editing, Editor, GroupTrack};
    let (mut song, media) = song();
    let id = EditGroupId(5);
    let mut group = EditGroup::new(id, "Drums", edit_classes_dsp::presets::drums());
    group.tracks.push(GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")]));
    song.editing = Editing::from_groups([group]);
    let detect = EditRequest::Detect {
        group: id,
        all_takes: true,
        span: None,
        classes: vec![],
        settings: Default::default(),
    };
    let outcome = EditingEngine::new(media).edit(song.clone(), detect).unwrap();
    let song = song.after(&outcome).unwrap();
    let expected = song.group(id).unwrap().passes.iter().map(|p| p.waiting.len()).sum::<usize>() + song.group(id).unwrap().events.len();
    assert!(expected > 0);
    let ranked = EditingEngine::new(Memory::with([]))
        .analyse_comps(
            &song,
            None,
            None,
            &CompAnalysisAction::RankTakes {
                stretches: vec![Stretch { start: 0., end: 16. }],
            },
        )
        .unwrap();
    let CompAnalysisAnswer::Ranking { stretches } = ranked.answer else {
        panic!("ranking")
    };
    assert_eq!(stretches[0].takes.iter().map(|t| t.played.len()).sum::<usize>(), expected);
}
