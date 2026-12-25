//! The setlists in Keyflow: Studio's own pages (`launcher-view`), the ones
//! every app shows. A song pressed there opens its Session project here, on
//! its chart, and the set's next and previous song go from one project to
//! the next. What a set holds and how it's changed is `launcher-model`'s;
//! reading and keeping it is the app's ([`Setlists`], in its supply).

use std::rc::Rc;

use app_frame::look::{DIM, INK, RIM};
use dioxus::prelude::*;
use launcher_model::editing::{self, Open, Playing, Shelf};
use launcher_model::navigation::{App, Opened, Place, Where};
use launcher_model::{Does, Launcher, RunningOrder};
use launcher_view::editing::{Change, Chart, Charts, Editing, OnlyHere, SignIn};
use launcher_view::theme::KEYFLOW as LOOK;
use launcher_view::{I, Icon, LauncherPage};
use setlist::{SetlistId, Transition};

use crate::actions::{Action, SpaceId};
use crate::notes::OpeningSong;
use crate::parts::ACCENT_TEXT;
use crate::state::{Entry, Keyflow};
use crate::supply::{Opening, Supply};
use crate::tabs::TabId;

/// The project a song of a set opens, as an entry to open (read then, or
/// already). Refused: why.
pub type Finds = dyn Fn(&Open) -> Result<Entry, String>;

/// Finds a song's project (the app's).
#[derive(Clone)]
pub struct Projects(pub Rc<Finds>);

impl PartialEq for Projects {
    fn eq(&self, other: &Projects) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The set's song open here, and the project it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Up {
    pub playing: Playing,
    /// Where its entry is from.
    pub from: String,
    /// The song before it ran on into it: it plays once it's shown.
    pub plays: bool,
}

/// A set's song on its way: it's up once its chart is open.
#[derive(Debug, Clone, PartialEq)]
pub struct Coming {
    from: String,
    playing: Option<Playing>,
    /// The set's song before it, closed then.
    leaves: Option<TabId>,
    plays: bool,
}

/// The setlists as the app has them: it reads and keeps them, the pages
/// show them.
#[derive(Clone, PartialEq)]
pub struct Setlists {
    /// What the setlists' page lists.
    pub home: Signal<Launcher>,
    pub shelf: Signal<Shelf>,
    /// Where in them the window is.
    pub at: Signal<Where>,
    /// The running order of the set shown.
    pub order: Signal<Option<RunningOrder>>,
    /// The song open here from a set.
    pub up: Signal<Option<Up>>,
    /// The song being opened: read first, it comes later than it's asked for.
    pub coming: Signal<Option<Coming>>,
    /// Changes the setlists, and keeps them; none: they're only looked at.
    pub act: Option<Callback<Change>>,
    /// Makes a project from a copy of a chart that's no song yet, and puts
    /// it in the set; none: charts here are songs already.
    pub add_chart: Option<Callback<(SetlistId, Entry)>>,
    /// Reads this set's running order into `order`.
    pub show: Callback<SetlistId>,
    pub projects: Projects,
    /// Reads a project it found, when the library's own reader doesn't.
    pub read: Option<crate::supply::Reader>,
    /// Nobody is signed in: signs in, so there are setlists.
    pub sign_in: Option<Callback<()>>,
    /// They are on this device and nowhere else: how they're kept, and a copy to take away.
    pub only_here: Option<OnlyHere>,
}

/// An account's setlists, beside this device's own.
#[derive(Clone, PartialEq)]
pub struct AccountSets {
    /// What the page calls them.
    pub name: String,
    pub sets: Setlists,
    /// They are the ones shown, not the device's.
    pub shown: Signal<bool>,
}

/// Where Keyflow's setlists start: all of them.
#[must_use]
pub fn start() -> Where {
    Where {
        app: App::Keyflow,
        ..Where::at(Place::Setlists)
    }
}

