//! One song open on several devices as one history. Everyone who has the song
//! open meets on a carrier; what they edit travels as `session-host`'s frames.
//! This crate sees to it that they are frames of one history, and that one
//! of them writes the song's file.
//!
//! - **One history.** Each device makes its copy from the file it read. Copies
//!   made from one text are one history ([`seed`]): they merge as any two do.
//!   Two that began from different versions of the file aren't, and merged
//!   as they are they would hold the song twice. So each says which history its
//!   copy is ([`Says`]); the one begun later takes the other's whole and does
//!   its own changes again on it.
//! - **Nothing is dropped.** Changes that can't be done again for certain (both
//!   changed the same thing apart from each other) leave the copy as it is,
//!   out of the room ([`SongRoom::is_apart`]), to be kept as a song of its own.
//! - **One keeper.** One of those who may edit writes the file
//!   ([`SongRoom::keeps`]) and tells the others what it wrote. When it goes,
//!   another does, and knows a file written meanwhile holds nothing it lacks
//!   ([`SongRoom::includes`]).
//! - **A change from outside** (another app wrote the file), taken in by the
//!   keeper, moves the history's name on ([`SongRoom::took_in`]): a copy that
//!   was away and made that very change itself mustn't have it twice.
//!
//! - **A guest is taken at the carrier's word** ([`Standing`]), whatever they
//!   say: they never write the file, no history of theirs stays, and what they
//!   claim to know of the file's versions is passed over.
//!
//! It keeps no clock and no thread: its owner calls [`SongRoom::step`], then
//! the host's own `receive`, `announce` and `heartbeat`.
//!
//! Only an assembly depends on it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use carrier::{Carrier as _, CarrierRef, Event, PeerId, Standing, Standings, To};
use project::{Project as _, ProjectAction, ProjectState};
use sync::{SharedDocument as _, Version};

mod copy;
mod inside;
mod says;

pub use copy::{Copy, Make, Seed, Song, Unopened, seed};
use inside::Inside;
use says::{Says, Word};

/// How long after coming into a room, or hearing someone new, before anything
/// is decided: everyone there has spoken by then.
pub const SETTLE_MS: f64 = 1_500.0;
/// The longest that newcomers one after another put that off.
const MOST_SETTLE_MS: f64 = 6_000.0;
/// How long nobody new is waited for once they have.
const UNWAITED_MS: f64 = 30_000.0;
/// How often each says what it has.
const SAY_MS: f64 = 2_000.0;
/// Someone not heard for this long has gone.
const GONE_MS: f64 = 6_000.0;
/// How long the whole of a history is waited for before it's asked for again.
const ASK_AGAIN_MS: f64 = 5_000.0;
/// How long until a guest is given the whole of a history again.
const GIVEN_MS: f64 = 3_000.0;
/// The most versions of the file a history remembers.
const KNOWN: usize = 64;

/// The most writes under way that are remembered.
const WRITING: usize = 8;

/// What `mine` (changed since `base`) did, as actions that do it again on
/// `theirs`: none when no merge is certain.
pub type Again = fn(base: &ProjectState, mine: &ProjectState, theirs: &ProjectState) -> Option<Vec<ProjectAction>>;

/// What a step changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stepped {
    /// Our copy is of another history now: the host's frames are tagged with
    /// [`SongRoom::tag`] from here on.
    pub moved: bool,
    /// Someone's copy and ours began from versions of the file that one of us
    /// doesn't hold: the file is to be read again, and what is new in it taken
    /// in ([`SongRoom::took_in`]).
    pub look: bool,
}

/// Someone else in the room, as they last spoke.
struct Other {
    says: Says,
    heard_ms: f64,
}

