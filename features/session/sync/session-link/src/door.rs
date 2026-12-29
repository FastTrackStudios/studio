//! What whoever shares a session lets in from the others' copies: changes to
//! the song it has open, never another song under that one's name.
//!
//! A frame says which document it's of, and that can be wrong: a copy that
//! took the next song's name without letting go of the last one's (Sessions
//! up to 26.12.3 could) sent all of the last into it. So what a copy holds is
//! looked at too:
//!
//! - A document's number is new each time a song is opened, so nobody holds
//!   any of it before they were given it. A copy from elsewhere that names it
//!   for the first time and holds what it doesn't has another song in it.
//! - A change that brings the beginning of a song ([`Home::begins`]) is
//!   another song's, unless whoever sent it made it: what a person does
//!   before the song has reached them begins in their empty copy. A copy that
//!   others do something in says who they are ([`Frame::Authors`]). One from
//!   before that frame can't: what it passes on that others began isn't
//!   taken, for nothing tells it from a small song.
//!
//! Nothing more of the song is taken from such a copy until it has let go of
//! what it holds. It's told so ([`Frame::Refused`]), keeps what it has beside
//! and asks for the song afresh. One from before that frame is led there: it's
//! told the session went to a song nobody has, and back.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use carrier::{Carrier, CarrierError, CarrierRef, Event, PeerId, To};
use sync::{Update, Version};

use crate::frame::{Frame, Part, Parts, decode_tagged, is_part};

/// The song open in the session, as whoever shares it has it.
pub trait Home: Send + Sync {
    /// Its number; none for a blank session.
    fn document(&self) -> Option<u64>;

    /// Whether a song is open, in a folder of its own: with none, as when the
    /// app has just started, there's nothing for a device elsewhere to be in.
    fn is_open(&self) -> bool;

    /// Whether it has all a copy at `version` has; none when `document` isn't
    /// the one open any more.
    fn has(&self, document: u64, version: &Version) -> Option<bool>;

    /// What `update` begins rather than changes, of the one open or one left
    /// that's still at hand. Nothing when `document` is neither: whoever
    /// keeps that one looks for itself.
    fn begins(&self, document: u64, update: &Update) -> Beginning;

    /// Whether the song, open or left, was begun since it was opened: a person
    /// may have begun in it with a whole template, before they heard of it.
    fn is_new(&self, document: u64) -> bool;

    /// What these authors began goes in, whoever brings it.
    fn lets_in(&self, document: u64, authors: &[u64]);

    /// Who does what's done in this copy itself, its agents: another for
    /// each song.
    fn author(&self) -> u64;
}

/// What a change has that rests on nothing home has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Beginning {
    /// Who began something; nobody, when it changes the song.
    pub authors: Vec<u64>,
    /// How much was done from there on, in steps of the document.
    pub much: usize,
}

/// How much is a song of its own, not a person's first steps in one that
/// hadn't reached them: a track with its strip is some twenty.
pub const A_SONG: usize = 1000;

pub type HomeRef = Arc<dyn Home>;

/// How often a copy that was told says it still has the other song before
/// it's taken for one that doesn't know the word.
const TOLD_TWICE: u32 = 2;

/// How many looks a copy's first word waits for changes of its own that are
/// still on their way into the song: about two seconds of a device's line.
const LOOKS: u32 = 1000;

/// What's known of what one copy holds.
#[derive(Debug)]
enum Holds {
    /// It hasn't said; whether it sent changes already.
    Unsaid { sent: bool },
    /// The song.
    It,
    /// Another one: how often it has said so since it was told.
    Another { said: u32 },
    /// The same, sent to the song with this number to let go of it.
    SentTo { nobodys: u64 },
}

impl Default for Holds {
    fn default() -> Holds {
        Holds::Unsaid { sent: false }
    }
}

/// What becomes of a frame.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Passes,
    /// Not taken; the sender is told this, if anything.
    Stays(Option<Frame>),
    /// Asked again: what it sent before may still be on its way in.
    Later,
}

