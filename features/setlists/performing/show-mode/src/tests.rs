use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use super::check::{Facts, Finding, Held, Late, Severity, Song, Tried, findings, report};
use super::*;

fn song(title: &str) -> Song {
    Song {
        title: title.into(),
        held: Held::Ready,
        seconds: 240.0,
        tried: Some(Ok(Tried { load: 20, without: vec![] })),
        ..Song::default()
    }
}

fn good() -> Facts {
    Facts {
        set: Some("Gig".into()),
        songs: vec![song("One"), song("Two")],
        rate: 48_000,
        monitor_ms: 6.0,
        ..Facts::default()
    }
}

/// What a set with its second song changed comes to.
fn with_song(change: impl FnOnce(&mut Song)) -> Vec<Finding> {
    let mut facts = good();
    change(&mut facts.songs[1]);
    findings(&facts)
}

fn with(change: impl FnOnce(&mut Facts)) -> Vec<Finding> {
    let mut facts = good();
    change(&mut facts);
    findings(&facts)
}

/// The one thing found: how bad, where and what.
fn one(found: &[Finding]) -> (Severity, &str, &str) {
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(!found[0].fix.is_empty());
    (found[0].severity, &found[0].place, &found[0].what)
}

#[test]
fn a_set_that_is_all_there_has_nothing_to_say() {
    let report = report(&good(), 5);
    assert_eq!(
        (report.findings.as_slice(), report.headroom, report.measured_at),
        (&[][..], Some(80), 5)
    );
    assert_eq!(Mode::Rehearsal.enter(9, &report), Ok(Mode::Show { since: 9 }));
}

#[test]
fn a_missing_song_blocks() {
    let found = with_song(|song| song.not_here = Some("it isn't on this computer".into()));
    assert_eq!(one(&found), (Severity::Blocks, "Two", "it isn't on this computer"));
}

#[test]
fn a_missing_or_undecodable_file_blocks() {
    let found = with_song(|song| song.unread = ["a.wav", "b.wav", "c.wav", "d.wav"].map(String::from).to_vec());
    let what = "4 of its recordings don't play: a.wav, b.wav, c.wav and 1 more";
    assert_eq!(one(&found), (Severity::Blocks, "Two", what));
}

#[test]
fn a_missing_plugin_blocks() {
    let without = vec!["Vocal: Reverb is not on this computer".to_string()];
    let found = with_song(|song| song.tried = Some(Ok(Tried { load: 5, without })));
    assert_eq!(one(&found).0, Severity::Blocks);
}

#[test]
fn a_song_that_cannot_be_played_through_blocks() {
    let found = with_song(|song| song.tried = Some(Err("no".into())));
    assert_eq!(one(&found), (Severity::Blocks, "Two", "it couldn't be played through: no"));
}

#[test]
fn an_over_budget_set_blocks() {
    assert_eq!(one(&with_song(|song| song.held = Held::OverBudget)).0, Severity::Blocks);
    assert_eq!(one(&with_song(|song| song.held = Held::Failed("no".into()))).0, Severity::Blocks);
    assert_eq!(one(&with_song(|song| song.held = Held::NotYet)).0, Severity::Warns);
    assert_eq!(one(&with_song(|song| song.held = Held::Released)).0, Severity::Warns);
}

#[test]
fn low_headroom_warns() {
    let load = |load| move |song: &mut Song| song.tried = Some(Ok(Tried { load, without: vec![] }));
    assert_eq!(with_song(load(70)), []);
    let found = with_song(load(71));
    assert_eq!(
        one(&found),
        (Severity::Warns, "Two", "its busiest bars take 71 % of the time there is")
    );
}

#[test]
fn a_recording_at_another_rate_is_noted() {
    let found = with_song(|song| song.rates = vec![44_100]);
    assert_eq!(
        one(&found),
        (Severity::Notes, "Two", "recordings at 44100 Hz are converted to 48000 Hz")
    );
}

#[test]
fn no_set_blocks() {
    let none = with(|facts| (facts.set, facts.songs) = (None, vec![]));
    assert_eq!(one(&none), (Severity::Blocks, "", "no set is open"));
    assert_eq!(
        one(&with(|facts| facts.songs.clear())),
        (Severity::Blocks, "Gig", "it has no songs")
    );
}

#[test]
fn a_lost_output_blocks() {
    let found = with(|facts| facts.output_lost = Some("Card".into()));
    assert_eq!(one(&found), (Severity::Blocks, "Card", "the sound card is gone"));
}

