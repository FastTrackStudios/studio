//! The frame round every page: which pages the foot has in which mode, where
//! Back goes, where the FX page is, and what a device remembers of it. The
//! bars that show it are in `bars`; the pages reach it through [`Frame`].

use dioxus::prelude::*;
use effect_chains::BlockId;
use mixer::StripId;
use mixer_view_model::strips;
use project::ProjectState;

use crate::Touch;
use crate::icon::I;
use crate::sheet::Showing;

/// A page of the song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Play,
    /// The track panel.
    Tracks,
    Arrange,
    Inspector,
    Mix,
    Fx,
    /// Legacy destination, now the first page.
    Review,
    /// What to record on, and what was taken.
    Takes,
    Songs,
    Chart,
    Lyrics,
}

impl Page {
    pub(crate) fn destination(self) -> Self {
        if self == Self::Review { Self::Play } else { self }
    }

    /// As the foot says it.
    pub fn name(self) -> &'static str {
        match self {
            Page::Play | Page::Review => "Listen",
            Page::Tracks => "TCP",
            Page::Arrange => "Arrange",
            Page::Inspector => "Inspector",
            Page::Mix => "Mix",
            Page::Fx => "FX",
            Page::Takes => "Takes",
            Page::Songs => "Songs",
            Page::Chart => "Chart",
            Page::Lyrics => "Lyrics",
        }
    }

    pub(crate) fn icon(self) -> I {
        match self {
            Page::Play => I::Play,
            Page::Tracks => I::Tracks,
            Page::Arrange => I::Arrange,
            Page::Inspector => I::Inspector,
            Page::Mix => I::Mix,
            Page::Fx => I::Fx,
            Page::Review => I::Review,
            Page::Takes => I::Takes,
            Page::Songs => I::Songs,
            Page::Chart => I::Chart,
            Page::Lyrics => I::Lyrics,
        }
    }
}

/// What the song is open for: it decides the foot's pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Mix,
    Record,
    Live,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Mix, Mode::Record, Mode::Live];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Mix => "Mix",
            Mode::Record => "Record",
            Mode::Live => "Live",
        }
    }

    fn pages(self) -> &'static [Page] {
        match self {
            Mode::Mix => &[Page::Play, Page::Tracks, Page::Arrange, Page::Inspector, Page::Mix, Page::Fx],
            Mode::Record => &[Page::Play, Page::Tracks, Page::Takes],
            Mode::Live => &[Page::Play, Page::Songs, Page::Chart, Page::Lyrics, Page::Mix, Page::Fx],
        }
    }
}

/// Pages a host draws itself, each in a plain box that fills the room: no
/// padding, no scrolling and no handlers round it.
#[derive(Clone, PartialEq, Default)]
pub struct Slots {
    /// Optional host controls at the left of the page header.
    pub tools: Option<Element>,
    /// The host supplies the two views of its timeline.
    pub tracks: Option<Element>,
    pub arrange: Option<Element>,
    pub fx: Option<Element>,
    /// Listen with a comment field. Without a writer, show the stage player.
    pub review: Option<Element>,
    pub chart: Option<Element>,
    pub lyrics: Option<Element>,
    /// Over the mixer page, in its room: a card of the host's.
    pub over_mix: Option<Element>,
    /// Live's first page while a set is open: what it's run from.
    pub perform: Option<Element>,
    /// The recording gone through: its inputs and its passes.
    pub takes: Option<Element>,
    /// Under every page, over the bars: something to play from.
    pub keyboard: Option<Element>,
}

impl Slots {
    pub(crate) fn of(&self, page: Page) -> Option<Element> {
        match page {
            Page::Tracks => self.tracks.clone(),
            Page::Arrange => self.arrange.clone(),
            Page::Fx => self.fx.clone(),
            Page::Review => self.review.clone(),
            Page::Chart => self.chart.clone(),
            Page::Lyrics => self.lyrics.clone(),
            Page::Takes => self.takes.clone(),
            Page::Play | Page::Inspector | Page::Mix | Page::Songs => None,
        }
    }

    /// Whether there's a `page` to show, on a device that `records` or not.
    pub(crate) fn have(&self, page: Page, records: bool) -> bool {
        match page {
            Page::Review | Page::Chart | Page::Lyrics => self.of(page).is_some(),
            Page::Takes => records,
            _ => true,
        }
    }

    /// The foot's pages in `mode`.
    pub fn foot(&self, mode: Mode, records: bool) -> Vec<Page> {
        let pages = mode.pages().iter().copied();
        pages.filter(|page| self.have(*page, records)).collect()
    }

    /// The modes there are.
    pub fn modes(&self, records: bool) -> Vec<Mode> {
        Mode::ALL.into_iter().filter(|mode| records || *mode != Mode::Record).collect()
    }
}

