//! One of Ignition's pages, picked by its tab, with what every page shares:
//! the stage's picture, the show's bar, the song's bar and the transport.
//! It tells the window's strip ([`crate::shell::Strip`]) what's live and
//! does what the strip's presses ask.

use dioxus::prelude::*;
use launcher_model::Press;
use launcher_model::busk::{BuskPress, Hold, View};
use launcher_model::desk::{DeskPress, PhoneDesk};
use launcher_model::ignition::{Ask, Ignition, IgnitionPress, Mode, Shows};
use launcher_model::live_fx::LightAsk;
use launcher_model::navigation::Tab;
use launcher_view::{InLauncher, LinkChip, RemoteBusk, now_ms, use_busk, use_send};

use crate::busk::{BuskPage, Ui, ViewBar};
use crate::fx::FxPage;
use crate::groups::{Hands, use_picked};
use crate::home::HomePage;
use crate::looks::LooksPage;
use crate::parts::{Room, Say};
use crate::rig::RigPage;
use crate::safety::Safety;
use crate::shell::{Output, Page, Shell, ShellPress, Strip, Transport, bar_has_transport, use_shell};
use crate::show::ShowPage;

/// How the page is laid out: a phone's one column, a phone on its
/// side (two, and no stage), an iPad upright (the
/// stage over the page), a wide window (the page beside the stage and the
/// arrangement).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Phone,
    Side,
    Tall,
    Wide,
}

impl Layout {
    #[must_use]
    pub fn of(size: Option<(f64, f64)>) -> Layout {
        match size {
            None => Layout::Phone,
            size if crate::shell::on_its_side(size) => Layout::Side,
            Some((width, height)) if crate::shell::form_factor(width, height) == app_shell::ui::FormFactor::Phone => Layout::Phone,
            Some((width, height)) if width >= 960.0 && width > height => Layout::Wide,
            Some(_) => Layout::Tall,
        }
    }

    #[must_use]
    pub fn class(self) -> &'static str {
        match self {
            Layout::Phone => "is-phone",
            Layout::Side => "is-side",
            Layout::Tall => "is-tall",
            Layout::Wide => "is-wide",
        }
    }
}

/// Ignition's way of running the lights as it starts for `shows` (and
/// `start`, a mode asked), started again for another song's shows, and
/// off the show or on it as the engine says (`manual`).
fn use_ignition(shows: &Shows, start: Option<Mode>, manual: Option<bool>) -> Signal<Ignition> {
    let begun = |shows: &Shows| {
        let mut ig = Ignition::new(shows.clone());
        if let Some(mode) = start {
            ig.put(mode);
        } else if let Some(manual) = manual {
            ig.taken_over = manual && shows.loaded.is_some();
        }
        ig
    };
    let mut ig = use_signal(|| begun(shows));
    let mut was = use_signal(|| (shows.clone(), start));
    let mut hand = use_signal(|| manual);
    if *was.peek() != (shows.clone(), start) {
        was.set((shows.clone(), start));
        ig.set(begun(shows));
    }
    if *hand.peek() != manual {
        hand.set(manual);
        if let Some(manual) = manual {
            let over = manual && shows.loaded.is_some();
            if ig.peek().taken_over != over {
                ig.write().taken_over = over;
            }
        }
    }
    ig
}

