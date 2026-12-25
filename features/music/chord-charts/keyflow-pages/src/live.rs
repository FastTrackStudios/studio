//! The chart's shared document, and who else is on it. A chart open in
//! Keyflow is a copy of a Loro document (`project-document`): a chart
//! alone has one of its own, a song's chart is its song's, joined live
//! when Session (or another Keyflow) has it open. Every edit is the
//! document's action, so undo is the document's, each person's own, and
//! two people on one chart merge as they type.
//!
//! The app's assembly makes a [`Live`] for a chart opened (its copy, its
//! session host on a carrier, the pump between them); the window reads
//! it at the screen's pace: what changed, and who's here.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use notation_view::gesture::Selected;
use session::SessionHost as _;
use session::chart_presence::{ChartPresence, ChartSelection};

/// A chart's copy of its document and its part in the session.
#[derive(Clone)]
pub struct Live {
    /// The copy: every edit an action on it.
    pub project: project::ProjectRef,
    /// Who's here, and saying where we are.
    pub host: session::SessionHostRef,
    /// This person on this device.
    pub me: session::Author,
    /// Counts the copy's changes, ours and arrived: what the window
    /// compares at its pace to know it should read the chart again.
    pub changes: Arc<AtomicU64>,
    /// The session's clock, in milliseconds.
    pub clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// Who writes the chart's file: the copy that hosts it. A song joined
    /// from Session is saved by Session, until Session closes.
    pub keeper: Keeper,
    /// Whether this program had the document open already, so that it may be
    /// ahead of what was read from the chart's file.
    pub open_already: bool,
    /// What keeps it going (the pump, the carrier): dropped with the last
    /// clone, it stops.
    pub keep: Arc<dyn std::any::Any + Send + Sync>,
    /// Told where the chart is kept, when that changes ([`Live::keep_at`]).
    pub place: Arc<Places>,
    /// Why no one else can join it, when they should be able to: said on the page.
    pub unshared: Option<String>,
    /// Why nothing can be changed here just now, when nothing can (someone
    /// let in only to look): asked at each edit, which is refused with it.
    pub barred: Arc<Bars>,
}

/// Tells why a chart can't be changed, when it can't.
pub type Bars = dyn Fn() -> Option<String> + Send + Sync;

/// Takes a document to the place its chart is kept at from now on: whoever
/// opens the chart there joins it. False: another document is there already.
pub type Places = dyn Fn(&Live, &str) -> bool + Send + Sync;

/// Whether a chart opened has anything kept at its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// A new chart: its document is its own from the first press, and has a
    /// place only once something is entered ([`Live::keep_at`]).
    New,
    /// Read from its place: joined there, when someone has it open.
    Kept,
}

/// Who writes a chart's file: this copy, or the program it's joined to.
/// Shared by every clone, for that program may close and leave it to us.
#[derive(Clone, Default)]
pub struct Keeper(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    /// What we're joined to, as the status line says it.
    joined: Option<String>,
    /// The file is ours since the other one closed, and what the document
    /// holds hasn't been written by us yet.
    owed: bool,
    /// What's entered here is told to be kept all the same, whoever writes the file.
    told: bool,
}

impl Keeper {
    /// This copy's, which is told of everything entered here even while
    /// someone else writes the file: it looks after that until they have it.
    #[must_use]
    pub fn told() -> Keeper {
        let keeper = Keeper::default();
        keeper.held().told = true;
        keeper
    }

    /// Whether what's entered here is to be told to whoever keeps charts.
    #[must_use]
    pub fn is_told(&self) -> bool {
        let kept = self.held();
        kept.told || kept.joined.is_none()
    }

    /// The file is kept by the program `with`.
    #[must_use]
    pub fn joined(with: String) -> Keeper {
        let keeper = Keeper::default();
        keeper.join(with);
        keeper
    }

