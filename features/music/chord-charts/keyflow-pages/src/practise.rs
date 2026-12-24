//! Practising a chart: how fast it plays (its recording keeps its pitch),
//! the bars played round and round, and a click under it all. Each song's
//! own, and only heard: the chart, its song and anyone joined to it never
//! change.
//!
//! The player is told a song already practised ([`Heard::practised`]): its
//! tempos, items and recordings placed as they come at that speed, so every
//! player plays it with nothing of its own to do. The window goes on
//! counting in the song's own seconds, and only what goes to the player and
//! comes from it is in the player's ([`Practice::to_player`]).

use app_frame::look::{DIM, INK, PILL, RIM};
use chart::ChartPage;
use chart_midi::band::Players;
use dioxus::prelude::*;
use item::{Fade, Item};
use tempo_map::{TempoMap, TempoPoint};

use crate::actions::Action;
use crate::parts::ACCENT;
use crate::playback::{Heard, Reference};
use crate::state::Keyflow;

/// The slowest and the fastest a chart is practised, and a step between.
pub const SLOWEST: f64 = 0.5;
pub const FASTEST: f64 = 1.5;
const STEP: f64 = 0.05;

/// What of a chart with a melody is played, to play the rest yourself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Plays {
    #[default]
    All,
    Chords,
    Melody,
}

impl Plays {
    /// What a press goes on to.
    #[must_use]
    pub fn next(self) -> Plays {
        match self {
            Plays::All => Plays::Chords,
            Plays::Chords => Plays::Melody,
            Plays::Melody => Plays::All,
        }
    }

    /// `item` (voiced for the piano) with only this in it.
    fn only(self, item: Item) -> Item {
        let Some(mut notes) = midi_item::MidiItem::of(&item).filter(|_| self != Plays::All) else {
            return item;
        };
        notes
            .notes
            .retain(|_, note| (note.channel >= chart_midi::MELODY_CHANNEL) == (self == Plays::Melody));
        Item {
            data: notes.write_into(&item.data),
            ..item
        }
    }
}

/// How one song is practised.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Practice {
    /// How fast: 1 is the song's own tempo.
    pub speed: f64,
    /// The bars played round, first to last.
    pub looped: Option<(u32, u32)>,
    /// A click on every beat, not only the count-in's.
    pub click: bool,
    pub plays: Plays,
}

impl Default for Practice {
    fn default() -> Practice {
        Practice {
            speed: 1.0,
            looped: None,
            click: false,
            plays: Plays::All,
        }
    }
}

impl Practice {
    /// `speed`, held to what a song is practised at, to the percent.
    #[must_use]
    pub fn at(self, speed: f64) -> Practice {
        let speed = if speed.is_finite() {
            (speed.clamp(SLOWEST, FASTEST) * 100.0).round() / 100.0
        } else {
            1.0
        };
        Practice { speed, ..self }
    }

    /// Five percent faster (`by` 1) or slower (-1), on the fives.
    #[must_use]
    pub fn stepped(self, by: i8) -> Practice {
        let fives = self.speed / STEP;
        let next = if by > 0 {
            (fives + 0.01).floor() + 1.0
        } else {
            (fives - 0.01).ceil() - 1.0
        };
        self.at(next * STEP)
    }

    /// The song's second `seconds` on the player's timeline.
    #[must_use]
    pub fn to_player(self, seconds: f64) -> f64 {
        seconds / self.speed
    }

    /// The player's second `seconds` on the song's timeline.
    #[must_use]
    pub fn from_player(self, seconds: f64) -> f64 {
        seconds * self.speed
    }

    /// Where playing from `at` starts: there, or the loop's start when it's
    /// outside the loop.
    #[must_use]
    pub fn starting(self, page: &ChartPage, at: f64) -> f64 {
        match self.looped.and_then(|bars| span(page, bars, at)) {
            Some((from, to)) if at < from || at >= to => from,
            _ => at,
        }
    }
}