/// Where the open song is in its set: its place among the songs, how many
/// there are, and the set's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InSet {
    pub setlist: SetlistId,
    pub name: String,
    pub place: usize,
    pub songs: usize,
    pub before: bool,
    pub after: bool,
    /// The key the set plays it in, when it says one.
    pub key: Option<String>,
}

/// `playing` in `shelf`; none when it was taken out since.
#[must_use]
pub fn in_set(shelf: &Shelf, playing: &Playing) -> Option<InSet> {
    let set = shelf.setlists.get(&playing.setlist)?;
    let songs: Vec<_> = set.entries.iter().filter(|entry| entry.song().is_some()).collect();
    let at = songs.iter().position(|entry| entry.id == playing.entry)?;
    Some(InSet {
        setlist: set.id.clone(),
        name: set.name.clone(),
        place: at + 1,
        songs: songs.len(),
        before: editing::step(shelf, playing, -1).is_some(),
        after: editing::step(shelf, playing, 1).is_some(),
        key: editing::open_entry(shelf, playing).and_then(|open| Some(editing::key_name(open.key?))),
    })
}

/// Those of `supply`, this device's first.
fn every(supply: Option<&Supply>) -> Vec<Setlists> {
    let own = supply.and_then(|supply| supply.sets.clone());
    let account = supply
        .and_then(|supply| supply.account_sets.as_ref())
        .map(|account| account.sets.clone());
    own.into_iter().chain(account).collect()
}

/// The one of `supply`'s the page has: the account's when they are `chosen`, or the only ones.
fn shown(supply: &Supply, chosen: impl Fn(&AccountSets) -> bool) -> Option<Setlists> {
    let account = supply.account_sets.as_ref();
    let account = account.filter(|account| supply.sets.is_none() || chosen(account));
    account.map(|account| account.sets.clone()).or_else(|| supply.sets.clone())
}

impl Keyflow {
    /// The setlists the page shows, where the app has any.
    #[must_use]
    pub fn setlists(&self) -> Option<Setlists> {
        let supply = self.supply.peek();
        shown(supply.as_ref()?, |account| *account.shown.peek())
    }

    /// Whether there is a page of setlists.
    pub(crate) fn has_sets(&self) -> bool {
        let supply = self.supply.read();
        supply
            .as_ref()
            .is_some_and(|supply| supply.sets.is_some() || supply.account_sets.is_some())
    }

    /// This device's setlists and an account's, those there are.
    fn every_sets(&self) -> Vec<Setlists> {
        every(self.supply.read().as_ref())
    }

    /// The page given `sets` to show, of the two it may have.
    fn show_sets(&self, sets: &Setlists) {
        let account = self.supply.peek().as_ref().and_then(|supply| supply.account_sets.clone());
        if let Some(mut account) = account {
            account.shown.set(account.sets == *sets);
        }
    }

    /// The setlists the open song, or the one on its way, was opened from,
    /// whichever the page shows since; else those it shows.
    fn playing_sets(&self) -> Option<Setlists> {
        let every = every(self.supply.peek().as_ref());
        let from = self.chart.peek().from.clone();
        let coming = every.iter().find(|sets| sets.coming.peek().is_some());
        let up = || every.iter().find(|sets| sets.up.peek().as_ref().is_some_and(|up| up.from == from));
        coming.or_else(up).cloned().or_else(|| self.setlists())
    }

    /// Where the chart shown is in the set it was opened from; none when
    /// another chart is shown.
    #[must_use]
    pub fn in_set(&self) -> Option<InSet> {
        let from = self.chart.read().from.clone();
        self.every_sets().iter().find_map(|sets| {
            let up = sets.up.read();
            let up = up.as_ref().filter(|up| up.from == from)?;
            in_set(&sets.shelf.read(), &up.playing)
        })
    }