    fn held(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the chart is joined to (`Session`, a second window). None: alone.
    #[must_use]
    pub fn with(&self) -> Option<String> {
        self.held().joined.clone()
    }

    /// Whether this copy writes the file.
    #[must_use]
    pub fn is_here(&self) -> bool {
        self.held().joined.is_none()
    }

    /// The file is `with`'s to keep from now on.
    pub fn join(&self, with: String) {
        let mut kept = self.held();
        kept.joined = Some(with);
        kept.owed = false;
    }

    /// The file is ours from now on, and owed what the document holds.
    pub fn take_over(&self) {
        let mut kept = self.held();
        kept.joined = None;
        kept.owed = true;
    }

    /// Whether the file is owed what the document holds, asked once.
    #[must_use]
    pub fn owed(&self) -> bool {
        std::mem::take(&mut self.held().owed)
    }
}

impl PartialEq for Live {
    fn eq(&self, other: &Live) -> bool {
        Arc::ptr_eq(&self.changes, &other.changes)
    }
}

impl Live {
    /// A document no one else is on, and that has nothing to keep it going.
    #[must_use]
    pub fn alone(
        project: project::ProjectRef,
        host: session::SessionHostRef,
        me: session::Author,
        changes: Arc<AtomicU64>,
        clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    ) -> Live {
        Live {
            project,
            host,
            me,
            changes,
            clock,
            keeper: Keeper::default(),
            open_already: false,
            keep: Arc::new(()),
            place: Arc::new(|_, _| true),
            unshared: None,
            barred: Arc::new(|| None),
        }
    }

    /// The chart is kept at `place` from now on: the same document, its
    /// history with it. False: another document is there, and this one
    /// stays where it was.
    #[must_use]
    pub fn keep_at(&self, place: &str) -> bool {
        (self.place)(self, place)
    }

    /// How many changes the copy has had.
    #[must_use]
    pub fn changed(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }

    /// Where we are in the chart, said to everyone.
    pub fn say(&self, chart: ChartPresence) {
        let presence = session::Presence {
            chart,
            ..session::Presence::default()
        };
        let at_ms = (self.clock)();
        // Not here yet (the carrier's join still under way): said again on
        // the next change, and by the host's heartbeat.
        let _ = self.host.act(self.me, session::SessionAction::SetPresence { presence, at_ms });
    }

    /// Everyone else on the chart, in the order they came.
    #[must_use]
    pub fn others(&self) -> Vec<Other> {
        let session = self.host.session();
        session
            .devices()
            .iter()
            .filter(|device| device.author != self.me)
            .filter_map(|device| {
                let person = session.person(device.author.person)?;
                Some(Other {
                    author: device.author,
                    name: person.name.clone(),
                    hue: clear_of_selection(session.hue_of(person.id)),
                    chart: device.presence.chart,
                })
            })
            .collect()
    }

    /// Where the song is, seconds, while someone it's joined to plays it:
    /// the one who leads, else the first who plays. `heard` is what it goes
    /// by from one look to the next.
    #[must_use]
    pub fn playing(&self, heard: &mut HeardAt) -> Option<f64> {
        self.keeper.with()?;
        heard.now(played(&self.host.session(), self.me), (self.clock)())
    }

    /// Our own colour, as everyone else sees it.
    #[must_use]
    pub fn my_hue(&self) -> Option<u16> {
        let session = self.host.session();
        session
            .person(self.me.person)
            .map(|person| clear_of_selection(session.hue_of(person.id)))
    }
}

/// Someone's playhead as it last came, and when that was here. Their own
/// time of it is on their program's clock, which isn't ours: they send it
/// again every couple of seconds while they play, so it's never far out.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeardAt(Option<(session::Playhead, f64)>);

impl HeardAt {
    /// Where `theirs` is at `now_ms`, seconds; none: they don't play.
    fn now(&mut self, theirs: Option<session::Playhead>, now_ms: f64) -> Option<f64> {
        let came = self
            .0
            .filter(|(before, _)| Some(*before) == theirs)
            .map_or(now_ms, |(_, came)| came);
        self.0 = theirs.map(|theirs| (theirs, came));
        theirs.map(|theirs| session::Playhead { at_ms: came, ..theirs }.seconds_at(now_ms).max(0.0))
    }
}

/// The playhead of someone other than `me` in `session` who plays.
fn played(session: &session::Session, me: session::Author) -> Option<session::Playhead> {
    let leader = session.leader();
    session
        .devices()
        .iter()
        .filter(|device| device.author != me)
        .filter_map(|device| Some((device.author.person, device.presence.playhead.filter(|playhead| playhead.playing)?)))
        .min_by_key(|(person, _)| Some(*person) != leader)
        .map(|(_, playhead)| playhead)
}

/// Whose playhead the page shows, when a joined song is played there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Follows {
    /// Our own.
    #[default]
    Ours,
    /// Theirs, while they play.
    Theirs,
    /// Ours: stopped here while they played, until they stop.
    Apart,
}

