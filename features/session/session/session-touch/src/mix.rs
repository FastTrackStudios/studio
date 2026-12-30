//! Strip levels, groups and sends shared by the mixer and the bus sheet.

use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::{Edit as Asked, strips};
use project::ProjectState;

use track::TrackId;

use crate::Touch;
use crate::frame::Frame;
use crate::sheet::Sheet;

/// A finger that went less far than this hasn't said what it does.
const SLOP: f64 = 10.0;
/// It goes along the fader when it goes this many times further across than
/// up or down; anything else scrolls the list, however long it goes on.
const ALONG: f64 = 1.7;
/// Two taps within this reset the fader.
pub(crate) const TWICE_MS: f64 = 320.0;
pub(crate) fn track_of(id: StripId) -> Option<TrackId> {
    match id {
        StripId::Track(track) => Some(track),
        StripId::Master(_) => None,
    }
}

pub(crate) fn colour_of(color: Option<u32>) -> String {
    color.map_or_else(|| "#4d6f94".to_owned(), |rgb| format!("#{:06x}", rgb & 0xff_ffff))
}

/// The buses others send to, by name.
pub fn buses(project: &ProjectState) -> Vec<(TrackId, String)> {
    let tracks = project.tracks.all().iter();
    tracks
        .filter(|track| project.routing.receives(track.id).next().is_some())
        .map(|track| (track.id, track.name.clone()))
        .collect()
}

/// Where a fader held at `from` (0 to 1) is, dragged `by` px along `width`.
pub fn dragged(from: f64, by: f64, width: f64) -> f64 {
    (from + by / width.max(1.0)).clamp(0.0, 1.0)
}

/// What a finger that went `x` and `y` px from where it came down does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goes {
    /// Nothing yet: it may be a tap.
    Nowhere,
    Along,
    /// It scrolls: this finger moves no fader any more.
    Elsewhere,
}

pub fn goes(x: f64, y: f64) -> Goes {
    match (x.abs(), y.abs()) {
        (x, y) if x.hypot(y) < SLOP => Goes::Nowhere,
        (x, y) if x > ALONG * y => Goes::Along,
        _ => Goes::Elsewhere,
    }
}

/// Whether a pointer gone from what it's on lets go of what it holds. A
/// finger doesn't, wherever it goes: a browser leaves it what it was put on,
/// and Blitz does for `data-pointer-capture`.
pub(crate) fn leaves(event: &PointerEvent) -> bool {
    event.pointer_type() != "touch"
}

/// The host told of a page's drag ([`Touch::held`]): one that begins ends
/// once, also where the page goes away under the finger.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Hold {
    on: Signal<bool>,
    held: Callback<bool>,
}

impl Hold {
    pub(crate) fn begins(mut self) {
        if !self.on.replace(true) {
            self.held.call(true);
        }
    }

    pub(crate) fn ends(mut self) {
        if self.on.replace(false) {
            self.held.call(false);
        }
    }
}

pub(crate) fn use_hold() -> Hold {
    let held = use_context::<Touch>().held;
    let on = use_signal(|| false);
    let hold = Hold { on, held };
    use_drop(move || hold.ends());
    hold
}

/// The mixer’s horizontal position before opening FX.
#[derive(Clone, Copy)]
pub(crate) struct Scroll {
    pub strips: Signal<f64>,
}

pub(crate) fn use_scroll() -> Scroll {
    Scroll {
        strips: use_signal(|| 0.0),
    }
}

impl Scroll {
    pub fn clear(mut self) {
        self.strips.set(0.0);
    }
}

/// The bus the levels go into, none for the mix: the pages' and its sheet's.
#[derive(Clone, Copy)]
pub(crate) struct Into(pub Signal<Option<TrackId>>);

#[derive(Clone, Copy)]
pub(crate) struct Folded(pub Signal<Vec<TrackId>>);

pub(crate) fn folders(project: &ProjectState) -> Vec<TrackId> {
    strips(project, None)
        .iter()
        .filter(|s| s.is_folder)
        .filter_map(|s| track_of(s.id))
        .collect()
}

/// The same panel as a docked mixer. Session owns the bank and open folders
/// across page changes, and provides the track and master FX destinations.
#[component]
pub fn MixPage() -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let Folded(folded) = use_context();
    let timeline = use_context::<Option<ReadSignal<timeline::Timeline>>>().map(|read| read());
    let Into(bus) = use_context();
    let bank = use_context::<Scroll>().strips;
    use_context_provider(|| mixer_view::FadersShown(bus));
    let project = (touch.project)();
    let execute = use_callback(move |edit: Asked| {
        touch.run.call(edit.into());
        Ok(())
    });
    let mut shows = frame.shows;
    let choose = use_callback(move |()| shows.set(Some(crate::sheet::Showing::Buses)));
    let fingers = mixer_view::Fingers {
        bank,
        folded,
        hold: touch.held,
        fx: use_callback(move |id| frame.open_fx(id)),
        now: use_callback(move |()| (touch.now_ms)()),
        buses: (!buses(&project).is_empty()).then_some(choose),
    };
    let (master_visible, inset, master_top, switch) = mixer_view::use_bank(true);
    let mut width = use_signal(|| mixer_view::components::fingers::width(600.));
    let rack = use_context::<crate::stack::Rack>();
    if (rack.effects)() {
        return rsx! {crate::bank::Bank { project,fingers,execute,master_visible,timeline }};
    }
    rsx! {
        div {style:"position:absolute; inset:0; display:flex; overflow-y:auto;box-sizing:border-box;padding-top:{inset}px;",
            onresize:move |event| {
                if let Ok(size)=event.get_content_box_size(){
                    let next=mixer_view::components::fingers::width(size.height as f32);
                    if *width.peek()!=next {width.set(next);}
                }
            },
            {switch}
            div {style:"flex:1 1 0; min-width:0; min-height:244px;",
                mixer_view::MixerPanel{project:project.clone(),timeline:timeline.clone(),execute,levels:Some(touch.levels),fingers}
            }
            if master_visible { div {"data-touch-master":"", style:"width:{width}px; flex:none; min-height:244px;box-sizing:border-box;padding-top:{master_top}px;",
                mixer_view::MixerPanel{project,timeline,execute,levels:Some(touch.levels),fingers,master:true}
            }}
        }
    }
}

/// What the levels go into: the mix, or a bus others send to (a monitor).
#[component]
pub(crate) fn BusSheet() -> Element {
    let touch = use_context::<Touch>();
    let mut shows = use_context::<Frame>().shows;
    let Into(mut bus) = use_context();
    let mut to = move |id: Option<TrackId>| {
        bus.set(id);
        shows.set(None);
    };
    rsx! {
        Sheet { name: "Levels into",
            div { class: "st-sections",
                button { class: "st-song", "data-touch-bus": "", aria_current: "{bus().is_none()}", onclick: move |_| to(None), span { class: "n", "Mix" } }
                for (id, name) in buses(&touch.project.read()) {
                    button { key: "{id.0}", class: "st-song", "data-touch-bus": "{name}", aria_current: "{bus() == Some(id)}", onclick: move |_| to(Some(id)), span { class: "n", "{name}" } }
                }
            }
        }
    }
}
