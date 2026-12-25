//! The charts open, each a tab of the window's strip. One is shown: its
//! state is the window's own ([`Keyflow::chart`], its document, its text).
//! The others are [`Parked`], each as it was left: its document stays, so
//! its undo does and other people's edits still arrive.

use chord_chart_view::view::editor_state::EditorState;
use dioxus::prelude::*;
use notation_view::gesture::Selected;
use project::Project as _;

use crate::actions::SpaceId;
use crate::chart::OpenChart;
use crate::live::{Live, Start};
use crate::state::{Entry, Keyflow, Opener};
use crate::supply::Opening;

/// What the chart on screen is remembered as, for this window.
const ON_SCREEN: &str = "on-screen";

/// A page loaded again (a reload, or a phone that had let it go) opens on
/// the chart it showed, once the library lists it. A chart opened first is
/// what is wanted instead.
pub(crate) fn use_chart_after_reload(keyflow: Keyflow) {
    let memory = use_hook(|| keyflow.supply.peek().as_ref().and_then(|supply| supply.memory.clone()));
    let mut wanted = use_signal({
        let memory = memory.clone();
        move || {
            memory
                .and_then(|memory| memory.0.get_here(ON_SCREEN))
                .filter(|from| !from.is_empty())
        }
    });
    // The library's first chart, where one is up from the start.
    let first = use_hook(|| keyflow.tabs.peek().shown);
    use_effect(move || {
        let Some(from) = wanted() else { return };
        let entry = keyflow.library.read().iter().find(|entry| entry.from == from).cloned();
        if keyflow.tabs.read().shown != first {
            wanted.set(None);
        } else if let Some(entry) = entry {
            wanted.set(None);
            keyflow.open(&entry);
        }
    });
    let shown = use_memo(move || match keyflow.space() {
        SpaceId::Chart => keyflow.chart.read().from.clone(),
        SpaceId::Home | SpaceId::Setlists => String::new(),
    });
    use_effect(move || {
        let shown = shown();
        if let Some(memory) = memory.as_ref().filter(|_| wanted.read().is_none()) {
            memory.0.set_here(ON_SCREEN, &shown);
        }
    });
}

/// Which tab: never used again once it's closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabId(u64);

/// An open chart that isn't the one shown.
#[derive(Clone)]
pub(crate) struct Parked {
    chart: OpenChart,
    live: Option<Live>,
    /// Why it has no document, when it should.
    without: Option<String>,
    /// The document's changes `chart` has been read at.
    seen: u64,
    last_page: chart::ChartPage,
    selected: Selected,
    /// Where playing starts again.
    resume: f64,
    editor: EditorState,
    agreed: String,
}

impl Parked {
    /// `entry` just opened, `live` its document, or why it has none.
    fn of(entry: &Entry, (live, without): (Option<Live>, Option<String>)) -> Parked {
        // Counted first: a change arriving meanwhile is read again.
        let seen = live.as_ref().map_or(0, Live::changed);
        let chart = entry.opened_on(live.as_ref());
        Parked {
            seen,
            live,
            without,
            last_page: chart.page().unwrap_or_default(),
            selected: Selected::Nothing,
            resume: 0.0,
            editor: EditorState::new(chart.text.clone()),
            agreed: chart.text.clone(),
            chart,
        }
    }

    /// What the window shows with no chart open.
    fn none() -> Parked {
        let nothing = Entry {
            title: "Untitled".to_owned(),
            from: String::new(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: false,
        };
        Parked::of(&nothing, (None, None))
    }
}

/// One tab: `parked` unless it's the one shown.
#[derive(Clone)]
pub(crate) struct Tab {
    id: TabId,
    parked: Option<Parked>,
}

/// The tabs, in the strip's order.
#[derive(Clone, Default)]
pub struct Tabs {
    all: Vec<Tab>,
    /// The one whose chart the window shows; none with no chart open.
    shown: Option<TabId>,
    next: u64,
}

impl Tabs {
    /// One chart open, or none.
    pub(crate) fn starting(open: bool) -> Tabs {
        let mut tabs = Tabs::default();
        if open {
            tabs.add();
        }
        tabs
    }

