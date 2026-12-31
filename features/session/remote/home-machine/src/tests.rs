use media::{MediaPeaks, PeakLevel, PeakPairs};
use mixer::Levels;
use sound_stream::Moment;
use time::{SampleRate, Samples};
use track::TrackId;
use transport::{TransportAction, TransportState};

use crate::{
    code::{Code, CodeError},
    desk::{self, Answer, Ask, News, Peaks, Say},
    effects::{Looks, Packed, Reading},
    heard::Far,
    machines::{GOOD_FOR, Listed, Machines, Rights, shown},
    strips::{StripPoint, StripReading, StripTap},
};

const RATE: SampleRate = SampleRate::constant(48_000);

#[test]
fn a_code_is_read_back_however_its_typed() {
    let code = Code::from_random([7, 200, 13, 99, 1, 250, 42, 3]);
    let shown = code.to_string();
    assert_eq!(shown.len(), 14);
    assert_eq!(Code::typed(&shown).unwrap(), code);
    assert_eq!(Code::typed(&format!(" {} ", shown.to_lowercase().replace('-', " "))).unwrap(), code);
    let zeros = Code::from_random([0; 8]);
    assert_eq!(Code::typed("oooo-OOOO-0000").unwrap(), zeros, "an O is a zero");
    assert_eq!(Code::typed("0000").unwrap_err(), CodeError::Length(4));
    assert_eq!(Code::typed("0000-0000-000U").unwrap_err(), CodeError::Letter('U'));
    assert!(!format!("{code:?}").contains(&shown[..4]), "a log never has it");
}

#[test]
fn a_proof_is_good_for_one_code_one_caller_and_one_meeting() {
    let (code, other) = (Code::from_random([1; 8]), Code::from_random([2; 8]));
    let (caller, meeting) = ([3; 32], [4; 32]);
    let proof = code.proof(&caller, &meeting);
    assert!(code.proves(&proof, &caller, &meeting));
    assert!(!other.proves(&proof, &caller, &meeting));
    assert!(!code.proves(&proof, &[5; 32], &meeting));
    assert!(!code.proves(&proof, &caller, &[5; 32]));
    assert_ne!(code.meeting_key(), other.meeting_key());
    assert_ne!(code.meeting_key(), proof);
}

#[test]
fn nobody_may_do_anything_until_its_turned_on() {
    let mut machines = Machines::default();
    machines.let_in("a", "Laptop", Rights::OWN);
    assert_eq!(machines.may("a"), Rights::default(), "off until a person turns it on");
    machines.on = true;
    assert_eq!(machines.may("a"), Rights::OWN);
    assert!(!machines.may("a").record);
    assert_eq!(machines.may("b"), Rights::default());
    machines.offered_by("b", "Tower\n\u{7}");
    assert_eq!(machines.homes().map(|home| home.name.as_str()).collect::<Vec<_>>(), ["Tower"]);
    assert_eq!(machines.may("b"), Rights::default(), "opening its projects lets it do nothing here");
    assert!(machines.forget("a") && !machines.forget("a"));
    assert_eq!(machines.may("a"), Rights::default());
    assert_eq!(shown(" \n "), "A computer");
}

#[test]
fn every_message_comes_back_as_it_was_said() {
    let moved = Say::Move {
        number: 3,
        action: TransportAction::Seek { seconds: 12.345 },
    };
    assert_eq!(desk::hear_said::<Say>(&desk::said(&moved)).unwrap(), moved);
    let ask = Ask::Open {
        project: u64::MAX,
        copy: true,
    };
    assert_eq!(desk::hear_said::<Ask>(&desk::said(&ask)).unwrap(), ask);
    let mut state = TransportState::new(RATE, 97.5);
    state.loop_range = Some(transport::LoopRange {
        start: Samples(1),
        end: Samples(48_000),
    });
    let level = Levels {
        peak_left: 0.5,
        loudness: Some(mixer::Loudness {
            momentary: -14.0,
            short_term: -14.0,
            integrated: -14.0,
            true_peak: -1.0,
        }),
        ..Levels::default()
    };
    for news in [
        News::Transport { clock: 9, done: 3, state },
        News::Levels {
            clock: 9,
            master: level,
            tracks: vec![(TrackId(4), level)],
            gone: vec![TrackId(5)],
        },
    ] {
        assert_eq!(desk::hear_told::<News>(&desk::told(&news)).unwrap(), news);
    }
    assert!(desk::hear_told::<Answer>(&[250, 1, 2]).is_err());
    assert!(desk::hear_said::<Say>(b"{\"say\":\"render\"}").is_err());
}