/// When the bars `from` to `to` play, seconds: on the pass `at` is in, else
/// the first. None: not bars of the page, or they never follow each other.
#[must_use]
pub fn span(page: &ChartPage, (from, to): (u32, u32), at: f64) -> Option<(f64, f64)> {
    let (first, last) = (page.bar(from)?, page.bar(to)?);
    let passes = || {
        first.plays.iter().filter_map(|(start, _)| {
            let end = last
                .plays
                .iter()
                .map(|(_, end)| *end)
                .filter(|end| end > start)
                .min_by(f64::total_cmp)?;
            Some((*start, end))
        })
    };
    passes().find(|(start, end)| *start <= at && at < *end).or_else(|| passes().next())
}

/// The bars of the section playing `at`, first to last (the first section
/// before the song starts).
#[must_use]
pub fn section_at(page: &ChartPage, at: f64) -> Option<(u32, u32)> {
    let playing = page.playing(at).map(|bar| bar.number);
    let bars = |section: &chart::PageSection| Some((section.bars.first()?.number, section.bars.last()?.number));
    let mut all = page.sections.iter().filter_map(bars);
    match playing {
        Some(bar) => all.find(|(from, to)| (*from..=*to).contains(&bar)),
        None => all.next(),
    }
}

/// `map` at `speed`: each tempo that much faster, each change that much sooner.
fn tempo_at(map: &TempoMap, speed: f64) -> TempoMap {
    let points = map.points().iter().map(|point| TempoPoint {
        at: point.at / speed,
        bpm: point.bpm * speed,
        ..*point
    });
    TempoMap::from_points(map.bpm * speed, map.signature, points)
}

/// `item` where it comes at `speed`.
fn placed_at(item: &Item, speed: f64) -> Item {
    let fade = |fade: &Fade| Fade {
        seconds: fade.seconds / speed,
        ..*fade
    };
    Item {
        position: item.position / speed,
        length: item.length / speed,
        fade_in: fade(&item.fade_in),
        fade_out: fade(&item.fade_out),
        ..item.clone()
    }
}

impl Heard {
    /// This, practised: `looped` is the loop's bars in the song's seconds.
    #[must_use]
    pub fn practised(self, practice: Practice, looped: Option<(f64, f64)>) -> Heard {
        let speed = practice.speed;
        let sooner = |span: (f64, f64)| (span.0 / speed, span.1 / speed);
        let heard = Heard {
            click: practice.click,
            looped: looped.map(sooner),
            item: practice.plays.only(self.item),
            ..self
        };
        // As it is, note for note, at the song's own speed.
        if speed == 1.0 {
            return heard;
        }
        let recording = |reference: &Reference| {
            let placed = placed_at(&reference.item, speed);
            Reference {
                item: Item {
                    rate: placed.rate * speed,
                    preserve_pitch: true,
                    ..placed
                },
                file: reference.file.clone(),
            }
        };
        Heard {
            item: placed_at(&heard.item, speed),
            band: heard.band.as_ref().map(|band| placed_at(band, speed)),
            tempo: tempo_at(&heard.tempo, speed),
            references: heard.references.iter().map(recording).collect(),
            count_in: heard.count_in.map(sooner),
            ..heard
        }
    }
}

