//! One device's part in a session ([`SessionHost`]): its copy of the
//! project on a carrier (`session-link`), who is here ([`Session`]), its
//! sync lock (`sync`'s [`Hold`]) and its connection. A window's Studio is
//! a host for its person; the engine is a host for no one (its document is
//! one more copy, and it serves the session's actions by name). One
//! implementation, so both do the same.
//!
//! - **Frames.** What a step changed goes to everyone ([`Host::announce`]);
//!   what arrives is taken in ([`Host::receive`]); now and then each says
//!   what it has and who it is ([`Host::heartbeat`]), and whoever has more
//!   answers: lost messages, a latecomer and a copy that was away are one
//!   case.
//! - **One document.** Every update and version goes out tagged with the
//!   document this copy is (the song: [`Host::with_document`],
//!   [`Host::set_document`]), and one of another document is dropped: a
//!   copy still on the last song never merges it into the next one. A
//!   copy that joined by invite learns its document from the first update.
//!   Whoever keeps several (the engine: [`Host::with_documents`]) puts each
//!   update in the one it's of, so an edit made as the song is switched is
//!   in the song it was made in.
//! - **Another song.** Who shares the session says which document it's of
//!   ([`Frame::Document`]); a copy joined from elsewhere follows when that
//!   changes, onto an empty copy they fill. Another song sent under this
//!   one's name is refused by who shares it ([`Host::with_home`]), and a
//!   copy that was refused passes nothing of it on. What somebody lacks
//!   they get from who shares it, while they're there, and nobody else.
//! - **Who is here** is never saved: session actions travel as frames and
//!   every host applies them by the session's rule, timed by its own clock
//!   as they arrive (two programs' clocks needn't agree); a device not heard
//!   from in [`session::PRESENCE_TIMEOUT_MS`] has gone.
//! - **The cue line** ([`Host::calls`]): what's called on every screen, the
//!   latest anybody said; said again with every heartbeat and to whoever
//!   joins. A guest hears it and doesn't say it.
//! - **Locked**, nothing goes out and what arrives waits; unlocking hands
//!   both over, this device's first.
//! - **Connecting** goes through the assembly's [`Network`]: sharing makes a
//!   place others join (its invite in [`SessionHost::status`]), connecting
//!   joins one by invite, and only on this machine (127.0.0.1, or a Unix socket); leaving
//!   drops the carrier, and everyone else with it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use carrier::{CarrierError, CarrierRef, Connection, ConnectionAction, ConnectionStatus, Event, Network, PeerId, Standing, Standings, To};
use session::{Author, DeviceKind, PersonKind, Presence, Role, Session, SessionAction, SessionError, SessionHost};
use session_link::{
    door::{Heard, HomeRef},
    frame::{Frame, Said, decode_tagged, is_part},
    link::{Arrived, Link},
};
use sync::{Hold, SharedDocument, SharedDocumentRef, SyncAction, SyncError, Update, Version};

mod guests;

pub use guests::{GUEST, Own};

/// The person a host is, on its device: a window's.
#[derive(Debug, Clone, PartialEq)]
pub struct Me {
    pub author: Author,
    pub name: String,
    pub role: Role,
    pub device: DeviceKind,
}

/// Which document a host's copy is.
#[derive(Clone)]
enum Document {
    /// Known, or learned from the first update taken in (`None` until then).
    Known(Option<u64>),
    /// Read each time: the engine's, whose session a song switch replaces
    /// (`None` while it has no song: its frames go untagged).
    Of(Arc<dyn Fn() -> Option<u64> + Send + Sync>),
}

/// Puts updates in the document they're of, whether it's the one open now
/// or another kept here (a song just left); `false` when it isn't here.
type Take = Arc<dyn Fn(u64, Vec<Update>) -> Result<bool, SyncError> + Send + Sync>;

/// Makes our copy an empty one of another document, which the others fill;
/// `false` when what's open here has to stay.
type Follow = Arc<dyn Fn(u64, bool) -> bool + Send + Sync>;

/// One device's part in a session: a handle, cloned to share it (the
/// engine's dispatch and the frame loop drive the same host).
#[derive(Clone)]
pub struct Host {
    inner: Arc<Mutex<Inner>>,
    /// `Inner::let_go`, read by the frames: not held while a change is taken in.
    let_go: Arc<AtomicBool>,
}

/// A joining copy can repeat its version while the first answer is still
/// travelling or being read. Remember only the request, never its payload.
struct Transfer {
    document: Option<u64>,
    from: Version,
    to: Version,
    since_ms: f64,
    deferred: bool,
}

impl Transfer {
    fn pending(&self, document: Option<u64>, from: &Version, to: &Version, now_ms: f64) -> bool {
        let interval = if self.deferred { 6000.0 } else { 10_000.0 };
        self.requested(document, from) && (self.deferred || &self.to == to) && (0.0..interval).contains(&(now_ms - self.since_ms))
    }

    fn requested(&self, document: Option<u64>, from: &Version) -> bool {
        self.document == document && &self.from == from
    }
}