#[test]
fn no_bytes_from_another_machine_make_a_reader_panic() {
    let ask = Ask::Open { project: 7, copy: true };
    let seek = Say::Move {
        number: 3,
        action: TransportAction::Seek { seconds: 1.5 },
    };
    let state = TransportState::new(RATE, 97.5);
    let good = [
        desk::said(&ask),
        desk::said(&seek),
        desk::told(&News::Transport { clock: 9, done: 3, state }),
    ];
    // The same bytes each run.
    let mut word = 0x9e37_79b9_7f4a_7c15_u64;
    let mut any = || {
        word ^= word << 13;
        word ^= word >> 7;
        word ^= word << 17;
        word
    };
    for round in 0..20_000 {
        let mut bytes = good[round % good.len()].clone();
        for _ in 0..=any() % 4 {
            let at = usize::try_from(any()).unwrap_or(usize::MAX) % bytes.len();
            bytes[at] = any().to_le_bytes()[0];
        }
        bytes.truncate(usize::try_from(any()).unwrap_or(usize::MAX) % (bytes.len() + 1));
        _ = desk::hear_said::<Ask>(&bytes);
        _ = desk::hear_said::<Say>(&bytes);
        _ = desk::hear_told::<News>(&bytes);
        _ = desk::hear_told::<Answer>(&bytes);
    }
}

#[test]
fn a_machine_lets_nobody_in_until_a_person_turns_it_on() {
    let machines = Machines::default();
    assert!(!machines.on && machines.known.is_empty() && machines.account.is_none());
}

#[test]
fn a_waveform_comes_roughly_first_and_finely_when_its_wanted() {
    let level = |samples_per_peak, words: Vec<i16>| PeakLevel {
        samples_per_peak,
        channels: 1,
        pairs: PeakPairs::Words(words),
    };
    let whole = MediaPeaks {
        rate: 48_000,
        levels: vec![level(160, vec![1, -1, 300, -300]), level(2_400, vec![300, -300])],
    };
    let rough = Peaks::of(&whole, false).unpacked();
    assert_eq!(rough.levels, whole.levels[1..]);
    let packed = desk::told(&Answer::Peaks(Some(Peaks::of(&whole, true))));
    let Answer::Peaks(Some(peaks)) = desk::hear_told(&packed).unwrap() else {
        panic!("peaks")
    };
    assert_eq!(peaks.unpacked(), whole);
}

fn playing(from: i64, at: u64) -> TransportState {
    TransportState {
        playing: true,
        anchor: Samples(from),
        anchor_clock: at,
        ..TransportState::new(RATE, 120.0)
    }
}

/// Home's frame 10,000 is heard on this device's 500.
fn moment(position: f64, rate: f64) -> Option<Moment> {
    Some(Moment {
        here: 500,
        clock: 10_000,
        position,
        rate,
    })
}

#[test]
fn the_playhead_is_where_its_heard_not_where_home_is() {
    let mut far = Far::default();
    let stopped = far.state(None, 7, RATE);
    assert!(!stopped.playing && stopped.position_at(900) == Samples(0));
    // Home began at its frame 9,000, from the song's sample 48,000.
    far.hear(News::Transport {
        clock: 14_800,
        done: 0,
        state: playing(48_000, 9_000),
    });
    let heard = far.state(moment(49_000.0, 1.0), 600, RATE);
    assert_eq!((heard.playing, heard.position_at(600)), (true, Samples(49_100)));
    // Nothing more comes: it stands, rather than run on through the silence.
    let silent = far.state(moment(49_000.0, 1.0), 60_000, RATE);
    assert_eq!((silent.playing, silent.position_at(60_000)), (false, Samples(49_000)));
}

