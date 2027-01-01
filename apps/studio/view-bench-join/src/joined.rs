//! A bench joined to a session: its own copy of the project on the
//! carrier, as one more person. What arrives is taken in every frame; its
//! own edits go to its copy and out to everyone (the engine plays them);
//! its presence (selection, pointer) is sent as any window's is.
//!
//! The transport is the bench's own: a session doesn't carry the engine's
//! playhead yet (see the report: the hub would have to send it).

use carrier::{CarrierRef, To};
use project::{Project as _, ProjectRef, ProjectState};
use session::{Author, DeviceKind, PersonKind, Pointer, Presence, Role, Session, SessionAction};
use session_link::{
    frame::{Frame, Said},
    link::Link,
};
use sync::{SharedDocument, SharedDocumentRef};
use timeline::Timeline;
use timeline::Tool;
use timeline_view_model::source::{Shown, Source};
use timeline_view_model::{Edit, Refusal, gesture::PointerAt};
use transport::TransportState;

/// Presence goes out at most this often, milliseconds (30 a second).
const PRESENCE_EVERY_MS: f64 = 33.0;
/// Who we are and what we have, this often: about two seconds.
const HEARTBEAT_MS: f64 = 2_000.0;

pub struct Joined {
    author: Author,
    name: String,
    project: ProjectRef,
    /// What's drawn: the copy's state, read once a change arrives.
    state: ProjectState,
    link: Link,
    session: Session,
    timeline: Timeline,
    pointer: Option<Pointer>,
    /// The tool the pointer would take up, and what we're in the middle of.
    tool: Tool,
    gesture: Option<timeline::Gesture>,
    /// When each of the others last changed what they're doing.
    seen: session_people::Seen,
    transport: TransportState,
    presence_changed: bool,
    sent_presence_ms: f64,
    heartbeat_ms: f64,
}

impl Joined {
    pub fn new(author: Author, name: String, project: ProjectRef, shared: SharedDocumentRef, carrier: CarrierRef, now_ms: f64) -> Joined {
        let mut joined = Joined {
            author,
            name,
            state: project.state(),
            project,
            link: Link::new(shared, carrier),
            session: Session::default(),
            timeline: Timeline::default(),
            pointer: None,
            tool: Tool::Pointer,
            gesture: None,
            seen: session_people::Seen::default(),
            transport: TransportState {
                metronome: false,
                ..TransportState::new(view_fixtures_rate(), 120.0)
            },
            presence_changed: false,
            sent_presence_ms: now_ms,
            heartbeat_ms: now_ms,
        };
        let join = joined.join(now_ms);
        joined.session = joined.session.apply(author, &join).expect("a new session takes its first person");
        joined.heartbeat(now_ms);
        joined
    }

    fn join(&self, now_ms: f64) -> SessionAction {
        SessionAction::Join {
            name: self.name.clone(),
            kind: PersonKind::Human,
            role: Role::Member,
            device: DeviceKind::Desktop,
            at_ms: now_ms,
        }
    }

    fn presence(&self) -> Presence {
        Presence {
            timeline: self.timeline.presence.clone(),
            chart: Default::default(),
            pointer: self.pointer.map(|pointer| Pointer {
                tool: self.tool,
                ..pointer
            }),
            playhead: None,
            gesture: self.gesture.clone(),
            mixer: Vec::new(),
            midi: Default::default(),
            looking: None,
            in_midi: None,
            open: Vec::new(),
            seat: None,
            claims: Vec::new(),
        }
    }

    fn hello(&self, now_ms: f64) -> Frame {
        Frame::Session(Said {
            by: self.author,
            actions: vec![
                self.join(now_ms),
                SessionAction::SetPresence {
                    presence: self.presence(),
                    at_ms: now_ms,
                },
            ],
        })
    }

    /// Say who we are and what we have; forget whoever went quiet.
    fn heartbeat(&mut self, now_ms: f64) {
        let hello = self.hello(now_ms);
        self.link.send(To::Everyone, &hello);
        self.link.say_version();
        self.session = self.session.expire(now_ms);
        self.heartbeat_ms = now_ms;
    }

    /// The people here, by name.
    #[allow(dead_code, reason = "the bench's tests read it; its binary does not")]
    pub fn people(&self) -> Vec<String> {
        self.session
            .devices()
            .iter()
            .filter_map(|device| self.session.person(device.author.person).map(|person| person.name.clone()))
            .collect()
    }
}

/// The rate the bench's own transport counts at.
fn view_fixtures_rate() -> time::SampleRate {
    time::SampleRate::constant(48_000)
}

fn clock(now_ms: f64) -> u64 {
    (now_ms.max(0.0) * 48.0) as u64
}

impl Source for Joined {
    fn project(&self) -> &ProjectState {
        &self.state
    }

    fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    fn playhead(&self, now_ms: f64) -> f64 {
        self.transport.rate.seconds(self.transport.position_at(clock(now_ms))).0
    }

    fn shown(&self) -> Shown {
        Shown {
            playing: self.transport.playing,
            looping: self.transport.looping,
        }
    }