    /// The set's song `by` places on opened, from the one on its way when one
    /// is; one that isn't here is gone past. What it couldn't do, said.
    pub(crate) fn step_song(self, by: isize) -> Option<String> {
        let nothing = || Some("No setlist is open".to_owned());
        let Some(sets) = self.playing_sets() else { return nothing() };
        let coming = sets.coming.peek().as_ref().and_then(|coming| coming.playing.clone());
        let Some(mut at) = coming.or_else(|| Some(sets.up.peek().as_ref()?.playing.clone())) else {
            return nothing();
        };
        let mut missing = None;
        loop {
            let next = editing::step(&sets.shelf.peek(), &at, by);
            let Some(open) = next else {
                let end = if by > 0 { "That's the last song" } else { "That's the first song" };
                return missing.or_else(|| Some(end.to_owned()));
            };
            match (self.open_project(&sets, &open), open.playing) {
                (Ok(()), _) => return missing,
                (Err(why), Some(playing)) => {
                    missing.get_or_insert(why);
                    at = playing;
                }
                (Err(why), None) => return Some(why),
            }
        }
    }

    /// A set's song opened: its project, on its chart. The set's song shown
    /// before it gives up its tab, once this one is up.
    ///
    /// # Errors
    ///
    /// It has no project, or it can't be found, in words.
    pub fn open_project(self, sets: &Setlists, open: &Open) -> Result<(), String> {
        let found = (sets.projects.0)(open)?;
        // One of the window's own charts is as the window has it now.
        let own = self.library.peek().iter().find(|entry| entry.from == found.from).cloned();
        let entry = own.unwrap_or(found);
        let shown = self.shown_tab();
        let leaves = sets
            .up
            .peek()
            .as_ref()
            .filter(|up| up.from != entry.from && up.from == self.chart.peek().from)
            .and(shown);
        let mut coming = sets.coming;
        coming.set(Some(Coming {
            from: entry.from.clone(),
            playing: open.playing.clone(),
            leaves,
            plays: false,
        }));
        self.open(&entry);
        self.arrived(sets);
        Ok(())
    }

    /// The song on its way is the set's song now, if its chart is open.
    fn arrived(self, sets: &Setlists) {
        let (mut coming, mut up) = (sets.coming, sets.up);
        let here = coming.peek().as_ref().is_some_and(|coming| coming.from == self.chart.peek().from);
        let Some(now) = here.then(|| coming.take()).flatten() else { return };
        up.set(now.playing.map(|playing| Up {
            playing,
            from: now.from,
            plays: now.plays,
        }));
        if let Some(tab) = now.leaves {
            self.close_tab(tab);
        }
    }

    /// The set's song has played to its end (`at`) and runs on into the next:
    /// that one opened, to play from its start. Whether it does; one that
    /// stops there, or a loop, is left alone.
    pub(crate) fn runs_on(self, at: f64) -> bool {
        let ends = *self.ends.peek();
        if ends <= 0.0 || at < ends || self.practice_now().looped.is_some() {
            return false;
        }
        let Some(sets) = self.playing_sets() else { return false };
        let up = sets.up.peek().clone().filter(|up| up.from == self.chart.peek().from);
        let runs = up.is_some_and(|up| {
            let shelf = sets.shelf.peek();
            let entry = shelf.setlists.get(&up.playing.setlist).and_then(|set| set.entry(up.playing.entry));
            entry.is_some_and(|entry| entry.transition == Transition::Segue) && editing::step(&shelf, &up.playing, 1).is_some()
        });
        if !runs {
            return false;
        }
        self.stop();
        let mut resume = self.resume;
        resume.set(0.0);
        if let Some(why) = self.step_song(1) {
            let mut note = self.note;
            note.set(Some(why));
        }
        // Read first, it's still on its way; else it's up already.
        let (mut coming, mut up) = (sets.coming, sets.up);
        if let Some(coming) = coming.write().as_mut() {
            coming.plays = true;
        } else if let Some(up) = up.write().as_mut().filter(|up| up.from == self.chart.peek().from) {
            up.plays = true;
        }
        true
    }