/// One copy, as whoever shares the session knows it.
#[derive(Debug, Default)]
pub struct Copy {
    /// The document `holds` is about.
    of: Option<u64>,
    holds: Holds,
    /// On this computer: each song its own until it shows otherwise.
    trusted: bool,
    /// Its author in the document: the device's number, whichever its line.
    who: u64,
    /// Who else did something in it itself, as it says.
    authors: Vec<u64>,
    /// Whether its first word of this song was that it has nothing, or what
    /// home has; none before it.
    began_right: Option<bool>,
}

/// The number of a song there is none of: a copy that holds another under the
/// name `open` is sent there, and lets go of it as for any next song.
#[must_use]
pub fn nobodys(open: u64) -> u64 {
    open.rotate_left(23) ^ 0x6E6F_626F_6479_7321
}

impl Copy {
    /// A copy on this computer: of each song until it shows otherwise.
    #[must_use]
    pub fn trusted(peer: PeerId) -> Copy {
        Copy {
            trusted: true,
            ..Copy::of(peer)
        }
    }

    /// One of a device elsewhere.
    #[must_use]
    pub fn of(peer: PeerId) -> Copy {
        Copy {
            who: peer.0 & DEVICE,
            ..Copy::default()
        }
    }

    /// One that was found to hold `of`.
    fn known(self, of: u64) -> Copy {
        Copy {
            of: Some(of),
            holds: Holds::It,
            began_right: Some(true),
            ..self
        }
    }

    /// Whether it was found to hold another song, and hasn't let go of it.
    #[must_use]
    pub fn is_refused(&self) -> bool {
        matches!(self.holds, Holds::Another { .. } | Holds::SentTo { .. })
    }

    /// `frame`, tagged `tag`, came from it.
    pub fn heard(&mut self, home: &dyn Home, tag: Option<u64>, frame: &Frame) -> Heard {
        if !matches!(frame, Frame::Update(_) | Frame::Version(_) | Frame::Authors(_)) {
            return Heard::Passes;
        }
        let Some(open) = home.document() else { return Heard::Passes };
        if let Holds::SentTo { nobodys } = self.holds
            && tag == Some(nobodys)
        {
            (self.holds, self.began_right) = (Holds::Unsaid { sent: false }, None);
            self.authors.clear();
            return Heard::Stays(Some(Frame::Document(open)));
        }
        // Another one's by name: it goes in that one, if it's kept. One just
        // left takes what was begun in it, and nothing else that begins.
        if let Some(left) = tag.filter(|tag| *tag != open) {
            if self.of == tag && !self.is_refused() {
                self.heard_of_left(home, left, frame);
            }
            return Heard::Passes;
        }
        if self.of != Some(open) {
            self.of = Some(open);
            self.holds = if self.trusted { Holds::It } else { Holds::default() };
            self.began_right = None;
            self.authors.clear();
        }
        match frame {
            Frame::Authors(authors) => {
                self.authors.clone_from(authors);
                Heard::Stays(None)
            }
            Frame::Version(version) => {
                if self.began_right.is_none() {
                    // Nothing is one byte: no authors.
                    self.began_right = Some(version.0.len() <= 1 || home.has(open, version) == Some(true));
                }
                self.says(home, open, version)
            }
            Frame::Update(update) if !self.is_refused() => {
                let begins = home.begins(open, update);
                if !begins.authors.is_empty() {
                    if !self.may_begin(home.is_new(open), &begins) {
                        return self.refuse(open, update.0.len());
                    }
                    home.lets_in(open, &begins.authors);
                }
                if let Holds::Unsaid { sent } = &mut self.holds {
                    *sent = true;
                }
                Heard::Passes
            }
            _ => Heard::Stays(None),
        }
    }

    /// The same of `left`, the song it was heard of last.
    fn heard_of_left(&mut self, home: &dyn Home, left: u64, frame: &Frame) {
        match frame {
            Frame::Authors(authors) => self.authors.clone_from(authors),
            Frame::Update(update) => {
                let begins = home.begins(left, update);
                if !begins.authors.is_empty() && self.may_begin(home.is_new(left), &begins) {
                    home.lets_in(left, &begins.authors);
                }
            }
            _ => {}
        }
    }