#[test]
fn normal_priority_blocks() {
    assert_eq!(one(&with(|facts| facts.priority = Some("normal".into()))).0, Severity::Blocks);
}

#[test]
fn a_missing_midi_port_warns() {
    let found = with(|facts| facts.ports_missing = vec!["Keys".into()]);
    assert_eq!(one(&found), (Severity::Warns, "Keys", "its MIDI device isn't here"));
}

#[test]
fn a_file_that_does_not_read_warns() {
    assert_eq!(
        one(&with(|facts| facts.broken = vec![("a.song".into(), "no".into())])).0,
        Severity::Warns
    );
}

#[test]
fn a_disk_with_less_room_than_the_set_is_long_warns() {
    assert_eq!(with(|facts| facts.recording_seconds = Some(480)), []);
    let found = with(|facts| facts.recording_seconds = Some(300));
    let what = "the disk has room to record 5 minutes, and the set is 8 long";
    assert_eq!(one(&found), (Severity::Warns, "", what));
}

#[test]
fn a_track_heard_late_warns_until_it_is_back_within_the_budget() {
    let late = |ms| {
        move |facts: &mut Facts| {
            facts.late = vec![Late {
                track: "Guitar".into(),
                ms,
                why: Some("Look-ahead, 9.0 ms".into()),
            }];
        }
    };
    let found = with(late(12.0));
    let what = "whoever plays it hears it 12.0 ms late (Look-ahead, 9.0 ms)";
    assert_eq!(one(&found), (Severity::Warns, "Guitar", what));
    assert_eq!(with(late(6.0)), []);
}

#[test]
fn a_click_no_player_hears_warns() {
    assert_eq!(one(&with(|facts| facts.unheard = vec!["Click".into()])).0, Severity::Warns);
}

#[test]
fn the_worst_comes_first_and_only_that_keeps_the_show_from_starting() {
    let mut facts = good();
    facts.working = vec!["Rendering".into()];
    facts.ports_missing = vec!["Keys".into()];
    let fine = report(&facts, 0);
    assert!(Mode::Rehearsal.enter(1, &fine).is_ok());
    facts.songs[0].not_here = Some("it isn't here".into());
    let report = report(&facts, 0);
    let worst: Vec<Severity> = report.findings.iter().map(|finding| finding.severity).collect();
    assert_eq!(worst, [Severity::Blocks, Severity::Warns, Severity::Notes]);
    let refused = ShowModeError::CheckFailed {
        blocking: vec!["One: it isn't here".into()],
    };
    assert_eq!(Mode::Rehearsal.enter(1, &report), Err(refused));
}

#[test]
fn show_mode_is_entered_and_left_once() {
    let show = Mode::Show { since: 1 };
    assert_eq!(show.enter(2, &Report::default()), Err(ShowModeError::AlreadyInShow));
    assert_eq!(show.leave(), Ok(Mode::Rehearsal));
    assert_eq!(Mode::Rehearsal.leave(), Err(ShowModeError::NotInShow));
}

#[test]
fn a_show_takes_what_plays_it_and_saves_between_songs() {
    let show = Mode::Show { since: 1 };
    let let_in = |mode: Mode, playing| [Class::Live, Class::Edit, Class::Background, Class::Save].map(|class| mode.lets(class, playing));
    assert_eq!(let_in(show, true), [true, false, false, false]);
    assert_eq!(let_in(show, false), [true, false, false, true]);
    assert_eq!(let_in(Mode::Rehearsal, true), [true; 4]);
}

#[test]
fn listening_keeps_agents_from_editing_and_nothing_else() {
    let listening = Listening { since: 3 };
    let lets = [Class::Live, Class::Edit, Class::Background, Class::Save].map(|class| listening.lets_an_agent(class));
    assert_eq!(lets, [true, false, true, true]);
}

#[test]
fn background_work_waits_for_a_show_and_for_whoever_listens() {
    let quiet = ShowModeNow::default();
    let show = ShowModeNow {
        mode: Mode::Show { since: 1 },
        ..ShowModeNow::default()
    };
    let listening = ShowModeNow {
        listening: Some(Listening { since: 1 }),
        ..ShowModeNow::default()
    };
    assert_eq!([quiet, show, listening].map(|now| now.background_waits()), [false, true, true]);
}