    /// The song the one before ran on into, played once it's shown and heard
    /// as it is. Another chart opened meanwhile, it waits to be started.
    pub(crate) fn play_run_on(self) {
        let Some(mut up) = self.playing_sets().map(|sets| sets.up) else {
            return;
        };
        if !up.peek().as_ref().is_some_and(|up| up.plays) {
            return;
        }
        let mut here = false;
        if let Some(up) = up.write().as_mut() {
            up.plays = false;
            here = up.from == self.chart.peek().from;
        }
        if here {
            self.play_from(0.0);
        }
    }

    /// `from` is opened now: a set's song on its way that isn't it, isn't.
    pub(crate) fn only_coming(self, from: &str) {
        for mut sets in every(self.supply.peek().as_ref()) {
            let other = sets.coming.peek().as_ref().is_some_and(|coming| coming.from != from);
            if other {
                sets.coming.set(None);
            }
        }
    }

    /// The song on its way couldn't be read: the set stays where it is.
    pub(crate) fn not_coming(self) {
        for mut sets in every(self.supply.peek().as_ref()) {
            if sets.coming.peek().is_some() {
                sets.coming.set(None);
            }
        }
    }
}

/// A set's song up once its chart is.
pub(crate) fn use_arriving(keyflow: Keyflow) {
    use_effect(move || {
        let _opened = keyflow.chart.read().from.clone();
        for sets in every(keyflow.supply.peek().as_ref()) {
            keyflow.arrived(&sets);
        }
    });
}

/// The setlists' pages, the window's whole centre.
#[component]
pub fn SetlistsPage() -> Element {
    let keyflow: Keyflow = use_context();
    let supply = keyflow.supply.read();
    let Some(supply) = supply.as_ref() else { return rsx! {} };
    let Some(sets) = shown(supply, |account| (account.shown)()) else {
        return rsx! {};
    };
    // Two lists: which of them, chosen above the list; a page narrow enough to be a set alone has it no more.
    let both = supply.sets.as_ref().and(supply.account_sets.clone());
    let which = both.as_ref().is_some_and(|account| (account.shown)());
    let wide = keyflow.viewport.read().is_none_or(|(width, _)| width >= WIDE);
    let choose = both.filter(|_| wide || *sets.at.read() == start());
    rsx! {
        div { style: "position:absolute; inset:0; display:flex; flex-direction:column;",
            div { class: "kf-sets-said", style: "flex:none; background:{LOOK.desk};",
                style { ".kf-sets-said > [data-made-here] {{ margin:12px 16px 0; }}" }
                crate::made_here::MadeHereNote { later: true }
            }
            if let Some(account) = choose {
                Whose { account }
            }
            div { style: "position:relative; flex:1 1 0; min-height:0;",
                // The page holds the lists it was drawn with: another one for the others.
                for sets in [sets] {
                    Pages { key: "{which}", sets }
                }
            }
        }
    }
}

/// The page has the list beside a set from this width, logical px.
const WIDE: f64 = 700.0;

/// Whose setlists the page lists: this device's, or the account's.
#[component]
fn Whose(account: AccountSets) -> Element {
    let keyflow: Keyflow = use_context();
    let mut shown = account.shown;
    let one = |theirs: bool, name: String| {
        let on = shown() == theirs;
        let (ground, ink) = if on { (LOOK.surface_2, INK) } else { ("transparent", DIM) };
        rsx! {
            button {
                "data-setlists-of": if theirs { "account" } else { "device" },
                "aria-pressed": "{on}",
                style: "flex:1 1 0; min-width:0; height:40px; display:flex; align-items:center; justify-content:center; box-sizing:border-box; padding:0 16px; border:none; border-radius:20px; background:{ground}; color:{ink}; font-size:14px; font-weight:600; white-space:nowrap; cursor:pointer;",
                onclick: move |_| {
                    shown.set(theirs);
                    keyflow.page_takes_keys();
                },
                "{name}"
            }
        }
    };
    rsx! {
        div { style: "flex:0 0 auto; display:flex; padding:12px 16px; background:{LOOK.desk};",
            div { style: "display:flex; flex:1 1 auto; max-width:360px; padding:2px; border-radius:22px; border:1px solid {LOOK.rule}; background:{LOOK.surface};",
                {one(false, "This device".to_owned())}
                {one(true, account.name.clone())}
            }
        }
    }
}