/// How the song is practised: slower and faster with the speed between them
/// (double-click: its own; Alt+double-click: typed), the loop, the click,
/// and, with a melody, which of it and the chords is played.
/// `tall`: a thumb's targets (a phone's row).
#[component]
pub fn PractisePill(#[props(default)] tall: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let practice = keyflow.practice();
    let mut typing = use_signal(|| false);
    let (height, wide, size) = if tall { (44, 48, 15) } else { (30, 24, 11) };
    let changed = practice.speed != 1.0;
    let speed = if changed { "#ffffff" } else { DIM };
    let percent = (practice.speed * 100.0).round();
    let button = |action: Action, on: bool, glyph: Element| pressed(keyflow, (height, wide), action, on, glyph);
    rsx! {
        div { "data-practise": "{percent}", style: "flex:none; display:flex; align-items:center; gap:2px; height:{height}px; padding:0 3px; box-sizing:border-box; border-radius:{height / 2}px; border:1px solid {RIM}; background:{PILL};",
            {button(Action::Speed(-1), false, rsx! { path { d: "M4 8h8" } })}
            if typing() {
                input {
                    "data-field": "speed",
                    r#type: "text",
                    inputmode: "numeric",
                    value: "{percent}",
                    style: "width:44px; border:0; outline:none; background:transparent; color:{INK}; text-align:center; font-size:{size.max(16)}px; font-weight:700;",
                    onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        if event.key().to_string() == "Escape" { typing.set(false); }
                    },
                    onchange: move |event: FormEvent| {
                        if let Ok(typed) = event.value().trim().trim_end_matches('%').parse::<f64>() {
                            keyflow.practise(|now| now.at(typed / 100.0));
                        }
                        typing.set(false);
                    },
                    onblur: move |_| typing.set(false),
                }
            } else {
                div {
                    "data-speed": "{percent}",
                    title: "Speed: double-click for the song's own, Alt+double-click to type it",
                    style: "min-width:{wide + 14}px; text-align:center; font-size:{size}px; font-weight:700; font-variant-numeric:tabular-nums; color:{speed}; cursor:default; user-select:none; -webkit-user-select:none;",
                    ondoubleclick: move |event: MouseEvent| {
                        if event.modifiers().alt() { typing.set(true); } else { keyflow.practise(|now| now.at(1.0)); }
                    },
                    "{percent}%"
                }
            }
            {button(Action::Speed(1), false, rsx! { path { d: "M4 8h8M8 4v8" } })}
            {button(Action::Loop, practice.looped.is_some(), rsx! { path { d: "M11 2l2.5 2.5L11 7M13.5 4.5H5A2.5 2.5 0 0 0 2.5 7v1M5 14l-2.5-2.5L5 9M2.5 11.5H11A2.5 2.5 0 0 0 13.5 9V8" } })}
            {button(Action::Click, practice.click, rsx! { path { d: "M5.5 2.5h5L13 13.5H3zM8 11l4-7" } })}
            if (keyflow.has_melody)() {
                {button(Action::Plays, practice.plays != Plays::All, match practice.plays {
                    // Chords as a stack of notes, the tune as one; both, side by side.
                    Plays::All => rsx! { path { d: "M2 5h4M2 8h4M2 11h4M10.5 11.5V3l3 2" } circle { cx: "9", cy: "11.5", r: "1.5" } },
                    Plays::Chords => rsx! { path { d: "M5 4.5h6M5 8h6M5 11.5h6" } },
                    Plays::Melody => rsx! { path { d: "M8.5 12V3l3.5 2.5" } circle { cx: "6.5", cy: "12", r: "2" } },
                })}
            }
        }
    }
}

/// A button of a pill `height` high, `wide` across: `action`'s, lit when it's `on`.
fn pressed(keyflow: Keyflow, (height, wide): (i32, i32), action: Action, on: bool, glyph: Element) -> Element {
    let ink = if on { "#ffffff" } else { INK };
    let ground = if on { ACCENT } else { "transparent" };
    rsx! {
        div {
            "data-action": "{action.id()}",
            "data-on": "{on}",
            role: "button",
            title: action.tip(&action.label()),
            "aria-label": "{action.label()}",
            style: "flex:none; width:{wide}px; height:{height - 6}px; border-radius:{(height - 6) / 2}px; display:flex; align-items:center; justify-content:center; background:{ground}; color:{ink}; cursor:pointer; touch-action:manipulation;",
            onclick: move |_| keyflow.run(action),
            svg { width: "14", height: "14", view_box: "0 0 16 16", fill: "none", stroke: ink, stroke_width: "1.5", stroke_linecap: "round", stroke_linejoin: "round", {glyph} }
        }
    }
}