    /// A tab after the rest, shown.
    fn add(&mut self) {
        let id = TabId(self.next);
        self.next += 1;
        self.all.push(Tab { id, parked: None });
        self.shown = Some(id);
    }

    fn place(&self, id: TabId) -> Option<usize> {
        self.all.iter().position(|tab| tab.id == id)
    }
}

/// A tab as the strip draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub id: TabId,
    pub title: String,
    /// Whether its chart is the window's (Home may be over it).
    pub current: bool,
}

impl Keyflow {
    /// The open charts, as the strip shows them. A chart put in a set is
    /// copied there: with both open, the set's says which set it is in.
    #[must_use]
    pub fn open_tabs(&self) -> Vec<Shown> {
        let tabs = self.tabs.read();
        let mut shown: Vec<Shown> = tabs
            .all
            .iter()
            .map(|tab| {
                let title = match &tab.parked {
                    Some(parked) => parked.last_page.title.clone(),
                    None => self.last_page.read().title.clone(),
                };
                Shown {
                    id: tab.id,
                    title: if title.is_empty() { "Untitled".to_owned() } else { title },
                    current: tabs.shown == Some(tab.id),
                }
            })
            .collect();
        if let Some((of_set, set)) = self.tab_of_set()
            && let Some(at) = shown.iter().position(|tab| tab.id == of_set)
            && shown.iter().filter(|tab| tab.title == shown[at].title).count() > 1
        {
            shown[at].title = format!("{} ({set})", shown[at].title);
        }
        shown
    }

    /// The tab of the set's song open here, and the set's name.
    fn tab_of_set(&self) -> Option<(TabId, String)> {
        let sets = self.setlists()?;
        let up = sets.up.read();
        let up = up.as_ref()?;
        let name = crate::setlists::in_set(&sets.shelf.read(), &up.playing)?.name;
        Some((self.tab_at(&up.from)?, name))
    }

    /// The tab whose chart is kept at `from`.
    fn tab_at(self, from: &str) -> Option<TabId> {
        if from.is_empty() {
            return None;
        }
        let tabs = self.tabs.peek();
        tabs.all
            .iter()
            .find(|tab| {
                tab.parked
                    .as_ref()
                    .map_or_else(|| self.chart.peek().from == from, |parked| parked.chart.from == from)
            })
            .map(|tab| tab.id)
    }

    /// `entry` opened in a tab of its own, or shown when it's open already.
    /// A song listed but not read is read first, with Home saying so, and
    /// opened when it has come.
    pub fn open(self, entry: &Entry) {
        self.open_as(entry, Start::Kept);
    }

    /// `entry` opened, a new chart or one kept already.
    pub(crate) fn open_as(self, entry: &Entry, start: Start) {
        if matches!(*self.opening.peek(), Opening::Reading { .. }) {
            let mut wanted = self.wanted;
            wanted.set(Some(entry.clone()));
        }
        if let Some(open) = self.tab_at(&entry.from) {
            return self.show_tab(open);
        }
        if entry.unread {
            return self.read_to_open(entry.clone());
        }
        self.park();
        let live = Opener::open(self.opener.peek().as_ref(), entry, start);
        let mut tabs = self.tabs;
        tabs.write().add();
        self.take_up(Parked::of(entry, live));
    }

    /// The tab shown; none with no chart open.
    pub(crate) fn shown_tab(self) -> Option<TabId> {
        self.tabs.peek().shown
    }

    /// Tab `id`'s chart shown, as it was left.
    pub fn show_tab(mut self, id: TabId) {
        if self.tabs.peek().shown == Some(id) {
            return self.go(SpaceId::Chart);
        }
        if self.tabs.peek().place(id).is_none() {
            return;
        }
        self.park();
        let mut tabs = self.tabs;
        let parked = {
            let mut tabs = tabs.write();
            tabs.shown = Some(id);
            let at = tabs.place(id);
            at.and_then(|at| tabs.all[at].parked.take())
        };
        if let Some(parked) = parked {
            self.take_up(parked);
        }
    }

