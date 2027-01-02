//! Session under a thumb: its pages on a phone and a tablet, for playing a
//! set, mixing, moving through the arrangement and recording.
//!
//! The host fills a [`Touch`] (what is shown, and where an edit goes) and
//! draws [`TouchSession`], which has the pages, the bars round them and the
//! way between them; pages of the host's own go in its [`Slots`], and reach
//! the frame through [`Frame`]. The rules are plain functions beside each
//! page: [`play`] (where the song is, what a press of the transport does),
//! [`mix`] (which strips show, what a drag does to one) and
//! [`record`].

#![forbid(unsafe_code)]

mod bank;
pub mod bars;
pub use bars::ClearSolo;
pub mod effect;
pub mod face;
pub mod far;
mod font;
pub mod frame;
mod heard;
pub mod icon;
mod inspector;
pub mod live;
mod macros;
mod mastering;
pub mod mix;
pub mod page_tools;
pub mod places;
pub mod play;
pub mod record;
pub mod review;
mod sheet;
mod slide;
mod stack;
pub mod strip;
pub mod strips;
pub mod symbol;
mod undisturbed;
pub mod undo;

use dioxus::prelude::*;
use mixer::{Levels, StripId};
use project::ProjectState;
use timeline_view_model::Edit;

pub use bars::Options;
pub use effect::{Effects, RigEditor};
pub use far::{Closed, Far};
use frame::Left;
pub use frame::{Frame, FxDepth, FxPlace, Kept, Mode, Page, Slots, Stay};
pub use heard::Heard;
use icon::{I, Icon};
pub use live::{Feeds, Live};
pub use mastering::{Mastering, MasteringWindow, Through};
use mix_wave::Shapes;
use sheet::Sheets;
pub use strip::Browsing;
use strip::Fx;
pub use undisturbed::{Undisturbed, UndisturbedSwitch};