/// Who plays along with the piano: the bass, and the drums, each on or off.
/// `tall`: a thumb's targets.
#[component]
pub fn PlayersPill(#[props(default)] tall: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let players = (keyflow.players)();
    // The whole target is 44 high for a thumb: the pill's edge is round it.
    let (height, wide) = if tall { (50, 48) } else { (30, 24) };
    rsx! {
        div { "data-players": "{named(players)}", style: "flex:none; display:flex; align-items:center; gap:2px; height:{height}px; padding:0 3px; box-sizing:border-box; border-radius:{height / 2}px; border:1px solid {RIM}; background:{PILL};",
            // A bass clef, and a drum with its stick.
            {pressed(keyflow, (height, wide), Action::Bass, players.bass, rsx! { path { d: "M4 6a3.2 3.2 0 1 1 6.2 1.2C9.5 10 7.3 12 3.5 13.5M13 5v.1M13 8.5v.1" } circle { cx: "5.2", cy: "6.2", r: "0.8" } })}
            {pressed(keyflow, (height, wide), Action::Drums, players.drums, rsx! { path { d: "M2.5 7.5v4c0 1.2 2.5 2.2 5.5 2.2s5.5-1 5.5-2.2v-4M13 1.5L8.5 6.5" } ellipse { cx: "8", cy: "7.5", rx: "5.5", ry: "2.2" } })}
        }
    }
}

/// `players` as they're remembered: who plays, by name.
#[must_use]
pub fn named(players: Players) -> String {
    let names = [("bass", players.bass), ("drums", players.drums)];
    let playing: Vec<&str> = names.into_iter().filter(|(_, plays)| *plays).map(|(name, _)| name).collect();
    playing.join(" ")
}