/// What a device remembers of the frame, as one line of words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub mode: Mode,
    pub transport: bool,
    /// The song's sections, over the transport.
    pub progress: bool,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            mode: Mode::Mix,
            transport: true,
            progress: true,
        }
    }
}

impl Kept {
    /// What [`Kept::written`] wrote. Everything shows where it's cut off, or
    /// names a mode this app hasn't.
    pub fn read(line: &str) -> Kept {
        let says = |word: &str| line.split_whitespace().any(|each| each == word);
        let mode = Mode::ALL.into_iter().find(|mode| says(mode.name()));
        mode.map_or_else(Kept::default, |mode| Kept {
            mode,
            transport: says("transport"),
            progress: says("progress"),
        })
    }

    /// The mode the song is open in: another than the one kept where that
    /// can't be.
    pub(crate) fn mode(self, records: bool) -> Mode {
        match self.mode {
            Mode::Record if !records => Mode::Mix,
            mode => mode,
        }
    }

    pub fn written(self) -> String {
        let shown = [(self.transport, "transport"), (self.progress, "progress")];
        let words = shown.into_iter().filter(|(on, _)| *on).map(|(_, word)| word);
        std::iter::once(self.mode.name()).chain(words).collect::<Vec<_>>().join(" ")
    }
}

/// Where the FX page is: whose effects, and how far in.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxPlace {
    /// None only while the song has no track.
    pub strip: Option<StripId>,
    pub at: FxDepth,
    /// The strips chosen or worked on, the last first.
    pub used: Vec<StripId>,
}

/// So many of the strips used last are offered, beside the one shown.
pub(crate) const USED: usize = 5;

impl FxPlace {
    /// All of `strip`, from here.
    pub fn chosen(&self, strip: StripId) -> FxPlace {
        let mut place = FxPlace {
            strip: Some(strip),
            at: FxDepth::All,
            used: self.used.clone(),
        };
        place.uses(strip);
        place
    }

    /// `strip` is worked on.
    pub(crate) fn uses(&mut self, strip: StripId) {
        self.used.retain(|each| *each != strip);
        self.used.insert(0, strip);
        self.used.truncate(USED + 1);
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum FxDepth {
    /// Everything on the strip.
    #[default]
    All,
    Macro(String),
    Effect {
        block: BlockId,
        /// The macro it was opened from.
        from: Option<String>,
    },
}

impl FxDepth {
    /// One level out; none at the outermost.
    pub fn out(&self) -> Option<FxDepth> {
        match self {
            FxDepth::All => None,
            FxDepth::Effect { from: Some(from), .. } => Some(FxDepth::Macro(from.clone())),
            FxDepth::Macro(_) | FxDepth::Effect { from: None, .. } => Some(FxDepth::All),
        }
    }
}

/// `strip`, or the first there is when it's gone.
pub(crate) fn standing(project: &ProjectState, strip: Option<StripId>) -> Option<StripId> {
    match strip {
        Some(StripId::Track(track)) if project.tracks.get(track).is_none() => first(project),
        None => first(project),
        there => there,
    }
}

fn first(project: &ProjectState) -> Option<StripId> {
    project.tracks.all().first().map(|track| StripId::Track(track.id))
}

/// The strip `by` places after `strip` in the mixer, the master last, round
/// and round.
pub fn beside(project: &ProjectState, strip: StripId, by: isize) -> StripId {
    let shown = strips(project, None);
    let shown = shown.iter().filter(|strip| !strip.hidden_in_mixer).map(|strip| strip.id);
    let mut all: Vec<StripId> = shown.filter(|id| matches!(id, StripId::Track(_))).collect();
    all.push(StripId::MASTER);
    let at = all.iter().position(|each| *each == strip).unwrap_or(0);
    let to = (at as isize + by).rem_euclid(all.len() as isize);
    all[to as usize]
}

/// Where the frame is, for a host that keeps it (in context, above
/// [`crate::TouchSession`]): one drawn anew, for the next song or back from
/// another of the app's pages, goes on from there.
#[derive(Clone, Copy, PartialEq)]
pub struct Stay(pub(crate) Signal<Option<Left>>);

impl Stay {
    pub fn new() -> Stay {
        Stay(Signal::new(None))
    }
}

impl Default for Stay {
    fn default() -> Stay {
        Stay::new()
    }
}

/// Stable across renames and reordering, distinct across sets and computers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Song {
    Entry((String, u64)),
    Remote((String, u64)),
}

/// The page shown, and what the host asked for then.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Left {
    pub song: Song,
    pub asked: Page,
    pub page: Page,
    pub behind: Vec<Page>,
    pub kept: Kept,
    /// The song's own: another's effects are others.
    pub fx: FxPlace,
}