/// Ignition's page on `tab`.
#[component]
pub fn Pages(
    tab: Tab,
    /// The stage's picture, the app's to draw.
    feed: Element,
    /// The picture is kept while it's turned off: the page's lights live in it (the web).
    #[props(default)]
    feed_stays: bool,
    /// The song's shows (none: Realtime, or nothing programmed).
    #[props(default)]
    shows: Shows,
    /// Where the playback is, seconds into the song.
    at: ReadSignal<f64>,
    #[props(default)] start: Option<Mode>,
    /// The show's desk; none: not here.
    #[props(default)]
    desk: Option<ReadSignal<PhoneDesk>>,
    #[props(default)] patch: Option<launcher_model::address::PhonePatch>,
    #[props(default)] tested: Option<fixture_test::TestedFixture>,
    #[props(default)] on_ask: Option<EventHandler<Ask>>,
    #[props(default)] on_light: Option<EventHandler<LightAsk>>,
    #[props(default)] on_desk: Option<EventHandler<DeskPress>>,
    #[props(default)] on_address: Option<EventHandler<launcher_model::address::AddressPress>>,
    #[props(default)] on_test: Option<EventHandler<playback::PlaybackAction>>,
    /// Whether the stage's picture shows, kept by the app from tab to tab.
    #[props(default)]
    visualizer: Option<Signal<bool>>,
    #[props(default)] venue: Option<String>,
    /// Where the lights go out, and the press that holds or frees them.
    #[props(default)]
    output: Output,
    #[props(default)] on_output: Option<EventHandler<()>>,
    /// What each universe is doing on the wire (Rig's Outputs).
    #[props(default)]
    wire: Option<ReadSignal<Option<dmx_out::OutputStatus>>>,
    /// The lights off the show by hand, as the engine says.
    #[props(default)]
    manual: Option<bool>,
    /// Opens the app's settings, from Home (none: no button).
    #[props(default)]
    on_settings: Option<EventHandler<()>>,
    /// The song's progress bar (a phone's; a wide window has the arrangement).
    #[props(default)]
    progress: Option<Element>,
    #[props(default)] playing: bool,
    /// A song open with no set: its name. Its transport is shown as a set's
    /// song's is, and Play asks `on_play`.
    #[props(default)]
    own_song: Option<String>,
    #[props(default)] on_play: Option<EventHandler<()>>,
    /// The song's arrangement, on a wide window under the stage.
    #[props(default)]
    arrangement: Option<Element>,
) -> Element {
    let shell = use_shell();
    let busk = use_busk();
    let launcher = try_use_context::<InLauncher>();
    let own = use_signal(|| true);
    let mut stage = visualizer.unwrap_or(own);
    let light = use_callback(move |ask: LightAsk| {
        if let Some(on_light) = on_light {
            on_light.call(ask);
        }
    });
    let desk_press = use_callback(move |press: DeskPress| {
        if let Some(on_desk) = on_desk {
            on_desk.call(press);
        }
    });
    let address_press = use_callback(move |press| {
        if let Some(on_address) = on_address {
            on_address.call(press);
        }
    });
    let test_press = use_callback(move |press| {
        if let Some(on_test) = on_test {
            on_test.call(press);
        }
    });
    let output_press = use_callback(move |()| {
        if let Some(on_output) = on_output {
            on_output.call(());
        }
    });
    let send = use_send(light);
    let say = use_context_provider(Say::new);
    let mut ui = use_signal(Ui::default);
    let mut safety = use_signal(|| false);
    let empty = use_signal(PhoneDesk::default);
    let here: ReadSignal<PhoneDesk> = desk.unwrap_or_else(|| empty.into());
    let ig = use_ignition(&shows, start, manual);
    let press = use_callback(move |press: IgnitionPress| {
        let mut ig = ig;
        let ask = ig.write().press(press);
        if let (Some(ask), Some(on_ask)) = (ask, on_ask) {
            on_ask.call(ask);
        }
    });
    let page = Page::of(tab);
    // On a device that plays another machine's lights, the output is that machine's.
    let link = try_use_context::<LinkChip>();
    let linked = try_use_context::<RemoteBusk>().is_some();
    let output = link
        .filter(|_| linked)
        .and_then(|LinkChip(chip, _)| linked_output(chip.read().as_ref()))
        .unwrap_or(output);
    // Something to play: a set's song, or one open on its own.
    let playing = (own_song.is_some() || launcher.is_some_and(|launcher| launcher.at.read().drives_the_engine())).then_some(playing);
    let names = own_song
        .clone()
        .map(|song| (song, String::new()))
        .or_else(|| launcher.map(InLauncher::names))
        .unwrap_or_default();
    tell(shell, page, busk, stage, &venue, output.clone(), names, playing);
    let alone = own_song.is_some();
    let pressed = use_callback(move |press: ShellPress| {
        let mut home = shell.home;
        match press {
            ShellPress::Page(to) => {
                safety.set(false);
                home.set(false);
                ui.write().more = false;
                if to != page {
                    light.call(LightAsk::Open(to.tab()));
                }
            }
            ShellPress::Home => home.toggle(),
            ShellPress::Stage => stage.toggle(),
            ShellPress::Output if linked => {
                if let Some(LinkChip(_, Some(open))) = link {
                    open.call(());
                }
            }
            ShellPress::Output => {
                // A fault says what's wrong; the output is turned from the rest.
                let fault = match &shell.strip.peek().output {
                    Output::Fault(why) => Some(why.clone()),
                    _ => None,
                };
                match fault {
                    Some(why) => say.say(why),
                    None => output_press.call(()),
                }
            }
            ShellPress::Master => {
                let open = page == Page::Busk && !home() && ui.peek().more;
                home.set(false);
                ui.write().more = !open;
                if page != Page::Busk {
                    light.call(LightAsk::Open(Tab::Ignition));
                }
            }
            ShellPress::Tap => send.call(BuskPress::Tap(now_ms())),
            ShellPress::Black => {
                safety.set(false);
                send.call(BuskPress::Hold(Hold::BlackOut));
            }
            ShellPress::Safety => safety.toggle(),
            ShellPress::Play if alone => {
                if let Some(on_play) = on_play {
                    on_play.call(());
                }
            }
            // No set: no song before it or after it.
            ShellPress::Song(_) if alone => {}
            ShellPress::Play => ask_launcher(launcher, Press::PlaySong),
            ShellPress::Song(by) => ask_launcher(launcher, Press::Step(by)),
            ShellPress::Section(by) => ask_launcher(launcher, Press::Section(by)),
        }
    });
    use_hook(|| {
        let mut on = shell.on;
        on.set(Some(pressed));
    });
    let hands = Hands {
        desk: here,
        picked: use_picked(),
        press: desk_press,
        send,
        recent: use_signal(Vec::new),
    };
    let layout = Layout::of((shell.size)());
    let home = (shell.home)();
    let view = busk.read().view;
    let black = busk.read().hold == Some(Hold::BlackOut);
    let mode = ig.read().mode();
    let body = if home {
        rsx! { HomePage { venue: venue.clone(), on_light: light, on_settings } }
    } else {
        match page {
            Page::Busk => rsx! {
                if matches!(mode, Mode::Synced | Mode::Cues) {
                    ShowBar { name: shows.loaded.clone().unwrap_or_default(), synced: mode == Mode::Synced, press }
                }
                BuskPage { desk: here, on_light: light, ui }
            },
            Page::Show => rsx! { ShowPage { ig, at, press } },
            Page::Looks if desk.is_some() => rsx! { LooksPage { tab, hands, on_light: light } },
            Page::Fx if desk.is_some() => rsx! { FxPage { hands, on_light: light } },
            Page::Rig => {
                rsx! { RigPage { hands, on_light: light, patch, on_address: address_press, tested, on_test: test_press, wire, output, on_output: output_press } }
            }
            // The desk isn't here (a browser on its own): nothing to program.
            Page::Looks | Page::Fx => rsx! { div { class: "gn-empty", b { "No desk here" } } },
        }
    };
    // An action's controls open where the stage was: the pads don't move.
    // Not shown, but a page's stage goes on (a browser stops a frame that's `display: none`).
    let away = if feed_stays { "gn-stage kept" } else { "gn-stage out" };
    let staged = layout == Layout::Phone && stage() && !home && !(page == Page::Busk && ui.read().controls_open());
    // The busk page has its own view badge, and Home has none.
    let viewed = page != Page::Busk && !home;
    // A wide window's transport is on its control bar.
    let song = playing.filter(|_| !bar_has_transport((shell.size)())).map(|playing| rsx! { SongBar { shell, progress, playing, slim: layout == Layout::Side || !matches!(page, Page::Busk | Page::Show) || home } });
    rsx! {
        Room { class: "gn-pages {layout.class()}",
            // The view queued or blind rings the page, so it can't be missed.
            div { class: "gn-page", "data-page-shown": if home { "home" } else { page.id() }, "data-ignition-mode": mode.name(), "data-view": view.name(),
                // Kept while Home or an action's controls cover it: a stage takes seconds to start.
                if layout == Layout::Phone && (stage() || feed_stays) {
                    div { class: if !staged { away } else if page == Page::Busk { "gn-stage" } else { "gn-stage low" }, "data-lights-feed": "", {feed.clone()} }
                }
                div { class: if staged { "gn-body staged" } else if viewed { "gn-body viewed" } else { "gn-body" },
                    if viewed {
                        ViewBar { send }
                    }
                    {body}
                }
                {song}
                if safety() {
                    Safety { show: shows.loaded.is_some(), desk: here, send, press: desk_press, on_show: move |()| press.call(IgnitionPress::Resume), on_close: move |()| safety.set(false) }
                }
                if black {
                    div { class: "gn-ring v-black" }
                } else if view != View::Live {
                    div { class: "gn-ring v-{view.name().to_lowercase()}" }
                }
            }
            if matches!(layout, Layout::Tall | Layout::Wide) {
                div { class: "gn-beside",
                    if stage() || feed_stays || arrangement.is_none() {
                        div { class: if stage() || arrangement.is_none() { "gn-stage" } else { away }, "data-lights-feed": "", {feed} }
                    }
                    if let Some(arrangement) = arrangement {
                        div { class: "gn-arrangement", "data-lights-arrangement": "", {arrangement} }
                    }
                }
            }
        }
    }
}