struct Inner {
    transfers: std::collections::BTreeMap<PeerId, Transfer>,
    shared: SharedDocumentRef,
    /// This device on a carrier.
    peer: PeerId,
    me: Option<Me>,
    /// Our person's presence, as last said.
    presence: Presence,
    /// Whether this device knows its person's seat: it was said to it, or
    /// it took the one another device of theirs had.
    seat_known: bool,
    link: Option<Link>,
    /// What each of the others may do, and whether a change is a guest's own.
    standings: Standings,
    own: guests::Own,
    /// When each guest was last told what they lack.
    told: std::collections::BTreeMap<PeerId, f64>,
    /// Frames sent on links since dropped.
    sent_before: u64,
    session: Session,
    calls: call::Calls,
    hold: Hold,
    status: ConnectionStatus,
    /// What the others have been sent of our copy.
    announced: Version,
    /// A local history burst may have moved further on screen than in
    /// this copy. Keep receiving edits, but publish only its final side.
    reversals: usize,
    deferred: Option<Version>,
    /// Another song is opening whose copies are handed to those here
    /// ([`Host::hand_over`]): nothing is announced meanwhile.
    handing_over: bool,
    network: Option<Arc<dyn Network>>,
    /// While sharing: what keeps the place others join.
    sharing: Option<Box<dyn std::any::Any + Send + Sync>>,
    /// The session's clock as last told.
    now_ms: f64,
    /// Which document our copy is: what our frames are tagged with.
    document: Document,
    /// Where updates go by the document they're of, and how to follow to
    /// another, when several are kept.
    documents: Option<(Take, Follow)>,
    /// The document who shares the session last said it's of: what they
    /// were told of ours, or what we heard of theirs.
    shown: Option<u64>,
    /// The one we didn't follow to, said once.
    refused: Option<u64>,
    /// The document each update held while locked is of, arrived and made:
    /// a song switched to meanwhile gets neither.
    held_of: (Vec<Option<u64>>, Vec<Option<u64>>),
    /// Sharing, the song as the others are held to it, what each one's copy
    /// holds, and what to do once another song was sent to everyone here.
    home: Option<(HomeRef, Arc<dyn Fn() + Send + Sync>)>,
    copies: std::collections::BTreeMap<PeerId, session_link::door::Copy>,
    /// Joined, who sent us their first steps in this document themselves
    /// before the song had come: who shares it hears who they are, or what
    /// we pass on of theirs could be any song's.
    began: (Option<u64>, std::collections::BTreeSet<u64>),
    /// Who they were as last said to everyone, and of which document.
    said_authors: Option<(Option<u64>, Vec<u64>)>,
    /// Who shares the session we joined doesn't take our copy for their song:
    /// the one it was refused as.
    let_go: Arc<AtomicBool>,
    not_of: Option<u64>,
    /// Who shares the session we joined, while they're there: who says which
    /// song it's of.
    sharer: Option<PeerId>,
    /// They were there, and went.
    is_gone: bool,
    /// They went, and aren't back: not over by saying we join again.
    on_its_own: bool,
    /// Joined, whether something done here isn't known to be there, and
    /// whether they've been gone since it was: it may never get there.
    unheard: bool,
    lost: bool,
    /// How many steps they may lack, and when the last of those was made.
    waits: (u32, f64),
    /// What's done once they have what's been done here, and since when it
    /// waits.
    once_heard: Vec<(f64, OnceHeard)>,
}

/// Whether it could be done.
type OnceHeard = Box<dyn FnOnce() -> bool + Send>;

/// Whoever goes on editing is always a step ahead: what waits for them to
/// be heard is done after this, ms.
const HEARD_WITHIN_MS: f64 = 10_000.0;

/// Changes closer together than this are one drag, a single step.
const A_DRAG_GOES_ON_MS: f64 = 300.0;

impl Host {
    /// A host for `shared`, as `peer` on a carrier, alone. `me` is the
    /// person it is (a window), who joins its session at `now_ms`; `None`
    /// for the engine.
    pub fn new(shared: SharedDocumentRef, peer: u64, me: Option<Me>, now_ms: f64) -> Host {
        let announced = shared.version();
        let mut inner = Inner {
            shared,
            peer: PeerId(peer),
            me,
            presence: Presence::default(),
            seat_known: false,
            link: None,
            sent_before: 0,
            session: Session::default(),
            calls: call::Calls::default(),
            hold: Hold::default(),
            status: ConnectionStatus::default(),
            announced,
            reversals: 0,
            deferred: None,
            handing_over: false,
            network: None,
            standings: Arc::new(|_| Standing::Member),
            own: Arc::new(|_, _| false),
            transfers: std::collections::BTreeMap::new(),
            told: std::collections::BTreeMap::new(),
            sharing: None,
            now_ms,
            document: Document::Known(None),
            documents: None,
            shown: None,
            refused: None,
            held_of: Default::default(),
            home: None,
            copies: std::collections::BTreeMap::new(),
            began: Default::default(),
            said_authors: None,
            let_go: Arc::default(),
            not_of: None,
            sharer: None,
            is_gone: false,
            on_its_own: false,
            unheard: false,
            waits: (0, 0.0),
            once_heard: Vec::new(),
            lost: false,
        };
        inner.join_me(now_ms);
        Host {
            let_go: Arc::clone(&inner.let_go),
            inner: Arc::new(Mutex::new(inner)),
        }
    }

    /// Where `share` and `connect` get their carriers: the assembly's.
    #[must_use]
    pub fn with_network(self, network: Arc<dyn Network>) -> Host {
        self.inner().network = Some(network);
        self
    }

    /// The same, on a host already made (the app hands the engine's over).
    pub fn set_network(&self, network: Arc<dyn Network>) {
        self.inner().network = Some(network);
    }

    /// Our copy's document read from `document` whenever it's tagged (the
    /// engine's: the song it has open now; `None`, a blank session).
    #[must_use]
    pub fn with_document(self, document: impl Fn() -> Option<u64> + Send + Sync + 'static) -> Host {
        self.inner().document = Document::Of(Arc::new(document));
        self
    }

    /// Updates put in the document they're of by `take`, the one open or
    /// another it keeps: an edit that arrives just as the song is switched
    /// goes in the song it was made in. `take` says `false` when that
    /// document isn't here. `follow` makes ours an empty copy of another:
    /// asked when a session we joined opens another song, `false` when what
    /// we have has to stay. It's told whether something done here may never
    /// have got there ([`Host::is_lost`]): that goes with our copy.
    #[must_use]
    pub fn with_documents(
        self,
        take: impl Fn(u64, Vec<Update>) -> Result<bool, SyncError> + Send + Sync + 'static,
        follow: impl Fn(u64, bool) -> bool + Send + Sync + 'static,
    ) -> Host {
        self.inner().documents = Some((Arc::new(take), Arc::new(follow)));
        self
    }

    /// Sharing, take nothing of another song sent as `home`'s: whoever sent
    /// it is told. `sent` is called when one was, for it went to everyone in
    /// the session: this computer's windows have it.
    #[must_use]
    pub fn with_home(self, home: HomeRef, sent: impl Fn() + Send + Sync + 'static) -> Host {
        self.inner().home = Some((home, Arc::new(sent)));
        self
    }

