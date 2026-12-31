//! "Start here": what a first run most likely wants next, in one card over
//! the empty arrangement (docs/onboarding): hear a sound, open a song, try
//! the example, bring old Studio's settings. Never a page in front and
//! never a wizard. Answered or put away it stays away, until it's asked for
//! (Help › Show Start Here, or Settings › General).

use std::path::Path;

use audio_device::OutputAction;
use device_settings::DeviceAction;
use dioxus::prelude::*;
use key_bindings::Command;

use crate::screen::Screen;

/// What the card shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Card {
    /// A first run nobody has answered yet: shown while the song is empty.
    first: bool,
    /// Asked for: shown over any song.
    asked: bool,
    /// Old Studio's settings are here to bring.
    old: bool,
    /// What bringing them came to.
    brought: Option<Brought>,
}

/// What came over, counted, and what didn't, in words.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Brought {
    pub changes: usize,
    pub left: Vec<String>,
}

impl Card {
    /// The card as this window opens: `started` once it was answered on
    /// this device, `songs` that were opened here before.
    pub(crate) fn opening(is_session: bool, started: bool, songs: usize, old: bool) -> Card {
        Card {
            // The one song is the empty one the first launch made itself.
            first: is_session && !started && songs <= 1,
            asked: false,
            old,
            brought: None,
        }
    }

    fn is_shown(&self, song_is_empty: bool) -> bool {
        self.asked || (self.first && song_is_empty)
    }
}

/// Where old Studio kept its settings: this person's own folders, looked in
/// by the Session app alone (a test's window reads nobody's settings).
fn old_places() -> Option<old_settings::Places> {
    (crate::launch::product() == crate::launch::Product::Session)
        .then(dirs::config_dir)
        .flatten()
        .map(|config| old_settings::Places::under(&config))
}

/// The card this window starts with.
fn at_opening(screen: &Screen) -> Card {
    let is_session = crate::launch::product() == crate::launch::Product::Session;
    let started = screen
        .platform
        .hub
        .as_ref()
        .is_none_or(|hub| hub.borrow().engine().device_settings().started);
    let songs = screen.platform.home.as_ref().map_or(0, |places| places.recents().list().len());
    let old = is_session && old_places().is_some_and(|places| !old_settings::read(&places).is_empty());
    Card::opening(is_session, started, songs, old)
}

impl Screen {
    /// The commands the card and the Help menu run; false: none of them.
    pub(crate) fn run_start_here(&self, command: &Command) -> bool {
        let mut card = self.start_here;
        match command {
            Command::ShowStartHere => card.with_mut(|card| card.asked = true),
            Command::OpenExampleSong => {
                if self.platform.home.is_some() {
                    self.started();
                    crate::launcher::press_example(self);
                }
            }
            Command::BringOldSettings => {
                let brought = bring(self, old_places().as_ref());
                card.with_mut(|card| {
                    card.asked = true;
                    card.old = false;
                    card.brought = Some(brought);
                });
            }
            _ => return false,
        }
        true
    }

    /// The card answered or put away, for good.
    fn started(&self) {
        let mut card = self.start_here;
        let old = card.peek().old;
        card.set(Card { old, ..Card::default() });
        let Some(hub) = &self.platform.hub else { return };
        if let Err(why) = hub.borrow().engine().change_settings(DeviceAction::Started(true)) {
            tracing::warn!(%why, "Start here isn't remembered as answered");
        }
    }
}

/// Old Studio's settings at `places` taken up here, one change at a time:
/// one refused (an interface that isn't plugged in) stays behind, said.
fn bring(screen: &Screen, places: Option<&old_settings::Places>) -> Brought {
    let (Some(places), Some(hub)) = (places, screen.platform.hub.clone()) else {
        return Brought::default();
    };
    let engine = hub.borrow().engine().clone();
    let old_settings::Changes { actions, not_carried } = old_settings::read(places).changes(&engine.device_settings());
    let mut brought = Brought {
        changes: 0,
        left: not_carried,
    };
    for action in actions {
        match taken_up(&engine, screen.platform.studio.borrow().who().author, action) {
            Ok(()) => brought.changes += 1,
            Err(why) => brought.left.push(why),
        }
    }
    screen.follow_keymap();
    tracing::info!(changes = brought.changes, left = brought.left.len(), "old settings brought over");
    brought
}

fn taken_up(engine: &studio_engine::Engine, by: session::Author, action: DeviceAction) -> Result<(), String> {
    let run = |action| engine.run(actions::Request { by, action }).map(drop).map_err(|why| why.to_string());
    match action {
        DeviceAction::KeyBindings(keys) => run(actions::Action::KeyBindings(keys)),
        DeviceAction::Output(OutputAction::ChooseOutput {
            output_device,
            sample_rate,
            buffer_size,
        }) => {
            // The device opens now; its rate is the engine's while it runs,
            // so another is only kept, for the next start.
            let device = output_device.clone().unwrap_or_else(|| "the default output".to_owned());
            run(actions::Action::AudioOutput(OutputAction::ChooseOutput {
                output_device,
                sample_rate: None,
                buffer_size,
            }))
            .map_err(|why| format!("{device}: {why}"))?;
            if sample_rate.is_some() {
                let rate = OutputAction::ChooseOutput {
                    output_device: None,
                    sample_rate,
                    buffer_size: None,
                };
                engine.change_settings(DeviceAction::Output(rate)).map_err(|why| why.to_string())?;
            }
            Ok(())
        }
        other => engine.change_settings(other).map(drop).map_err(|why| why.to_string()),
    }
}

