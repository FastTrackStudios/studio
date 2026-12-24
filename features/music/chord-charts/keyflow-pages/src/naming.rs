//! The windows that ask about a chart as a whole: Chart setup (its title,
//! artist, key, meter, tempo, clef and pickup, each as the open chart has it)
//! and Make a copy, which asks the copy's name. A new chart asks nothing: it
//! opens empty ([`Keyflow::new_chart`]), and is set up whenever that's wanted.

use app_frame::look::{DIM, INK, RIM};
use dioxus::prelude::*;
use notation_view::engraving::Opening;

use crate::actions::PICKUPS;
use crate::arrangement::TOUCH;
use crate::chart::OpenChart;
use crate::parts::ACCENT;
use crate::state::Keyflow;

/// What a chart nobody named is called.
pub const UNNAMED: &str = "Untitled";

/// What is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// How the open chart is set up, opened at one of its parts.
    Setup(Opening),
    /// What a copy of the open one is called.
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

/// The roots a chart's key is offered, as a player calls them.
const ROOTS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

/// The meters a chart is offered.
const METERS: [(u16, u16); 7] = [(4, 4), (3, 4), (2, 4), (5, 4), (6, 8), (7, 8), (12, 8)];

/// The tempos a chart can have.
const TEMPOS: std::ops::RangeInclusive<f64> = 20.0..=400.0;

/// How a chart is set up, as Chart setup shows and writes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    /// Blank for a chart nobody has named.
    pub name: String,
    /// Blank for none.
    pub artist: String,
    /// In the note the meter counts.
    pub tempo: f64,
    /// As it's typed on a chart: `F#`, `Bbm`.
    pub key: String,
    pub meter: (u16, u16),
    /// Blank for the one its notes give it.
    pub clef: String,
    /// How long its pickup is; none: 0 over anything.
    pub pickup: (u8, u8),
}

impl Setup {
    /// `chart`'s, as it is now (one that doesn't read: as far as it's known).
    #[must_use]
    pub fn of(chart: &OpenChart) -> Setup {
        let page = chart.page().unwrap_or_default();
        let header = chart_editing::header_of(&chart.text);
        let (name, artist) = header.title.split_once(" - ").unwrap_or((&header.title, ""));
        let meter = match page.meter {
            (0, _) | (_, 0) => (4, 4),
            (over, under) => (over.into(), under.into()),
        };
        let note = app_frame::song::NoteValue::counted_in(meter.0, meter.1);
        Setup {
            name: name.trim().to_owned(),
            artist: artist.trim().to_owned(),
            tempo: app_frame::song::shown_bpm(page.tempo.unwrap_or(120.0), note),
            key: page.key.clone().unwrap_or_else(|| "C".to_owned()),
            meter,
            clef: header.clef,
            pickup: page.bars().next().filter(|bar| bar.pickup).map_or((0, 4), |bar| bar.meter),
        }
    }

    /// `chart` set up like this, where it differs from `was`: nothing else of
    /// it is touched.
    pub(crate) fn write_on(&self, was: &Setup, chart: &mut OpenChart) -> Result<(), String> {
        use chart::{ChartAction, HeaderField};
        let apply = |action: ChartAction, chart: &mut OpenChart| chart.apply(&action).map_err(|why| why.to_string());
        let tidy = |typed: &str| typed.split_whitespace().collect::<Vec<_>>().join(" ");
        let (name, artist) = (tidy(&self.name), tidy(&self.artist));
        if (&name, &artist) != (&was.name, &was.artist) {
            let value = match (name.is_empty(), artist.is_empty()) {
                (true, _) => return Err("Give it a title first".to_owned()),
                (false, true) => name,
                (false, false) => format!("{name} - {artist}"),
            };
            apply(
                ChartAction::SetHeader {
                    field: HeaderField::Title,
                    value,
                },
                chart,
            )?;
        }
        if self.tempo != was.tempo || self.meter != was.meter {
            // As typed: the note its meter counts, a dotted quarter in 6/8.
            let note = app_frame::song::NoteValue::counted_in(self.meter.0, self.meter.1);
            chart.set_tempo(Some(self.tempo / note.per_quarter()), Some(self.meter))?;
        }
        if self.key != was.key {
            apply(
                ChartAction::SetKey {
                    bar: 1,
                    key: self.key.clone(),
                },
                chart,
            )?;
        }
        if self.clef != was.clef {
            apply(
                ChartAction::SetHeader {
                    field: HeaderField::Clef,
                    value: self.clef.clone(),
                },
                chart,
            )?;
        }
        if self.pickup != was.pickup {
            apply(
                ChartAction::SetPickup {
                    numerator: self.pickup.0,
                    denominator: self.pickup.1,
                },
                chart,
            )?;
        }
        Ok(())
    }
}