    /// Whether who shares the session we joined refuses our copy: it isn't
    /// of their song. It's to be kept beside, and an empty one begun
    /// ([`Host::starts_afresh`]); until then we follow nowhere.
    pub fn is_refused(&self) -> bool {
        self.let_go.load(Ordering::Acquire)
    }

    /// Whether something done here may never have got to who shares the
    /// session we joined: they went before they were known to have it, or
    /// it's held here while locked.
    pub fn is_lost(&self) -> bool {
        let inner = self.inner();
        inner.lost || inner.unheard && inner.hold.locked
    }

    /// Whether who shares the session we joined went, and isn't back: what's
    /// here goes on by itself.
    pub fn is_on_its_own(&self) -> bool {
        self.inner().on_its_own
    }

    /// `then`, once whoever shares the session we joined is known to have
    /// everything done here so far: at once when they are, or when nobody is
    /// there to say so. Whether it was done, or will be.
    pub fn once_heard(&self, then: impl FnOnce() -> bool + Send + 'static) -> bool {
        let mut inner = self.inner();
        if !inner.unheard || inner.is_gone || inner.sharer.is_none() {
            drop(inner);
            return then();
        }
        let now_ms = inner.now_ms;
        inner.once_heard.push((now_ms, Box::new(then)));
        true
    }

    /// About how many steps made here wait for whoever shares the session to
    /// be there again.
    pub fn waiting(&self) -> u32 {
        let inner = self.inner();
        if inner.lost { inner.waits.0.max(1) } else { 0 }
    }

    /// Whether who shares the session we joined went to another song, and
    /// what we have stays instead: it's only here.
    pub fn stays_behind(&self) -> bool {
        self.inner().refused.is_some()
    }

    /// Our copy is an empty one now: they're asked for the song.
    pub fn starts_afresh(&self) {
        let mut inner = self.inner();
        inner.is_let_go();
        (inner.unheard, inner.lost) = (false, false);
        inner.began = Default::default();
        if inner.document_now() != inner.shown {
            // It never had their song's name: they say it again, and ours
            // follows.
            inner.shown = None;
        }
        inner.announced = inner.shared.version();
        inner.say_version();
    }

    /// Our copy is of `document` (a window following the engine to a
    /// song: the song's); `None` learns it from the first update.
    pub fn set_document(&self, document: Option<u64>) {
        self.inner().set_document(Document::Known(document));
    }

    /// Which document our copy is, if known.
    pub fn document(&self) -> Option<u64> {
        self.inner().document_now()
    }

