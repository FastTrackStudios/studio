//! Session under a thumb: its pages on a phone and a tablet, for playing a
//! set, mixing, moving through the arrangement and recording.
//!
//! The host fills a [`Touch`] (what is shown, and where an edit goes) and
//! draws [`TouchSession`], which has the pages, the bars round them and the
//! way between them; pages of the host's own go in its [`Slots`], and reach
//! the frame through [`Frame`]. The rules are plain functions beside each
//! page: [`play`] (where the song is, what a press of the transport does),
//! [`mix`] (which strips show, what a drag does to one), [`arrange`] and
//! [`record`].

#![forbid(unsafe_code)]

pub mod arrange;
pub mod bars;
pub mod effect;
pub mod far;
mod font;
pub mod frame;
mod heard;
pub mod icon;
pub mod live;
pub mod mix;
pub mod places;
pub mod play;
pub mod record;
mod sheet;
mod slide;
pub mod strip;
pub mod undo;
pub mod upright;

use dioxus::prelude::*;
use mixer::{Levels, StripId};
use project::ProjectState;
use timeline_view_model::Edit;

pub use effect::Effects;
pub use far::{Closed, Far};
use frame::Left;
pub use frame::{Frame, FxDepth, FxPlace, Kept, Mode, Page, Slots, Stay};
pub use heard::Heard;
use icon::{I, Icon};
pub use live::{Feeds, Live};
pub use mix_wave::Shapes;
use sheet::Sheets;
use strip::Fx;

const STYLE: &str = include_str!("../assets/touch.css");

/// The pages' look, and their letters.
#[component]
fn Look() -> Element {
    rsx! {
        style { {font::face()} }
        style { {STYLE} }
    }
}

/// A song of the set, as the list of them says it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetSong {
    /// The set and this occurrence of the song within it.
    pub entry: (String, u64),
    pub title: String,
    pub key: String,
    /// Its cover's colour as a hue, 0 to 359: the ground glows in it.
    pub hue: u32,
}

/// What the pages show and where a press goes: the host's, shared down.
#[derive(Clone, Copy)]
pub struct Touch {
    pub project: ReadSignal<ProjectState>,
    /// Seconds along the song.
    pub playhead: ReadSignal<f64>,
    pub playing: ReadSignal<bool>,
    pub looping: ReadSignal<bool>,
    /// The meters, as last heard; empty where nothing sounds.
    pub levels: ReadSignal<Vec<(StripId, Levels)>>,
    /// The set's songs, and which is open.
    pub songs: ReadSignal<Vec<SetSong>>,
    pub song: ReadSignal<usize>,
    /// An edit, one step of undo.
    pub run: Callback<Edit>,
    /// A drag begins (true) or ends: its edits are one step.
    pub held: Callback<bool>,
    /// Another song of the set opened, playing on if it was.
    pub open: Callback<usize>,
    /// Undone (true) or done again.
    pub undo: Callback<bool>,
    /// Recording started or stopped; none where nothing records.
    pub record: Option<Callback<()>>,
    pub recording: ReadSignal<bool>,
    /// The song is played on another computer: how the line there is.
    pub far: ReadSignal<Option<Far>>,
    /// Its reference heard, or its tracks; none where that isn't chosen.
    pub heard: Option<Heard>,
    /// The song that computer closed, opened there again.
    pub again: Callback<()>,
    /// What the recordings look like; none where nobody can say.
    pub shapes: Option<Shapes>,
    /// What the effects are.
    pub effects: Effects,
    /// What an effect shows of itself while it plays; none where nobody can say.
    pub live: Option<Live>,
    /// The host's clock, milliseconds.
    pub now_ms: fn() -> f64,
}

impl Touch {
    /// The song that's open.
    pub(crate) fn open_song(self) -> SetSong {
        self.songs.read().get((self.song)()).cloned().unwrap_or_default()
    }
}