/// The charts of `keyflow`'s that are files of their own (`.kf`).
fn loose_charts(keyflow: Keyflow) -> Memo<Vec<Chart>> {
    Memo::new(move || {
        let library = keyflow.library.read();
        let loose = library.iter().filter(|entry| !entry.snippet && entry.from.ends_with(".kf"));
        loose
            .map(|entry| Chart {
                key: entry.from.clone(),
                title: entry.title.clone(),
            })
            .collect()
    })
}

#[component]
fn Pages(sets: Setlists) -> Element {
    let keyflow: Keyflow = use_context();
    let (session, song) = (use_signal(|| None), use_signal(|| None));
    let width = use_memo(move || keyflow.viewport.read().map_or(1280.0, |(width, _)| width));
    let mut said = keyflow.said;
    use_hook(|| {
        if let Some(sign_in) = sets.sign_in {
            provide_context(SignIn(sign_in));
        }
        if let Some(only_here) = sets.only_here {
            provide_context(only_here);
        }
        if let Some(act) = sets.act {
            provide_context(Editing {
                shelf: sets.shelf.into(),
                act,
            });
        }
        if let Some(add) = sets.add_chart {
            let listed = loose_charts(keyflow);
            provide_context(Charts {
                listed: listed.into(),
                add: Callback::new(move |(set, chart): (SetlistId, Chart)| {
                    let entry = keyflow.library.peek().iter().find(|entry| entry.from == chart.key).cloned();
                    if let Some(entry) = entry {
                        add.call((set, entry));
                    }
                }),
            });
        }
    });
    let does = {
        let sets = sets.clone();
        move |does: Does| match does {
            Does::Go(next) => go(&sets, next),
            Does::OpenSong { setlist, entry } => {
                let open = editing::open_entry(&sets.shelf.peek(), &Playing { setlist, entry });
                let opened = match open {
                    Some(open) => keyflow.open_project(&sets, &open),
                    None => Err("That song isn't in the library".to_owned()),
                };
                said.set(opened.err());
            }
            // Session's: its recent projects, its own playing of a set.
            _ => {}
        }
    };
    rsx! {
        div { "data-setlists": "", style: "position:absolute; inset:0; display:flex;",
            // A letter typed in a set's fields is its own, never a note.
            onkeydown: move |event| {
                let held = event.modifiers();
                if !(held.ctrl() || held.meta() || held.alt()) {
                    event.stop_propagation();
                }
            },
            // What was pressed may be gone with its page or sheet, the keyboard with it: the
            // window has it after any press but one in a field, which keeps its own.
            onclick: move |_| keyflow.page_takes_keys(),
            LauncherPage {
                home: sets.home,
                at: sets.at,
                order: sets.order,
                session,
                song,
                width,
                page: rsx! {},
                on_does: does,
                foot: false,
                places: false,
            }
            Refused {}
        }
    }
}