    fn execute(&mut self, edit: Edit, now_ms: f64) -> Result<(), Refusal> {
        match edit {
            Edit::Project(action) => {
                let before = self.link.shared.version();
                self.project.execute(action)?;
                self.link.send_since(before);
                self.state = self.project.state();
            }
            // A joined bench has no engine of its own.
            Edit::Engine(_) | Edit::Preset(_) => return Err(Refusal::NoEngine),
            Edit::Together(actions) => {
                let before = self.link.shared.version();
                self.project.execute_all(actions)?;
                self.link.send_since(before);
                self.state = self.project.state();
            }
            Edit::Timeline(action) => {
                self.timeline = self.timeline.apply(&action)?;
                self.presence_changed = true;
            }
            Edit::Transport(action) => self.transport = self.transport.apply(action, clock(now_ms))?,
        }
        Ok(())
    }

    fn tick(&mut self, now_ms: f64) {
        let arrived = self.link.take_in();
        for said in &arrived.said {
            for action in &said.actions {
                // Someone joining again, or presence before their join: their next heartbeat says both.
                if let Ok(next) = self.session.apply(said.by, action) {
                    self.session = next;
                }
            }
        }
        for peer in &arrived.joined {
            let hello = self.hello(now_ms);
            self.link.send(To::Peer(*peer), &hello);
            self.link.send(To::Peer(*peer), &Frame::Version(self.link.shared.version()));
        }
        if arrived.changed {
            self.state = self.project.state();
            let state = &self.state;
            self.timeline = self.timeline.prune(
                |track| state.tracks.get(track).is_some(),
                |item| state.items.get(item).is_some(),
                |_| true,
            );
        }
        if self.presence_changed && now_ms - self.sent_presence_ms >= PRESENCE_EVERY_MS {
            self.presence_changed = false;
            self.sent_presence_ms = now_ms;
            let set = SessionAction::SetPresence {
                presence: self.presence(),
                at_ms: now_ms,
            };
            if let Ok(next) = self.session.apply(self.author, &set) {
                self.session = next;
            }
            let by = self.author;
            self.link.send(To::Everyone, &Frame::Session(Said { by, actions: vec![set] }));
        }
        if now_ms - self.heartbeat_ms >= HEARTBEAT_MS {
            self.heartbeat(now_ms);
        }
    }

    fn pointer(&mut self, at: Option<PointerAt>) {
        let pointer = at.map(|at| Pointer {
            seconds: at.seconds,
            track: at.track,
            tool: Tool::Pointer,
            down: at.across,
        });
        if self.pointer != pointer {
            self.pointer = pointer;
            self.presence_changed = true;
        }
    }

    fn gesture(&mut self, tool: Tool, gesture: Option<timeline::Gesture>) {
        if (self.tool, &self.gesture) != (tool, &gesture) {
            self.tool = tool;
            self.gesture = gesture;
            self.presence_changed = true;
        }
    }

    fn people(&mut self, now_ms: f64) -> Vec<timeline_view_model::people::Someone> {
        session_people::others(&self.session, self.author, now_ms, &mut self.seen)
    }

    fn me(&self) -> timeline_view_model::people::Someone {
        session_people::me(&self.session, self.author)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use item::ItemId;
    use item::{Item, ItemAction};
    use session::{DeviceId, PersonId};
    use timeline::{Pick, TimelineAction};
    use track::{Track, TrackAction, TrackId};

    use super::*;

    fn person(n: u64, network: &carrier_fake::FakeNetwork) -> Joined {
        let author = Author {
            person: PersonId(n),
            device: DeviceId(100 + n),
        };
        let copy = studio_assembly::copy(author.peer());
        let carrier: CarrierRef = Arc::new(network.join(carrier::PeerId(author.peer())));
        Joined::new(author, format!("Person {n}"), copy.project, copy.shared, carrier, 0.0)
    }

    /// Frames handed on until nobody has anything left.
    fn pump(people: &mut [&mut Joined], now_ms: f64) {
        for _ in 0..16 {
            for joined in people.iter_mut() {
                joined.tick(now_ms);
            }
        }
    }

    #[test]
    fn an_edit_in_one_bench_reaches_the_other_and_so_does_a_selection() {
        let network = carrier_fake::FakeNetwork::new();
        let (mut cody, mut bench) = (person(1, &network), person(2, &network));
        pump(&mut [&mut cody, &mut bench], 0.0);
        cody.execute(
            Edit::Project(
                TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Drums"),
                }
                .into(),
            ),
            0.0,
        )
        .expect("adds");
        cody.execute(
            Edit::Project(
                ItemAction::AddItem {
                    item: Item::new(ItemId(10), TrackId(1), "audio", 0.0, 2.0),
                }
                .into(),
            ),
            0.0,
        )
        .expect("adds");
        pump(&mut [&mut cody, &mut bench], 10.0);
        assert_eq!(bench.project().tracks.len(), 1, "the bench has the track Cody added");
        cody.execute(
            TimelineAction::SelectItems {
                items: vec![ItemId(10)],
                how: Pick::Only,
            }
            .into(),
            50.0,
        )
        .expect("selects");
        pump(&mut [&mut cody, &mut bench], 100.0);
        let people = Source::people(&mut bench, 100.0);
        let cody_there = people
            .iter()
            .find(|someone| someone.name == "Person 1")
            .expect("Cody is among the bench's people");
        assert_eq!(cody_there.presence.items, [ItemId(10)], "Cody's selection");
        assert_eq!(cody_there.hue, bench.session.hue_of(PersonId(1)), "in Cody's hue");
        assert!(!cody_there.is_me);
        assert!(bench.people().contains(&"Person 1".to_owned()));
    }
}
