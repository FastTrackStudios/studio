//! New chart, and Make a copy, ask what the chart is called before they make
//! it: a chart is filed under its name (on Drive, its song's folder), and
//! what is filed keeps that name, whatever the title on the page is changed
//! to later. A new one is asked its artist, tempo, key and meter too, each
//! with an answer already in it: a name and Enter is still all it takes.

use app_frame::look::{DIM, INK, RIM};
use dioxus::prelude::*;

use crate::arrangement::TOUCH;
use crate::parts::ACCENT;
use crate::state::{Entry, Keyflow};

/// What a chart nobody named is called.
pub const UNNAMED: &str = "Untitled";

/// The chart a name is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// A new one.
    New,
    /// A copy of the open one.
    Copy,
}

/// The name typed as it's used: its spaces trimmed, [`UNNAMED`] for none.
#[must_use]
pub fn named(typed: &str) -> String {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { UNNAMED.to_owned() } else { name }
}

/// `name` as a file or folder can be called: `AC/DC` is `AC-DC`.
#[must_use]
pub fn filed(name: &str) -> String {
    let safe = name.replace(['/', '\\'], "-");
    if safe.trim_matches('.').is_empty() {
        UNNAMED.to_owned()
    } else {
        safe
    }
}

/// The roots a new chart's key can have, as a player calls them.
const ROOTS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

/// The meters a new chart can start in.
const METERS: [(u16, u16); 7] = [(4, 4), (3, 4), (2, 4), (5, 4), (6, 8), (7, 8), (12, 8)];

/// The tempos a chart can have.
const TEMPOS: std::ops::RangeInclusive<f64> = 20.0..=400.0;

/// A chart about to be made.
#[derive(Debug, Clone, PartialEq)]
pub struct Fresh {
    pub name: String,
    /// Blank for none.
    pub artist: String,
    /// In the note the meter counts.
    pub tempo: f64,
    /// As it's typed on a chart: `F#`, `Bbm`.
    pub key: String,
    pub meter: (u16, u16),
}

impl Fresh {
    /// One called `name`, the rest as [`crate::state::new_chart_text`] has it.
    #[must_use]
    pub fn named(name: &str) -> Fresh {
        Fresh {
            name: name.to_owned(),
            artist: String::new(),
            tempo: 120.0,
            key: "C".to_owned(),
            meter: (4, 4),
        }
    }

    /// `entry`, just placed, given what differs from how every chart starts.
    pub(crate) fn write_on(&self, entry: &mut Entry) -> Result<(), String> {
        let start = Fresh::named(&self.name);
        if *self == start {
            return Ok(());
        }
        let mut chart = entry.opened();
        let artist = self.artist.split_whitespace().collect::<Vec<_>>().join(" ");
        if !artist.is_empty() {
            let value = format!("{} - {artist}", entry.title);
            chart
                .apply(&chart::ChartAction::SetHeader {
                    field: chart::HeaderField::Title,
                    value,
                })
                .map_err(|why| why.to_string())?;
        }
        if self.key != start.key {
            chart
                .apply(&chart::ChartAction::SetKey {
                    bar: 1,
                    key: self.key.clone(),
                })
                .map_err(|why| why.to_string())?;
        }
        if self.tempo != start.tempo || self.meter != start.meter {
            // As typed: the note its meter counts, a dotted quarter in 6/8.
            let note = app_frame::song::NoteValue::counted_in(self.meter.0, self.meter.1);
            chart.set_tempo(Some(self.tempo / note.per_quarter()), Some(self.meter))?;
        }
        entry.text = chart.text;
        entry.song = chart.song;
        Ok(())
    }
}

/// The tempo typed, or why it isn't one.
fn tempo_of(typed: &str) -> Result<f64, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(Fresh::named("").tempo);
    }
    typed
        .parse::<f64>()
        .ok()
        .filter(|bpm| TEMPOS.contains(bpm))
        .ok_or_else(|| format!("A tempo is a number from {} to {}", TEMPOS.start(), TEMPOS.end()))
}