/// The next of [`Follows`], where they are (`theirs`, playing) and whether
/// we play ourselves: whoever starts here is left to it.
#[must_use]
pub fn follow(now: Follows, theirs: bool, playing_here: bool) -> Follows {
    match now {
        _ if !theirs => Follows::Ours,
        Follows::Ours if !playing_here => Follows::Theirs,
        now => now,
    }
}

/// The hue of our own selection's blue (rgb 0, 120, 215).
const SELECTION_HUE: i32 = 206;
/// How far from it a person's colour is kept.
const SELECTION_CLEARANCE: i32 = 40;

/// `hue` moved out of the band around our own selection's blue, to its
/// nearer edge: someone drawn in it would look like what we've selected
/// (Session's second person is 222°).
#[must_use]
pub fn clear_of_selection(hue: u16) -> u16 {
    let hue = i32::from(hue % 360);
    let off = hue - SELECTION_HUE;
    if off.abs() >= SELECTION_CLEARANCE {
        return hue as u16;
    }
    let moved = if off < 0 {
        SELECTION_HUE - SELECTION_CLEARANCE
    } else {
        SELECTION_HUE + SELECTION_CLEARANCE
    };
    moved as u16
}

/// The most bars someone else's selection is shown over.
const MOST_BARS: u32 = 10_000;

/// Someone else on the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct Other {
    pub author: session::Author,
    pub name: String,
    /// Their colour, 0 to 359.
    pub hue: u16,
    pub chart: ChartPresence,
}

impl Other {
    /// Up to two letters: their name's first and last words' first.
    #[must_use]
    pub fn initials(&self) -> String {
        // `Ava (guest)` is A, not A(.
        let words: Vec<&str> = self.name.split_whitespace().filter(|word| !word.starts_with('(')).collect();
        match words.as_slice() {
            [] => "?".to_owned(),
            [one] => one.chars().take(2).collect::<String>().to_uppercase(),
            [first, .., last] => [first, last]
                .iter()
                .filter_map(|word| word.chars().next())
                .collect::<String>()
                .to_uppercase(),
        }
    }

    /// Their colour, as CSS, at `alpha` (0 to 1).
    #[must_use]
    pub fn colour(&self, alpha: f32) -> String {
        format!("hsla({}, 80%, 62%, {alpha})", self.hue)
    }

    /// What they've selected, as the page selects.
    #[must_use]
    pub fn selected(&self) -> Selected {
        match selected_of(self.chart.selected) {
            // More than any chart has is counted out by nobody.
            Selected::Bars { from, to } => Selected::Bars {
                from,
                to: to.min(from.saturating_add(MOST_BARS)),
            },
            selected => selected,
        }
    }

    /// Their pointer, as the page places one: the bar and how far across
    /// and down it, 0 to 1.
    #[must_use]
    pub fn pointer(&self) -> Option<(u32, f64, f64)> {
        self.chart
            .pointer
            .map(|at| (at.bar, f64::from(at.across) / 1000.0, f64::from(at.down) / 1000.0))
    }
}

/// The page's selection, as presence says it.
#[must_use]
pub fn selection_of(selected: Selected) -> ChartSelection {
    match selected {
        Selected::Nothing => ChartSelection::Nothing,
        Selected::Bar(bar) => ChartSelection::Bar { bar },
        Selected::Beat { bar, beat } => ChartSelection::Beat { bar, beat },
        Selected::Bars { from, to } => ChartSelection::Bars { from, to },
        Selected::Section(section) => ChartSelection::Section { section },
    }
}

/// Presence's selection, as the page selects.
#[must_use]
pub fn selected_of(selection: ChartSelection) -> Selected {
    match selection {
        ChartSelection::Nothing => Selected::Nothing,
        ChartSelection::Bar { bar } => Selected::Bar(bar),
        ChartSelection::Beat { bar, beat } => Selected::Beat { bar, beat },
        ChartSelection::Bars { from, to } => Selected::Bars { from, to },
        ChartSelection::Section { section } => Selected::Section(section),
    }
}