    /// Whether what it sent, that `begins` something, was done in the song:
    /// in this copy, before the song reached it. Never another whole song.
    fn may_begin(&self, is_new: bool, begins: &Beginning) -> bool {
        let is_its_own = |author: &u64| is_by(*author, PeerId(self.who)) || self.authors.contains(author);
        // In an empty new song a person may begin with a whole template.
        begins.authors.iter().all(is_its_own) && (is_new || begins.much < A_SONG) && self.began_right != Some(false)
    }

    fn says(&mut self, home: &dyn Home, open: u64, version: &Version) -> Heard {
        // What it has made of the song since is news, not another song.
        if matches!(self.holds, Holds::It) {
            return Heard::Passes;
        }
        match home.has(open, version) {
            None => return Heard::Stays(None),
            Some(true) => {
                self.holds = Holds::It;
                return Heard::Passes;
            }
            Some(false) => {}
        }
        match &mut self.holds {
            Holds::Unsaid { sent: true } => Heard::Later,
            Holds::Another { said } if *said < TOLD_TWICE => {
                *said += 1;
                Heard::Stays(None)
            }
            Holds::Another { .. } | Holds::SentTo { .. } => {
                let nobodys = nobodys(open);
                self.holds = Holds::SentTo { nobodys };
                Heard::Stays(Some(Frame::Document(nobodys)))
            }
            Holds::Unsaid { sent: false } | Holds::It => self.refuse(open, 0),
        }
    }

    /// It holds another song: told so.
    fn refuse(&mut self, open: u64, bytes: usize) -> Heard {
        tracing::warn!(
            bytes,
            "a copy that joined holds another song under this one's name: refused, nothing of it was taken in"
        );
        self.holds = Holds::Another { said: 0 };
        Heard::Stays(Some(Frame::Refused(open)))
    }
}

/// The way in for devices elsewhere: each one's carrier into the session goes
/// through it, so what's refused reaches nobody in the session.
pub struct Door {
    home: HomeRef,
    /// The document each device was found to hold: it may come back with
    /// what it did while the line was down.
    known: Arc<Mutex<BTreeMap<u64, u64>>>,
    behind: Arc<Behind>,
}

/// Which song each device went on saying it has after another was opened, and
/// how often: it doesn't follow, and what's done there reaches nobody.
#[derive(Default)]
struct Behind(Mutex<BTreeMap<u64, (u64, u32)>>);

impl Behind {
    /// `device` told everyone it has `song`, with `open` the one open.
    fn hears(&self, device: u64, song: u64, open: u64) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if song == open {
            all.remove(&device);
            return;
        }
        if all.len() >= REMEMBERED && !all.contains_key(&device) {
            all.pop_first();
        }
        let said = all.entry(device).or_insert((song, 0));
        *said = (song, if said.0 == song { said.1.saturating_add(1) } else { 1 });
    }
}

/// How often a device says it has another song before it's taken for one that
/// doesn't follow: it says so every two seconds, and one that does is there by
/// the first or second.
const DOESNT_FOLLOW: u32 = 4;

/// The most bytes a frame saying which song it is has, with its tag: longer
/// ones aren't looked into.
const SAYS_WHICH: usize = 64;

/// Devices remembered.
const REMEMBERED: usize = 1024;

/// A device's number whichever line it's on: a line's is above it.
const DEVICE: u64 = (1 << 48) - 1;

/// Whether what `author` did was done on `peer`, whichever line it's on.
#[must_use]
pub fn is_by(author: u64, peer: PeerId) -> bool {
    author & DEVICE == peer.0 & DEVICE
}

impl Door {
    #[must_use]
    pub fn new(home: HomeRef) -> Door {
        Door {
            home,
            known: Arc::default(),
            behind: Arc::default(),
        }
    }