/// The question, over the window while it's asked.
#[component]
pub fn NameChart() -> Element {
    let keyflow: Keyflow = use_context();
    match (keyflow.naming)() {
        Some(what) => rsx! { Asked { what } },
        None => rsx! {},
    }
}

#[component]
fn Asked(what: Naming) -> Element {
    let keyflow: Keyflow = use_context();
    let mut naming = keyflow.naming;
    let mut typed = use_signal(|| match what {
        Naming::New => String::new(),
        Naming::Copy => format!("{} copy", keyflow.chart.peek().title),
    });
    let new = what == Naming::New;
    let mut artist = use_signal(String::new);
    let mut tempo = use_signal(|| "120".to_owned());
    let mut root = use_signal(|| "C");
    let mut minor = use_signal(|| false);
    let mut meter = use_signal(|| METERS[0]);
    let (heading, does) = match what {
        Naming::New => ("New chart", "Create"),
        Naming::Copy => ("Make a copy", "Copy"),
    };
    let mut refused = use_signal(|| None::<String>);
    // The field typed in has the lit rim.
    let mut typing_in = use_signal(|| Field::Name);
    let rim = move |field: Field| if typing_in() == field { ACCENT } else { RIM };
    let mut make = move || {
        let name = named(&typed.peek());
        let made = match what {
            Naming::New => tempo_of(&tempo.peek()).and_then(|tempo| {
                let key = format!("{}{}", root.peek(), if *minor.peek() { "m" } else { "" });
                keyflow.start_chart(&Fresh {
                    name,
                    artist: artist.peek().clone(),
                    tempo,
                    key,
                    meter: *meter.peek(),
                })
            }),
            Naming::Copy => keyflow.copy_chart(&name),
        };
        match made {
            Ok(()) => naming.set(None),
            Err(why) => refused.set(Some(why)),
        }
    };
    // 16 px on a phone, or Safari zooms the page to the field.
    let (height, font) = if keyflow.phone() { (TOUCH, 16) } else { (32.0, 14) };
    let width = if new { 480 } else { 420 };
    // Taller than a short window, its fields scroll between the heading and
    // the buttons, which are always in view.
    let scrolls = match new {
        // A browser draws a scrollbar only when there is something to scroll; the desktop's page knows no `auto`.
        true if cfg!(target_arch = "wasm32") => "auto",
        true => "scroll",
        false => "hidden",
    };
    // Near the top: a phone's keyboard covers the lower half. A phone on
    // its side has no height to leave over it.
    let short = keyflow.viewport.read().is_some_and(|(_, height)| height < SHORT);
    let (over, under) = if short { ("8px", 8) } else { ("12vh", 16) };
    let (pad, gap) = if short { (10, 8) } else { (18, 12) };
    let button = format!("height:{height}px; padding:0 18px; border-radius:10px; font-size:{font}px; font-weight:600; cursor:pointer;");
    let field = format!(
        "width:100%; height:{height}px; box-sizing:border-box; padding:0 12px; border-radius:10px; outline:none; background:#0D0E10; color:inherit; font-size:{font}px;"
    );
    let label = format!("font-size:12px; font-weight:600; color:{DIM}; margin:12px 0 5px;");
    // A field's keys are its own, never the window's.
    let mut keys = move |event: KeyboardEvent| {
        event.stop_propagation();
        match event.key().to_string().as_str() {
            "Enter" => make(),
            "Escape" => naming.set(None),
            _ => {}
        }
    };
    rsx! {
        div {
            "data-name-chart": "",
            style: "position:absolute; inset:0; z-index:50; display:flex; align-items:flex-start; justify-content:center; box-sizing:border-box; padding:max({over}, env(safe-area-inset-top)) 16px {under}px; background:rgba(0,0,0,0.55);",
            onclick: move |_| naming.set(None),
            div {
                role: "dialog",
                aria_label: heading,
                style: "width:100%; max-width:{width}px; max-height:100%; display:flex; flex-direction:column; overflow:hidden; box-sizing:border-box; border-radius:16px; background:#1D1E22; border:1px solid {RIM}; color:{INK};",
                onclick: move |event| event.stop_propagation(),
                div { style: "flex:none; padding:{pad}px 18px {gap}px; font-size:17px; font-weight:700;", "{heading}" }
                div { "data-name-fields": "", style: "flex:0 1 auto; min-height:0; overflow-y:{scrolls}; padding:0 18px 2px;",
                    if new {
                        div { style: "{label} margin-top:0;", "Name" }
                    }
                    input {
                        "data-name-input": "",
                        r#type: "text",
                        aria_label: "What the chart is called",
                        placeholder: "What is it called?",
                        autocomplete: "off",
                        value: "{typed}",
                        style: "{field} border:1px solid {rim(Field::Name)};",
                        onfocus: move |_| typing_in.set(Field::Name),
                        onmounted: move |event: MountedEvent| async move {
                            let _ = event.set_focus(true).await;
                        },
                        oninput: move |event| {
                            typed.set(event.value());
                            refused.set(None);
                        },
                        onkeydown: move |event| keys(event),
                    }
                    if new {
                        div { style: "{label}", "Artist" }
                        input {
                            "data-new-artist": "",
                            r#type: "text",
                            aria_label: "Who the song is by",
                            placeholder: "Optional",
                            autocomplete: "off",
                            value: "{artist}",
                            style: "{field} border:1px solid {rim(Field::Artist)};",
                            onfocus: move |_| typing_in.set(Field::Artist),
                            oninput: move |event| artist.set(event.value()),
                            onkeydown: move |event| keys(event),
                        }
                        div { style: "{label}", "Key" }
                        div { style: "display:grid; grid-template-columns:repeat(6, minmax(0, 1fr)); gap:5px;",
                            for each in ROOTS {
                                Choice { key: "{each}", hook: "key-{each}", words: crate::theory::shown(each), on: root() == each, height, onpress: move |()| root.set(each) }
                            }
                        }
                        div { style: "display:grid; grid-template-columns:repeat(2, minmax(0, 1fr)); gap:5px; margin-top:5px;",
                            Choice { hook: "major", words: "Major", on: !minor(), height, onpress: move |()| minor.set(false) }
                            Choice { hook: "minor", words: "Minor", on: minor(), height, onpress: move |()| minor.set(true) }
                        }
                        div { style: "{label}", "Meter" }
                        div { style: "display:grid; grid-template-columns:repeat(7, minmax(0, 1fr)); gap:5px;",
                            for each in METERS {
                                Choice { key: "{each:?}", hook: "meter-{each.0}-{each.1}", words: "{each.0}/{each.1}", on: meter() == each, height, onpress: move |()| meter.set(each) }
                            }
                        }
                        div { style: "{label}", "Tempo" }
                        div { style: "display:flex; align-items:center; gap:8px;",
                            input {
                                "data-new-tempo": "",
                                r#type: "text",
                                inputmode: "decimal",
                                aria_label: "Beats a minute",
                                autocomplete: "off",
                                value: "{tempo}",
                                style: "{field} width:96px; border:1px solid {rim(Field::Tempo)};",
                                onfocus: move |_| typing_in.set(Field::Tempo),
                                oninput: move |event| {
                                    tempo.set(event.value());
                                    refused.set(None);
                                },
                                onkeydown: move |event| keys(event),
                            }
                            span { style: "font-size:13px; color:{DIM};", "beats a minute" }
                        }
                    }
                }
                if let Some(why) = refused() {
                    div { "data-name-refused": "", style: "flex:none; padding:8px 18px 0; font-size:13px; color:{DIM};", "{why}" }
                }
                div { style: "flex:none; display:flex; justify-content:flex-end; gap:10px; padding:{gap}px 18px {pad}px;",
                    button {
                        "data-name-cancel": "",
                        style: "{button} border:1px solid {RIM}; background:transparent; color:{INK};",
                        onclick: move |_| naming.set(None),
                        "Cancel"
                    }
                    button {
                        "data-name-make": "",
                        style: "{button} border:none; background:{ACCENT}; color:#ffffff;",
                        onclick: move |_| make(),
                        "{does}"
                    }
                }
            }
        }
    }
}