/// What `mine` (typed over `base`) becomes over `theirs` (`base` with
/// someone else's edits that arrived meanwhile): each of my changes made
/// again on their text, line by line, so that theirs elsewhere (before, after,
/// on every other line of a chart they transposed) are all kept. Two changes
/// to the same stretch of the same lines: mine, as typed.
#[must_use]
pub fn rebase(base: &str, mine: &str, theirs: &str) -> String {
    if theirs == base {
        return mine.to_owned();
    }
    if mine == base {
        return theirs.to_owned();
    }
    // Both typed at one place: mine after.
    let mut all: Vec<(bool, Hunk)> = hunks(base, theirs).into_iter().map(|hunk| (false, hunk)).collect();
    all.extend(hunks(base, mine).into_iter().map(|hunk| (true, hunk)));
    all.sort_by_key(|(ours, hunk)| (hunk.at, hunk.end, *ours));
    let mut out = String::with_capacity(theirs.len() + mine.len().saturating_sub(base.len()));
    let mut from = 0;
    let mut rest = all.as_slice();
    while let Some((_, first)) = rest.first() {
        let mut end = first.end;
        let meet = 1 + rest[1..]
            .iter()
            .take_while(|(_, next)| {
                let meets = next.at < end;
                end = if meets { end.max(next.end) } else { end };
                meets
            })
            .count();
        let (together, after) = rest.split_at(meet);
        let (at, stretch) = (first.at, &base[first.at..end]);
        // The stretch as one of us has it.
        let as_changed = |ours: bool| {
            let mut text = String::new();
            let mut from = at;
            for (_, hunk) in together.iter().filter(|(whose, _)| *whose == ours) {
                text.push_str(&base[from..hunk.at]);
                text.push_str(hunk.put);
                from = hunk.end;
            }
            text + &base[from..end]
        };
        out.push_str(&base[from..at]);
        out.push_str(&over(stretch, &as_changed(true), &as_changed(false)));
        from = end;
        rest = after;
    }
    out + &base[from..]
}

/// [`rebase`] of a stretch both may have changed, each in one place of it.
fn over(base: &str, mine: &str, theirs: &str) -> String {
    if theirs == base {
        return mine.to_owned();
    }
    if mine == base {
        return theirs.to_owned();
    }
    let (at, end, typed) = splice(base, mine);
    let (their_at, their_end, their_typed) = splice(base, theirs);
    // Theirs wholly before mine (or both typed at one place: mine after).
    let (at, end) = if at >= their_end {
        let moved = their_typed.len() as isize - (their_end - their_at) as isize;
        (at.saturating_add_signed(moved), end.saturating_add_signed(moved))
    } else if end <= their_at {
        (at, end)
    } else {
        return mine.to_owned();
    };
    format!("{}{typed}{}", &theirs[..at], &theirs[end..])
}

/// Whole lines of a text changed: where they start and end in it, and what's there now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hunk<'a> {
    at: usize,
    end: usize,
    put: &'a str,
}