#[test]
fn a_move_is_in_what_was_sent_until_home_has_made_it() {
    let mut far = Far::default();
    let still = moment(0.0, 0.0);
    far.hear(News::Transport {
        clock: 10_100,
        done: 0,
        state: TransportState::new(RATE, 120.0),
    });
    let Say::Move { number, .. } = far.asks(TransportAction::Play) else {
        panic!("a move")
    };
    assert!(!far.state(still, 600, RATE).playing, "it isn't heard yet");
    assert!(far.sent(still, 600, RATE).playing, "a second press stops it");
    // Home has: heard here once its frame 12,000 is.
    far.hear(News::Transport {
        clock: 12_100,
        done: number,
        state: playing(0, 12_000),
    });
    let sent = far.sent(still, 700, RATE);
    assert!(sent.playing);
    assert_eq!((sent.position_at(2_500), sent.position_at(2_600)), (Samples(0), Samples(100)));
    // One refused was never made.
    let Say::Move { number, .. } = far.asks(TransportAction::Stop) else {
        panic!("a move")
    };
    assert!(!far.sent(still, 700, RATE).playing);
    far.hear(News::Refused { number, why: "no".into() });
    assert!(far.sent(still, 700, RATE).playing);
}

#[test]
fn a_meter_moves_with_the_sound() {
    let level = |peak| Levels {
        peak_left: peak,
        ..Levels::default()
    };
    let mut far = Far::default();
    let mut read = |clock, peak, tracks, gone| {
        far.hear(News::Levels {
            clock,
            master: level(peak),
            tracks,
            gone,
        });
    };
    read(1_000, 0.1, vec![(TrackId(1), level(0.1)), (TrackId(2), level(0.2))], vec![]);
    read(2_000, 0.5, vec![(TrackId(1), level(0.5))], vec![TrackId(2)]);
    assert_eq!(far.meters(Some(999)).master, Levels::default());
    let first = far.meters(Some(1_500)).clone();
    assert_eq!((first.master, first.tracks.len()), (level(0.1), 2));
    let second = far.meters(Some(2_000));
    assert_eq!(second.tracks.iter().collect::<Vec<_>>(), [(&TrackId(1), &level(0.5))]);
    assert_eq!(far.meters(None).master, Levels::default(), "nothing is heard, so nothing is shown");
}

#[test]
fn what_an_effect_shows_comes_near_enough_to_draw_and_small() {
    let line = |points: usize| -> Vec<f64> { (0..points).map(|n| -90.0 + 80.0 * (n as f64 * 0.07).sin()).collect() };
    let mut spectrum = line(480);
    (spectrum[3], spectrum[4]) = (f64::NEG_INFINITY, f64::INFINITY);
    let feeds = vec![
        ("input".to_owned(), vec![-6.3, f64::NEG_INFINITY]),
        ("spectrum".to_owned(), spectrum),
        ("beats".to_owned(), (0..480).map(|n| f64::from(n % 3)).collect()),
        ("nothing".to_owned(), vec![]),
        // Times, levels and numbers side by side; -1 is a row that isn't there.
        (
            "repeats".to_owned(),
            [[0.0, 0.0, 7.0, 0.0], [1_003.0, -37.4, 1.0, 2.0], [-1.0, -120.0, 0.0, 0.0]].concat(),
        ),
    ];
    let bytes = desk::told(&Answer::Effects(Reading {
        clock: 9,
        effects: vec![(7, Some(Packed::of(&feeds))), (8, None)],
    }));
    assert!(bytes.len() < 2_100, "{} bytes", bytes.len());
    let Answer::Effects(reading) = desk::hear_told(&bytes).unwrap() else {
        panic!("what effects show")
    };
    let [(7, Some(shown)), (8, None)] = &reading.effects[..] else {
        panic!("both, in turn: {reading:?}")
    };
    let shown = shown.clone().unpacked();
    let near = |name: &str, within: f64| {
        let of = |feeds: &[(String, Vec<f64>)]| feeds.iter().find(|(there, _)| there == name).unwrap().1.clone();
        let (sent, came) = (of(&feeds), of(&shown));
        assert_eq!(sent.len(), came.len(), "{name}");
        for (sent, came) in sent.into_iter().zip(came) {
            let same = sent == came || (sent - came).abs() <= within * sent.abs();
            assert!(same, "{name}: {sent} came as {came}");
        }
    };
    near("input", 1e-6);
    near("spectrum", 1.0 / 256.0);
    near("beats", 0.0);
    near("nothing", 0.0);
    near("repeats", 1.0 / 256.0);
}

