//! AUTO, an intelligent busker that plays the same controls a person
//! would (the owner's): it keeps the NEXT look queued ahead (a saved look
//! and an energy, shown on GO: "Auto: next → Chorus"), fires it on a
//! section change or, with no sections, every few bars on the downbeat,
//! and plays hits, builds and fills from the tagged palettes on the beat.
//! The person can let it fire, fire it now (GO), or have it pick again
//! (REROLL). A press of their own wins: auto's realtime moves hold off a
//! couple of bars, its queue stays.
//!
//! Pure: [`Auto::tick`] takes what's known now ([`Heard`]: the clock, the
//! tapped beat, the section, the looks, the palettes) and a roll, and says
//! what to do ([`Act`]); the app makes them busk presses. Sound analysis
//! (onsets, level) isn't an input yet (`features/lighting/WIRING.md`).

use crate::live_fx::{FxItem, Tagged, pick};

/// Bars a look plays before auto moves on, with no section to go by.
pub const BARS_A_LOOK: u32 = 8;
/// Bars auto's realtime moves hold off after a press of a person's.
pub const HOLD_OFF_BARS: f64 = 2.0;
/// Beats a bar, for how long a press holds AUTO off.
const BEATS: f64 = 4.0;

/// What auto knows now.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard<'a> {
    pub now: f64,
    /// The tapped beat's phase (a tap's time) and the tempo; none: no
    /// tempo, so nothing on the beat.
    pub beat: Option<f64>,
    pub bpm: f64,
    pub beats_a_bar: f64,
    /// The song's section now, when it's known.
    pub section: Option<i64>,
    /// The look playing and the energy.
    pub look: Option<&'a str>,
    pub energy: f32,
    /// The saved looks to pick from, by name.
    pub looks: &'a [String],
    pub hits: &'a [Tagged],
    pub builds: &'a [Tagged],
    pub fills: &'a [Tagged],
}

/// What auto does.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Act {
    /// The next look and energy queued (shown, not playing).
    Queue { look: String, energy: f32 },
    /// The queued look plays now.
    Fire { look: String, energy: f32 },
    /// A hit, let go a beat later.
    Hit(Tagged),
    /// A build over the bar before the next look.
    Build { item: FxItem, bars: f32 },
    /// A fill held over the last beat before the next look, then let go.
    Fill { item: FxItem, down: bool },
}

/// Auto's own state.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Auto {
    /// The next look and energy, queued.
    pub next: Option<(String, f32)>,
    /// The looks played lately, newest last.
    recent: Vec<String>,
    /// The section last heard.
    section: Option<i64>,
    /// The bar it last acted on, and the bar the look started.
    bar: Option<i64>,
    started: Option<i64>,
    /// What its bars are counted by: the beat's phase, the tempo, the beats
    /// a bar.
    counted: Option<(f64, f64, f64)>,
    /// Its realtime moves wait until then (a person's press).
    quiet_until: f64,
    /// The fill it holds, to let go.
    filling: Option<FxItem>,
}

impl Auto {
    /// Off: the fill it holds, to let go.
    pub fn let_go(&mut self) -> Option<FxItem> {
        self.rest();
        self.filling.take()
    }

    /// Waiting: its bars are counted from when it goes on.
    pub fn rest(&mut self) {
        self.bar = None;
        self.started = None;
    }

    /// A next look other than the one playing and the last two, at an
    /// energy away from now (up from calm, down from wild).
    #[must_use]
    pub fn pick_next(&self, looks: &[String], playing: Option<&str>, energy: f32, roll: f64) -> Option<(String, f32)> {
        let fresh: Vec<&String> = looks
            .iter()
            .filter(|name| Some(name.as_str()) != playing && !self.recent.iter().rev().take(2).any(|r| r == *name))
            .collect();
        let others: Vec<&String> = looks.iter().filter(|name| Some(name.as_str()) != playing).collect();
        let from = if !fresh.is_empty() {
            fresh
        } else if !others.is_empty() {
            others
        } else {
            looks.iter().collect()
        };
        let at = ((roll.clamp(0.0, 0.999_999) * from.len() as f64) as usize).min(from.len().checked_sub(1)?);
        let lift = 0.2 + 0.3 * roll as f32;
        let next_energy = if energy < 0.5 {
            (energy + lift).min(1.0)
        } else {
            (energy - lift).max(0.0)
        };
        Some((from[at].clone(), next_energy))
    }

    /// Another pick for the next look (REROLL): not the one queued.
    pub fn reroll(&mut self, looks: &[String], playing: Option<&str>, energy: f32, roll: f64) -> Vec<Act> {
        let was = self.next.take();
        let without: Vec<String> = looks
            .iter()
            .filter(|name| was.as_ref().is_none_or(|(queued, _)| queued != *name))
            .cloned()
            .collect();
        let pool = if without.is_empty() { looks.to_vec() } else { without };
        self.next = self.pick_next(&pool, playing, energy, roll);
        self.next
            .clone()
            .map(|(look, energy)| Act::Queue { look, energy })
            .into_iter()
            .collect()
    }

