//! The song as this page has it, beside that computer's copy, on a line that
//! loses messages.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use carrier_fake::{FakeNetwork, Faults};
use elsewhere_view::{Song, Way};
use home_machine::{
    desk::Say,
    effects::{Packed, Reading},
};
use item::{Item, ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::HistoryAction;
use session::{Author, DeviceId, DeviceKind, PersonId};
use sound_stream::Moment;
use time::SampleRate;
use timeline_view_model::source::Source as _;
use timeline_view_model::{Edit, Refusal};
use track::{Track, TrackAction, TrackId};
use transport::{TransportAction, TransportError};

/// A line that takes what's said, or doesn't, what's heard over it, and how
/// often it was asked whether somebody listens there.
struct Line(Cell<bool>, Cell<(Option<Moment>, u64)>, Cell<u32>);

impl Way for Line {
    fn say(&self, say: Say) -> bool {
        if matches!(say, Say::Listening { on: None }) {
            self.2.set(self.2.get() + 1);
        }
        self.0.get()
    }

    fn heard(&self) -> (Option<Moment>, u64) {
        self.1.get()
    }

    fn rate(&self) -> SampleRate {
        SampleRate::constant(48_000)
    }

    fn may(
        &self,
        session: &session::Session,
        by: session::Author,
        project: &project::ProjectState,
        edits: &[project::ProjectAction],
    ) -> Result<(), session::SessionError> {
        actions::claims::check(session, by, project, edits)
    }
}

const VOCAL: StripId = StripId::Track(TrackId(1));

fn someone(number: u64, network: &FakeNetwork, line: &Rc<Line>) -> Song {
    let author = Author {
        person: PersonId(number),
        device: DeviceId(number),
    };
    Song::new(
        (author, format!("Person {number}"), DeviceKind::Browser),
        studio_web_assembly::copy(author.peer()),
        Arc::new(network.join(carrier::PeerId(author.peer()))),
        line.clone(),
        0.0,
    )
}

/// Half a minute of frames, on every copy.
fn time_passes(now: &mut f64, songs: &mut [&mut Song]) {
    for _ in 0..600 {
        *now += 50.0;
        for song in songs.iter_mut() {
            song.tick(*now);
        }
    }
}

fn gain(song: &Song) -> f64 {
    song.project().mixer.strip(TrackId(1)).gain
}

#[test]
fn a_song_asks_whether_somebody_listens_as_it_opens_and_on_every_new_line() {
    let line = Rc::new(Line(Cell::new(true), Cell::default(), Cell::default()));
    let mut song = someone(1, &FakeNetwork::new(), &line);
    assert_eq!((line.2.get(), song.listening()), (1, None), "asked, and not told yet");
    song.line_is_new();
    assert_eq!(line.2.get(), 2);
}

#[test]
fn what_is_changed_here_is_there_and_undone_by_whoever_did_it() {
    let network = FakeNetwork::losing(3, 7);
    let line = Rc::new(Line(Cell::new(true), Cell::default(), Cell::default()));
    let mut now = 0.0;
    let mut there = someone(1, &network, &line);
    let names = |name| TrackAction::AddTrack {
        track: Track::new(TrackId(1), name),
    };
    there.execute(Edit::Project(names("Vocal").into()), now).unwrap();
    let mut here = someone(2, &network, &line);
    time_passes(&mut now, &mut [&mut there, &mut here]);
    assert_eq!(here.holds(), (1, 0), "all of it came");

    // A fader dragged is heard as it goes, and is one step.
    here.hold(true);
    for gain in [0.8, 0.6, 0.5] {
        here.execute(Edit::Project(MixerAction::SetVolume { id: VOCAL, gain }.into()), now)
            .unwrap();
    }
    here.hold(false);
    there
        .execute(Edit::Project(MixerAction::SetMute { id: VOCAL, muted: true }.into()), now)
        .unwrap();
    time_passes(&mut now, &mut [&mut there, &mut here]);
    assert_eq!((gain(&there), here.project()), (0.5, there.project()));

    let [back, again] = here.steps();
    assert!(back.is_some() && again.is_none(), "{back:?} {again:?}");
    here.execute(Edit::Project(project::ProjectAction::History(HistoryAction::Undo)), now)
        .unwrap();
    time_passes(&mut now, &mut [&mut there, &mut here]);
    assert_eq!(gain(&there), 1.0, "the whole drag");
    assert!(here.project().mixer.strip(TrackId(1)).muted, "what was done there stays");
    assert_eq!(here.steps(), [None, back.clone()], "theirs isn't this person's to take back");

    here.execute(Edit::Project(project::ProjectAction::History(HistoryAction::Redo)), now)
        .unwrap();
    there
        .execute(Edit::Project(project::ProjectAction::History(HistoryAction::Undo)), now)
        .unwrap();
    time_passes(&mut now, &mut [&mut there, &mut here]);
    assert_eq!((gain(&there), here.project()), (0.5, there.project()));
    assert!(!here.project().mixer.strip(TrackId(1)).muted, "undone there is undone here");
    assert_eq!(here.steps(), [back, None]);
    assert!(network.lost() > 0, "the line did lose some");
}

#[test]
fn play_with_the_line_down_says_so_and_isnt_waited_for() {
    let line = Rc::new(Line(Cell::new(false), Cell::default(), Cell::default()));
    let mut here = someone(2, &FakeNetwork::new(), &line);
    let refused = here.execute(Edit::Transport(TransportAction::Play), 0.0);
    assert_eq!(refused, Err(Refusal::from(TransportError::HomeAway)));
    assert!(!here.shown().playing);
    line.0.set(true);
    here.execute(Edit::Transport(TransportAction::Play), 0.0).unwrap();
    assert!(here.shown().playing, "asked for: the button answers at once");
}

#[test]
fn what_an_effect_shows_there_is_asked_for_while_its_drawn_and_comes_with_the_sound() {
    let line = Rc::new(Line(Cell::new(true), Cell::default(), Cell::default()));
    let mut here = someone(2, &FakeNetwork::new(), &line);
    let answer = |clock: u64, level: f64| {
        Some(Reading {
            clock,
            effects: vec![(7, Some(Packed::of(&[("gain_reduction".to_owned(), vec![level])])))],
        })
    };
    let shown = |here: &mut Song, now_ms: f64| here.effect_feeds(7, now_ms).map(|feeds| feeds[0].1[0]);

    let asked = |here: &mut Song| here.looks_into().map(|question| (question.number, question.slots));
    assert_eq!(asked(&mut here), None, "nobody looks at one");
    assert_eq!(shown(&mut here, 1_000.0), None);
    assert_eq!((asked(&mut here), asked(&mut here)), (Some((1, vec![7])), None), "asked once");
    assert_eq!((shown(&mut here, 1_010.0), asked(&mut here)), (None, None), "it hasn't answered");
    // Nobody pressed to hear it: there's no sound to wait for.
    here.shows_effects(1, answer(9_000, -2.0));
    assert_eq!((shown(&mut here, 1_020.0), asked(&mut here)), (Some(-2.0), None), "not so soon");
    assert_eq!((shown(&mut here, 1_200.0), asked(&mut here)), (Some(-2.0), Some((2, vec![7]))));

    // Heard: what's shown is what the sound was read with.
    let hears = |clock: u64, now: u64| {
        let moment = Moment {
            here: 500,
            clock,
            position: 0.0,
            rate: 1.0,
        };
        line.1.set((Some(moment), now));
    };
    hears(10_000, 500);
    here.shows_effects(2, answer(10_100, -6.0));
    assert_eq!(shown(&mut here, 1_210.0), Some(-2.0), "its sound isn't here yet");
    hears(10_100, 500);
    assert_eq!(shown(&mut here, 1_220.0), Some(-6.0));

    // An older Session there doesn't answer: it's left alone till the line is new.
    assert_eq!((shown(&mut here, 1_300.0), asked(&mut here)), (Some(-6.0), Some((3, vec![7]))));
    here.shows_effects(3, None);
    assert_eq!((shown(&mut here, 2_000.0), asked(&mut here)), (Some(-6.0), None));
    here.line_is_new();
    assert_eq!((shown(&mut here, 2_010.0), asked(&mut here)), (Some(-6.0), Some((4, vec![7]))));
}

/// Two of them with the vocal's track in both, the second over a line that can be cut.
fn a_song_on_both(network: &FakeNetwork, line: &Rc<Line>, now: &mut f64) -> [Song; 2] {
    let mut there = someone(1, network, line);
    let track = Track::new(TrackId(1), "Vocal");
    there.execute(Edit::Project(TrackAction::AddTrack { track }.into()), *now).unwrap();
    let mut here = someone(2, network, line);
    time_passes(now, &mut [&mut there, &mut here]);
    [there, here]
}

fn peer(number: u64) -> carrier::PeerId {
    let author = Author {
        person: PersonId(number),
        device: DeviceId(number),
    };
    carrier::PeerId(author.peer())
}

fn turns(song: &mut Song, gain: f64) {
    song.execute(Edit::Project(MixerAction::SetVolume { id: VOCAL, gain }.into()), 0.0)
        .unwrap();
}

#[test]
fn what_waits_for_the_line_is_counted_in_steps_until_its_there() {
    let network = FakeNetwork::new();
    let line = Rc::new(Line(Cell::new(true), Cell::default(), Cell::default()));
    let mut now = 0.0;
    let [mut there, mut here] = a_song_on_both(&network, &line, &mut now);
    turns(&mut here, 0.9);
    assert_eq!(here.waiting(), 0, "the line is there");
    time_passes(&mut now, &mut [&mut there, &mut here]);

    network.cut(peer(2));
    here.line_is_down();
    here.hold(true);
    for gain in [0.8, 0.7, 0.6] {
        turns(&mut here, gain);
    }
    here.hold(false);
    turns(&mut here, 0.5);
    time_passes(&mut now, &mut [&mut there, &mut here]);
    assert_eq!((here.waiting(), gain(&there)), (2, 0.9), "a drag is one");

    network.heal(peer(2));
    here.line_is_new();
    assert_eq!(here.waiting(), 2, "not known to be there yet");
    time_passes(&mut now, &mut [&mut there, &mut here]);
    assert_eq!((here.waiting(), gain(&there), here.unsent()), (0, 0.5, None));
    turns(&mut here, 0.4);
    assert_eq!(here.waiting(), 0);
}

/// The page is loaded again with the line still down: what it kept is in the
/// next copy of the song, and gets there.
#[test]
fn what_waits_for_the_line_outlives_the_page() {
    let network = FakeNetwork::new();
    let line = Rc::new(Line(Cell::new(true), Cell::default(), Cell::default()));
    let mut now = 0.0;
    let [mut there, mut here] = a_song_on_both(&network, &line, &mut now);
    network.cut(peer(2));
    here.line_is_down();
    turns(&mut here, 0.5);
    let kept = here.unsent().and_then(|unsent| unsent.to_text()).expect("it's kept");
    drop(here);
    there
        .execute(Edit::Project(MixerAction::SetMute { id: VOCAL, muted: true }.into()), now)
        .unwrap();

    let mut again = someone(3, &network, &line);
    time_passes(&mut now, &mut [&mut there, &mut again]);
    assert_eq!(gain(&again), 1.0);
    let unsent = elsewhere_view::Unsent::from_text(&kept).expect("as it was");
    assert!(again.take_back(unsent.clone()));
    assert_eq!((gain(&again), again.waiting()), (0.5, 1));
    time_passes(&mut now, &mut [&mut there, &mut again]);
    assert_eq!((gain(&there), again.waiting(), again.unsent()), (0.5, 0, None));
    assert!(there.project().mixer.strip(TrackId(1)).muted, "what was done there meanwhile stays");
    // Taken back twice, it's in it once.
    assert!(again.take_back(unsent.clone()));
    assert_eq!(again.unsent(), None);

    let another = elsewhere_view::Unsent {
        document: Some(9),
        ..unsent
    };
    let was = again.project().clone();
    assert!(!again.take_back(another), "of the song before it was opened anew");
    assert_eq!(*again.project(), was);
}

/// What one does to the mix or the arrangement is at the other within a second,
/// both ways, over a line that's slow and says some of it twice.
#[test]
fn a_fader_and_an_item_are_at_the_other_within_a_second_both_ways() {
    const FRAME_MS: u64 = 50;
    let mut slowest = 0;
    for seed in 1..=8 {
        let faults = Faults {
            twice_one_in: 5,
            delay_ms: (20, 150),
            ..Faults::default()
        };
        let network = FakeNetwork::faulty(faults, seed);
        let line = Rc::new(Line(Cell::new(true), Cell::default(), Cell::default()));
        let mut now = 0.0;
        let mut there = someone(1, &network, &line);
        let track = Track::new(TrackId(1), "Vocal");
        there.execute(Edit::Project(TrackAction::AddTrack { track }.into()), now).unwrap();
        let mut here = someone(2, &network, &line);
        let mut frame = |both: [&mut Song; 2]| {
            network.step(FRAME_MS);
            now += FRAME_MS as f64;
            both.map(|song| song.tick(now));
        };
        for _ in 0..200 {
            frame([&mut there, &mut here]);
        }
        assert_eq!(here.project(), there.project(), "seed {seed}");

        for turn in 0..12_u64 {
            let edit: project::ProjectAction = if turn % 4 < 2 {
                MixerAction::SetVolume {
                    id: VOCAL,
                    gain: 0.9 - turn as f64 * 0.05,
                }
                .into()
            } else {
                ItemAction::AddItem {
                    item: Item::new(ItemId(100 + turn), TrackId(1), "midi", turn as f64 * 4.0, 4.0),
                }
                .into()
            };
            let (from, to) = match turn % 2 {
                0 => (&mut there, &mut here),
                _ => (&mut here, &mut there),
            };
            from.execute(Edit::Project(edit), 0.0).unwrap();
            let mut waited = 0;
            while from.project() != to.project() {
                frame([&mut *from, &mut *to]);
                waited += FRAME_MS;
                assert!(waited <= 1_000, "seed {seed}, edit {turn}: not there after a second");
            }
            slowest = slowest.max(waited);
        }
    }
    println!("at the other after {slowest} ms at most");
}

/// A phone beside a wide screen: the same bars at a zoom of its own, until a
/// thumb moves them, whatever the line loses.
#[test]
fn a_phone_follows_a_wide_screen_until_its_scrolled() {
    use session::follow::Looking;
    use timeline::TimelineAction;
    let network = FakeNetwork::losing(3, 11);
    let line = Rc::new(Line(Cell::new(true), Cell::default(), Cell::default()));
    let mut now = 0.0;
    let (mut wide, mut phone) = (someone(1, &network, &line), someone(2, &network, &line));
    wide.is_drawn(2_000.0);
    phone.is_drawn(400.0);
    time_passes(&mut now, &mut [&mut wide, &mut phone]);
    let other = phone.here().others[0].clone();
    assert!(other.looks && !other.followed);
    phone.follow(Some(other.id)).unwrap();
    let sees = |song: &Song, width: f64| Looking::at(&song.timeline().view, width).unwrap();
    for (at, zoom) in [(12.0, 50.0), (90.0, 20.0)] {
        wide.execute(Edit::Timeline(TimelineAction::SetZoom { zoom }), now).unwrap();
        wide.execute(Edit::Timeline(TimelineAction::ScrollTo { at }), now).unwrap();
        time_passes(&mut now, &mut [&mut wide, &mut phone]);
        assert_eq!(sees(&phone, 400.0), sees(&wide, 2_000.0));
    }
    phone.execute(Edit::Timeline(TimelineAction::ScrollTo { at: 3.0 }), now).unwrap();
    time_passes(&mut now, &mut [&mut wide, &mut phone]);
    assert_eq!(phone.timeline().view.scroll, 3.0, "theirs again");
    assert!(!phone.here().others[0].followed);

    // Nobody leads, so either may bring the other here (pressed again when
    // the line loses it, as a person would).
    for _ in 0..10 {
        phone.gather().unwrap();
        time_passes(&mut now, &mut [&mut wide, &mut phone]);
    }
    assert!(wide.here().others[0].followed);
    assert_eq!(sees(&wide, 2_000.0), sees(&phone, 400.0));
}