fn ask_launcher(launcher: Option<InLauncher>, press: Press) {
    if let Some(launcher) = launcher {
        launcher.press.call(press);
    }
}

/// What the strip says of a link to the lights machine, from its chip (its
/// words and its dot).
fn linked_output(chip: Option<&(String, String)>) -> Option<Output> {
    let (words, dot) = chip?;
    Some(match dot.as_str() {
        "green" => Output::Linked,
        "amber" | "red" => Output::Lost(words.clone()),
        _ => Output::Linking,
    })
}

/// The strip told what's live, only when it changed.
fn tell(
    shell: Shell,
    page: Page,
    busk: Signal<launcher_model::busk::Busk>,
    stage: Signal<bool>,
    venue: &Option<String>,
    output: Output,
    (song, set): (String, String),
    playing: Option<bool>,
) {
    let note = try_use_context::<crate::shell::StripNote>().and_then(|note| note.0.read().clone());
    let now = busk.read();
    let strip = Strip {
        song: if song.is_empty() { "Busking".to_owned() } else { song },
        under: note.unwrap_or_else(|| if set.is_empty() { venue.clone().unwrap_or_default() } else { set }),
        output,
        master: now.masters.intensity,
        bpm: now.bpm * f64::from(now.time.factor()),
        hold: now.hold,
        stage: stage(),
        playing,
    };
    let (mut told, mut shown) = (shell.strip, shell.page);
    use_effect(use_reactive((&strip, &page), move |(strip, page)| {
        if *told.peek() != strip {
            told.set(strip);
        }
        if *shown.peek() != page {
            shown.set(page);
        }
    }));
}