    /// Whether a device was found, since this was last asked, that stays on a
    /// song that isn't open any more and was told so again and again.
    #[must_use]
    pub fn finds_one_behind(&self) -> bool {
        let mut all = self.behind.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut found = false;
        for (_, times) in all.values_mut().filter(|(_, times)| (DOESNT_FOLLOW..u32::MAX).contains(times)) {
            // Once for each song.
            (*times, found) = (u32::MAX, true);
        }
        found
    }

    /// `inside`, a carrier into the session, for the device it was made for.
    #[must_use]
    pub fn through(&self, inside: CarrierRef) -> CarrierRef {
        Arc::new(self.threshold(inside))
    }

    fn threshold(&self, inside: CarrierRef) -> Threshold {
        let device = inside.me().0 & DEVICE;
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner).get(&device).copied();
        Threshold {
            inside,
            home: Arc::clone(&self.home),
            device,
            known: Arc::clone(&self.known),
            behind: Arc::clone(&self.behind),
            now: Mutex::new(Now {
                copy: match known {
                    Some(of) => Copy::of(PeerId(device)).known(of),
                    None => Copy::of(PeerId(device)),
                },
                ..Now::default()
            }),
        }
    }
}

#[derive(Default)]
struct Now {
    copy: Copy,
    /// Frames in parts, and the messages they came in: sent on as they came.
    parts: Parts,
    pieces: BTreeMap<u64, Vec<Vec<u8>>>,
    /// Waiting for changes on their way in: the frame asked again, how often,
    /// and what came after it.
    waits: Option<u32>,
    held: std::collections::VecDeque<Held>,
    /// For the device.
    says: Vec<Frame>,
    /// Who shares the session, as they said which song it's of.
    sharer: Option<PeerId>,
}

/// A whole frame, and the messages it came in.
struct Held {
    to: To,
    whole: Option<(Option<u64>, Frame)>,
    messages: Vec<Vec<u8>>,
}

struct Threshold {
    inside: CarrierRef,
    home: HomeRef,
    device: u64,
    known: Arc<Mutex<BTreeMap<u64, u64>>>,
    behind: Arc<Behind>,
    now: Mutex<Now>,
}

impl Threshold {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Pass on what waits, up to a frame that has to wait longer.
    fn go_on(&self, now: &mut Now) -> Result<(), CarrierError> {
        while let Some(next) = now.held.front() {
            if let (To::Everyone, Some((Some(song), Frame::Version(_)))) = (next.to, &next.whole)
                && now.waits.is_none()
                && self.home.is_open()
                && let Some(open) = self.home.document()
            {
                self.behind.hears(self.device, *song, open);
            }
            let heard = match &next.whole {
                Some((tag, frame)) => now.copy.heard(&*self.home, *tag, frame),
                None => Heard::Passes,
            };
            if heard == Heard::Later {
                let looked = now.waits.get_or_insert(0);
                *looked += 1;
                if *looked < LOOKS {
                    return Ok(());
                }
                // Nothing of it is on its way any more: it's another song's.
                now.copy.holds = Holds::Unsaid { sent: false };
                continue;
            }
            now.waits = None;
            let Some(held) = now.held.pop_front() else { break };
            match heard {
                Heard::Stays(said) => now.says.extend(said),
                _ => {
                    for message in held.messages {
                        self.inside.send(held.to, message)?;
                    }
                }
            }
            if let (Holds::It, Some(of)) = (&now.copy.holds, now.copy.of) {
                let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
                if known.len() >= REMEMBERED && !known.contains_key(&self.device) {
                    known.pop_first();
                }
                known.insert(self.device, of);
            }
        }
        Ok(())
    }
}

impl Carrier for Threshold {
    fn me(&self) -> PeerId {
        self.inside.me()
    }

    fn peers(&self) -> Vec<PeerId> {
        self.inside.peers()
    }