/// The song under a thumb, over [`Touch`] (in context), `width` logical px
/// wide; at `wide` (a tablet) in two panes where that helps.
///
/// `page` is the host's say in what is shown: another one goes there. The
/// frame goes between pages by itself, and tells (`on_page`).
#[component]
pub fn TouchSession(
    page: Page,
    width: f64,
    wide: bool,
    /// The host's own pages.
    #[props(default)]
    slots: Slots,
    /// What this device remembered, and what it has to now.
    #[props(default)]
    kept: Kept,
    #[props(default)] on_kept: Callback<Kept>,
    #[props(default)] on_page: Callback<Page>,
    /// Out of the song.
    #[props(default)]
    on_back: Callback<()>,
    /// Where else the mode button leads.
    #[props(default)]
    also: Vec<String>,
    #[props(default)] on_also: Callback<usize>,
    /// Under the line's sign: the computer that plays the song, or what this
    /// device plays.
    #[props(default)]
    extra: Option<Element>,
    /// Under the top: what must be seen without looking for it.
    #[props(default)]
    under: Option<Element>,
) -> Element {
    let host = use_context::<Touch>();
    let records = use_memo(move || host.record.is_some() && host.far.read().is_none());
    let stay = try_use_context::<Stay>();
    let song = use_memo(move || match host.far.read().as_ref().and_then(|far| far.project.clone()) {
        Some(project) => frame::Song::Remote(project),
        None => frame::Song::Entry(host.open_song().entry),
    });
    let left = use_hook(|| {
        let left = stay.and_then(|stay| stay.0.peek().clone())?;
        (left.asked == page).then(|| Left {
            fx: if left.song == *song.peek() { left.fx } else { FxPlace::default() },
            ..left
        })
    });
    let Left {
        page: first,
        behind,
        kept,
        fx: place,
        ..
    } = left.unwrap_or(Left {
        song: song.peek().clone(),
        asked: page,
        page,
        behind: Vec::new(),
        kept,
        fx: FxPlace::default(),
    });
    let down = far::use_gate();
    let scrub = use_signal(|| None);
    let frame = Frame {
        page: use_signal(|| {
            if first == Page::Takes && !*records.peek() {
                Page::Play
            } else {
                first
            }
        }),
        behind: use_signal(|| behind),
        foot: use_signal(|| slots.foot(kept.mode(*records.peek()), *records.peek())),
        kept: use_signal(|| kept),
        records,
        shows: use_signal(|| None),
        scrub,
        sent: bars::use_seek(scrub),
        fx: use_signal(|| place),
        compared: use_signal(|| false),
        stay,
        on_page,
        on_kept,
    };
    use_context_provider(|| frame);
    use_context_provider(|| Fx(frame.fx));
    let mut bus = use_signal(|| None);
    use_context_provider(|| mix::Into(bus));
    let scroll = mix::use_scroll();
    use_context_provider(|| scroll);
    let opened = mix::use_opened();
    use_context_provider(|| opened);
    let arranged = arrange::use_kept();
    use_context_provider(|| arranged);
    let heard = heard::here(&use_context::<Touch>());
    let by_reference = heard.is_some_and(|heard| (heard.by_reference)());
    let mut compared = frame.compared;
    if by_reference && !*compared.peek() {
        compared.set(true);
    }
    use_effect(move || {
        if let Some(to) = bus()
            && host.project.read().tracks.get(to).is_none()
        {
            bus.set(None);
        }
    });
    let place = play::use_place(frame);
    use_context_provider(|| place);
    let mut asked = use_signal(|| page);
    if *asked.peek() != page {
        asked.set(page);
        if *frame.page.peek() != page {
            frame.go(page);
        }
    }
    // Another mode has other pages; the one shown stays if it has it too.
    let pages = slots.foot(frame.mode(), records());
    if *frame.foot.peek() != pages {
        let mut foot = frame.foot;
        let shown = !frame.is_over();
        foot.set(pages);
        if shown && frame.is_over() {
            frame.go(Page::Play);
        }
    }
    // Another song's tracks are others, whatever their numbers.
    let mut of = use_signal(|| song.peek().clone());
    use_effect(move || {
        let now = song();
        if *of.peek() != now {
            of.set(now);
            let (mut fx, mut bus) = (frame.fx, bus);
            fx.set(FxPlace::default());
            bus.set(None);
            opened.shut();
            let (mut shows, mut scrub) = (frame.shows, frame.scrub);
            shows.set(None);
            scrub.set(None);
            scroll.clear();
        }
    });
    use_effect(move || {
        let Some(Stay(mut stay)) = stay else { return };
        stay.set(Some(Left {
            song: song(),
            asked: asked(),
            page: frame.page(),
            behind: (frame.behind)(),
            kept: (frame.kept)(),
            fx: (frame.fx)(),
        }));
    });
    // The strip whose effects are shown may be taken away.
    use_effect(move || {
        let mut fx = frame.fx;
        let was = fx.read().strip;
        let strip = frame::standing(&host.project.read(), was);
        if strip != was {
            fx.set(FxPlace { strip, at: FxDepth::All });
        }
    });
    let hue = use_memo(move || host.open_song().hue);
    let kept = (frame.kept)();
    let on = frame.page();
    let transport = frame.has_transport(host);
    // Where the reference is heard, no fader or effect changes that.
    let compares = heard.filter(|_| by_reference && matches!(on, Page::Tracks | Page::Mix | Page::Fx));
    rsx! {
        Look {}
        div { style: "--st-hue:{hue}", class: "st", class: if wide { "wide" }, class: if down.cut() { "cut" }, class: if by_reference { "by-reference" }, class: if on == Page::Songs { "listed" }, "data-session-touch": "{on:?}",
            bars::Top { on_back }
            far::Cut { down }
            // The line down says so itself.
            if let Some(under) = under.filter(|_| !down.cut()) { div { class: "st-under", {under} } }
            div { class: "st-page",
                match (slots.of(on), on) {
                    (Some(own), _) => rsx! { {own} },
                    (None, Page::Play) => rsx! { play::PlayPage { width, wide } },
                    (None, Page::Tracks) => rsx! { mix::MixerPage { width, wide } },
                    (None, Page::Mix) => rsx! { upright::MixPage {} },
                    (None, Page::Arrange) => rsx! { arrange::ArrangePage { width } },
                    (None, Page::Fx) => rsx! { strip::FxPage { width } },
                    (None, Page::Takes) => rsx! { record::TakesPage {} },
                    (None, Page::Songs) => rsx! { play::SongsPage {} },
                    (None, Page::Review | Page::Chart | Page::Lyrics) => rsx! {},
                }
            }
            if let Some(heard) = compares { div { class: "st-compare", heard::Switch { heard } } }
            div { class: "st-bars", class: if transport { "beside" },
                if kept.progress { bars::Progress { width } }
                if transport { bars::Transport {} }
                bars::Foot {}
            }
            Sheets { slots, also, on_also, extra }
        }
    }
}

/// Effect `effect` of `strip` by itself, `width` logical px wide, for a host
/// whose mixer is another page: its name leads to all of the strip. Over
/// [`Touch`], and gone (`on_close`) when it's closed or its strip is taken away.
#[component]
pub fn EffectWindow(strip: StripId, effect: effect_chains::BlockId, width: f64, on_close: Callback<()>) -> Element {
    let at = use_signal(|| FxPlace {
        strip: Some(strip),
        at: FxDepth::Effect { block: effect, from: None },
    });
    use_context_provider(|| Fx(at));
    use_effect(move || {
        if at.read().strip.is_none() {
            on_close.call(());
        }
    });
    rsx! {
        style { {STYLE} }
        div { class: "st alone", "data-effect-window": "",
            strip::FxPage { width }
            button { class: "shut", "data-touch": "shut", aria_label: "Close", onclick: move |_| on_close.call(()), Icon { name: I::Close, size: 22 } }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window;