fn reading(clock: u64, effects: &[(u64, Option<f64>)]) -> Option<Reading> {
    let packed = |level: f64| Packed::of(&[("input".to_owned(), vec![level])]);
    Some(Reading {
        clock,
        effects: effects.iter().map(|(slot, level)| (*slot, level.map(packed))).collect(),
    })
}

/// The slots asked about, and the question's number.
fn asked(looks: &mut Looks, slot: u64, now: u64) -> Option<(u64, Vec<u64>)> {
    looks.look(slot, now).map(|question| (question.number, question.slots))
}

fn level(feeds: Option<Vec<(String, Vec<f64>)>>) -> Option<f64> {
    feeds.map(|feeds| feeds[0].1[0])
}

#[test]
fn effects_are_asked_about_only_while_theyre_looked_at_and_all_in_one_question() {
    let mut looks = Looks::default();
    assert_eq!(asked(&mut looks, 7, 0), Some((1, vec![7])));
    assert_eq!((looks.look(9, 10), looks.look(7, 9_000)), (None, None), "it hasn't answered");
    looks.hear(1, reading(0, &[(7, None)]));
    assert_eq!(asked(&mut looks, 9, 9_001), Some((2, vec![7, 9])));
    looks.hear(2, reading(0, &[]));
    assert_eq!(looks.look(9, 9_500), None, "not so soon");
    assert_eq!(asked(&mut looks, 9, 30_000), Some((3, vec![9])), "the other's window is closed");
    // An answer to it all that comes late does nothing to the one that's gone.
    looks.hear(3, reading(0, &[(7, Some(-3.0)), (9, None)]));
    assert_eq!(looks.shown(7, None), None);
    assert_eq!(
        asked(&mut looks, 9, 5),
        Some((4, vec![9])),
        "the device was opened again and counts afresh"
    );
}

/// A line whose answers take 9,600 frames, a fifth of a second.
#[test]
fn on_a_slow_line_two_questions_are_on_the_way() {
    let mut looks = Looks::default();
    let numbers = |looks: &mut Looks, until: std::ops::Range<u64>| -> Vec<(u64, u64)> {
        until
            .step_by(100)
            .filter_map(|now| looks.look(7, now).map(|question| (now, question.number)))
            .collect()
    };
    assert_eq!(
        numbers(&mut looks, 0..9_600),
        [(0, 1)],
        "one, till home has answered: it may not know them"
    );
    looks.hear(1, reading(4_800, &[(7, Some(-1.0))]));
    assert_eq!(
        numbers(&mut looks, 9_600..19_200),
        [(9_600, 2), (14_400, 3)],
        "the second halfway to the first one's answer"
    );
    looks.hear(2, reading(14_400, &[(7, Some(-2.0))]));
    assert_eq!(numbers(&mut looks, 19_200..24_000), [(19_200, 4)]);
    looks.hear(3, reading(19_200, &[(7, Some(-3.0))]));
    assert_eq!(numbers(&mut looks, 24_000..28_800), [(24_000, 5)]);
    assert_eq!(level(looks.shown(7, Some(19_200))), Some(-3.0));

    // Home is slow all at once: two, and no third.
    assert_eq!(numbers(&mut looks, 28_800..200_000), []);
}

#[test]
fn an_answer_that_was_overtaken_isnt_shown() {
    let mut looks = Looks::default();
    looks.look(7, 0).unwrap();
    looks.hear(1, reading(100, &[(7, Some(-1.0))]));
    assert_eq!(asked(&mut looks, 7, 9_600), Some((2, vec![7])));
    assert_eq!(asked(&mut looks, 7, 14_400), Some((3, vec![7])));
    looks.hear(3, reading(12_000, &[(7, Some(-3.0))]));
    looks.hear(2, reading(7_000, &[(7, Some(-2.0))]));
    assert_eq!(level(looks.shown(7, Some(11_999))), Some(-1.0), "as if it had never come");
    assert_eq!(level(looks.shown(7, Some(12_000))), Some(-3.0));

    // Home's frames may begin again: only what was on the way is held to it.
    assert_eq!(asked(&mut looks, 7, 19_200), Some((4, vec![7])));
    looks.hear(4, reading(50, &[(7, Some(-4.0))]));
    assert_eq!(level(looks.shown(7, Some(60))), Some(-4.0));
}

