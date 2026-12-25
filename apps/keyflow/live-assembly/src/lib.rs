//! A chart's document shared with everyone who has the chart open, wired
//! once for every Keyflow: the page, the desktop's window and the iPhone's
//! are each a [`Together`], and differ only in the carrier they bring and in
//! what calls [`Together::step`].
//!
//! `song-room` sees to it that the copies are one history and that one of the
//! devices writes the file; `session-host` says who is here and carries the
//! edits; `project-document` holds the song and undoes each one's own.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use architect::Traced;
use carrier::{CarrierRef, Connection, ConnectionAction, Invite, Standings};
use keyflow_pages::live::{Keeper, Live};
use project::{ProjectAction, ProjectState};
use project_document::ProjectDocument;
use session::SessionHost as _;
use song_room::{Copy, Make, SongRoom, Unopened};

#[cfg(test)]
mod tests;

/// How often who is here is said.
const HEARTBEAT_MS: f64 = 2_000.0;

/// Whoever has the chart open here.
#[derive(Debug, Clone)]
pub struct Person {
    pub name: String,
    /// The person, and this window: another window of theirs is another.
    pub author: session::Author,
    pub device: session::DeviceKind,
    /// They may change the song, not only look on.
    pub edits: bool,
    /// The song's file is theirs to write; not so for someone let in by a
    /// link, whose changes a member who has it open keeps.
    pub keeps: bool,
}

/// What a step came to, for the owner to see to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tick {
    /// The song's file is to be read again: someone here began from a version
    /// of it this copy doesn't hold.
    pub look: bool,
}

struct Pace {
    /// The copy as the others were last told of it.
    announced: Vec<u8>,
    /// The history the host's frames are tagged with.
    tag: u64,
    beat: f64,
}

/// A chart open here, and everyone else who has it open.
#[derive(Clone)]
pub struct Together {
    room: Arc<SongRoom>,
    host: session_host::Host,
    changes: Arc<AtomicU64>,
    keeper: Keeper,
    me: session::Author,
    pace: Arc<Mutex<Pace>>,
}

/// What `mine` did since `base`, done again on `theirs`: `keyflow-drive`'s
/// rule for two versions of a file, from the other side.
fn again(base: &ProjectState, mine: &ProjectState, theirs: &ProjectState) -> Option<Vec<ProjectAction>> {
    keyflow_drive::merge(base, theirs, &session_text::to_text(mine)).map(|(_, mine)| mine)
}

/// Empty copies whose changes `changes` counts.
fn copies(changes: Arc<AtomicU64>) -> Make {
    Arc::new(move |author| {
        let document = Arc::new(Traced(ProjectDocument::new(author)));
        let counted = changes.clone();
        document.0.on_change(move |_| {
            counted.fetch_add(1, Ordering::AcqRel);
        });
        let (includes, adds, history) = (document.clone(), document.clone(), document.clone());
        Copy {
            project: document.clone(),
            shared: document,
            includes: Arc::new(move |version| includes.0.includes(&version.0)),
            adds_only: Arc::new(move |update, peer| adds.0.adds_only_by(&update.0, |author| peer.is_author(author))),
            history: Arc::new(move || history.0.history()),
        }
    })
}

impl Together {
    /// `file`'s song open here for `person`, alone until [`Together::enter`].
    ///
    /// # Errors
    /// The song has no document.
    pub fn open(file: &ProjectState, person: &Person, now: f64) -> Result<Together, Unopened> {
        let changes = Arc::new(AtomicU64::new(0));
        let me = person.author;
        let room = SongRoom::open(copies(changes.clone()), again, me.peer(), file, person.edits && person.keeps, now)?;
        let window = session_host::Me {
            author: me,
            name: person.name.clone(),
            role: if person.edits {
                session::Role::Member
            } else {
                session::Role::Guest
            },
            device: person.device,
        };
        let host = session_host::Host::new(room.song(), me.peer(), Some(window), now);
        host.set_document(Some(room.tag()));
        let (announced, tag) = (version(&room), room.tag());
        Ok(Together {
            room: Arc::new(room),
            host,
            changes,
            keeper: Keeper::told(),
            me,
            pace: Arc::new(Mutex::new(Pace {
                announced,
                tag,
                beat: f64::NEG_INFINITY,
            })),
        })
    }

    /// Everyone `carrier` reaches has this chart open too, from now on, each
    /// held to what `standings` says they may do.
    pub fn enter(&self, carrier: CarrierRef, standings: Standings, now: f64) {
        let song = self.room.song();
        self.host
            .hold_to(standings.clone(), Arc::new(move |peer, update| song.adds_only(update, peer)));
        let inside = self.room.enter(carrier, standings, now);
        self.host.attach(
            inside,
            Connection::Joined {
                invite: Invite(String::new()),
            },
        );
    }

    /// Out of the room; what was edited together stays.
    pub fn leave(&self) {
        // Alone already: nothing to leave.
        let _ = self.host.connect(ConnectionAction::Disconnect);
        self.room.leave();
    }

    /// The song's room: whether this device writes the file, and what it holds of it.
    #[must_use]
    pub fn room(&self) -> &Arc<SongRoom> {
        &self.room
    }

    /// Who has it open here.
    #[must_use]
    pub fn author(&self) -> session::Author {
        self.me
    }

    /// The chart's document as the window has it, `keep` with it while it's open.
    #[must_use]
    pub fn live(&self, clock: Arc<dyn Fn() -> f64 + Send + Sync>, keep: Arc<dyn std::any::Any + Send + Sync>) -> Live {
        Live {
            keeper: self.keeper.clone(),
            keep,
            ..Live::alone(self.room.song(), Arc::new(self.host.clone()), self.me, self.changes.clone(), clock)
        }
    }

    /// What arrived taken in, and what changed here sent. Called at the
    /// owner's pace, a few times a frame at most.
    pub fn step(&self, now: f64) -> Tick {
        let mut pace = self.pace.lock().unwrap_or_else(PoisonError::into_inner);
        let stepped = self.room.step(now);
        // It moves on between steps too, when what someone outside changed is taken in.
        let tag = self.room.tag();
        if pace.tag != tag {
            self.host.set_document(Some(tag));
            pace.tag = tag;
        }
        if stepped.moved {
            // Another copy may be in place of ours: read again.
            self.changes.fetch_add(1, Ordering::AcqRel);
        }
        self.host.receive(now);
        let version = version(&self.room);
        if version != pace.announced {
            self.host.announce();
            pace.announced = version;
        }
        if now - pace.beat >= HEARTBEAT_MS {
            self.host.heartbeat(now);
            pace.beat = now;
        }
        self.mind_the_file();
        Tick { look: stepped.look }
    }

    /// Who writes the file, as the window goes by it.
    fn mind_the_file(&self) {
        if self.room.keeps() {
            if !self.keeper.is_here() {
                self.keeper.take_over();
                // The window looks when the count moves: it saves then.
                self.changes.fetch_add(1, Ordering::AcqRel);
            }
        } else if self.keeper.is_here()
            && let Some(keeper) = self.room.keeper()
        {
            let session = self.host.session();
            let name = session
                .devices()
                .iter()
                .find(|device| device.author.peer() == keeper.0)
                .and_then(|device| session.person(device.author.person))
                .map_or_else(|| "someone else".to_owned(), |person| person.name.clone());
            self.keeper.join(name);
        }
    }
}

fn version(room: &SongRoom) -> Vec<u8> {
    use sync::SharedDocument as _;
    room.song().version().0
}