    /// The tab `by` places after the one shown, round the ends; from Home,
    /// the one it was left on.
    pub(crate) fn step_tab(mut self, by: isize) {
        let next = {
            let tabs = self.tabs.peek();
            let Some(at) = tabs.shown.and_then(|id| tabs.place(id)) else {
                return;
            };
            let count = isize::try_from(tabs.all.len()).unwrap_or(isize::MAX);
            let to = (isize::try_from(at).unwrap_or(0) + by).rem_euclid(count);
            tabs.all[usize::try_from(to).unwrap_or(0)].id
        };
        if self.space() != SpaceId::Chart {
            self.go(SpaceId::Chart);
        } else {
            self.show_tab(next);
        }
    }

    /// The tab shown closed (the close key). What it couldn't do, said.
    pub(crate) fn close_shown(self) -> Option<String> {
        if self.space() != SpaceId::Chart {
            return Some("Home stays open: go to a chart to close it".to_owned());
        }
        // Read first: closing writes the tabs.
        let shown = self.tabs.peek().shown;
        match shown {
            Some(id) => {
                self.close_tab(id);
                None
            }
            None => Some("No chart is open".to_owned()),
        }
    }

    /// Tab `id` closed: what was typed in it is kept, its document let go.
    /// The one after it is shown (else the one before), or Home with none left.
    pub fn close_tab(mut self, id: TabId) {
        let Some(at) = self.tabs.peek().place(id) else { return };
        let mut tabs = self.tabs;
        if self.tabs.peek().shown != Some(id) {
            let closed = tabs.write().all.remove(at);
            if let Some(parked) = closed.parked {
                self.list(&parked.chart);
                self.left_untouched(&parked.chart.from);
            }
            return;
        }
        self.settle_down();
        self.list(&self.chart.peek().clone());
        self.left_untouched(&self.chart.peek().from);
        let next = {
            let mut tabs = tabs.write();
            tabs.all.remove(at);
            let next = at.min(tabs.all.len().saturating_sub(1));
            let next = tabs
                .all
                .get_mut(next)
                .and_then(|tab| tab.parked.take().map(|parked| (tab.id, parked)));
            tabs.shown = next.as_ref().map(|(id, _)| *id);
            next
        };
        let space = self.space();
        match next {
            Some((_, parked)) => {
                self.take_up(parked);
                self.go(space);
            }
            None => {
                self.take_up(Parked::none());
                self.go(SpaceId::Home);
            }
        }
    }

    /// Every open chart as it is now, what's typed in the one shown in it.
    #[must_use]
    pub fn open_charts(self) -> Vec<OpenChart> {
        self.flush_typed();
        let tabs = self.tabs.peek();
        let charts = tabs.all.iter().map(|tab| match &tab.parked {
            Some(parked) => parked.chart.clone(),
            None => self.chart.peek().clone(),
        });
        charts.collect()
    }

    /// The open chart kept at `from` closed, if one is.
    pub fn close_at(self, from: &str) {
        if let Some(id) = self.tab_at(from) {
            self.close_tab(id);
        }
    }

    /// The chart shown left as it should be found: the typing made its own,
    /// its undo step ended, the playing stopped.
    fn settle_down(self) {
        self.flush_typed();
        self.stop_typing();
        if *self.playhead.peek() >= 0.0 {
            // Silent already: nothing to say of it.
            let _ = self.stop();
        }
    }

    /// The chart shown put away in its tab.
    fn park(self) {
        self.settle_down();
        let parked = Parked {
            chart: self.chart.peek().clone(),
            live: self.live.peek().clone(),
            without: self.without.peek().clone(),
            seen: *self.seen.peek(),
            last_page: self.last_page.peek().clone(),
            selected: self.page.peek().selected,
            resume: *self.resume.peek(),
            editor: self.editor.peek().clone(),
            agreed: self.agreed.peek().clone(),
        };
        self.list(&parked.chart);
        let mut tabs = self.tabs;
        let mut tabs = tabs.write();
        if let Some(at) = tabs.shown.and_then(|id| tabs.place(id)) {
            tabs.all[at].parked = Some(parked);
        }
    }

