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
    machines::{Machines, Rights, shown},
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