/// What a press here refused, or the song being opened: the chart's status
/// line isn't under these pages.
#[component]
fn Refused() -> Element {
    let keyflow: Keyflow = use_context();
    let said = keyflow.said.read().clone();
    let opening = keyflow.opening.read().said();
    if said.is_none() && opening.is_none() {
        return rsx! {};
    }
    let (mut close_said, mut close_opening) = (keyflow.said, keyflow.opening);
    rsx! {
        div { "data-setlists-said": "", style: "position:absolute; left:0; right:0; bottom:12px; z-index:5; display:flex; justify-content:center; padding:0 12px; pointer-events:none;",
            if let Some(said) = said {
                div {
                    role: "status",
                    style: "pointer-events:auto; max-width:560px; min-height:44px; box-sizing:border-box; display:flex; align-items:center; padding:10px 16px; border-radius:10px; border:1px solid {RIM}; background:#1D1E22; color:{INK}; font-size:14px; line-height:1.35; cursor:pointer;",
                    onclick: move |_| {
                        close_said.set(None);
                        if matches!(*close_opening.peek(), Opening::Failed { .. }) {
                            close_opening.set(Opening::Idle);
                        }
                    },
                    "{said}"
                }
            } else {
                div { style: "pointer-events:auto; max-width:560px; flex:1 1 auto; font-size:14px;", OpeningSong {} }
            }
        }
    }
}

/// The setlists' pages gone to `next`, its set read.
pub fn go(sets: &Setlists, next: Where) {
    let shown = |at: &Where| match at.top() {
        Some(Opened::Setlist(id)) => Some(id.clone()),
        _ => None,
    };
    let next = next.within(App::Keyflow);
    let (was, now) = (shown(&sets.at.peek()), shown(&next));
    let (mut at, mut order) = (sets.at, sets.order);
    if was != now {
        order.set(None);
    }
    at.set(next);
    if let Some(id) = now.filter(|id| was.as_ref() != Some(id)) {
        sets.show.call(id);
    }
}

/// Which song of its set the chart is, and the way to the next and the one
/// before; pressed between them, the set. `touch`: a finger's size.
#[component]
pub fn SetStrip(#[props(default)] touch: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let Some(here) = keyflow.in_set() else { return rsx! {} };
    let (side, ink) = if touch { (44.0, "var(--as-text)") } else { (24.0, ACCENT_TEXT) };
    let setlist = here.setlist.clone();
    let to_the_set = move |_| {
        if let Some(sets) = keyflow.playing_sets() {
            keyflow.show_sets(&sets);
            go(&sets, start().push(Opened::Setlist(setlist.clone())));
            keyflow.run(Action::Space(SpaceId::Setlists));
        }
    };
    let step = |action: Action, icon: I, on: bool| {
        let (mark, opacity) = (action.id(), if on { 1.0 } else { 0.3 });
        rsx! {
            div {
                "data-set-step": "{mark}",
                role: "button",
                title: action.tip(&action.label()),
                "aria-label": action.label(),
                "aria-disabled": if on { "false" } else { "true" },
                style: "flex:none; width:{side}px; height:{side}px; display:flex; align-items:center; justify-content:center; color:{ink}; opacity:{opacity}; cursor:pointer; touch-action:manipulation;",
                onclick: move |event| {
                    event.stop_propagation();
                    if on {
                        keyflow.run(action);
                    }
                },
                Icon { name: icon, size: if touch { 20 } else { 14 } }
            }
        }
    };
    let name_size = if touch { 14 } else { 12 };
    rsx! {
        div { "data-set-strip": "{here.place}/{here.songs}", style: "flex:none; display:flex; align-items:center; min-width:0; max-width:100%;",
            {step(Action::PreviousSong, I::ChevLeft, here.before)}
            div {
                "data-set-name": "{here.setlist.0}",
                role: "button",
                style: "flex:1 1 auto; min-width:0; display:flex; align-items:center; justify-content:center; gap:6px; height:{side}px; font-size:{name_size}px; white-space:nowrap; cursor:pointer;",
                onclick: to_the_set,
                span { style: "min-width:0; overflow:hidden; text-overflow:ellipsis; font-weight:600;", "{here.name}" }
                span { style: "opacity:0.65; font-variant-numeric:tabular-nums;", "{here.place} / {here.songs}" }
                if let Some(key) = &here.key {
                    span { "data-set-plays-in": "{key}", style: "flex:none; font-weight:600;", "Set: {key}" }
                }
            }
            {step(Action::NextSong, I::ChevRight, here.after)}
        }
    }
}