#[test]
fn a_home_that_doesnt_say_is_left_alone() {
    let mut looks = Looks::default();
    looks.look(7, 0).unwrap();
    looks.hear(1, None);
    assert_eq!((looks.look(7, 2_400), looks.look(7, 48_000)), (None, None));
    looks.starts_again();
    assert_eq!(
        asked(&mut looks, 7, 48_001),
        Some((2, vec![7])),
        "another line, and perhaps it's up to date now"
    );
    looks.hear(2, None);
    assert_eq!(asked(&mut looks, 7, 300_000), Some((3, vec![7])), "or one answer was lost");
}

#[test]
fn an_answer_from_the_last_line_is_nothing_to_this_one() {
    let mut looks = Looks::default();
    looks.look(7, 0).unwrap();
    looks.starts_again();
    assert_eq!(asked(&mut looks, 7, 100), Some((2, vec![7])));
    looks.hear(1, None);
    looks.hear(2, reading(500, &[(7, Some(-2.0))]));
    assert_eq!(level(looks.shown(7, None)), Some(-2.0));
    assert_eq!(asked(&mut looks, 7, 5_000), Some((3, vec![7])), "that home does answer");
}

#[test]
fn what_an_effect_shows_moves_with_the_sound() {
    let mut looks = Looks::default();
    for (n, (clock, shows)) in (1..).zip([(1_000, Some(-10.0)), (3_400, Some(-20.0)), (5_800, None)]) {
        looks.look(7, n * 2_400).unwrap();
        looks.hear(n, reading(clock, &[(7, shows)]));
    }
    assert_eq!(level(looks.shown(7, Some(999))), None);
    assert_eq!(level(looks.shown(7, Some(3_399))), Some(-10.0));
    assert_eq!(level(looks.shown(7, Some(3_400))), Some(-20.0));
    assert_eq!(level(looks.shown(7, Some(3_401))), Some(-20.0), "until the next is heard");
    assert_eq!(level(looks.shown(7, None)), None, "it's silent there: how it ended");
    assert_eq!(looks.shown(8, None), None);
}

/// A page from before it could follow a song opened anew hears of another
/// project, and what it shows after "Opening" says what to do; a window that
/// knows the word hears what's open.
#[test]
fn a_page_that_stays_behind_is_led_to_the_song() {
    let open = desk::Open {
        project: Some((7, "A song".into())),
        holds: (1, 2),
        opening: None,
    };
    let led = open.clone().for_one_behind();
    assert_ne!(led.project.as_ref().unwrap().0, 7);
    assert!(
        led.opening
            .as_ref()
            .unwrap()
            .starts_with("A song again: this page is from before an update")
    );
    let heard = |open: &desk::Open| {
        let News::Open(heard) = desk::hear_told(&desk::told(&News::Open(open.clone()))).unwrap() else {
            panic!("that's what is open")
        };
        heard.as_it_is()
    };
    assert_eq!(heard(&led), open, "whoever knows the word isn't led anywhere");
    let opening = desk::Open {
        opening: Some("A song".into()),
        ..open.clone()
    };
    assert_eq!((heard(&open), heard(&opening)), (open, opening));
    let nothing = desk::Open::default();
    assert_eq!(nothing.clone().for_one_behind(), nothing, "nothing is open: nothing to be led to");
}

fn listed(key: &str, kind: &str) -> Listed {
    Listed {
        key: key.into(),
        name: format!("The {key}"),
        kind: kind.into(),
        since: 5,
    }
}

fn names(machines: &Machines) -> Vec<&str> {
    machines.known.iter().map(|machine| machine.name.as_str()).collect()
}