    fn max_message(&self) -> usize {
        self.inside.max_message()
    }

    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        let mut now = self.now();
        let part = is_part(&bytes).then(|| Part::decode(&bytes)).flatten();
        let (whole, messages) = match part {
            Some(part) => {
                let message = part.message;
                now.pieces.entry(message).or_default().push(bytes);
                while now.pieces.len() > crate::frame::MOST_UNFINISHED {
                    now.pieces.pop_first();
                }
                let Some(whole) = now.parts.take(part) else { return Ok(()) };
                (decode_tagged(&whole), now.pieces.remove(&message).unwrap_or_default())
            }
            None => (decode_tagged(&bytes), vec![bytes]),
        };
        now.held.push_back(Held { to, whole, messages });
        self.go_on(&mut now)
    }

    fn receive(&self) -> Vec<Event> {
        let mut came = self.inside.receive();
        let mut now = self.now();
        came.retain(|event| {
            if let Event::Received { from, bytes } = event
                && bytes.len() <= SAYS_WHICH
                && let Some((_, Frame::Document(_))) = decode_tagged(bytes)
            {
                now.sharer = Some(*from);
                // With no song open there's none to follow to: a device in
                // the last one keeps it as it was, until it's open again.
                return self.home.is_open();
            }
            true
        });
        if now.waits.is_some()
            && let Err(why) = self.go_on(&mut now)
        {
            tracing::debug!(error = %why, "the session a device is in has gone");
        }
        // As if from who shares the session: it's their word.
        let from = now.sharer.or_else(|| self.inside.peers().first().copied()).unwrap_or(PeerId(0));
        came.extend(std::mem::take(&mut now.says).iter().map(|frame| Event::Received {
            from,
            bytes: frame.encode(),
        }));
        came
    }
}

#[cfg(test)]
mod tests {
    use carrier_fake::FakeNetwork;
    use sync::SharedDocument;
    use sync_fake::FakeDocument;

    use super::*;
    use crate::frame::{encode_for, split};

    const SONG: u64 = 7;
    const NEXT: u64 = 8;
    const NONE: u64 = 0;
    /// One begun since it was opened.
    const NEW: u64 = 9;
    /// Shared with no song open.
    const EMPTY: u64 = 10;

    /// The song at home: an update of whoever numbered themselves from 100
    /// begins something, unless they were let in.
    struct Open(Mutex<u64>, FakeDocument, Mutex<Vec<u64>>);

    impl Home for Open {
        fn document(&self) -> Option<u64> {
            Some(*self.0.lock().unwrap()).filter(|open| *open != NONE)
        }

        fn is_open(&self) -> bool {
            *self.0.lock().unwrap() != EMPTY
        }

        fn has(&self, document: u64, version: &Version) -> Option<bool> {
            let ours = self.1.version();
            let theirs = FakeDocument::new(0);
            theirs.receive(vec![self.1.updates_since(Version::NOTHING).unwrap()?]).ok()?;
            (Some(document) == self.document()).then(|| {
                let copies = |version: &Version| version.0[1..].as_chunks::<16>().0.to_vec();
                version.0.is_empty() || copies(version).iter().all(|one| copies(&ours).contains(one))
            })
        }

        fn begins(&self, document: u64, update: &Update) -> Beginning {
            let author = u64::from_le_bytes(update.0[1..9].try_into().unwrap());
            let is_another = Some(document) == self.document() && author >= 100 && !self.2.lock().unwrap().contains(&author);
            let authors = is_another.then_some(author).into_iter().collect();
            // From 200 on it's a person's first steps.
            let much = if author < 200 { A_SONG } else { 20 };
            Beginning { authors, much }
        }

        fn is_new(&self, document: u64) -> bool {
            document == NEW
        }

        fn lets_in(&self, _: u64, authors: &[u64]) {
            self.2.lock().unwrap().extend(authors);
        }

        fn author(&self) -> u64 {
            1
        }
    }

    /// Everyone behind the door, and no song open at home: it's a carrier
    /// like any other.
    struct Doors(FakeNetwork, Door);

    impl Default for Doors {
        fn default() -> Doors {
            let home = Open(Mutex::new(NONE), FakeDocument::new(1), Mutex::default());
            Doors(FakeNetwork::new(), Door::new(Arc::new(home)))
        }
    }

    impl carrier_conformance::Rig for Doors {
        type Carrier = Threshold;

        fn join(&mut self, peer: PeerId) -> Threshold {
            self.1.threshold(Arc::new(self.0.join(peer)))
        }