/// What a chart's title says it's called, its artist and subtitle left out;
/// none when nobody has named it.
#[must_use]
pub fn title_in(text: &str) -> Option<String> {
    let title = chart_editing::header_of(text).title;
    let name = title.split(" - ").next().unwrap_or_default().trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Whether `name` is one a chart nobody has named is filed under.
#[must_use]
pub fn is_unnamed(name: &str) -> bool {
    name.strip_prefix(UNNAMED)
        .is_some_and(|rest| rest.is_empty() || rest.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok()))
}

/// The tempo typed, or why it isn't one.
fn tempo_of(typed: &str) -> Result<f64, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(120.0);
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
    // As the chart is when it's opened; what is pressed Done differs from this.
    let was = use_hook(|| {
        if let Naming::Setup(_) = what {
            keyflow.flush_typed();
        }
        std::rc::Rc::new(Setup::of(&keyflow.chart.peek()))
    });
    let setup = what != Naming::Copy;
    let mut typed = use_signal(|| match what {
        Naming::Setup(_) => was.name.clone(),
        Naming::Copy => format!("{} copy", keyflow.chart.peek().title),
    });
    let mut artist = use_signal(|| was.artist.clone());
    let tempo_was = format!("{}", (was.tempo * 100.0).round() / 100.0);
    let mut tempo = use_signal(|| tempo_was.clone());
    let mut root = use_signal(|| was.key.trim_end_matches('m').to_owned());
    let mut minor = use_signal(|| was.key.ends_with('m'));
    let mut meter = use_signal(|| was.meter);
    let mut clef = use_signal(|| was.clef.clone());
    let mut pickup = use_signal(|| was.pickup);
    let by_itself =
        use_hook(|| keyflow_lang::parse(keyflow.chart.peek().text.as_str()).map_or(chart::CLEFS[0], |chart| chart.clef_of_notes().word()));
    let (heading, does) = match what {
        Naming::Setup(_) => ("Chart setup", "Done"),
        Naming::Copy => ("Make a copy", "Copy"),
    };
    let mut refused = use_signal(|| None::<String>);
    // The field typed in has the lit rim.
    let starts = match what {
        Naming::Setup(Opening::Tempo) => Field::Tempo,
        // Keys and meters are pressed: no field, so no keyboard over them.
        Naming::Setup(Opening::Key | Opening::Meter) => Field::None,
        Naming::Setup(Opening::Title) | Naming::Copy => Field::Name,
    };
    let mut typing_in = use_signal(|| starts);
    let rim = move |field: Field| if typing_in() == field { ACCENT } else { RIM };
    let had = was.clone();
    let make = use_callback(move |()| {
        let made = match what {
            Naming::Setup(_) => {
                // One left as it was is what it was, not what it was rounded to.
                let kept = (*tempo.peek() == tempo_was).then_some(Ok(had.tempo));
                kept.unwrap_or_else(|| tempo_of(&tempo.peek())).and_then(|tempo| {
                    keyflow.set_up(
                        &had,
                        &Setup {
                            name: typed.peek().clone(),
                            artist: artist.peek().clone(),
                            tempo,
                            key: format!("{}{}", root.peek(), if *minor.peek() { "m" } else { "" }),
                            meter: *meter.peek(),
                            clef: clef.peek().clone(),
                            pickup: *pickup.peek(),
                        },
                    )
                })
            }
            Naming::Copy => keyflow.copy_chart(&named(&typed.peek())),
        };
        match made {
            Ok(()) => naming.set(None),
            Err(why) => refused.set(Some(why)),
        }
    });
    // 16 px on a phone, or Safari zooms the page to the field.
    let (height, font) = if keyflow.phone() { (TOUCH, 16) } else { (32.0, 14) };
    let width = if setup { 480 } else { 420 };
    // Taller than a short window, its fields scroll between the heading and
    // the buttons, which are always in view.
    let scrolls = match setup {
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
            "Enter" => make.call(()),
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
                tabindex: -1,
                // Opened at something pressed, not typed, the keys are still this window's.
                onmounted: move |event: MountedEvent| async move {
                    if starts == Field::None {
                        let _ = event.set_focus(true).await;
                    }
                },
                onkeydown: move |event| keys(event),
                aria_label: heading,
                style: "width:100%; max-width:{width}px; max-height:100%; display:flex; flex-direction:column; overflow:hidden; box-sizing:border-box; border-radius:16px; background:#1D1E22; border:1px solid {RIM}; color:{INK}; outline:none;",
                onclick: move |event| event.stop_propagation(),
                div { style: "flex:none; padding:{pad}px 18px {gap}px; font-size:17px; font-weight:700;", "{heading}" }
                div { "data-name-fields": "", style: "flex:0 1 auto; min-height:0; overflow-y:{scrolls}; padding:0 18px 2px;",
                    if setup {
                        div { style: "{label} margin-top:0;", "Title" }
                    }
                    input {
                        "data-name-input": "",
                        r#type: "text",
                        aria_label: "What the chart is called",
                        placeholder: if setup { UNNAMED } else { "What is it called?" },
                        autocomplete: "off",
                        value: "{typed}",
                        style: "{field} border:1px solid {rim(Field::Name)};",
                        onfocus: move |_| typing_in.set(Field::Name),
                        onmounted: move |event: MountedEvent| async move {
                            if starts == Field::Name {
                                let _ = event.set_focus(true).await;
                            }
                        },
                        oninput: move |event| {
                            typed.set(event.value());
                            refused.set(None);
                        },
                        onkeydown: move |event| keys(event),
                    }
                    if setup {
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
                                Choice { key: "{each}", hook: "key-{each}", words: crate::theory::shown(each), on: root() == each, height, onpress: move |()| root.set(each.to_owned()) }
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
                                onmounted: move |event: MountedEvent| async move {
                                    if starts == Field::Tempo {
                                        let _ = event.set_focus(true).await;
                                    }
                                },
                                oninput: move |event| {
                                    tempo.set(event.value());
                                    refused.set(None);
                                },
                                onkeydown: move |event| keys(event),
                            }
                            span { style: "font-size:13px; color:{DIM};", "beats a minute" }
                        }
                        div { style: "{label}", "Clef" }
                        div { style: "display:grid; grid-template-columns:repeat({chart::CLEFS.len()}, minmax(0, 1fr)); gap:5px;",
                            for each in chart::CLEFS {
                                Choice {
                                    key: "{each}",
                                    hook: "clef-{each}",
                                    words: if each == "percussion" { "Drums".to_owned() } else { format!("{}{}", each[..1].to_uppercase(), &each[1..]) },
                                    on: if clef.read().is_empty() { each == by_itself } else { *clef.read() == each },
                                    height,
                                    onpress: move |()| clef.set(if each == by_itself { String::new() } else { each.to_owned() }),
                                }
                            }
                        }
                        div { style: "{label}", "Pickup bar" }
                        div { style: "display:grid; grid-template-columns:repeat({PICKUPS.len()}, minmax(0, 1fr)); gap:5px;",
                            for each in PICKUPS.into_iter().rev() {
                                Choice {
                                    key: "{each:?}",
                                    hook: "pickup-{each.0}-{each.1}",
                                    words: if each.0 == 0 { "None".to_owned() } else { format!("{}/{}", each.0, each.1) },
                                    on: pickup() == each,
                                    height,
                                    onpress: move |()| pickup.set(each),
                                }
                            }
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
                        onclick: move |_| make.call(()),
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
    None,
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

    fn new() -> OpenChart {
        OpenChart::new("Untitled", crate::state::new_chart_text())
    }

    #[test]
    fn a_new_chart_is_set_up_in_any_key_and_meter_and_keeps_its_four_empty_bars() {
        for meter in METERS {
            for root in ROOTS {
                for key in [root.to_owned(), format!("{root}m")] {
                    let mut chart = new();
                    let was = Setup::of(&chart);
                    let set = Setup {
                        name: "Harbor Lights".into(),
                        artist: " The  Tides ".into(),
                        tempo: 87.0,
                        key: key.clone(),
                        meter,
                        ..was.clone()
                    };
                    set.write_on(&was, &mut chart).expect("written");
                    let (text, page) = (&chart.text, chart.page().expect("reads"));
                    assert!(text.starts_with("Harbor Lights - The Tides\n"), "{text}");
                    assert_eq!((page.title.as_str(), page.bars().count()), ("Harbor Lights", 4), "{text}");
                    let read = page.key.as_deref().and_then(crate::theory::Key::read);
                    assert_eq!(read, crate::theory::Key::read(&key), "{text}");
                    assert!(
                        text.contains("87bpm") && text.contains(&format!("{}/{}", meter.0, meter.1)),
                        "{text}"
                    );
                    let again = Setup::of(&chart);
                    assert_eq!((again.name.as_str(), again.artist.as_str()), ("Harbor Lights", "The Tides"));
                    assert_eq!((again.tempo.round(), again.meter), (87.0, meter), "read back as it was set: {text}");
                }
            }
        }
    }

    #[test]
    fn set_up_as_it_is_a_chart_is_left_alone_named_or_not() {
        for text in [
            crate::state::new_chart_text(),
            "Fire (Nights Out) - The Band\n#D 97.5bpm 4/4 bass\n\nVS 1\nG\n".to_owned(),
        ] {
            let mut chart = OpenChart::new("x", text.clone());
            let was = Setup::of(&chart);
            was.write_on(&was, &mut chart).expect("nothing to write");
            assert_eq!(
                (chart.text.as_str(), chart.revision),
                (text.as_str(), OpenChart::new("x", "").revision)
            );
        }
    }

    #[test]
    fn a_new_chart_has_no_title_in_its_text_and_a_clef_a_pickup_and_a_key_need_none() {
        let mut chart = new();
        assert_eq!(title_in(&chart.text), None);
        let was = Setup::of(&chart);
        assert_eq!(
            (was.name.as_str(), was.key.as_str(), was.meter, was.tempo),
            ("", "C", (4, 4), 120.0)
        );
        let set = Setup {
            key: "G".into(),
            clef: "bass".into(),
            pickup: (1, 4),
            ..was.clone()
        };
        set.write_on(&was, &mut chart).expect("written");
        let page = chart.page().expect("reads");
        assert_eq!((title_in(&chart.text), page.key.as_deref()), (None, Some("G")), "{}", chart.text);
        let again = Setup::of(&chart);
        assert_eq!((again.clef.as_str(), again.pickup), ("bass", (1, 4)), "{}", chart.text);
        // An artist alone is nothing to print.
        let alone = Setup {
            artist: "The Tides".into(),
            ..again.clone()
        };
        assert!(alone.write_on(&again, &mut chart).is_err());
    }

    #[test]
    fn what_an_unnamed_chart_is_filed_under_is_told_from_a_name() {
        assert!(is_unnamed("Untitled") && is_unnamed("Untitled 12"));
        assert!(!is_unnamed("Untitled Blues") && !is_unnamed("Harbor Lights"));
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
