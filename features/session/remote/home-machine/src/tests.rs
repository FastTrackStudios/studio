use media::{MediaPeaks, PeakLevel, PeakPairs};
use mixer::Levels;
use sound_stream::Moment;
use time::{SampleRate, Samples};
use track::TrackId;
use transport::{TransportAction, TransportState};

use crate::{
    code::{Code, CodeError},
    desk::{self, Answer, Ask, News, Peaks, Say},
    heard::Far,
    machines::{GOOD_FOR, Listed, Machines, Rights, shown},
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