        fn settle(&mut self) {}
    }

    carrier_conformance::suite!(Doors::default);

    struct Rig {
        home: Arc<Open>,
        door: Door,
        network: FakeNetwork,
        engine: carrier_fake::FakeCarrier,
        lines: u64,
    }

    impl Rig {
        fn new() -> Rig {
            let home = Arc::new(Open(Mutex::new(SONG), FakeDocument::new(1), Mutex::default()));
            home.1.edit(1);
            let network = FakeNetwork::new();
            Rig {
                door: Door::new(home.clone()),
                engine: network.join(PeerId(1)),
                network,
                home,
                lines: 0,
            }
        }

        /// The device's line into the session: another each time.
        fn line(&mut self) -> CarrierRef {
            self.lines += 1;
            let line = self.door.through(Arc::new(self.network.join(PeerId(5 | self.lines << 48))));
            line.receive();
            self.engine.receive();
            line
        }

        /// What got in, of what a device sent.
        fn came(&self) -> usize {
            let events = self.engine.receive();
            events.iter().filter(|event| matches!(event, Event::Received { .. })).count()
        }
    }

    fn say(line: &CarrierRef, tag: Option<u64>, frame: Frame) {
        line.send(To::Everyone, encode_for(&frame, tag)).unwrap();
    }

    fn told(line: &CarrierRef) -> Vec<Frame> {
        let events = line.receive().into_iter();
        events
            .filter_map(|event| match event {
                Event::Received { bytes, .. } => Frame::decode(&bytes),
                _ => None,
            })
            .collect()
    }

    /// A device with the last song under this one's name, from before it
    /// could be told: nothing of it gets in, and it's led to let go of it.
    #[test]
    fn a_copy_that_names_the_song_before_it_was_given_any_holds_another() {
        let mut rig = Rig::new();
        let line = rig.line();
        let other = FakeDocument::new(100);
        let all = other.edit(1);
        for tag in [Some(SONG), None] {
            say(&line, tag, Frame::Version(other.version()));
            say(&line, tag, Frame::Update(all.clone()));
        }
        assert_eq!(rig.came(), 0);
        assert_eq!(told(&line), [Frame::Refused(SONG)], "told once");
        say(&line, Some(SONG), Frame::Version(other.version()));
        assert_eq!(told(&line), [], "one that knows the word is letting go of it");
        say(&line, Some(SONG), Frame::Version(other.version()));
        let Some(Frame::Document(nobodys)) = told(&line).pop() else {
            panic!("it's sent away")
        };
        // Said again until it goes there: it may have been lost.
        say(&line, Some(SONG), Frame::Version(other.version()));
        assert_eq!(told(&line), [Frame::Document(nobodys)]);
        say(&line, Some(nobodys), Frame::Version(Version::NOTHING));
        assert_eq!(told(&line), [Frame::Document(SONG)]);
        assert_eq!(rig.came(), 0);
        // Empty, it's asked for the song and heard again.
        say(&line, Some(SONG), Frame::Version(Version::NOTHING));
        let device = FakeDocument::new(5);
        say(&line, Some(SONG), Frame::Update(device.edit(1)));
        assert_eq!((rig.came(), told(&line).len()), (2, 0));
    }

    /// Home started again has no song open at first: a device in the last one
    /// isn't led out of it before there's one to go to.
    #[test]
    fn nobody_is_led_to_a_session_with_no_song_open() {
        let mut rig = Rig::new();
        let line = rig.line();
        for (open, hears) in [(EMPTY, false), (NEXT, true), (EMPTY, false)] {
            *rig.home.0.lock().unwrap() = open;
            let shown = encode_for(&Frame::Document(open), Some(open));
            rig.engine.send(To::Everyone, shown).unwrap();
            let hears = hears.then_some(Frame::Document(open));
            assert_eq!(told(&line), Vec::from_iter(hears));
        }
    }