/// Who [`named`] says.
#[must_use]
pub fn players_named(names: &str) -> Players {
    let plays = |name: &str| names.split_whitespace().any(|said| said == name);
    Players {
        bass: plays("bass"),
        drums: plays("drums"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn practised_page() -> ChartPage {
        // Four bars at 120 (two seconds each), bars 2 and 3 played twice.
        let text = "Round\n120bpm 4/4 #G\n\nVS 4\nG\n|: C | D :|\nG\n";
        chart_editing::page_of(text, &TempoMap::default(), "x").expect("a page")
    }

    #[test]
    fn the_speed_steps_by_fives_and_stops_at_its_ends() {
        let now = Practice::default();
        assert_eq!(now.stepped(-1).speed, 0.95);
        assert_eq!(now.at(0.83).stepped(1).speed, 0.85);
        assert_eq!(now.at(0.83).stepped(-1).speed, 0.8);
        assert_eq!(now.at(0.85).stepped(-1).speed, 0.8);
        assert_eq!((0..40).fold(now, |at, _| at.stepped(-1)).speed, SLOWEST);
        assert_eq!((0..40).fold(now, |at, _| at.stepped(1)).speed, FASTEST);
        assert_eq!(now.at(f64::NAN).speed, 1.0);
        let slow = now.at(0.7);
        assert!((slow.from_player(slow.to_player(12.3)) - 12.3).abs() < 1e-9);
    }

    #[test]
    fn a_loop_is_its_bars_on_the_pass_being_heard() {
        let page = practised_page();
        let of = |bars, at| span(&page, bars, at).unwrap();
        assert_eq!(of((1, 1), 0.0), (0.0, 2.0));
        assert_eq!(of((2, 3), 0.0), (2.0, 6.0), "the first pass from outside it");
        assert_eq!(of((2, 3), 7.0), (6.0, 10.0), "the second pass, playing it");
        assert_eq!(span(&page, (2, 9), 0.0), None, "no bar 9");
        let looping = Practice {
            looped: Some((2, 3)),
            ..Practice::default()
        };
        assert_eq!(looping.starting(&page, 0.5), 2.0, "from outside, the loop's start");
        assert_eq!(looping.starting(&page, 3.5), 3.5, "inside, where it is");
        assert_eq!(section_at(&page, 5.0), Some((1, 4)));
    }

    #[test]
    fn the_chords_or_the_melody_alone() {
        let text = "Tune\n120bpm 4/4 #C\n\nVS 1\n<< C ; m{ C:54 D:54 E:52 } >>\n";
        let chart = crate::chart::OpenChart::new("Tune", text);
        let heard = crate::playback::heard(&chart).expect("it plays");
        let notes = |plays| {
            let played = heard.clone().practised(
                Practice {
                    plays,
                    ..Practice::default()
                },
                None,
            );
            let notes = midi_item::MidiItem::of(&played.item).expect("MIDI").notes;
            let tune = notes.values().filter(|note| note.channel >= chart_midi::MELODY_CHANNEL).count();
            (notes.len() - tune, tune)
        };
        assert_eq!(notes(Plays::All), (4, 3), "a bass and a triad, and the tune");
        assert_eq!(notes(Plays::Chords), (4, 0));
        assert_eq!(notes(Plays::Melody), (0, 3));
        assert_eq!(Plays::All.next().next().next(), Plays::All);
    }

    #[test]
    fn who_plays_along_is_nobody_until_asked_and_is_remembered_by_name() {
        let text = "Along\n120bpm 4/4 #G\n\nCount 1\n\nVS 2\nG | C\n";
        let chart = crate::chart::OpenChart::new("Along", text);
        let alone = crate::playback::heard(&chart).expect("heard");
        assert_eq!(alone.clone().joined_by(Players::default(), &chart), alone);
        for (bass, drums) in [(true, false), (false, true), (true, true)] {
            let players = Players { bass, drums };
            assert_eq!(players_named(&named(players)), players);
            let joined = alone.clone().joined_by(players, &chart);
            assert_eq!(joined.item, alone.item, "the piano as it was");
            let band = midi_item::MidiItem::of(joined.band.as_ref().expect("a band")).expect("MIDI");
            let on = |channel: u8| band.notes.values().any(|note| note.channel == channel);
            assert_eq!(
                (on(chart_midi::band::BASS_CHANNEL), on(chart_midi::band::DRUM_CHANNEL)),
                (bass, drums)
            );
            let first = band.notes.values().map(|note| note.start).min();
            assert_eq!(first, Some(4 * midi_item::TICKS_PER_QUARTER), "after the count-in, with the piano");
        }
        assert_eq!(players_named(""), Players::default());
    }

    #[test]
    fn a_song_practised_slower_comes_later_at_the_same_pitch() {
        let text = "Slow\n120bpm 4/4 #G\n\nVS 4\nG | C | D | G\n";
        let chart = crate::chart::OpenChart::new("Slow", text);
        let both = Players { bass: true, drums: true };
        let mut heard = crate::playback::heard(&chart).expect("heard").joined_by(both, &chart);
        let reference = Item {
            position: 1.0,
            length: 8.0,
            rate: 1.0,
            ..heard.item.clone()
        };
        heard.references = vec![Reference {
            item: reference,
            file: "take.wav".into(),
        }];
        assert_eq!(
            heard.clone().practised(Practice::default(), None),
            heard,
            "at its own speed, as it is"
        );
        let half = heard.clone().practised(
            Practice {
                speed: 0.5,
                looped: Some((1, 2)),
                click: true,
                ..Practice::default()
            },
            Some((2.0, 6.0)),
        );
        assert_eq!(half.tempo.bpm, 60.0);
        assert_eq!(
            (half.item.position, half.item.length),
            (heard.item.position * 2.0, heard.item.length * 2.0)
        );
        let recorded = &half.references[0].item;
        assert_eq!(
            (recorded.position, recorded.length, recorded.rate, recorded.preserve_pitch),
            (2.0, 16.0, 0.5, true)
        );
        assert_eq!((half.looped, half.click), (Some((4.0, 12.0)), true));
        let band = half.band.as_ref().expect("the bass and drums too");
        assert_eq!((band.position, band.length), (half.item.position, half.item.length));
        // A tempo change comes as many beats in, at its share of the speed.
        let changing = TempoMap::from_points(120.0, heard.tempo.signature, [TempoPoint::new(4.0, 90.0)]);
        let slowed = tempo_at(&changing, 0.5);
        assert_eq!(
            slowed.points().iter().map(|point| (point.at, point.bpm)).collect::<Vec<_>>(),
            [(8.0, 45.0)]
        );
    }
}