/// The example song written in the new, empty song at `folder`, open in
/// `engine`, as one step.
pub(crate) fn fill_example(engine: &studio_engine::Engine, folder: &Path) -> Result<(), String> {
    use project::Project as _;
    let song = example_song::write(folder).map_err(|why| why.to_string())?;
    engine.project.execute_all(song).map(drop).map_err(|why| why.to_string())
}

/// The card, over the window's panels.
#[component]
pub(crate) fn StartHere() -> Element {
    let screen: Screen = use_context();
    let card = screen.start_here;
    use_hook(|| {
        let mut card = card;
        card.set(at_opening(&screen));
    });
    let project = screen.project;
    let shown = use_memo(move || card.read().is_shown(project.read().tracks.is_empty()));
    if !shown() {
        return rsx! {};
    }
    let running = screen.clone();
    rsx! {
        StartHereCard {
            old: card.read().old,
            brought: card.read().brought.clone(),
            on_press: move |press| match press {
                Press::Sound => { running.run_command(Command::OpenAudioSettings); }
                Press::Open => {
                    running.started();
                    running.run_command(Command::OpenProject);
                }
                Press::Example => { running.run_command(Command::OpenExampleSong); }
                Press::Old => { running.run_command(Command::BringOldSettings); }
                Press::Explore => running.started(),
            },
        }
    }
}

/// What was pressed on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Press {
    Sound,
    Open,
    Example,
    Old,
    Explore,
}

const ROW: &str = "display:flex;flex-direction:column;gap:1px;width:100%;min-height:44px;box-sizing:border-box;justify-content:center;padding:6px 12px;border:1px solid #2a2c31;border-radius:8px;background:#26282d;color:#e8e9ec;font-size:13px;text-align:left;cursor:pointer;";

#[component]
pub(crate) fn StartHereCard(old: bool, brought: Option<Brought>, on_press: EventHandler<Press>) -> Element {
    let rows = [
        (
            Press::Sound,
            "sound",
            "Check your sound",
            "Pick the output, play a test sound, see the input",
        ),
        (
            Press::Open,
            "open",
            "Open a session or DAW project",
            "Yours, or one from another program",
        ),
        (
            Press::Example,
            "example",
            "Open the example song",
            "Sixteen bars to play, mix and cut",
        ),
        (
            Press::Old,
            "old",
            "Bring old Studio's settings",
            "Its sound card and keys; its files stay as they are",
        ),
    ];
    rsx! {
        div {
            "data-start-here": "",
            role: "region",
            aria_label: "Start here",
            // Clear of the transport below and the bars above.
            style: "position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);z-index:30;box-sizing:border-box;width:340px;max-width:calc(100% - 24px);display:flex;flex-direction:column;gap:6px;padding:12px;border:1px solid #2a2c31;border-radius:12px;background:#1b1c20;color:#e8e9ec;font-size:13px;",
            // A press here isn't one on the arrangement under it.
            onmousedown: move |event| event.stop_propagation(),
            div { style: "display:flex;align-items:center;justify-content:space-between;gap:12px;",
                strong { style: "padding-left:2px;font-size:14px;font-weight:600;", "Start here" }
                button { "data-start-here-press": "explore", r#type: "button",
                    style: "min-height:32px;padding:0 10px;border:0;border-radius:8px;background:transparent;color:#969eab;font-size:13px;cursor:pointer;",
                    onclick: move |_| on_press.call(Press::Explore),
                    "I'll explore"
                }
            }
            for (press, mark, title, says) in rows {
                if press != Press::Old || old {
                    button { key: "{mark}", "data-start-here-press": "{mark}", r#type: "button", style: ROW,
                        onclick: move |_| on_press.call(press),
                        span { style: "font-weight:600;", "{title}" }
                        span { style: "color:#969eab;font-size:12px;", "{says}" }
                    }
                }
            }
            if let Some(Brought { changes, left }) = brought {
                div { "data-start-here-brought": "{changes}", role: "status",
                    style: "max-height:120px;overflow-y:auto;padding:4px 2px 0;color:#969eab;font-size:12px;line-height:16px;",
                    div { style: "color:#e8e9ec;", {came(changes, left.is_empty())} }
                    for (at, line) in left.into_iter().enumerate() {
                        div { key: "{at}", "Not brought: {line}" }
                    }
                }
            }
        }
    }
}

/// What came over, in words.
fn came(changes: usize, nothing_left: bool) -> String {
    match changes {
        0 if nothing_left => "No old settings on this computer.".to_owned(),
        0 => "Nothing could be brought.".to_owned(),
        1 => "Brought 1 setting.".to_owned(),
        n => format!("Brought {n} settings."),
    }
}

#[cfg(test)]
mod tests;
