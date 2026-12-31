//! The window's states a gallery page asks for, beyond where Home goes:
//! the ruler open, a title-bar menu, a status panel, Settings in the
//! window's drawer, the transport playing. The same words and the same
//! file as Home's (`STUDIO_LAUNCHER_FOLLOW`, comma-separated), so one line
//! of a list says the whole page:
//!
//! ```text
//! ruler=open | menu=clock|note|timebase|count-in | status=audio|midi|sync
//! settings=audio|midi|privacy | transport=play|stop | at=<seconds>
//! ```
//!
//! A word not given is the window's default (the ruler condensed, nothing
//! open), so walking the pages closes what the last one opened. A headless
//! look draws a new window each time: [`use_follow`] reads the file as it
//! mounts, so the drawn window is in the asked state from its first frame.

use dioxus::prelude::*;

use crate::screen::Screen;
use crate::settings::Section;
use crate::status_icons::Panel;
use crate::title_bar::Menu;

/// What a page asks of the window. `None` for the transport: left as it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct States {
    pub ruler_open: bool,
    pub title_menu: Option<Menu>,
    pub status: Option<Panel>,
    pub settings: Option<Section>,
    /// Playing (`transport=play`) or stopped (`transport=stop`).
    pub playing: Option<bool>,
    /// Where the playhead is put, seconds (`at=20`).
    pub at: Option<f64>,
}

/// The states `asked` names (Home's words, comma-separated); a word that
/// isn't one of these (`setlist=…`, `tab=…`) is Home's, and left to it.
#[must_use]
pub fn states(asked: &str) -> States {
    let mut states = States::default();
    for (name, value) in asked.split(',').filter_map(|word| word.split_once('=')) {
        let value = value.trim().to_ascii_lowercase();
        match name.trim() {
            "ruler" => states.ruler_open = value == "open",
            "menu" => {
                states.title_menu = match value.as_str() {
                    "clock" => Some(Menu::Clock),
                    "note" => Some(Menu::Note),
                    "timebase" => Some(Menu::Timebase),
                    "count-in" | "countin" => Some(Menu::CountIn),
                    _ => None,
                }
            }
            "status" => {
                states.status = match value.as_str() {
                    "audio" => Some(Panel::Audio),
                    "midi" => Some(Panel::Midi),
                    "sync" => Some(Panel::Sync),
                    _ => None,
                }
            }
            "settings" => {
                states.settings = match value.as_str() {
                    "audio" => Some(Section::Audio),
                    "midi" => Some(Section::Midi),
                    "privacy" => Some(Section::Privacy),
                    _ => None,
                }
            }
            "transport" => {
                states.playing = match value.as_str() {
                    "play" | "playing" => Some(true),
                    "stop" | "stopped" => Some(false),
                    _ => None,
                }
            }
            "at" => states.at = value.parse().ok(),
            _ => {}
        }
    }
    states
}

/// `signal` set to `value`, written only when it differs (no redraw for
/// nothing).
fn put<T: PartialEq + 'static>(mut signal: Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

/// The window's view put in `states`: what it draws, not the engine.
pub fn show(screen: &Screen, states: States) {
    put(screen.ruler_open, states.ruler_open);
    put(screen.title_menu, states.title_menu);
    put(screen.status_menu, states.status);
    put(screen.settings_drawer, states.settings);
}

/// The engine's transport put as `states` asks: by the live window only
/// (a drawn one runs nothing).
fn transport(screen: &Screen, states: States) {
    use transport::TransportAction;
    let playing = screen.transport.peek().playing;
    let mut run: Vec<actions::Action> = Vec::new();
    if let Some(seconds) = states.at {
        run.push(TransportAction::Seek { seconds }.into());
    }
    match states.playing {
        Some(true) if !playing => run.push(TransportAction::Play.into()),
        Some(false) | None if playing => run.push(TransportAction::Stop.into()),
        _ => {}
    }
    if !run.is_empty() {
        screen.run_actions(run);
    }
}

/// The window following `STUDIO_LAUNCHER_FOLLOW`'s states: as it mounts
/// (a headless look's window), and, in the live window, each time the file
/// changes (the transport too). Nothing without the variable.
pub fn use_follow(screen: &Screen) {
    let mounting = screen.clone();
    use_hook(move || {
        let Some(file) = crate::launcher::Start::on(&mounting).follow else {
            return;
        };
        if let Ok(asked) = std::fs::read_to_string(file) {
            show(&mounting, states(&asked));
        }
    });
    let following = screen.clone();
    use_future(move || {
        let screen = following.clone();
        async move {
            let Some(file) = crate::launcher::Start::on(&screen).follow else {
                return;
            };
            // A drawn window (no control slot) runs nothing and lives a moment.
            if screen.platform.control.is_none() {
                return;
            }
            let mut seen = None::<String>;
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(200)).await;
                let Ok(asked) = std::fs::read_to_string(&file) else { continue };
                if seen.as_deref() == Some(asked.as_str()) {
                    continue;
                }
                let asked_states = states(&asked);
                show(&screen, asked_states);
                transport(&screen, asked_states);
                seen = Some(asked);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Menu, Panel, Section, States, states};

    #[test]
    fn a_page_s_words_are_the_window_s_states_and_home_s_words_are_left() {
        assert_eq!(states(""), States::default(), "nothing asked: the ruler condensed, nothing open");
        assert!(states("ruler=open").ruler_open);
        assert!(!states("ruler=closed").ruler_open);
        assert_eq!(states("menu=clock").title_menu, Some(Menu::Clock));
        assert_eq!(states("menu=note").title_menu, Some(Menu::Note));
        assert_eq!(states("menu=timebase").title_menu, Some(Menu::Timebase));
        assert_eq!(states("menu=count-in").title_menu, Some(Menu::CountIn));
        assert_eq!(states("status=audio").status, Some(Panel::Audio));
        assert_eq!(states(" status = MIDI ").status, Some(Panel::Midi));
        assert_eq!(states("settings=midi").settings, Some(Section::Midi));
        assert_eq!(states("settings=privacy").settings, Some(Section::Privacy));
        let playing = states("setlist=abc,tab=session,ruler=open,transport=play,at=20.5");
        assert_eq!(
            playing,
            States {
                ruler_open: true,
                playing: Some(true),
                at: Some(20.5),
                ..States::default()
            },
            "Home's words (setlist, tab) aren't the window's"
        );
        assert_eq!(states("menu=nonsense,transport=stop").title_menu, None);
        assert_eq!(states("transport=stop").playing, Some(false));
    }
}