/// The lines that differ from `from` to `to`, first to last, the lines
/// between them the same in both.
fn hunks<'a>(from: &str, to: &'a str) -> Vec<Hunk<'a>> {
    /// Past this many lines against lines the middle is one change: a chart is hundreds.
    const MOST: usize = 4_000_000;
    let (had, now): (Vec<&str>, Vec<&'a str>) = (from.split_inclusive('\n').collect(), to.split_inclusive('\n').collect());
    let before = had.iter().zip(&now).take_while(|(a, b)| a == b).count();
    let after = had[before..]
        .iter()
        .rev()
        .zip(now[before..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&had[before..had.len() - after], &now[before..now.len() - after]);
    // How many lines the two have in common from here on, line by line.
    let wide = b.len() + 1;
    let mut common = vec![0_u32; if a.len() * b.len() > MOST { 0 } else { (a.len() + 1) * wide }];
    if !common.is_empty() {
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                common[i * wide + j] = if a[i] == b[j] {
                    common[(i + 1) * wide + j + 1] + 1
                } else {
                    common[(i + 1) * wide + j].max(common[i * wide + j + 1])
                };
            }
        }
    }
    // Nearly every line another, and as many of them: each line changed where it was (a chart
    // transposed), whatever line of the new one happens to say what another did.
    if a.len() == b.len() && common.first().is_some_and(|&common| common as usize * 2 < a.len()) {
        common.clear();
    }
    let length = |lines: &[&str]| lines.iter().map(|line| line.len()).sum::<usize>();
    let (mut at, mut put_at) = (length(&had[..before]), length(&now[..before]));
    let (mut i, mut j) = (0, 0);
    let mut hunks = Vec::new();
    while i < a.len() || j < b.len() {
        let (mut end, mut put_end) = (at, put_at);
        while (i < a.len() || j < b.len()) && !(i < a.len() && j < b.len() && !common.is_empty() && a[i] == b[j]) {
            let theirs_first =
                j == b.len() || (i < a.len() && !common.is_empty() && common[(i + 1) * wide + j] >= common[i * wide + j + 1]);
            if theirs_first || (common.is_empty() && i < a.len()) {
                end += a[i].len();
                i += 1;
            } else {
                put_end += b[j].len();
                j += 1;
            }
        }
        if (end, put_end) != (at, put_at) {
            let (old, new) = (&from[at..end], &to[put_at..put_end]);
            if old.lines().count() == new.lines().count() {
                // As many lines as there were: each is its own line changed.
                let (mut at, mut put_at) = (at, put_at);
                for (old, new) in old.split_inclusive('\n').zip(new.split_inclusive('\n')) {
                    let put = &to[put_at..put_at + new.len()];
                    if old != new {
                        hunks.push(Hunk {
                            at,
                            end: at + old.len(),
                            put,
                        });
                    }
                    at += old.len();
                    put_at += new.len();
                }
            } else {
                hunks.push(Hunk { at, end, put: new });
            }
        }
        (at, put_at) = (end, put_end);
        while i < a.len() && j < b.len() && a[i] == b[j] {
            at += a[i].len();
            put_at += b[j].len();
            i += 1;
            j += 1;
        }
    }
    hunks
}

/// Where each line of `from` is in `to`; none: taken out.
pub(crate) fn lines_moved(from: &str, to: &str) -> Vec<Option<usize>> {
    let mut moved = Vec::new();
    let mut lines = from.split_inclusive('\n');
    let mut changed = hunks(from, to).into_iter().peekable();
    let (mut at, mut now) = (0, 0);
    loop {
        if let Some(hunk) = changed.next_if(|hunk| hunk.at == at) {
            let put = hunk.put.split_inclusive('\n').count();
            let mut old = 0;
            while at < hunk.end {
                let Some(line) = lines.next() else { break };
                moved.push((old < put).then_some(now + old));
                at += line.len();
                old += 1;
            }
            now += put;
        } else if let Some(line) = lines.next() {
            moved.push(Some(now));
            at += line.len();
            now += 1;
        } else {
            return moved;
        }
    }
}

/// Where `caret` in `from` is once it says `to`: moved along by what changed before it.
/// At the end of what's written on a line it stays there, whatever is put after the line
/// (its ending, which a song's text always has, or lines of someone else's).
pub(crate) fn carried(caret: usize, from: &str, to: &str) -> usize {
    let mut moved = caret;
    for hunk in hunks(from, to) {
        if hunk.at > caret {
            break;
        }
        let (at, end, put) = splice(&from[hunk.at..hunk.end], hunk.put);
        let (at, end) = (hunk.at + at, hunk.at + end);
        let ends_a_line = caret == end && caret > 0 && !from[..caret].ends_with('\n');
        if ends_a_line && at == end && put.starts_with('\n') {
            continue;
        }
        if caret >= end {
            moved = moved + put.len() - (end - at) - usize::from(ends_a_line && put.ends_with('\n'));
        } else if caret > at {
            moved = moved - (caret - at) + (caret - at).min(put.len());
        }
    }
    let mut moved = moved.min(to.len());
    while !to.is_char_boundary(moved) {
        moved -= 1;
    }
    moved
}

/// The one change that takes `from` to `to`: where it starts, where what
/// it replaces ends (in `from`), and what it puts there. On character
/// boundaries.
pub(crate) fn splice<'a>(from: &str, to: &'a str) -> (usize, usize, &'a str) {
    let at = from
        .char_indices()
        .zip(to.chars())
        .find(|((_, a), b)| a != b)
        .map_or(from.len().min(to.len()), |((at, _), _)| at);
    // `to`'s end, but never back past `at` in either.
    let mut same = 0;
    for (a, b) in from[at..].chars().rev().zip(to[at..].chars().rev()) {
        if a != b {
            break;
        }
        same += a.len_utf8();
    }
    (at, from.len() - same, &to[at..to.len() - same])
}