    /// Updates and versions of another document dropped, on this link.
    pub fn foreign(&self) -> u64 {
        self.inner().link.as_ref().map_or(0, |link| link.foreign)
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Put this device on `carrier`, already in the session `connection`
    /// says (a carrier the assembly made, an in-process network in a test).
    pub fn attach(&self, carrier: CarrierRef, connection: Connection) {
        let mut inner = self.inner();
        inner.set_link(carrier);
        inner.status = ConnectionStatus {
            connection,
            ..ConnectionStatus::default()
        };
    }

    /// What each of the others may do, as their carrier vouches for it: until
    /// told, everyone is a member. `own` says whether all a change adds here
    /// was done by the guest it came from: nothing else of theirs is taken.
    pub fn hold_to(&self, standings: Standings, own: guests::Own) {
        let mut inner = self.inner();
        inner.standings = standings;
        inner.own = own;
    }

    /// How many others are here, for whoever asks many times a second;
    /// none while the host is busy taking something in.
    pub fn others(&self) -> Option<u32> {
        self.inner.try_lock().ok().map(|inner| inner.status.peers)
    }

    /// The person this host is, if any.
    pub fn me(&self) -> Option<Me> {
        self.inner().me.clone()
    }

    /// Frames this host has sent, ever.
    pub fn sent(&self) -> u64 {
        let inner = self.inner();
        inner.sent_before + inner.link.as_ref().map_or(0, |link| link.sent)
    }

    /// Everyone gets what our copy gained that they weren't sent: a step
    /// made here, or by anyone acting on this device (the engine's command
    /// line). Locked, it waits.
    pub fn announce(&self) {
        self.inner().announce();
    }

    /// Another song is about to open here, and those in the session are
    /// handed their copies of it as they are, not sent it: nothing is
    /// announced till what's given back says which version they have, or is
    /// dropped (they weren't handed any: all of it is announced).
    #[must_use]
    pub fn hand_over(&self) -> HandOver {
        let mut inner = self.inner();
        inner.announce();
        inner.handing_over = true;
        drop(inner);
        HandOver(self.clone())
    }

    /// One more local undo or redo is shown ahead of this copy.
    pub fn begin_reversal(&self) {
        self.inner().reversals += 1;
    }

    /// A queued reversal has finished, including one cancelled in place.
    /// The final answer publishes from before the first actual write.
    pub fn finish_reversal(&self) {
        let mut inner = self.inner();
        inner.reversals = inner.reversals.saturating_sub(1);
        if inner.reversals == 0
            && let Some(before) = inner.deferred.take()
        {
            inner.announce_since(before);
        }
    }

    /// Our copy is about to be let go of: everything in it that wasn't sent
    /// is, an undo still on its way through it included.
    pub fn last_words(&self) {
        let mut inner = self.inner();
        inner.reversals = 0;
        let before = inner.deferred.take().unwrap_or_else(|| inner.announced.clone());
        inner.announce_since(before);
    }

    /// Everyone gets the step just made here: what our copy gained since
    /// `before`, its version just before the step. Only the step, whatever
    /// else came in since we last announced (taken in apart, say, a whole
    /// session: announced against the last announced version, a step was
    /// the whole session again, a tenth of a second to write out).
    pub fn announce_since(&self, before: Version) {
        self.inner().announce_since(before);
    }

    /// Take in what arrived: the project's updates, versions to answer,
    /// session actions; someone new is told who we are and what we have.
    pub fn receive(&self, now_ms: f64) -> Arrived {
        let (arrived, heard) = {
            let mut inner = self.inner();
            let arrived = inner.receive(now_ms);
            (arrived, inner.heard(now_ms))
        };
        for then in heard {
            if !then() {
                tracing::warn!("what waited for the other computer to have the last edit couldn't be done");
            }
        }
        arrived
    }

    /// How many are here.
    #[must_use]
    pub fn people(&self) -> usize {
        self.inner().session.people().len()
    }

    /// Whether `person` follows someone, and where that one looks.
    #[must_use]
    pub fn followed(&self, person: session::PersonId) -> (bool, Option<session::follow::Looking>) {
        let session = &self.inner().session;
        let whom = session.follows(person);
        (whom.is_some(), whom.and_then(|whom| session.looks(whom)))
    }

    /// What whoever `person` follows does in the MIDI editor; none when they
    /// follow nobody, or that one has none open.
    #[must_use]
    pub fn followed_in_midi(&self, person: session::PersonId) -> Option<session::in_midi::InMidi> {
        let session = &self.inner().session;
        session.follows(person).and_then(|whom| session.in_midi(whom)).cloned()
    }

    /// Our person's presence, now, to everyone.
    pub fn set_presence(&self, presence: Presence, now_ms: f64) {
        let mut inner = self.inner();
        inner.now_ms = now_ms;
        let presence = inner.seated(presence);
        inner.presence = presence.clone();
        let Some(by) = inner.me.as_ref().map(|me| me.author) else { return };
        let set = SessionAction::SetPresence { presence, at_ms: now_ms };
        if let Ok(next) = inner.session.apply(by, &set) {
            inner.session = next;
        }
        inner.send(To::Everyone, &Frame::Session(Said { by, actions: vec![set] }));
    }

    /// What's called on every screen of the session.
    pub fn calls(&self) -> call::Calls {
        self.inner().calls.clone()
    }

    /// The cue line changed as `change` says, and said to everyone.
    ///
    /// # Errors
    /// What `change` refuses: nothing is changed.
    pub fn call<E>(&self, change: impl FnOnce(&call::Calls) -> Result<call::Calls, E>) -> Result<(), E> {
        let mut inner = self.inner();
        inner.calls = change(&inner.calls)?;
        inner.say_calls(To::Everyone);
        Ok(())
    }

    /// Our name on a carrier: what tells two computers' calls apart.
    pub fn peer(&self) -> u64 {
        self.inner().peer.0
    }

    /// Now and then (every two seconds): say who we are and what we have,
    /// so newcomers see us and anything lost is sent again, and forget
    /// whoever has gone quiet.
    pub fn heartbeat(&self, now_ms: f64) {
        let mut inner = self.inner();
        inner.now_ms = now_ms;
        if let Some(hello) = inner.hello(now_ms) {
            inner.send(To::Everyone, &hello);
            if let Frame::Session(said) = &hello
                && let Some(set) = said.actions.last()
                && let Ok(next) = inner.session.apply(said.by, set)
            {
                inner.session = next;
            }
        }
        inner.say_calls(To::Everyone);
        if !inner.hold.locked {
            // Said again however often: it may have been lost.
            if inner.sharing.is_some() {
                inner.shown = None;
            }
            inner.say_document();
            inner.say_version();
        }
        inner.session = inner.session.expire(now_ms);
    }
}

/// A song's copies on their way to those here ([`Host::hand_over`]).
pub struct HandOver(Host);

impl HandOver {
    /// They have the song as of `version`: only what's made since is sent.
    pub fn they_have(self, version: Version) {
        self.0.inner().announced = version;
    }
}

impl Drop for HandOver {
    fn drop(&mut self) {
        self.0.inner().handing_over = false;
    }
}

impl Inner {
    fn join_me(&mut self, now_ms: f64) {
        let Some(me) = self.me.clone() else { return };
        let join = join_of(&me, now_ms);
        if let Ok(next) = self.session.apply(me.author, &join) {
            self.session = next;
        }
    }

    fn set_link(&mut self, carrier: CarrierRef) {
        self.drop_link();
        (self.is_gone, self.unheard, self.lost, self.refused) = (false, false, false, None);
        let mut link = Link::new(self.shared.clone(), carrier);
        link.document = self.document_now();
        self.link = Some(link);
    }

    fn document_now(&self) -> Option<u64> {
        match &self.document {
            Document::Known(document) => *document,
            Document::Of(document) => document(),
        }
    }

    fn set_document(&mut self, document: Document) {
        self.document = document;
        self.tag();
    }

    /// The link tags with our document as it is now (the engine's changes
    /// with the song it opens).
    fn tag(&mut self) {
        let document = self.document_now();
        // Another song is open here by now: nobody refused that one.
        if document.is_some() && self.not_of.is_some() && document != self.not_of {
            self.is_let_go();
        }
        if let Some(link) = &mut self.link {
            if link.document.is_some() && link.document != document {
                // What isn't known to be there was of the last one.
                (self.unheard, self.lost) = (false, false);
                self.once_heard.clear();
            }
            link.document = document;
        }
    }

    /// Who shares the session is gone: what they aren't known to have may
    /// never get there.
    fn sharer_goes(&mut self) {
        let went = self.sharer.take().is_some();
        self.is_gone |= went;
        self.on_its_own |= went;
        self.lost |= self.unheard;
    }

    /// What was refused isn't what we have any more.
    fn is_let_go(&mut self) {
        self.not_of = None;
        self.let_go.store(false, Ordering::Release);
    }

    fn drop_link(&mut self) {
        self.transfers.clear();
        self.copies.clear();
        self.said_authors = None;
        self.sharer_goes();
        self.is_let_go();
        if let Some(link) = self.link.take() {
            self.sent_before += link.sent;
        }
    }

    fn send(&mut self, to: To, frame: &Frame) {
        self.tag();
        if let Some(link) = &mut self.link {
            link.send(to, frame);
        }
    }