    /// `parked` made the window's own chart, on the chart space.
    fn take_up(mut self, parked: Parked) {
        let Parked {
            chart,
            live,
            without,
            seen,
            last_page,
            selected,
            resume,
            editor,
            agreed,
        } = parked;
        self.seen.set(seen);
        self.live.set(live);
        self.without.set(without);
        self.others.set(Vec::new());
        self.chart.set(chart);
        self.touch.write().placed = false;
        *self.charts_opened.write() += 1;
        self.typed.set(None);
        self.editor.set(editor);
        self.agreed.set(agreed);
        // Changed by someone else while it was parked: the text has it too.
        self.text_follows();
        self.tempo_mark.set(crate::state::tempo_counted(&last_page));
        self.last_page.set(last_page);
        self.resume.set(resume);
        self.bare.set(true);
        self.select(selected);
        self.heard_later();
        self.go(SpaceId::Chart);
        // The text's keys were for the chart it showed.
        self.page_takes_keys();
    }

    /// The library's entry for `chart` given it as it is now: opened again
    /// (or its bars dropped in as a snippet) it's this, not what was read
    /// when the window opened. One read when it's opened is left to that.
    fn list(self, chart: &OpenChart) {
        let mut library = self.library;
        let at = library.peek().iter().position(|entry| {
            !chart.from.is_empty() && entry.from == chart.from && !entry.unread && (entry.text != chart.text || entry.song != chart.song)
        });
        if let Some(at) = at {
            let mut library = library.write();
            library[at].text.clone_from(&chart.text);
            library[at].song.clone_from(&chart.song);
        }
    }

    /// The document of the open chart kept at `from`, shown or parked.
    #[must_use]
    pub fn live_of(self, from: &str) -> Option<Live> {
        let id = self.tab_at(from)?;
        let tabs = self.tabs.peek();
        match &tabs.all[tabs.place(id)?].parked {
            Some(parked) => parked.live.clone(),
            None => self.live.peek().clone(),
        }
    }

    /// Whether the chart kept at `from` is open, shown or parked.
    #[must_use]
    pub fn is_open(self, from: &str) -> bool {
        self.tab_at(from).is_some()
    }

    /// The open chart kept at `from` is kept at `to` from now on.
    pub fn moved(self, from: &str, to: &str) {
        self.carry_marks(from, to);
        self.carry_unread(from, to);
        let mut practices = self.practices;
        let practised = practices.write().remove(from);
        if let Some(now) = practised {
            practices.write().insert(to.to_owned(), now);
        }
        // Its document goes along, with its history.
        if let Some(live) = self.live_of(from)
            && !live.keep_at(to)
        {
            tracing::warn!(keyflow.path = to, "keyflow: another document is open where the chart moved to");
        }
        let Some(id) = self.tab_at(from) else { return };
        let (mut tabs, mut chart) = (self.tabs, self.chart);
        let mut tabs = tabs.write();
        let at = tabs.place(id);
        match at.and_then(|at| tabs.all[at].parked.as_mut()) {
            Some(parked) => to.clone_into(&mut parked.chart.from),
            None => to.clone_into(&mut chart.write().from),
        }
    }

    /// The parked charts read again where someone else has changed them, and
    /// kept when this window keeps them. Called at the screen's pace.
    pub fn follow_parked(self) {
        let changed: Vec<usize> = {
            let tabs = self.tabs.peek();
            let behind = |tab: &Tab| {
                tab.parked
                    .as_ref()
                    .is_some_and(|parked| parked.live.as_ref().is_some_and(|live| live.changed() != parked.seen))
            };
            tabs.all
                .iter()
                .enumerate()
                .filter(|(_, tab)| behind(tab))
                .map(|(at, _)| at)
                .collect()
        };
        for at in changed {
            let mut tabs = self.tabs;
            let keep = {
                let mut tabs = tabs.write();
                let Some(parked) = tabs.all[at].parked.as_mut() else { continue };
                let Some(live) = parked.live.clone() else { continue };
                let before = parked.chart.revision;
                parked.seen = live.changed();
                parked.chart.follow(&live.project.latest().project);
                if let Ok(page) = parked.chart.page() {
                    parked.last_page = page;
                }
                (live.keeper.owed() || (parked.chart.revision != before && live.keeper.is_here())).then(|| parked.chart.clone())
            };
            if let Some((saved, chart)) = self.saved.zip(keep) {
                saved.call(chart);
            }
        }
    }
}