#[cfg(test)]
mod follow_tests {
    use session::{Author, DeviceId, DeviceKind, PersonId, PersonKind, Playhead, Presence, Role, Session, SessionAction};

    use super::{Follows, HeardAt, follow, played};

    fn author(person: u64) -> Author {
        Author {
            person: PersonId(person),
            device: DeviceId(person),
        }
    }

    /// Everyone here, the first leading, each with a playhead: whether it plays, and where.
    fn session(playheads: &[(bool, f64)]) -> Session {
        (1..)
            .zip(playheads)
            .fold(Session::default(), |session, (person, &(playing, seconds))| {
                let role = if person == 1 { Role::Leader } else { Role::Member };
                let join = SessionAction::Join {
                    name: format!("Person {person}"),
                    kind: PersonKind::Human,
                    role,
                    device: DeviceKind::Desktop,
                    at_ms: 0.0,
                };
                let presence = Presence {
                    playhead: Some(Playhead {
                        playing,
                        seconds,
                        at_ms: 1_000.0,
                        rate: 1.0,
                    }),
                    ..Presence::default()
                };
                let session = session.apply(author(person), &join).expect("joins");
                session
                    .apply(author(person), &SessionAction::SetPresence { presence, at_ms: 1_000.0 })
                    .expect("says where they are")
            })
    }

    #[test]
    fn a_joined_song_is_where_it_is_played() {
        let at = |playheads: &[(bool, f64)], me| played(&session(playheads), author(me)).map(|playhead| playhead.seconds);
        assert_eq!(at(&[(true, 8.0), (false, 0.0)], 2), Some(8.0));
        assert_eq!(at(&[(false, 8.0), (false, 0.0)], 2), None);
        assert_eq!(at(&[(true, 8.0)], 1), None, "never our own");
        assert_eq!(at(&[(true, 8.0), (true, 40.0), (false, 0.0)], 3), Some(8.0), "the leader's first");
        assert_eq!(at(&[(false, 8.0), (true, 40.0), (false, 0.0)], 3), Some(40.0));
    }

    /// Their clock starts when their program does, ours in 1970.
    #[test]
    fn it_goes_on_between_sends_whatever_their_clock_says() {
        let sent = |seconds: f64, at_ms: f64| {
            Some(Playhead {
                playing: true,
                seconds,
                at_ms,
                rate: 1.0,
            })
        };
        let mut heard = HeardAt::default();
        let start = 1_700_000_000_000.0;
        assert_eq!(heard.now(sent(8.0, 1_000.0), start), Some(8.0));
        assert_eq!(heard.now(sent(8.0, 1_000.0), start + 500.0), Some(8.5));
        assert_eq!(heard.now(sent(9.0, 2_000.0), start + 1_010.0), Some(9.0), "sent again");
        assert_eq!(heard.now(None, start + 1_100.0), None);
        assert_eq!(heard.now(sent(9.0, 2_000.0), start + 5_000.0), Some(9.0), "played again from there");
    }

    #[test]
    fn the_page_follows_until_it_is_stopped_here() {
        assert_eq!(follow(Follows::Ours, true, false), Follows::Theirs);
        assert_eq!(follow(Follows::Ours, true, true), Follows::Ours, "playing here already");
        assert_eq!(follow(Follows::Theirs, true, true), Follows::Theirs);
        assert_eq!(follow(Follows::Apart, true, false), Follows::Apart);
        assert_eq!(follow(Follows::Apart, false, false), Follows::Ours, "followed again the next time");
        assert_eq!(follow(Follows::Theirs, false, true), Follows::Ours);
    }
}

#[cfg(test)]
mod other_tests {
    use super::*;

    #[test]
    fn someone_elses_word_for_where_they_are_is_held_to_a_chart() {
        let other = Other {
            author: session::Author {
                person: session::PersonId(1),
                device: session::DeviceId(1),
            },
            name: "Ava Marsh (guest)".to_owned(),
            hue: 0,
            chart: ChartPresence {
                selected: ChartSelection::Bars { from: 2, to: u32::MAX },
                ..ChartPresence::default()
            },
        };
        assert_eq!(other.initials(), "AM");
        assert_eq!(
            other.selected(),
            Selected::Bars {
                from: 2,
                to: 2 + MOST_BARS
            }
        );
    }
}