const STYLE: &str = concat!(include_str!("../assets/touch.css"), include_str!("../assets/rack.css"));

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
    /// Recording peaks for the wave on Play.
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
    #[props(default)] timeline: Option<ReadSignal<timeline::Timeline>>,
    page: Page,
    width: f64,
    wide: bool,
    /// The host's own pages.
    #[props(default)]
    slots: Slots,
    #[props(default)] options: Options,
    /// What this device remembered, and what it has to now.
    #[props(default)]
    kept: Kept,
    #[props(default)] rack_settings: String,
    #[props(default)] on_rack_settings: Callback<String>,
    #[props(default)] on_kept: Callback<Kept>,
    /// The host keeps the mixer and arrangement on the same device view.
    #[props(default)]
    folders: Option<Signal<Vec<track::TrackId>>>,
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
    /// A line over the page's foot, for a moment.
    #[props(default)]
    said: Option<Element>,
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
                first.destination()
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
    use_context_provider(|| timeline);
    let master = mixer_view::use_master_switch();
    use_context_provider(|| master);
    stack::use_rack(rack_settings, on_rack_settings);
    let mut pin = use_context::<stack::Rack>().pin;
    use_context_provider(|| Fx(frame.fx));
    let own_bus = use_signal(|| None);
    let mut bus = try_use_context::<mixer_view::FadersShown>().map_or(own_bus, |host| host.0);
    use_context_provider(|| mix::Into(bus));
    let scroll = mix::use_scroll();
    use_context_provider(|| scroll);
    let local = use_signal(|| mix::folders(&host.project.peek()));
    let mut folded = folders.unwrap_or(local);
    use_context_provider(|| mix::Folded(folded));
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
            pin.set(None);
            bus.set(None);
            if folders.is_none() {
                folded.set(mix::folders(&host.project.peek()));
            }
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
        let was = fx.read().clone();
        let strip = frame::standing(&host.project.read(), was.strip);
        if strip != was.strip {
            fx.set(FxPlace {
                strip,
                at: FxDepth::All,
                ..was
            });
        }
    });
    let hue = use_memo(move || host.open_song().hue);
    let kept = (frame.kept)();
    let on = frame.page();
    let transport = frame.has_transport(host);
    let library = try_use_context::<launcher_view::PhoneHome>();
    let browsing = library.is_some_and(|library| (library.visible)());
    let page_name = if browsing { "Home".to_owned() } else { format!("{on:?}") };
    // Live keeps its countdown, markers and set navigation on stage.
    let listen = on == Page::Play && frame.mode() != Mode::Live && slots.review.is_some();
    let performs = on == Page::Play && frame.mode() == Mode::Live && slots.perform.is_some();
    let content = if listen {
        slots.review.clone()
    } else if performs {
        slots.perform.clone()
    } else {
        slots.of(on)
    };
    let at = use_memo(move || frame.at(host) as f32);
    let mut preview = frame.scrub;
    // Where the reference is heard, no fader or effect changes that.
    let compares = heard.filter(|_| by_reference && matches!(on, Page::Tracks | Page::Inspector | Page::Mix | Page::Fx));
    rsx! {
        Look {}
        div { style: "--st-hue:{hue}", class: "st", class: if wide { "wide" }, class: if down.cut() { "cut" }, class: if by_reference { "by-reference" }, class: if on == Page::Songs { "listed" }, "data-session-touch": "{page_name}",
            bars::Top { on_back, width, listening: options.undisturbed.as_ref().is_some_and(|undisturbed| undisturbed.on), tools:slots.tools.clone() }
            far::Cut { down }
            // The line down says so itself.
            if let Some(under) = under.filter(|_| !down.cut()) { div { class: "st-under", {under} } }
            if library.is_some() {
                div { class:"st-page", style:if !browsing {"visibility:hidden;position:absolute;inset:0;pointer-events:none;"}, launcher_view::LibraryBody {} }
            }
            div { class: "st-page", style:if browsing {"visibility:hidden; position:absolute; inset:0; pointer-events:none;"},
                match (content, on) {
                    (Some(own), _) => rsx! { {own} },
                    (None, Page::Play) => rsx! { play::PlayPage { width, wide } },
                    (None, Page::Inspector) => rsx! { inspector::Inspector {width} },
                    (None, Page::Mix) => rsx! { mix::MixPage {} {slots.over_mix.clone()} },
                    (None, Page::Tracks | Page::Arrange) => rsx! {},
                    (None, Page::Fx) => rsx! { strip::FxPage { width } },
                    (None, Page::Takes) => rsx! { record::TakesPage {} },
                    (None, Page::Songs) => rsx! { play::SongsPage {} },
                    (None, Page::Review | Page::Chart | Page::Lyrics) => rsx! {},
                }
            }
            if let Some(heard) = compares.filter(|_| !browsing) { div { class: "st-compare", heard::Switch { heard } } }
            if let Some(keyboard) = slots.keyboard.clone().filter(|_| !browsing) { div { class: "st-keyboard", {keyboard} } }
            if browsing {bars::LibrarySong {}} else {
            if kept.progress {
                div { class: "st-progress",
                    progress_view::ProgressBar {
                        project: host.project,
                        playhead: at,
                        height: "20px",
                        compact: true,
                        expected_width: width - 16.,
                        comments: listen,
                        disabled: (host.recording)(),
                        on_seek: move |seconds| frame.seek(seconds),
                        on_preview: move |seconds| preview.set(seconds),
                        snap: move |fraction| bars::landing(&place.song.peek(), &host.project.peek().tempo, fraction),
                    }
                }
            }
            if let Some(said) = said { div { class: "st-said", {said} } }
            div { class: "st-bars", class: if transport { "beside" },
                if transport { bars::Transport {} }
                bars::Foot {}
            }
            }
            Sheets { on_back, slots, options, also, on_also, extra }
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
        ..FxPlace::default()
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

/// The same page before a song supplies a position and transport.
#[component]
pub fn Start() -> Element {
    rsx! {
        Look {}
        div { class:"st", "data-session-touch":"Home",
            bars::LibraryTitle { playing_song:false }
            div {class:"st-page", launcher_view::LibraryBody {}}

        }
    }
}