    /// What a person did before the song reached them is of it, whether they
    /// said they had nothing first or not; a song somebody else began isn't,
    /// however new home's is.
    #[test]
    fn only_what_its_own_person_did_first_begins_in_the_song() {
        let home = Open(Mutex::new(SONG), FakeDocument::new(1), Mutex::default());
        home.1.edit(1);
        let heard = |copy: &mut Copy, open: u64, author: u64, first: Option<Version>| {
            *home.0.lock().unwrap() = open;
            home.2.lock().unwrap().clear();
            if let Some(first) = first {
                copy.heard(&home, Some(open), &Frame::Version(first));
            }
            let update = FakeDocument::new(author).edit(1);
            copy.heard(&home, Some(open), &Frame::Update(update)) == Heard::Passes
        };
        let (nothing, another) = (
            || Some(Version::NOTHING),
            || {
                let other = FakeDocument::new(100);
                other.edit(1);
                Some(other.version())
            },
        );
        for copy in [Copy::trusted as fn(PeerId) -> Copy, Copy::of] {
            for first in [None, nothing()] {
                assert!(heard(&mut copy(PeerId(200 | 3 << 48)), SONG, 200, first.clone()), "its first steps");
                assert!(heard(&mut copy(PeerId(100)), NEW, 100, first.clone()), "a template in a new song");
                assert!(
                    !heard(&mut copy(PeerId(100)), SONG, 100, first.clone()),
                    "a whole song in one that has some"
                );
                assert!(!heard(&mut copy(PeerId(5)), NEW, 100, first), "another's whole song in a new one");
            }
            assert!(!heard(&mut copy(PeerId(200)), SONG, 200, another()), "it came with another song");
            assert!(!heard(&mut copy(PeerId(5)), NEW, 100, another()));
            assert!(!heard(&mut copy(PeerId(5)), SONG, 200, nothing()), "somebody else's");
            for first in [None, nothing()] {
                assert!(!heard(&mut copy(PeerId(5)), NEW, 200, first), "a small song, for all home knows");
            }
            // It says who did something in it: nobody else gets in by that,
            // nor a whole song in one that has some.
            for (open, author, gets_in) in [(NEW, 200, true), (SONG, 200, true), (NEW, 201, false), (SONG, 100, false)] {
                *home.0.lock().unwrap() = open;
                let mut copy = copy(PeerId(5));
                let said = Frame::Authors(vec![300, if author == 201 { 200 } else { author }]);
                assert_eq!(
                    copy.heard(&home, Some(open), &said),
                    Heard::Stays(None),
                    "for whoever is at the door"
                );
                assert_eq!(heard(&mut copy, open, author, nothing()), gets_in, "{author} in {open}");
                // What it said was of that song.
                assert!(!heard(&mut copy, NEXT, 200, nothing()));
            }
        }
        // Brought by another copy, once they were let in.
        let mut copy = Copy::of(PeerId(5));
        assert!(heard(&mut copy, SONG, 5, nothing()));
        home.lets_in(SONG, &[200]);
        let relayed = FakeDocument::new(200).edit(1);
        assert_eq!(copy.heard(&home, Some(SONG), &Frame::Update(relayed)), Heard::Passes);
    }

    /// What a device did with the line down is news of the song, not another:
    /// it's let in as it comes back, on another line too.
    #[test]
    fn a_device_that_was_given_the_song_comes_back_with_what_it_did_meanwhile() {
        let mut rig = Rig::new();
        let line = rig.line();
        say(&line, Some(SONG), Frame::Version(Version::NOTHING));
        assert_eq!(rig.came(), 1);
        drop(line);
        let line = rig.line();
        let device = FakeDocument::new(5);
        let update = device.edit(1);
        say(&line, Some(SONG), Frame::Version(device.version()));
        say(&line, Some(SONG), Frame::Update(update));
        assert_eq!((rig.came(), told(&line).len()), (2, 0));
        // The next song is another matter: it has to begin that one empty.
        *rig.home.0.lock().unwrap() = NEXT;
        say(&line, Some(SONG), Frame::Version(device.version()));
        assert_eq!((rig.came(), told(&line).len()), (1, 0), "of the last song still, and it says so");
        say(&line, Some(NEXT), Frame::Version(device.version()));
        assert_eq!((rig.came(), told(&line)), (0, vec![Frame::Refused(NEXT)]));
    }