#[test]
fn the_accounts_machines_are_let_in_and_a_new_one_is_told_of_once() {
    let mut machines = Machines {
        on: true,
        ..Machines::default()
    };
    let first = [listed("me", "linux"), listed("laptop", "macos")];
    assert!(
        machines.hear_account("me", "ann", &first, 10).is_empty(),
        "what was there before this one signed in is no news"
    );
    assert_eq!(names(&machines), ["The laptop"], "not itself");
    assert_eq!(machines.may("laptop"), Rights::OWN);
    assert_eq!(machines.may("me"), Rights::default());

    let then = [listed("me", "linux"), listed("laptop", "macos"), listed("phone", "ios")];
    let came = machines.hear_account("me", "ann", &then, 20);
    assert_eq!(came.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["The phone"]);
    assert!(machines.hear_account("me", "ann", &then, 30).is_empty());
    let unseen = |machines: &Machines| {
        machines
            .known
            .iter()
            .filter(|machine| machine.by_account.as_ref().is_some_and(|by| by.unseen))
            .count()
    };
    assert_eq!(unseen(&machines), 1, "until the person has seen it");
    machines.seen();
    assert_eq!(unseen(&machines), 0);
    assert_eq!(
        machines.homes().map(|home| home.name.as_str()).collect::<Vec<_>>(),
        ["The laptop"],
        "nothing is opened from a phone"
    );

    machines.on = false;
    assert_eq!(machines.may("phone"), Rights::default(), "the switch comes first");
}

#[test]
fn one_taken_off_the_account_is_let_in_no_more_not_even_by_its_code() {
    let mut machines = Machines {
        on: true,
        ..Machines::default()
    };
    machines.let_in("phone", "Phone", Rights::OWN);
    machines.let_in("guest", "Guest", Rights::OWN);
    machines.hear_account("me", "ann", &[listed("me", "linux"), listed("phone", "ios")], 10);
    machines.hear_account("me", "ann", &[listed("me", "linux")], 20);
    assert_eq!(names(&machines), ["Guest"], "a code alone goes on");
    assert_eq!(machines.may("phone"), Rights::default());
}

#[test]
fn a_machine_is_called_what_it_said_last_whatever_it_was_paired_as() {
    let mut machines = Machines::default();
    machines.let_in("phone", "localhost", Rights::OWN);
    assert!(machines.calls_itself("phone", "iPhone 16 Pro"));
    assert!(!machines.calls_itself("phone", "iPhone 16 Pro"), "it's kept once");
    assert_eq!(names(&machines), ["iPhone 16 Pro"]);
    assert!(!machines.calls_itself("phone", " "), "that's no name");
    assert!(!machines.calls_itself("stranger", "Somebody"));

    // The account has the names from when its devices signed in.
    let nameless = Listed {
        name: "localhost".into(),
        ..listed("phone", "ios")
    };
    let tablet = Listed {
        key: "tablet".into(),
        ..nameless.clone()
    };
    machines.hear_account("me", "ann", &[nameless, tablet, listed("laptop", "macos")], 10);
    assert_eq!(names(&machines), ["iPhone 16 Pro", "iPhone or iPad", "The laptop"]);
    let kept = serde_json::to_string(&machines).unwrap();
    assert_eq!(serde_json::from_str::<Machines>(&kept).unwrap(), machines);
}

#[test]
fn signing_out_leaves_what_a_code_gave() {
    let mut machines = Machines {
        on: true,
        ..Machines::default()
    };
    machines.offered_by("tower", "Tower");
    let all = [listed("tower", "linux"), listed("laptop", "macos")];
    machines.hear_account("me", "ann", &all, 10);
    assert_eq!(machines.may("tower"), Rights::OWN);
    // Paired while on the account too.
    machines.let_in("laptop", "Laptop", Rights::OWN);
    machines.leave_account();
    assert_eq!(names(&machines), ["The tower", "Laptop"]);
    assert_eq!(machines.may("tower"), Rights::default(), "its code only let this one go there");
    assert_eq!(machines.homes().count(), 1);
    assert_eq!(machines.may("laptop"), Rights::OWN);
    assert!(machines.on, "for the laptop, which a code let in");
    machines.hear_account("me", "ann", &all, 20);
    machines.forget("laptop");
    machines.leave_account();
    assert!(!machines.on, "nobody is left who may come in");
    machines.on = true;
    machines.leave_account();
    assert!(machines.on, "turned on since, for a code");

    // Another account's are never mixed with this one's.
    let mut machines = Machines::default();
    machines.hear_account("me", "ann", &all, 10);
    let came = machines.hear_account("me", "ben", &[listed("other", "linux")], 20);
    assert!(came.is_empty());
    assert_eq!(names(&machines), ["The other"]);
}

