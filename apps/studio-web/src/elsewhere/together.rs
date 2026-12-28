//! The song as this page has it, beside that computer's copy, on a line that
//! loses messages.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use carrier_fake::FakeNetwork;
use elsewhere_view::{Song, Way};
use home_machine::desk::Say;
use mixer::{MixerAction, StripId};
use session::{Author, DeviceId, DeviceKind, PersonId};
use sound_stream::Moment;
use time::SampleRate;
use timeline_view_model::{Edit, Refusal};
use track::{Track, TrackAction, TrackId};
use transport::{TransportAction, TransportError};
use view_shell::Source as _;

/// A line that takes what's said, or doesn't.
struct Line(Cell<bool>);

impl Way for Line {
    fn say(&self, _: Say) -> bool {
        self.0.get()
    }

    fn heard(&self) -> (Option<Moment>, u64) {
        (None, 0)
    }

    fn rate(&self) -> SampleRate {
        SampleRate::constant(48_000)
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
fn what_is_changed_here_is_there_and_undone_by_whoever_did_it() {
    let network = FakeNetwork::losing(3, 7);
    let line = Rc::new(Line(Cell::new(true)));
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

    here.step(true).unwrap();
    time_passes(&mut now, &mut [&mut there, &mut here]);
    assert_eq!(gain(&there), 1.0, "the whole drag");
    assert!(here.project().mixer.strip(TrackId(1)).muted, "what was done there stays");
    assert!(network.lost() > 0, "the line did lose some");
}

#[test]
fn play_with_the_line_down_says_so_and_isnt_waited_for() {
    let line = Rc::new(Line(Cell::new(false)));
    let mut here = someone(2, &FakeNetwork::new(), &line);
    let refused = here.execute(Edit::Transport(TransportAction::Play), 0.0);
    assert_eq!(refused, Err(Refusal::from(TransportError::HomeAway)));
    assert!(!here.shown().playing);
    line.0.set(true);
    here.execute(Edit::Transport(TransportAction::Play), 0.0).unwrap();
    assert!(here.shown().playing, "asked for: the button answers at once");
}