struct Inner {
    /// Which history our copy is, and what it was called before: each name
    /// with the file's version, made outside the room, that ended it.
    tag: u64,
    was: Vec<(u64, u64)>,
    /// The histories our copy was of, and its changes done again on this one.
    took: Vec<u64>,
    /// When this history began, by whoever began it.
    begun: f64,
    /// The last version of the file our copy is known to hold whole.
    base: ProjectState,
    /// The file's versions our copy holds, by their texts' numbers, the last
    /// written last.
    known: Vec<u64>,
    /// The version the file was last known to be: one before it found there
    /// now has been put back.
    filed: u64,
    /// What of our history is in the file, and the versions on their way there.
    wrote: Version,
    writing: Vec<(u64, Version)>,
    /// The version last compared with the file's.
    looked: Version,
    /// Versions another copy of our history holds, ours once it has all that
    /// one had, in the order they were told.
    coming: Vec<(u64, Version)>,
    carrier: Option<CarrierRef>,
    standings: Standings,
    inside: Inside,
    others: BTreeMap<PeerId, Other>,
    /// This device may change the song.
    edits: bool,
    keeps: bool,
    /// Not yet settled for the first time: whoever keeps the file goes on doing so.
    new: bool,
    apart: bool,
    /// When we came in, or last heard someone new.
    since: f64,
    /// When we began to wait for who is new.
    waits: f64,
    /// Nobody new is waited for until then.
    unwaited: f64,
    said: f64,
    /// The history asked for, and when.
    asked: Option<(u64, f64)>,
    /// When each guest was last given the whole: it isn't made for them at every word.
    given: BTreeMap<PeerId, f64>,
    now: f64,
}

/// One device's place in a song's room.
pub struct SongRoom {
    song: Arc<Song>,
    again: Again,
    inner: Mutex<Inner>,
}

