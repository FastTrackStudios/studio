//! Home: the set's songs (a press puts the lights on one), the set to load,
//! and the venue the stage is.

use dioxus::prelude::*;
use launcher_model::live_fx::{LightAsk, VENUES};
use launcher_model::{Press, RowKind};
use launcher_view::{ChoosingSet, I, Icon, InLauncher, LinkChip};

use crate::parts::clock;
use crate::shell::use_shell;

/// A song of the set, as Home lists it.
#[derive(Debug, Clone, PartialEq)]
struct Song {
    title: String,
    /// Its key, tempo and length, as far as they're known.
    facts: String,
}

fn facts_of(key: Option<&str>, tempo: Option<f64>, length: Option<f64>) -> String {
    let tempo = tempo.map(|tempo| format!("{}", tempo.round()));
    let length = length.map(clock);
    [key.map(str::to_owned), tempo, length]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("  ·  ")
}

/// The link's words without its dot, which is drawn: `voyager · 12 ms`.
fn link_words(words: &str) -> String {
    words.trim_start_matches("Lights · ").replace(" ● ", " · ")
}

#[component]
pub fn HomePage(
    #[props(default)] venue: Option<String>,
    on_light: Callback<LightAsk>,
    #[props(default)] on_settings: Option<EventHandler<()>>,
) -> Element {
    let shell = use_shell();
    let launcher = try_use_context::<InLauncher>();
    let choosing = try_use_context::<ChoosingSet>();
    let signed_out = launcher_view::editing::use_sign_in();
    // Whose lights this device plays, and the sheet that picks them.
    let link = try_use_context::<LinkChip>().and_then(|LinkChip(chip, open)| Some((chip.read().clone()?, open?)));
    let (_, set) = launcher.map(InLauncher::names).unwrap_or_default();
    let on = launcher.map_or(0, |launcher| launcher.at.read().song);
    let songs: Vec<Song> = launcher.map_or_else(Vec::new, |launcher| {
        let order = launcher.order.read();
        order.as_ref().filter(|_| !set.is_empty()).map_or_else(Vec::new, |order| {
            order
                .songs()
                .into_iter()
                .map(|row| {
                    let facts = match &row.what {
                        RowKind::Song { key, tempo, length, .. } => facts_of(key.as_deref(), *tempo, *length),
                        _ => String::new(),
                    };
                    Song {
                        title: row.title.clone(),
                        facts,
                    }
                })
                .collect()
        })
    });
    let load = move |_| {
        if let Some(ChoosingSet(mut choosing)) = choosing {
            choosing.set(true);
        }
    };
    rsx! {
        div { class: "gn-home", "data-ignition-home": "",
            div { class: "gn-home-head",
                b { if set.is_empty() { "No setlist" } else { "{set}" } }
                button { class: "gn-key", "data-home-press": "load-set", onclick: load,
                    Icon { name: I::Setlist, size: 18 }
                    if set.is_empty() { "Load" } else { "Change" }
                }
            }
            if let Some(sign_in) = signed_out.filter(|_| set.is_empty()) {
                launcher_view::editing::AskSignIn { sign_in }
            }
            div { class: "gn-songs",
                for (n , song) in songs.into_iter().enumerate() {
                    button { key: "{n}", class: if n == on { "gn-line on" } else if n < on { "gn-line done-with" } else { "gn-line" }, "data-home-song": "{song.title}",
                        onclick: move |_| {
                            let mut home = shell.home;
                            if let Some(launcher) = launcher && n != on {
                                launcher.press.call(Press::Step(n as isize - on as isize));
                            }
                            home.set(false);
                        },
                        span { class: "gn-line-n", "{n + 1}" }
                        b { "{song.title}" }
                        i { "{song.facts}" }
                    }
                }
            }
            if let Some(((words, dot), open)) = link {
                div { class: "gn-home-head", b { "Lights machine" } }
                div { class: "gn-venues",
                    button { class: "gn-key link", "data-ignition-link": "{dot}", onclick: move |_| open.call(()),
                        span { class: "gn-link-dot d-{dot}" }
                        b { {link_words(&words)} }
                        Icon { name: I::ChevRight, size: 18 }
                    }
                }
            }
            div { class: "gn-home-head", b { "Venue" } }
            div { class: "gn-venues",
                for (id , name) in VENUES {
                    button { key: "{id}", class: "gn-key", "aria-pressed": if venue.as_deref().is_some_and(|venue| venue == name || venue == id) { "true" } else { "false" }, "data-console-venue": "{id}",
                        onclick: move |_| on_light.call(LightAsk::Venue(id.to_owned())),
                        "{name}"
                    }
                }
            }
            if let Some(open) = on_settings {
                button { class: "gn-key gn-home-settings", "data-home-press": "settings", onclick: move |_| open.call(()),
                    Icon { name: I::Settings, size: 18 }
                    "Settings"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_links_words_name_the_machine() {
        assert_eq!(link_words("Lights · voyager ● 12 ms"), "voyager · 12 ms");
        assert_eq!(link_words("On this phone"), "On this phone");
    }

    #[test]
    fn a_songs_facts_say_only_what_is_known() {
        assert_eq!(facts_of(Some("E"), Some(127.6), Some(245.0)), "E  ·  128  ·  4:05");
        assert_eq!(facts_of(None, None, None), "");
    }
}