    /// The same, `frame` being of `document`: read from it, whatever is
    /// open by now.
    fn send_of(&mut self, document: Option<u64>, to: To, frame: &Frame) {
        // Refused, what we have is of another song: not for the others in
        // the session either, who'd pass it on.
        let is_refused = self.not_of.is_some() && (document.is_none() || document == self.not_of);
        if matches!(frame, Frame::Update(_)) && is_refused {
            return;
        }
        if matches!(frame, Frame::Update(_) | Frame::Version(_)) {
            self.say_authors(document, to, matches!(frame, Frame::Version(_)));
        }
        if let Some(link) = &mut self.link {
            link.document = document;
            link.send(to, frame);
        }
    }

    /// Joined: whose first steps in `document` are ours to pass on, said
    /// before anything of it is: `again`, for it may have been lost, or when
    /// it isn't what everyone was told.
    fn say_authors(&mut self, document: Option<u64>, to: To, again: bool) {
        let Some((home, _)) = self.home.as_ref().filter(|_| self.sharing.is_none()) else {
            return;
        };
        let mut authors = vec![home.author()];
        if self.began.0 == document {
            authors.extend(&self.began.1);
        }
        let said = Some((document, authors.clone()));
        if to == To::Everyone {
            if !again && self.said_authors == said {
                return;
            }
            self.said_authors = said;
        }
        if let Some(link) = &mut self.link {
            link.document = document;
            link.send(to, &Frame::Authors(authors));
        }
    }

    /// `update`, of what's open, came from `from`: remembered when that's
    /// whose first steps it has.
    fn may_have_begun(&mut self, from: PeerId, document: Option<u64>, update: &Update) {
        let Some((home, _)) = self.home.as_ref().filter(|_| self.sharing.is_none() && self.sharer != Some(from)) else {
            return;
        };
        let Some(open) = document else { return };
        let begins = home.begins(open, update).authors;
        if begins.is_empty() || !begins.iter().all(|author| session_link::door::is_by(*author, from)) {
            return;
        }
        if self.began.0 != document {
            self.began = (document, Default::default());
        }
        self.began.1.extend(begins);
    }

    fn say_version(&mut self) {
        self.say_version_to(To::Everyone);
    }

    /// What we have, of the document we have it of: a song opened between
    /// the two is said a heartbeat later.
    fn say_version_to(&mut self, to: To) {
        if self.reversals != 0 {
            return;
        }
        let document = self.document_now();
        let version = Frame::Version(self.shared.version());
        if self.document_now() == document {
            self.send_of(document, to, &version);
        }
    }

    /// Sharing: everyone is told which document the session is of, when it
    /// isn't the one they were last told.
    fn say_document(&mut self) {
        let document = self.document_now();
        if self.sharing.is_none() || self.documents.is_none() || document == self.shown {
            return;
        }
        self.shown = document;
        if let Some(document) = document {
            self.send(To::Everyone, &Frame::Document(document));
        }
    }

    /// The session we joined is of `theirs` now: ours follows, what's been
    /// done here sent first. Only when they open another: a song of our own
    /// opened since stays.
    fn follow(&mut self, theirs: u64) {
        let Some((_, follow)) = self.documents.clone() else { return };
        // Sharing, it's ours to say. Locked, it waits as their edits do:
        // it's said again.
        if self.sharing.is_some() || self.hold.locked || self.shown == Some(theirs) {
            return;
        }
        let ours = self.document_now();
        if ours == Some(theirs) {
            (self.shown, self.refused) = (Some(theirs), None);
            return;
        }
        // Said to a copy they refused, which we've left for a song since.
        if ours != self.shown && self.shown.map(session_link::door::nobodys) == Some(theirs) {
            return;
        }
        self.announce();
        if !follow(theirs, self.lost) {
            // They say it again: followed once ours can go.
            if self.refused.replace(theirs) != Some(theirs) {
                tracing::warn!(
                    theirs,
                    "the session is of another song, and the one open here was never saved or is recorded into: it stays"
                );
            }
            return;
        }
        (self.shown, self.refused) = (Some(theirs), None);
        self.announced = self.shared.version();
        (self.is_gone, self.unheard, self.lost) = (false, false, false);
        self.once_heard.clear();
        // Answered with the whole song.
        self.say_version();
    }

    /// The cue line, once anybody has used it.
    fn say_calls(&mut self, to: To) {
        if self.calls.turn > 0 {
            let calls = Frame::Call(self.calls.clone());
            self.send(to, &calls);
        }
    }

    /// What waited for them to have what's done here, and needn't now.
    fn heard(&mut self, now_ms: f64) -> Vec<OnceHeard> {
        if self.once_heard.is_empty() || self.is_gone {
            return Vec::new();
        }
        let all = !self.unheard;
        let (due, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.once_heard)
            .into_iter()
            .partition(|(since, _)| all || now_ms - since >= HEARD_WITHIN_MS);
        self.once_heard = wait;
        due.into_iter().map(|(_, then)| then).collect()
    }

    fn hello(&self, now_ms: f64) -> Option<Frame> {
        let me = self.me.as_ref()?;
        Some(Frame::Session(Said {
            by: me.author,
            actions: vec![
                join_of(me, now_ms),
                SessionAction::SetPresence {
                    presence: self.presence.clone(),
                    at_ms: now_ms,
                },
            ],
        }))
    }

    fn announce_since(&mut self, before: Version) {
        if self.reversals != 0 {
            self.deferred.get_or_insert(before);
            return;
        }
        let document = self.document_now();
        let now = self.shared.version();
        if now == before {
            return;
        }
        // All of ours went out with this, and the rest came from the others.
        self.announced = now;
        let Ok(Some(update)) = self.shared.updates_since(before) else {
            return;
        };
        self.made(document, update);
    }

    /// An update made here, of `document`: sent, or held while locked.
    fn made(&mut self, document: Option<u64>, update: Update) {
        self.unheard |= self.sharing.is_none();
        self.lost |= self.unheard && self.is_gone;
        if self.unheard {
            let (steps, last_ms) = self.waits;
            let goes_on = steps != 0 && self.now_ms - last_ms < A_DRAG_GOES_ON_MS;
            self.waits = (steps + u32::from(!goes_on), self.now_ms);
        }
        match self.hold.made(update) {
            Some(update) => self.send_of(document, To::Everyone, &Frame::Update(update)),
            None => self.held_of.1.push(document),
        }
    }