/// A window shorter than this, px, is all the naming window's to fill.
const SHORT: f64 = 480.0;

/// A field of the window that is typed in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Artist,
    Tempo,
}

/// One answer of a few, lit when it's the one.
#[component]
pub(crate) fn Choice(hook: String, words: String, on: bool, height: f64, onpress: EventHandler<()>) -> Element {
    let (bg, ink, rim) = if on {
        (ACCENT, "#ffffff", ACCENT)
    } else {
        ("transparent", INK, RIM)
    };
    rsx! {
        div {
            "data-new-choice": "{hook}",
            "data-on": "{on}",
            role: "button",
            style: "height:{height}px; min-width:0; box-sizing:border-box; display:flex; align-items:center; justify-content:center; border-radius:8px; border:1px solid {rim}; \
                    background:{bg}; color:{ink}; font-size:13px; font-weight:600; white-space:nowrap; cursor:pointer;",
            onclick: move |_| onpress.call(()),
            "{words}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed() -> Entry {
        Entry {
            title: "Harbor Lights".into(),
            from: "harbor-lights.kf".into(),
            text: crate::state::new_chart_text("Harbor Lights"),
            song: None,
            snippet: false,
            unread: false,
        }
    }

    #[test]
    fn a_new_chart_has_what_it_was_given_and_its_four_empty_bars_in_any_key_and_meter() {
        for meter in METERS {
            for root in ROOTS {
                for key in [root.to_owned(), format!("{root}m")] {
                    let mut entry = placed();
                    let fresh = Fresh {
                        artist: " The  Tides ".into(),
                        tempo: 87.0,
                        key: key.clone(),
                        meter,
                        ..Fresh::named("Harbor Lights")
                    };
                    fresh.write_on(&mut entry).expect("written");
                    let page = entry.opened().page().unwrap_or_else(|why| panic!("{why:?}: {}", entry.text));
                    assert!(entry.text.starts_with("Harbor Lights - The Tides\n"), "{}", entry.text);
                    assert_eq!(page.title, "Harbor Lights", "{}", entry.text);
                    assert_eq!(page.bars().count(), 4, "{meter:?} {key}: {}", entry.text);
                    let read = page.key.as_deref().and_then(crate::theory::Key::read);
                    assert_eq!(read, crate::theory::Key::read(&key), "{}", entry.text);
                    assert!(
                        entry.text.contains("87bpm") && entry.text.contains(&format!("{}/{}", meter.0, meter.1)),
                        "{}",
                        entry.text
                    );
                }
            }
        }
    }

    #[test]
    fn a_new_chart_only_named_is_as_every_chart_starts() {
        let mut entry = placed();
        Fresh::named("Harbor Lights").write_on(&mut entry).expect("written");
        assert_eq!(entry, placed());
    }

    #[test]
    fn a_tempo_is_a_number_a_song_can_have() {
        assert_eq!(tempo_of(" 92.5 "), Ok(92.5));
        assert_eq!(tempo_of(""), Ok(120.0));
        assert!(tempo_of("fast").is_err() && tempo_of("0").is_err() && tempo_of("NaN").is_err());
    }

    #[test]
    fn a_name_is_tidied_and_none_is_untitled() {
        assert_eq!(named("  Harbor   Lights "), "Harbor Lights");
        assert_eq!(named(" "), "Untitled");
    }

    #[test]
    fn a_name_no_folder_can_have_is_filed_as_one_it_can() {
        assert_eq!(filed("North/South"), "North-South");
        assert_eq!(filed(".."), "Untitled");
        assert_eq!(filed("Harbor Lights"), "Harbor Lights");
    }
}