    /// A page from before it could follow goes on with the last song: found
    /// once for each. One that follows, though not at once, isn't.
    #[test]
    fn a_device_that_stays_on_the_last_song_is_found_once() {
        let mut rig = Rig::new();
        let line = rig.line();
        let has = |song| say(&line, Some(song), Frame::Version(Version::NOTHING));
        has(SONG);
        *rig.home.0.lock().unwrap() = NEXT;
        (0..DOESNT_FOLLOW - 1).for_each(|_| has(SONG));
        has(NEXT);
        (0..DOESNT_FOLLOW - 1).for_each(|_| has(SONG));
        assert!(!rig.door.finds_one_behind());
        has(SONG);
        assert!(rig.door.finds_one_behind());
        (0..DOESNT_FOLLOW).for_each(|_| has(SONG));
        assert!(!rig.door.finds_one_behind(), "once");
        *rig.home.0.lock().unwrap() = NEW;
        (0..DOESNT_FOLLOW).for_each(|_| has(NEXT));
        assert!(rig.door.finds_one_behind(), "another one");
        *rig.home.0.lock().unwrap() = EMPTY;
        (0..DOESNT_FOLLOW).for_each(|_| has(NEW));
        assert!(!rig.door.finds_one_behind(), "with no song open it stays where it is");
    }

    /// Changes sent before a device first said what it has may be on their
    /// way into the song still: it's asked again, and nothing after is lost.
    #[test]
    fn a_first_word_waits_for_changes_still_on_their_way() {
        let mut rig = Rig::new();
        let line = rig.line();
        let device = FakeDocument::new(5);
        let update = device.edit(1);
        say(&line, Some(SONG), Frame::Update(update.clone()));
        say(&line, Some(SONG), Frame::Version(device.version()));
        say(&line, Some(SONG), Frame::Update(device.edit(2)));
        assert_eq!((rig.came(), told(&line).len()), (1, 0));
        rig.home.1.receive(vec![update]).unwrap();
        assert_eq!((told(&line).len(), rig.came()), (0, 2));

        // Never there: it's of another song.
        let line = rig.line();
        *rig.home.0.lock().unwrap() = NEXT;
        let other = FakeDocument::new(9);
        say(&line, Some(NEXT), Frame::Update(other.edit(1)));
        say(&line, Some(NEXT), Frame::Version(other.version()));
        let said: Vec<Frame> = (0..=LOOKS).flat_map(|_| told(&line)).collect();
        assert_eq!(said, [Frame::Refused(NEXT)]);
    }

    /// One that has the song and sends another's beginning is told, and heard
    /// again once it has let go of it.
    #[test]
    fn a_change_of_another_song_is_refused_in_parts_too() {
        let mut rig = Rig::new();
        let line = rig.line();
        say(&line, Some(SONG), Frame::Version(Version::NOTHING));
        rig.came();
        let other = FakeDocument::new(100);
        (1..200).for_each(|n| _ = other.edit(n));
        let whole = other.updates_since(Version::NOTHING).unwrap().unwrap();
        let parts = split(encode_for(&Frame::Update(whole), Some(SONG)), 1000, 1);
        assert!(parts.len() > 3);
        for part in parts {
            line.send(To::Everyone, part).unwrap();
        }
        assert_eq!((rig.came(), told(&line)), (0, vec![Frame::Refused(SONG)]));
        let device = FakeDocument::new(5);
        (1..200).for_each(|n| _ = device.edit(n));
        say(&line, Some(SONG), Frame::Version(Version::NOTHING));
        let whole = device.updates_since(Version::NOTHING).unwrap().unwrap();
        let parts = split(encode_for(&Frame::Update(whole), Some(SONG)), 1000, 2);
        let count = parts.len();
        for part in parts {
            line.send(To::Everyone, part).unwrap();
        }
        assert_eq!(rig.came(), 1 + count, "what's of the song goes on as it came");
    }
}