/// The show that's running the lights, over the busk: its name, and taking
/// over from it.
#[component]
fn ShowBar(name: String, synced: bool, press: Callback<IgnitionPress>) -> Element {
    rsx! {
        div { class: "gn-showbar", "data-showbar": if synced { "synced" } else { "cues" },
            span { class: "gn-lamp on", style: "--c:#46c46a;" }
            b { "{name}" }
            i { if synced { "Synced" } else { "Cue list" } }
            button { class: "gn-key", "data-ignition-press": "take-over", onclick: move |_| press.call(IgnitionPress::TakeOver), "Take over" }
        }
    }
}

/// The song under the page: its bar and the transport, over the foot.
#[component]
fn SongBar(shell: Shell, progress: Option<Element>, playing: bool, slim: bool) -> Element {
    rsx! {
        div { class: if slim { "gn-song slim" } else { "gn-song" }, "data-home-transport": "",
            if let Some(progress) = progress {
                div { class: "gn-song-bar", "data-home-progress": "app", {progress} }
            }
            Transport { playing, on: move |press| shell.press(press) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ipad_upright_stacks_and_a_wide_window_sits_side_by_side() {
        assert_eq!(Layout::of(Some((402.0, 874.0))), Layout::Phone);
        assert_eq!(Layout::of(Some((844.0, 390.0))), Layout::Side);
        assert_eq!(Layout::of(Some((820.0, 1180.0))), Layout::Tall);
        assert_eq!(Layout::of(Some((1180.0, 820.0))), Layout::Wide);
        assert_eq!(Layout::of(Some((1440.0, 900.0))), Layout::Wide);
    }
}