    /// `updates`, of `document`, taken in there: ours, or another kept here.
    fn take_in(&self, document: Option<u64>, updates: Vec<Update>) {
        let taken = match (&self.documents, document) {
            (Some((take, _)), Some(document)) => take(document, updates).map(|here| {
                if !here {
                    tracing::debug!(document, "edits of a song that isn't kept here, not taken in");
                }
            }),
            _ if document.is_none() || document == self.document_now() => self.shared.receive(updates),
            _ => Ok(()),
        };
        if let Err(why) = taken {
            tracing::debug!(error = %why, "an update that isn't one, dropped");
        }
    }

    /// The same for what came from the others: nobody needs it again.
    /// Whether what's open here changed.
    fn arrived(&mut self, document: Option<u64>, updates: Vec<Update>) -> bool {
        let before = self.shared.version();
        self.take_in(document, updates);
        let now = self.shared.version();
        let changed = now != before;
        // A song opened meanwhile is another matter: all of it goes out.
        if self.announced == before && (document.is_none() || self.document_now() == document) {
            self.announced = now;
            // But what ours made of it is only here.
            if let Some(own) = self.shared.put_back() {
                self.made(self.document_now(), own);
            }
        }
        changed
    }

    fn announce(&mut self) {
        if self.handing_over {
            return;
        }
        if self.reversals != 0 {
            self.deferred.get_or_insert_with(|| self.announced.clone());
            return;
        }
        self.say_document();
        let document = self.document_now();
        let now = self.shared.version();
        if now == self.announced {
            return;
        }
        let update = self.shared.updates_since(self.announced.clone());
        if self.document_now() != document {
            // Another song came in as this was read: which one it's of can't
            // be told. The next announce reads it again.
            return;
        }
        self.announced = now;
        if let Ok(Some(update)) = update {
            self.made(document, update);
        }
    }

    /// Whether what a guest says is looked at at all. Before the link is: an
    /// update is the first word on which document this is, and an unfinished
    /// part is kept.
    fn takes_of_a_guest(&mut self, standing: Standing, from: PeerId, bytes: &[u8]) -> bool {
        // A frame in parts isn't a guest's: all they do fits in one message.
        let Some((_, frame)) = decode_tagged(bytes).filter(|_| !is_part(bytes)) else {
            return false;
        };
        match frame {
            Frame::Update(update) => standing == Standing::Edits && (self.own)(from, &update),
            // Answered with what they lack, which is made for them: now and then.
            Frame::Version(_) => {
                let now = self.now_ms;
                self.told.retain(|_, at| now - *at < guests::TOLD_MS);
                self.told.insert(from, now).is_none()
            }
            Frame::Session(said) => said.by.peer() == from.0,
            // Which song is open isn't a guest's to say.
            Frame::Document(_) | Frame::Refused(_) | Frame::Authors(_) => false,
            // Nor is what's called on every screen.
            Frame::Call(_) => false,
        }
    }

    /// Whether `peer` is told what they lack of ours. Who shares the session
    /// tells everyone, and the others tell only them: what isn't of the song
    /// stops there, instead of going round between two copies that have it.
    fn answers(&self, peer: PeerId) -> bool {
        self.sharing.is_some() || self.sharer.is_none_or(|sharer| sharer == peer)
    }

    /// Sharing: whether a frame from `from` is taken, or it holds another
    /// song under this one's name, and is told so.
    fn is_of_ours(&mut self, from: PeerId, bytes: &[u8], arrived: &mut Arrived) -> bool {
        let Some((home, sent)) = self.home.clone().filter(|_| self.sharing.is_some()) else {
            return true;
        };
        let Some((tag, frame)) = decode_tagged(bytes) else { return true };
        let copy = self.copies.entry(from).or_insert_with(|| session_link::door::Copy::trusted(from));
        let Heard::Stays(told) = copy.heard(&*home, tag, &frame) else {
            return true;
        };
        if let Some(told) = told {
            if matches!(told, Frame::Refused(_)) {
                sent();
            }
            self.send(To::Peer(from), &told);
        }
        arrived.frames += 1;
        false
    }