/// The frame, for whatever is drawn in it (in context).
#[derive(Clone, Copy, PartialEq)]
pub struct Frame {
    pub(crate) page: Signal<Page>,
    /// The pages Back goes to, the last first, from one that isn't the
    /// foot's or was opened from another.
    pub(crate) behind: Signal<Vec<Page>>,
    pub(crate) foot: Signal<Vec<Page>>,
    pub(crate) kept: Signal<Kept>,
    /// Whether a take can be made: not of a song on another computer.
    pub(crate) records: Memo<bool>,
    pub(crate) shows: Signal<Option<Showing>>,
    /// Where a finger along the song is, in seconds, or where it was sent
    /// and isn't yet.
    pub(crate) scrub: Signal<Option<f64>>,
    pub(crate) sent: Callback<f64>,
    /// The reference was heard here: from then on it and the tracks are
    /// compared by going back and forth.
    pub(crate) compared: Signal<bool>,
    pub(crate) stay: Option<Stay>,
    pub(crate) on_page: Callback<Page>,
    pub(crate) on_kept: Callback<Kept>,
    /// Where the FX page is: its own to read and write.
    pub fx: Signal<FxPlace>,
}

impl Frame {
    pub fn page(self) -> Page {
        (self.page)()
    }

    /// The active mode, including whether the connected host can record.
    pub fn mode(self) -> Mode {
        (self.kept)().mode((self.records)())
    }

    /// Whether the transport shows: always where a take is made or runs.
    pub(crate) fn has_transport(self, touch: Touch) -> bool {
        (self.kept)().transport || (touch.recording)() || self.page() == Page::Takes
    }

    /// Where a finger along the song has it, in seconds, or where it was sent
    /// and isn't yet: shown instead of the playhead.
    pub fn scrub(self) -> Option<f64> {
        (self.scrub)()
    }

    /// Where the song is shown to be.
    pub(crate) fn at(self, touch: Touch) -> f64 {
        self.scrub().unwrap_or_else(|| (touch.playhead)())
    }

    pub(crate) fn peek_at(self, touch: Touch) -> f64 {
        self.scrub.peek().unwrap_or(*touch.playhead.peek())
    }

    /// The song to these seconds; [`Frame::scrub`] is there at once. To a
    /// section's start is as a press on the section: the loop goes with it.
    pub fn seek(self, seconds: f64) {
        self.sent.call(seconds);
    }

    /// To `page`, as a press on it in the foot; FX pressed again shows all of
    /// the strip.
    pub fn go(mut self, page: Page) {
        let page = page.destination();
        let was = *self.page.peek();
        self.shows.set(None);
        if was == page {
            if page == Page::Fx {
                self.fx.write().at = FxDepth::All;
            }
            return;
        }
        if self.foot.peek().contains(&page) {
            self.behind.write().clear();
            self.show(page);
        } else {
            self.over(page);
        }
    }

    /// `page` over the one that shows: Back returns to it.
    pub(crate) fn over(mut self, page: Page) {
        let was = *self.page.peek();
        self.shows.set(None);
        if was == page {
            return;
        }
        let mut behind = self.behind.write();
        // One come back to by going on: what was opened from it is behind us.
        behind.push(was);
        if let Some(at) = behind.iter().position(|each| *each == page) {
            behind.truncate(at);
        }
        drop(behind);
        self.show(page);
    }

    /// The effects of `strip`; Back returns to the page this was pressed on.
    pub fn open_fx(mut self, strip: StripId) {
        let place = self.fx.peek().chosen(strip);
        self.fx.set(place);
        self.over(Page::Fx);
    }

    /// One level out. False from a page with nothing behind it: the song is
    /// left.
    pub(crate) fn out(mut self) -> bool {
        if self.shows.peek().is_some() {
            self.shows.set(None);
            return true;
        }
        let deep = (*self.page.peek() == Page::Fx).then(|| self.fx.peek().at.out()).flatten();
        if let Some(at) = deep {
            self.fx.write().at = at;
            return true;
        }
        let behind = self.behind.write().pop();
        if let Some(page) = behind {
            self.show(page);
        }
        behind.is_some()
    }

    /// Whether this page is over the foot's, not one of them.
    pub(crate) fn is_over(self) -> bool {
        !self.foot.peek().contains(&*self.page.peek())
    }

    pub(crate) fn keep(mut self, kept: Kept) {
        if *self.kept.peek() != kept {
            self.kept.set(kept);
            self.on_kept.call(kept);
        }
    }

    fn show(mut self, page: Page) {
        self.page.set(page);
        // Before the host hears of it: it may draw another frame.
        if let Some(Stay(mut stay)) = self.stay
            && let Some(left) = &mut *stay.write()
        {
            left.page = page;
            left.behind.clone_from(&self.behind.peek());
        }
        self.on_page.call(page);
    }

    /// Out of the song: the next one opens on what the host asks for.
    pub(crate) fn leave(self) {
        if let Some(Stay(mut stay)) = self.stay {
            stay.set(None);
        }
    }
}