#[test]
fn the_account_is_good_for_a_week_after_the_servers_last_word() {
    let week = u64::try_from(GOOD_FOR.as_millis()).unwrap();
    let heard = 1_000 * week;
    let mut machines = Machines {
        on: true,
        ..Machines::default()
    };
    machines.let_in("paired", "Paired", Rights::OWN);
    machines.hear_account("me", "ann", &[listed("laptop", "macos"), listed("paired", "linux")], heard);
    assert!(!machines.keep_time(heard + week));
    assert_eq!(machines.may("laptop"), Rights::OWN);
    assert!(machines.keep_time(heard + week + 1));
    assert_eq!(machines.may("laptop"), Rights::default());
    assert_eq!(machines.may("paired"), Rights::OWN, "its code has no end");
    assert!(!machines.keep_time(heard + week + 2), "no news");
    // Setting the clock back doesn't help, to before the server's last word
    // or to a day it was still good on.
    for back in [heard - week, heard + 1] {
        assert!(!machines.keep_time(back));
        assert_eq!(machines.may("laptop"), Rights::default());
    }
    machines.hear_account("me", "ann", &[listed("laptop", "macos")], heard + 2 * week);
    assert_eq!(machines.may("laptop"), Rights::OWN);
    // The latest it was heard is what counts, whatever order answers come in.
    machines.hear_account("me", "ann", &[listed("laptop", "macos")], heard + week);
    assert_eq!(machines.account.as_ref().map(|account| account.heard), Some(heard + 2 * week));
}

#[test]
fn an_answer_that_wasnt_written_down_still_counts_when_the_list_is_read_again() {
    let mut before = Machines::default();
    before.hear_account("me", "ann", &[listed("me", "linux")], 1_000);
    let read = before.clone();
    before.hear_account("me", "ann", &[listed("me", "linux")], 5_000);
    let heard = |mut read: Machines| {
        read.heard_already(&before);
        read.account.map(|account| account.heard)
    };
    assert_eq!(heard(read.clone()), Some(5_000));
    assert_eq!(heard(Machines::default()), None, "signed out in between");
    let mut other = Machines::default();
    other.hear_account("me", "ben", &[listed("me", "linux")], 2_000);
    assert_eq!(heard(other), Some(2_000));
}

#[test]
fn a_list_from_before_there_were_accounts_still_opens() {
    let before = r#"{"on":true,"quiet_here":true,"known":[
        {"key":"a","name":"Laptop","may":{"listen":true,"edit":true,"record":false},"offers":false}]}"#;
    let machines: Machines = serde_json::from_str(before).unwrap();
    assert_eq!(machines.may("a"), Rights::OWN);
    assert_eq!(machines.account, None);
    let mut signed_in = machines;
    signed_in.hear_account("me", "ann", &[listed("a", "linux"), listed("b", "ios")], 10);
    let again: Machines = serde_json::from_str(&serde_json::to_string(&signed_in).unwrap()).unwrap();
    assert_eq!(again, signed_in);
}

#[test]
fn a_meter_card_shows_the_readings_of_its_own_point_alone() {
    let point = |track| StripPoint {
        track: TrackId(track),
        tap: StripTap::PreFader,
    };
    let told = |track, reduction_db| {
        let reading = StripReading {
            figures: Ok(None),
            reduction_db: Some(reduction_db),
        };
        let news = News::Strip {
            point: point(track),
            reading,
        };
        desk::hear_told::<News>(&desk::told(&news)).unwrap()
    };
    let reduction = |far: &Far| (far.strip().0, far.strip().1.and_then(|reading| reading.reduction_db));
    let mut far = Far::default();
    far.hear(told(1, 9.0));
    assert_eq!(reduction(&far), (0, None), "no card is open");
    let say = far.watches_strip(point(1));
    assert_eq!(say, Say::Strip { point: Some(point(1)) });
    assert_eq!(desk::hear_said::<Say>(&desk::said(&say)).unwrap(), say);
    far.hear(told(1, 3.0));
    far.watches_strip(point(1));
    assert_eq!(reduction(&far), (1, Some(3.0)), "asked again, what was read stays");
    far.watches_strip(point(2));
    far.hear(told(1, 3.0));
    assert_eq!(reduction(&far), (0, None), "that one was on its way");
    assert_eq!(far.leaves_strip(point(1)), None, "another card is open");
    assert_eq!(far.leaves_strip(point(2)), Some(Say::Strip { point: None }));
    assert_eq!(far.strip_watched(), None);
}