    /// `session-link`'s taking in, with the lock: updates that arrive while
    /// locked wait, and versions aren't answered (the answer would carry
    /// what's held here).
    fn receive(&mut self, now_ms: f64) -> Arrived {
        self.now_ms = now_ms;
        if !self.unheard {
            self.waits.0 = 0;
        }
        let mut arrived = Arrived::default();
        let Some(carrier) = self.link.as_ref().map(|link| link.carrier.clone()) else {
            return arrived;
        };
        self.tag();
        let ours = self.document_now();
        let mut shown = None;
        let events = carrier::Carrier::receive(&*carrier);
        let mut updates: Vec<Update> = Vec::new();
        let mut elsewhere: std::collections::BTreeMap<u64, Vec<Update>> = std::collections::BTreeMap::new();
        let mut answers: Vec<(PeerId, Frame)> = Vec::new();
        for event in events {
            self.status = self.status.on(&event);
            let (from, bytes) = match event {
                Event::Received { from, bytes } => (from, bytes),
                Event::Joined { peer } => {
                    self.transfers.remove(&peer);
                    arrived.joined.push(peer);
                    continue;
                }
                Event::Left { peer } => {
                    self.transfers.remove(&peer);
                    self.copies.remove(&peer);
                    // Said again to whoever comes back.
                    self.said_authors = None;
                    if self.sharer == Some(peer) {
                        self.sharer_goes();
                    }
                    if let Some(link) = &mut self.link {
                        link.left(peer);
                    }
                    continue;
                }
            };
            let standing = (self.standings)(from);
            if standing != Standing::Member && !self.takes_of_a_guest(standing, from, &bytes) {
                continue;
            }
            // A frame too big for one message comes in parts.
            let Some(bytes) = self.link.as_mut().and_then(|link| link.whole(from, bytes)) else {
                continue;
            };
            if !self.is_of_ours(from, &bytes, &mut arrived) {
                continue;
            }
            // Another document's (a copy still on another song): put there,
            // where that song is kept.
            let Some(frame) = self
                .link
                .as_mut()
                .and_then(|link| link.accept_or(&bytes, |document, update| elsewhere.entry(document).or_default().push(update)))
            else {
                continue;
            };
            arrived.frames += 1;
            match frame {
                Frame::Update(update) => {
                    let document = self.link.as_ref().and_then(|link| link.document);
                    self.may_have_begun(from, document, &update);
                    if let Some(update) = self.hold.arrived(update) {
                        updates.push(update);
                    } else {
                        self.held_of.0.push(self.link.as_ref().and_then(|link| link.document));
                    }
                }
                Frame::Version(theirs) if !self.hold.locked && self.reversals == 0 && self.answers(from) => {
                    let ours_now = self.shared.version();
                    if self
                        .transfers
                        .get(&from)
                        .is_some_and(|copy| copy.pending(ours, &theirs, &ours_now, now_ms))
                    {
                        continue;
                    }
                    let retry = self.transfers.remove(&from).is_some_and(|copy| copy.requested(ours, &theirs));
                    match self.shared.updates_since(theirs.clone()) {
                        Ok(Some(missing)) => {
                            if missing.0.len() >= 256 * 1024 && theirs.0.len() <= 64 * 1024 {
                                // The sharing engine and every joined window can
                                // answer the same request. Give the engine first
                                // turn. A persistent gap gets a second source
                                // after three heartbeats, even if we've edited.
                                let deferred = self.network.is_some() && self.sharing.is_none() && !retry;
                                self.transfers.insert(
                                    from,
                                    Transfer {
                                        document: ours,
                                        from: theirs,
                                        to: ours_now,
                                        since_ms: now_ms,
                                        deferred,
                                    },
                                );
                                if deferred {
                                    continue;
                                }
                            }
                            answers.push((from, Frame::Update(missing)));
                        }
                        Ok(None) if self.sharer == Some(from) => (self.unheard, self.lost) = (false, false),
                        Ok(None) => {}
                        Err(why) => tracing::debug!(error = %why, "a version that isn't one, dropped"),
                    }
                }
                Frame::Version(_) | Frame::Authors(_) => {}
                Frame::Call(theirs) => self.calls = std::mem::take(&mut self.calls).merged(theirs),
                Frame::Session(said) => {
                    let said = match standing {
                        Standing::Member => said,
                        guest => guests::held(guest, from, said),
                    };
                    arrived.said.push(heard_at(said, now_ms));
                }
                Frame::Document(document) => {
                    self.sharer = Some(from);
                    self.on_its_own = false;
                    // With another song than ours, ours stays without them.
                    self.is_gone &= ours.is_some_and(|ours| ours != document);
                    shown = Some(document);
                }
                Frame::Refused(document) => {
                    if self.sharing.is_none() && ours.is_none_or(|ours| ours == document) {
                        self.not_of = Some(document);
                        // Which song theirs is, is known by that: one of our
                        // own opened next stays.
                        self.shown = Some(document);
                        self.let_go.store(true, Ordering::Release);
                        arrived.refused = true;
                    }
                }
            }
        }
        // A document learned from the first update: ours from now on.
        if let (Document::Known(None), Some(link)) = (&self.document, &self.link)
            && let Some(learned) = link.document
        {
            self.document = Document::Known(Some(learned));
        }
        // Of the document the link had as they came: the song open may be
        // another by now.
        let document = self.link.as_ref().and_then(|link| link.document);
        // Answers read from another song than the one asked about are not
        // sent: the asker, on the last one, would take both in.
        let now = self.document_now();
        if ours.is_none() || now == ours {
            for (to, frame) in answers {
                self.send_of(now, To::Peer(to), &frame);
            }
        }
        // What's refused is kept beside before it's let go.
        if let Some(theirs) = shown.filter(|_| !self.let_go.load(Ordering::Acquire)) {
            self.follow(theirs);
        }
        for (document, updates) in elsewhere {
            if self.documents.is_some() {
                arrived.changed |= self.arrived(Some(document), updates);
            }
        }
        if !updates.is_empty() {
            arrived.changed |= self.arrived(document, updates);
        }
        for said in &arrived.said {
            for action in &said.actions {
                match self.session.apply(said.by, action) {
                    Ok(next) => {
                        self.session = next;
                        self.take_seat(action);
                    }
                    // Joining again, or presence from someone whose join we
                    // haven't seen: their next heartbeat says both.
                    Err(SessionError::AlreadyHere { .. } | SessionError::NotHere { .. }) => {}
                    Err(why) => tracing::debug!(error = %why, "a session action refused"),
                }
            }
        }
        self.sit_with_their_others();
        for peer in arrived.joined.clone() {
            if let Some(hello) = self.hello(now_ms) {
                self.send(To::Peer(peer), &hello);
            }
            self.say_calls(To::Peer(peer));
            if !self.hold.locked {
                if self.sharing.is_some()
                    && self.documents.is_some()
                    && let Some(document) = self.document_now()
                {
                    self.send(To::Peer(peer), &Frame::Document(document));
                }
                self.say_version_to(To::Peer(peer));
            }
        }
        arrived
    }

    /// `presence` as a window says it, which knows of no seat, with ours.
    fn seated(&self, presence: Presence) -> Presence {
        let seat = presence.seat.or_else(|| self.presence.seat.clone());
        Presence { seat, ..presence }
    }

    /// `action` came to pass: if it's our person it seats, it's said with our
    /// presence from now on, so whoever comes later hears it from us.
    fn take_seat(&mut self, action: &SessionAction) {
        if let (SessionAction::Seat { person, seat }, Some(me)) = (action, &self.me)
            && me.author.person == *person
        {
            self.presence.seat = seat.clone();
            self.seat_known = true;
        }
    }