/// A number for a version of the file.
fn number(text: &str) -> u64 {
    text.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn number_of(state: &ProjectState) -> u64 {
    number(&session_text::to_text(state))
}

impl SongRoom {
    /// The song as `file` says it, on a copy of its own whose author is
    /// `author`, alone.
    ///
    /// # Errors
    /// The document refuses what the file holds.
    pub fn open(make: Make, again: Again, author: u64, file: &ProjectState, edits: bool, now: f64) -> Result<SongRoom, Unopened> {
        let seed = seed(&*make, file)?;
        let song = Song::new(make, author, file, &seed)?;
        let wrote = song.version();
        Ok(SongRoom {
            song: Arc::new(song),
            again,
            inner: Mutex::new(Inner {
                tag: seed.tag,
                was: Vec::new(),
                took: Vec::new(),
                begun: now,
                base: file.clone(),
                known: vec![number_of(file)],
                filed: number_of(file),
                wrote,
                writing: Vec::new(),
                looked: Version::NOTHING,
                coming: Vec::new(),
                carrier: None,
                standings: Arc::new(|_| Standing::Member),
                inside: Inside::default(),
                others: BTreeMap::new(),
                edits,
                keeps: edits,
                new: true,
                apart: false,
                since: now,
                waits: now,
                unwaited: f64::NEG_INFINITY,
                said: f64::NEG_INFINITY,
                asked: None,
                given: BTreeMap::new(),
                now,
            }),
        })
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The song: what the window edits and the host shares.
    #[must_use]
    pub fn song(&self) -> Arc<Song> {
        self.song.clone()
    }

    /// Which history our copy is: what the host tags its frames with.
    #[must_use]
    pub fn tag(&self) -> u64 {
        self.inner().tag
    }

    /// Come into the room `carrier` reaches. What's answered is the host's own
    /// carrier, through this one.
    pub fn enter(&self, carrier: CarrierRef, standings: Standings, now: f64) -> CarrierRef {
        let mut inner = self.inner();
        inner.standings = standings;
        inner.inside = Inside::over(carrier.clone());
        inner.carrier = Some(carrier);
        inner.since = now;
        inner.waits = now;
        inner.said = f64::NEG_INFINITY;
        Arc::new(inner.inside.clone())
    }

    /// Out of the room, alone with our copy.
    pub fn leave(&self) {
        let mut inner = self.inner();
        inner.carrier = None;
        inner.inside = Inside::default();
        inner.others.clear();
        inner.asked = None;
        inner.keeps = inner.edits;
        inner.apart = false;
        inner.new = true;
        // Nobody left to wait for.
        inner.since = f64::NEG_INFINITY;
    }

    /// Whether this device writes the song's file.
    #[must_use]
    pub fn keeps(&self) -> bool {
        self.inner().keeps
    }

    /// Whether who writes the file is settled: before that, nobody new does.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.inner().is_settled()
    }

    /// Who writes the file, when it's someone else.
    #[must_use]
    pub fn keeper(&self) -> Option<PeerId> {
        self.inner().keeper()
    }

    /// Whether whoever writes the file has written all we changed: until then,
    /// what we changed is ours to look after, for they may go before they do.
    #[must_use]
    pub fn is_handed_over(&self) -> bool {
        let theirs = {
            let inner = self.inner();
            let Some(keeper) = inner.keeper() else { return false };
            let says = &inner.others[&keeper].says;
            says.wrote.as_ref().unwrap_or(&says.version).clone()
        };
        matches!(self.song.updates_since(theirs), Ok(None))
    }

    /// Whether our changes can't be joined with the room's: we're out of it,
    /// and this copy is to be kept as a song of its own.
    #[must_use]
    pub fn is_apart(&self) -> bool {
        self.inner().apart
    }

    /// Whether our copy holds all that the file says when it's `text`. Not so
    /// of a version older than the last one written: somebody put that back,
    /// and what they undid by it is to be taken in.
    #[must_use]
    pub fn includes(&self, text: &str) -> bool {
        self.inner().includes(number(text))
    }

    /// Whether `state` is what the file was last known to say. When what this
    /// device read or wrote last isn't, another wrote it since: it's to be read
    /// again before it's written.
    #[must_use]
    pub fn is_filed(&self, state: &ProjectState) -> bool {
        self.inner().filed == number_of(state)
    }

    /// The last version of the file our copy is known to hold whole.
    #[must_use]
    pub fn base(&self) -> ProjectState {
        self.inner().base.clone()
    }

    /// Our copy, alone until now, holds changes the file doesn't, done here
    /// again: whoever has them from before must take them for the same, so
    /// this is a history of its own, joined as any other is.
    pub fn began_changed(&self, number: u64) {
        let mut inner = self.inner();
        inner.tag = after(inner.tag, number);
    }

    /// This device may not change the file after all: another writes it.
    pub fn may_only_look(&self) {
        let mut inner = self.inner();
        inner.edits = false;
        inner.keeps = false;
        inner.said = f64::NEG_INFINITY;
    }

    /// We are about to write `state`, our copy as it is, to the file: said
    /// first, so that whoever goes on after us knows the file's version for
    /// its own even if we're gone before the write is answered.
    pub fn writes(&self, state: &ProjectState) {
        // Before the song is looked at: never more than `state` has.
        let version = self.song.version();
        let is_all = self.song.state() == *state;
        let mut inner = self.inner();
        let number = number_of(state);
        inner.knows(number);
        if is_all {
            inner.writing.push((number, version));
            if inner.writing.len() > WRITING {
                inner.writing.remove(0);
            }
        }
        inner.say(&self.song);
    }

    /// We wrote `state`, our copy as it was, to the file.
    pub fn wrote(&self, state: &ProjectState) {
        let mut inner = self.inner();
        let number = number_of(state);
        inner.base = state.clone();
        inner.filed = number;
        inner.looked = Version::NOTHING;
        inner.knows(number);
        if let Some(at) = inner.writing.iter().rposition(|(writing, _)| *writing == number) {
            // Those before it are over too, however they went.
            let done = inner.writing.drain(..=at).next_back();
            if let Some((_, version)) = done {
                inner.wrote = version;
            }
        }
        inner.say(&self.song);
    }

    /// The file had been changed outside the room to `theirs`, and that change
    /// has just been done on our copy too.
    ///
    /// `by` is a number of this device's: two that each take it in have it as
    /// changes of their own, and so are two histories.
    pub fn took_in(&self, theirs: &ProjectState, by: u64) {
        let mut inner = self.inner();
        let number = number_of(theirs);
        if inner.includes(number) {
            return;
        }
        // One we had before, put back: every copy of this history has it
        // already, and gets what putting it back changed as any edit of ours.
        if !inner.known.contains(&number) {
            let before = inner.tag;
            inner.was.push((before, number));
            inner.tag = after(before, number ^ by);
        }
        inner.base = theirs.clone();
        inner.filed = number;
        inner.looked = Version::NOTHING;
        inner.knows(number);
        inner.say(&self.song);
    }

    /// What arrived taken in, who is there and who writes the file decided
    /// again, and what we have said now and then.
    pub fn step(&self, now: f64) -> Stepped {
        let mut inner = self.inner();
        inner.now = now;
        let mut stepped = Stepped::default();
        let tag = inner.tag;
        let Some(carrier) = inner.carrier.clone() else { return stepped };
        for event in carrier.receive() {
            match event {
                Event::Joined { peer } => {
                    // Nothing is decided by a guest, so nothing waits for one.
                    if inner.is_member(peer) {
                        inner.someone_new();
                    }
                    inner.said = f64::NEG_INFINITY;
                    inner.inside.arrived(Event::Joined { peer });
                }
                Event::Left { peer } => {
                    inner.others.remove(&peer);
                    inner.inside.arrived(Event::Left { peer });
                }
                Event::Received { from, bytes } => match Word::read(&bytes) {
                    Some(Word::Frame(frame)) => inner.inside.arrived(Event::Received {
                        from,
                        bytes: frame.to_vec(),
                    }),
                    Some(Word::Says(says)) => {
                        let says = if inner.is_member(from) { says } else { says.of_a_guest() };
                        inner.heard(from, says);
                    }
                    Some(Word::Ask(tag)) if tag == inner.tag && !inner.apart && inner.may_ask(from) => {
                        if let Ok(Some(whole)) = self.song.updates_since(Version::NOTHING) {
                            let _ = carrier.send(To::Peer(from), Word::Whole(tag, &whole.0).write());
                        }
                    }
                    Some(Word::Whole(tag, whole)) => {
                        if inner.is_member(from) {
                            self.take(&mut inner, from, tag, whole);
                        }
                    }
                    Some(Word::Ask(_)) | None => {}
                },
            }
        }
        inner.others.retain(|_, other| now - other.heard_ms < GONE_MS);
        inner.take_what_came(&self.song);
        if inner.is_settled() && !inner.apart {
            stepped.look = inner.ask(&carrier, now);
            inner.choose_keeper(carrier.me());
        }
        if now - inner.said >= SAY_MS {
            inner.say(&self.song);
        }
        stepped.moved = inner.tag != tag;
        stepped
    }

    /// The whole of the history we asked for, from `from`: our copy is it from
    /// now on, with our changes done again.
    fn take(&self, inner: &mut Inner, from: PeerId, tag: u64, whole: &[u8]) {
        if inner.asked.is_none_or(|(asked, _)| asked != tag) || tag == inner.tag {
            return;
        }
        let Some(theirs) = inner
            .others
            .get(&from)
            .map(|other| other.says.clone())
            .filter(|says| says.tag == tag)
        else {
            return;
        };
        inner.asked = None;
        match self.song.move_to(whole, &inner.base, self.again) {
            Ok(()) => {
                let ours = std::mem::replace(&mut inner.tag, tag);
                inner.took.push(ours);
                inner.was = theirs.was;
                inner.begun = theirs.begun;
                inner.known = theirs.known;
                inner.filed = theirs.filed.unwrap_or(theirs.base);
                inner.wrote = theirs.wrote.unwrap_or(Version::NOTHING);
                inner.writing.clear();
                inner.coming.clear();
                inner.said = f64::NEG_INFINITY;
            }
            Err(why) => {
                tracing::info!(%why, "a song changed apart from the others is kept as it is, apart");
                inner.apart = true;
                inner.keeps = inner.edits;
                inner.others.clear();
            }
        }
    }
}

/// The name of the history `tag` once the file's version `number`, made
/// outside it, has been taken in.
fn after(tag: u64, number: u64) -> u64 {
    (tag.rotate_left(23) ^ number).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1
}

impl Inner {
    fn is_member(&self, peer: PeerId) -> bool {
        (self.standings)(peer) == Standing::Member
    }

    fn may_ask(&mut self, from: PeerId) -> bool {
        if self.is_member(from) {
            return true;
        }
        let now = self.now;
        self.given.retain(|_, at| now - *at < GIVEN_MS);
        self.given.insert(from, now).is_none()
    }

    /// A member not heard before: given time to speak, but whoever makes up
    /// one after another doesn't keep the rest from deciding.
    fn someone_new(&mut self) {
        if self.now < self.unwaited {
            return;
        }
        if self.is_settled() {
            self.waits = self.now;
        }
        let last = self.waits + MOST_SETTLE_MS - SETTLE_MS;
        self.since = self.now.min(last);
        if self.now > last {
            self.unwaited = last + SETTLE_MS + UNWAITED_MS;
        }
    }

    fn is_settled(&self) -> bool {
        self.now - self.since >= SETTLE_MS
    }

    /// The file's version `number` is ours, the newest of them.
    fn knows(&mut self, number: u64) {
        self.known.retain(|known| *known != number);
        self.known.push(number);
        if self.known.len() > KNOWN {
            self.known.remove(0);
        }
    }

    fn includes(&self, number: u64) -> bool {
        let at = |number: u64| self.known.iter().position(|known| *known == number);
        // What isn't remembered any more is older than all that is.
        at(number).is_some_and(|here| at(self.filed).is_none_or(|filed| here >= filed))
    }

    fn is_coming(&self, number: u64) -> bool {
        self.coming.iter().any(|(coming, _)| *coming == number)
    }

    /// Those of our own history.
    fn ours(&self) -> impl Iterator<Item = (&PeerId, &Other)> {
        self.others.iter().filter(|(_, other)| other.says.tag == self.tag)
    }

    fn keeper(&self) -> Option<PeerId> {
        if self.keeps {
            return None;
        }
        self.ours().find(|(_, other)| other.says.keeps).map(|(peer, _)| *peer)
    }

    /// Whether our history goes on under the name `says` gives: it was ours,
    /// and what it has taken in from outside since isn't in our copy already
    /// (then it's another history to us, taken whole or not at all).
    fn goes_on_as(&self, says: &Says) -> bool {
        says.was.iter().position(|(tag, _)| *tag == self.tag).is_some_and(|at| {
            says.was[at..]
                .iter()
                .all(|(_, number)| !self.known.contains(number) && !self.is_coming(*number))
        })
    }

    fn heard(&mut self, from: PeerId, says: Says) {
        if self.apart {
            return;
        }
        if self.goes_on_as(&says) {
            self.tag = says.tag;
            self.was.clone_from(&says.was);
        }
        if says.tag == self.tag {
            self.begun = self.begun.min(says.begun);
            // The one they wrote last may be one we had before: it's the newest again.
            let again = says
                .known
                .last()
                .filter(|last| says.keeps && !self.keeps && self.known.last() != Some(*last));
            for number in &says.known {
                if (!self.known.contains(number) || again == Some(number)) && !self.is_coming(*number) {
                    self.coming.push((*number, says.version.clone()));
                }
            }
            if says.keeps && !self.keeps && self.is_member(from) {
                self.filed = says.filed.unwrap_or(says.base);
                if let Some(wrote) = &says.wrote {
                    self.wrote.clone_from(wrote);
                }
            }
        }
        if !self.others.contains_key(&from) {
            if self.is_member(from) {
                self.someone_new();
            }
            self.said = f64::NEG_INFINITY;
        }
        let heard_ms = self.now;
        self.others.insert(from, Other { says, heard_ms });
    }

    /// The file's versions we were told of that our copy now holds all of.
    fn take_what_came(&mut self, song: &Song) {
        if self.coming.is_empty() {
            return;
        }
        let here: Vec<u64> = self
            .coming
            .iter()
            .filter(|(_, version)| song.includes(version))
            .map(|(number, _)| *number)
            .collect();
        if here.is_empty() {
            return;
        }
        let state = song.state();
        let now = number_of(&state);
        for number in here {
            self.coming.retain(|(coming, _)| *coming != number);
            self.knows(number);
            if number == now {
                self.base = state.clone();
            }
        }
    }

    /// Whether the history of `says`, not ours, stays and ours goes.
    fn stays(&self, says: &Says) -> bool {
        // Who may only look on has nothing that could be lost, and takes nothing in.
        if !says.edits || !self.edits {
            return says.edits;
        }
        let mine_after = says.was.iter().any(|(tag, _)| *tag == self.tag);
        let theirs_after = self.was.iter().any(|(tag, _)| *tag == says.tag);
        match (mine_after, theirs_after) {
            (true, _) => true,
            (_, true) => false,
            _ => (says.begun, says.tag) < (self.begun, self.tag),
        }
    }

    /// The history that stays asked for, when it isn't ours. True when the
    /// two began from versions of the file one of them doesn't hold: whoever is
    /// behind the file learns it from there.
    ///
    /// Of several with one history whoever keeps the file moves first, and the
    /// rest take the other history from there: its changes are theirs too, and
    /// done again by each they'd be there more than once.
    fn ask(&mut self, carrier: &CarrierRef, now: f64) -> bool {
        if self.keeper().is_some() {
            return false;
        }
        let first = self
            .others
            .iter()
            .filter(|(_, other)| other.says.tag != self.tag && self.stays(&other.says))
            .min_by(|(_, a), (_, b)| {
                let last = |other: &Other| !other.says.took.contains(&self.tag);
                (last(a), a.says.begun, a.says.tag)
                    .partial_cmp(&(last(b), b.says.begun, b.says.tag))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some((peer, other)) = first {
            let tag = other.says.tag;
            // Our changes are told from the version we began at: they need to have it.
            let known = !self.edits || other.says.known.contains(&number_of(&self.base));
            let asked = self.asked.is_some_and(|(asked, at)| asked == tag && now - at < ASK_AGAIN_MS);
            if known && !asked {
                let _ = carrier.send(To::Peer(*peer), Word::Ask(tag).write());
                self.asked = Some((tag, now));
            }
            return !known && self.keeps;
        }
        self.keeps
            && self
                .others
                .values()
                .any(|other| other.says.edits && other.says.tag != self.tag && !self.known.contains(&other.says.base))
    }

    /// One of those who may change the song writes its file: whoever does goes
    /// on, and when nobody does, the lowest.
    fn choose_keeper(&mut self, me: PeerId) {
        let new = std::mem::take(&mut self.new);
        let keeping = self.ours().filter(|(_, other)| other.says.keeps).map(|(peer, _)| *peer).min();
        let keeps = self.edits
            && match keeping {
                Some(other) => self.keeps && !new && me < other,
                None => self.keeps || self.ours().filter(|(_, other)| other.says.edits).all(|(peer, _)| me < *peer),
            };
        if keeps != self.keeps {
            self.keeps = keeps;
            self.said = f64::NEG_INFINITY;
        }
    }

    /// What we have, said to everyone.
    fn say(&mut self, song: &Song) {
        let Some(carrier) = self.carrier.as_ref().filter(|_| !self.apart) else {
            return;
        };
        let version = song.version();
        // Changed and changed back (an undo), it's what the file says: there
        // is nothing to write, and whoever did it waits to hear that it's there.
        // (Not while a write is under way: the file may be that by now.)
        if self.keeps && self.writing.is_empty() && version != self.wrote && version != self.looked {
            if number_of(&song.state()) == self.filed {
                self.wrote = version.clone();
            }
            self.looked = version.clone();
        }
        let says = Says {
            tag: self.tag,
            was: self.was.clone(),
            begun: self.begun,
            base: number_of(&self.base),
            filed: Some(self.filed),
            known: self.known.clone(),
            version,
            wrote: Some(self.wrote.clone()),
            edits: self.edits,
            keeps: self.keeps,
            took: self.took.clone(),
        };
        let _ = carrier.send(To::Everyone, Word::Says(says).write());
        self.said = self.now;
    }
}