    /// The queued look fired now (GO in auto, or its moment come), the
    /// next picked.
    pub fn fire(&mut self, heard: &Heard<'_>, roll: f64) -> Vec<Act> {
        let Some((look, energy)) = self.next.take() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(item) = self.filling.take() {
            out.push(Act::Fill { item, down: false });
        }
        out.push(Act::Fire {
            look: look.clone(),
            energy,
        });
        self.recent.push(look.clone());
        if self.recent.len() > 4 {
            self.recent.remove(0);
        }
        self.started = self.bar;
        self.next = self.pick_next(heard.looks, Some(&look), energy, roll);
        out.extend(self.next.clone().map(|(look, energy)| Act::Queue { look, energy }));
        out
    }

    /// A person pressed something at `now`: realtime moves hold off.
    pub fn manual(&mut self, now: f64, bpm: f64) {
        self.quiet_until = now + HOLD_OFF_BARS * BEATS * 60_000.0 / bpm.max(1.0);
    }

    /// What to do at `heard.now`: queue a next look when there's none;
    /// fire it on a section change, or every [`BARS_A_LOOK`] bars on the
    /// downbeat; on the beat before, a fill; on the bar before a lift, a
    /// build; now and then a hit on a downbeat, likelier the higher the
    /// energy.
    pub fn tick(&mut self, heard: &Heard<'_>, roll: f64) -> Vec<Act> {
        let mut out = Vec::new();
        if self.next.is_none() {
            self.next = self.pick_next(heard.looks, heard.look, heard.energy, roll);
            out.extend(self.next.clone().map(|(look, energy)| Act::Queue { look, energy }));
        }
        let section_moved = heard.section.is_some() && self.section.is_some() && heard.section != self.section;
        self.section = heard.section.or(self.section);
        if section_moved {
            out.extend(self.fire(heard, roll));
            return out;
        }
        let Some(origin) = heard.beat else { return out };
        let beat_ms = 60_000.0 / heard.bpm.max(1.0);
        let beats = ((heard.now - origin) / beat_ms).floor();
        let beats_a_bar = heard.beats_a_bar.max(1.0);
        let bar = (beats / beats_a_bar).floor() as i64;
        let last_beat = beats.rem_euclid(beats_a_bar) >= beats_a_bar - 1.0;
        // Tapped again, or another tempo or meter: as far into its look as it
        // was, whatever the bars are called now.
        let counted = (origin, heard.bpm, beats_a_bar);
        if let Some((origin, bpm, long)) = self.counted.replace(counted).filter(|was| *was != counted)
            && let Some(started) = self.started
        {
            let was = (heard.now - origin) / (60_000.0 / bpm.max(1.0)) / long;
            let now = (heard.now - counted.0) / beat_ms / beats_a_bar;
            self.started = Some((now - was).round() as i64 + started);
            // The bar it's in was acted on, or is to be.
            self.bar = (self.bar == Some(was.floor() as i64)).then_some(bar);
        }
        let quiet = heard.now < self.quiet_until;
        let started = *self.started.get_or_insert(bar);
        let into = bar - started;
        let by_bars = heard.section.is_none();
        // The last beat before the next look: a fill.
        if by_bars
            && into == i64::from(BARS_A_LOOK) - 1
            && last_beat
            && self.filling.is_none()
            && !quiet
            && let Some(item) = pick(heard.fills, &[], roll, false)
        {
            self.filling = Some(item.clone());
            out.push(Act::Fill { item, down: true });
        }
        if self.bar == Some(bar) {
            return out;
        }
        self.bar = Some(bar);
        if by_bars && into >= i64::from(BARS_A_LOOK) {
            out.extend(self.fire(heard, roll));
            return out;
        }
        if quiet {
            return out;
        }
        // The bar before a lift: a build over it.
        let lifts = self.next.as_ref().is_some_and(|(_, energy)| *energy > heard.energy + 0.25);
        if by_bars
            && into == i64::from(BARS_A_LOOK) - 1
            && lifts
            && let Some(item) = pick(heard.builds, &[], roll, false)
        {
            out.push(Act::Build { item, bars: 1.0 });
        } else if into % 2 == 1
            && roll < f64::from(heard.energy)
            && let Some(item) = pick(heard.hits, &[], roll, false)
            && let Some(hit) = heard.hits.iter().find(|each| each.item == item)
        {
            out.push(Act::Hit(hit.clone()));
        }
        out
    }
}