    /// A device of someone who sits already takes their seat as it comes:
    /// once, for getting up is said to it after that.
    fn sit_with_their_others(&mut self) {
        let Some(me) = self.me.as_ref().map(|me| me.author) else { return };
        if self.seat_known || self.session.devices_of(me.person).count() < 2 {
            return;
        }
        self.seat_known = true;
        let seat = self.session.seat_of(me.person).cloned();
        let said = SessionAction::Seat { person: me.person, seat };
        if let Ok(next) = self.session.apply(me, &said) {
            self.session = next;
        }
        self.take_seat(&said);
    }

    /// Alone again: no carrier, and of the session only ourselves.
    fn alone(&mut self) {
        self.drop_link();
        self.on_its_own = false;
        self.sharing = None;
        self.shown = None;
        self.session = Session::default();
        self.calls = call::Calls::default();
        (self.presence.seat, self.seat_known) = (None, false);
        let now = self.now_ms;
        self.join_me(now);
    }
}

/// `said`, by our clock.
fn heard_at(mut said: Said, now_ms: f64) -> Said {
    said.actions = said.actions.into_iter().map(|action| action.heard_at(now_ms)).collect();
    said
}

fn join_of(me: &Me, now_ms: f64) -> SessionAction {
    SessionAction::Join {
        name: me.name.clone(),
        kind: PersonKind::Human,
        role: me.role,
        device: me.device,
        at_ms: now_ms,
    }
}

impl SessionHost for Host {
    fn session(&self) -> Session {
        self.inner().session.clone()
    }

    fn act(&self, by: Author, action: SessionAction) -> Result<(), SessionError> {
        let mut inner = self.inner();
        let action = match action {
            SessionAction::SetPresence { presence, at_ms } if inner.me.as_ref().is_some_and(|me| me.author == by) => {
                let presence = inner.seated(presence);
                SessionAction::SetPresence { presence, at_ms }
            }
            other => other,
        };
        inner.session = inner.session.apply(by, &action)?;
        inner.take_seat(&action);
        if let (SessionAction::SetPresence { presence, .. }, Some(me)) = (&action, &inner.me)
            && me.author == by
        {
            inner.presence = presence.clone();
        }
        // Claimed or released: said again with the next heartbeat.
        if let Some(claims) = inner
            .me
            .as_ref()
            .filter(|me| me.author == by)
            .and_then(|_| Some(inner.session.device(by)?.presence.claims.clone()))
        {
            inner.presence.claims = claims;
        }
        inner.send(To::Everyone, &Frame::Session(Said { by, actions: vec![action] }));
        Ok(())
    }

    fn sync(&self, action: SyncAction) -> Result<(), SyncError> {
        let mut inner = self.inner();
        let (hold, held) = inner.hold.apply(&action)?;
        inner.hold = hold;
        // Unlocked: ours go out first, then theirs come in, and everyone
        // hears what we have.
        let (arrived_in, made_in) = std::mem::take(&mut inner.held_of);
        let document = inner.document_now();
        // Each of the song it was made in: one since left is still that
        // song's, for whoever is on it.
        for (update, of) in held.outgoing.into_iter().zip(made_in) {
            inner.send_of(of.or(document), To::Everyone, &Frame::Update(update));
        }
        if !held.incoming.is_empty() {
            let mut by_document: std::collections::BTreeMap<Option<u64>, Vec<Update>> = std::collections::BTreeMap::new();
            for (update, of) in held.incoming.into_iter().zip(arrived_in) {
                by_document.entry(of).or_default().push(update);
            }
            for (of, updates) in by_document {
                inner.arrived(of, updates);
            }
        }
        if action == SyncAction::Unlock {
            inner.say_version();
        }
        Ok(())
    }

    fn held(&self) -> (bool, usize, usize) {
        let inner = self.inner();
        let (outgoing, incoming) = inner.hold.waiting();
        (inner.hold.locked, outgoing, incoming)
    }

    fn connect(&self, action: ConnectionAction) -> Result<(), CarrierError> {
        let mut inner = self.inner();
        let tried = inner.connect(&action);
        if let Err(why) = &tried {
            inner.status.last_error = Some(why.clone());
        }
        tried
    }

    fn status(&self) -> ConnectionStatus {
        self.inner().status.clone()
    }
}

impl Inner {
    fn connect(&mut self, action: &ConnectionAction) -> Result<(), CarrierError> {
        if let ConnectionAction::Connect { invite } = action {
            match &self.network {
                Some(network) => network.reaches(invite)?,
                None => _ = invite.local()?,
            }
        }
        let connection = self.status.connection.apply(action)?;
        match action {
            ConnectionAction::Share => {
                let network = self.network.clone().ok_or_else(no_network)?;
                let shared = network.share(self.peer)?;
                self.set_link(shared.carrier);
                // This carrier is new. Peers joining it ask for what they
                // lack by version. Only changes made after sharing need
                // announcing to everyone, not the whole song just opened.
                self.announced = self.shared.version();
                self.sharing = Some(shared.keep);
                self.shown = None;
                self.status = ConnectionStatus {
                    connection,
                    invite: Some(shared.invite),
                    ..ConnectionStatus::default()
                };
            }
            ConnectionAction::Connect { invite } => {
                let network = self.network.clone().ok_or_else(no_network)?;
                let carrier = network.connect(invite, self.peer)?;
                // Joined by invite: the document is the session's, learned
                // from the first update it sends. Who keeps several becomes
                // its copy then, or as it's said which it is.
                if self.documents.is_none() {
                    self.document = Document::Known(None);
                }
                self.shown = None;
                self.set_link(carrier);
                self.status = ConnectionStatus {
                    connection,
                    ..ConnectionStatus::default()
                };
                // Say who we are and what we have at once.
                let now = self.now_ms;
                if let Some(hello) = self.hello(now) {
                    self.send(To::Everyone, &hello);
                }
                self.say_version();
            }
            ConnectionAction::Disconnect => {
                self.alone();
                self.status = ConnectionStatus::default();
            }
        }
        Ok(())
    }
}

fn no_network() -> CarrierError {
    CarrierError::Unreachable {
        why: "this device has no network to share or connect over".into(),
    }
}

#[cfg(test)]
mod tests;
