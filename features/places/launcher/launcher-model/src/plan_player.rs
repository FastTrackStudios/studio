//! A song's Ignition plan played (docs/ignition/layers.md): AUTO's Plan
//! mode. The plan and the song's intent cues live in the song's session
//! (the desk's `plan` and `cues`, their JSON); the player follows the
//! transport (the song's sections and bars) and says what to press: the
//! section's look at its energy and focus, the energy as a ramp climbs,
//! the colour preset, the timed actions, each intent cue. The app makes
//! these the busk's own presses, so a person's press overrides them: a
//! look, energy or focus a person moves is theirs (the plan lets it be)
//! until the next section or Follow plan.
//!
//! Pure: [`PlanPlayer::tick`] takes where the song is ([`Clock`]) and what
//! the busk shows now, and answers [`PlanAct`]s.

use std::collections::BTreeSet;

use ignition_library::format::{AtTimes, Energy, FxChoice, PlanSection, Target, When};
use ignition_library::{Cue, Cues, Library, Plan};

use crate::busk::Hold;
use crate::library_looks::{focus_named, is_talking};

/// One of the song's sections (its regions), in beats and bars.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    /// Song beats from its start, and its bar from 1 (fractional).
    pub start: f64,
    pub end: f64,
    pub start_bar: f64,
    pub end_bar: f64,
}

/// Where the song is: its beat (from 0), its bar (from 1, fractional),
/// the beats a bar now, its sections.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clock {
    pub beat: f64,
    pub bar: f64,
    pub beats_per_bar: f64,
    pub sections: Vec<Section>,
}

/// What the plan presses.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanAct {
    /// A section's look: a library look's id (seeded onto the desk when it
    /// has none of its name) or a desk look's name; the name the busk will
    /// show; its energy and focus (the look's own when the plan says none).
    Look {
        look: String,
        name: String,
        energy: f32,
        focus: Option<f32>,
    },
    Energy(f32),
    /// A colour preset of the library, and a variant of it.
    Preset {
        preset: String,
        variant: Option<String>,
    },
    /// A live action pressed (`hit`, `fill`, `build`, `stop`,
    /// `stop-groove`, `ending`), its FX pinned or not, held for `beats`
    /// (let go with [`PlanAct::Release`]), its strength (0 to 1) and
    /// target by role when it has them. `id` names it (a cue's id).
    Action {
        id: String,
        action: String,
        fx: Option<FxChoice>,
        beats: Option<f32>,
        strength: Option<f32>,
        target: Option<Target>,
    },
    /// A held action let go.
    Release {
        id: String,
        action: String,
    },
    /// A hold (a blackout cue) for `beats`, let go with [`PlanAct::Unhold`].
    Hold {
        hold: Hold,
        beats: f32,
    },
    Unhold(Hold),
    /// The Talking toggle set: on for a section of an overlay (House /
    /// Talking, over the look before it) or an older plan's `talking`
    /// focus; off as the next section starts.
    Talking(bool),
}

/// The plan player: the plan and cues, and what it has done.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlanPlayer {
    /// The JSON it was read from: a player is made again when it changes.
    pub source: (String, String),
    pub plan: Option<Plan>,
    pub cues: Option<Cues>,
    section: Option<usize>,
    last_beat: Option<f64>,
    fired: BTreeSet<String>,
    /// Actions and holds to let go, at a beat.
    releases: Vec<(f64, PlanAct)>,
    /// A person moved the energy in this section: the plan's ramp lets it
    /// be. (The look and focus are pressed only as a section starts, so a
    /// person's stays theirs until the next.)
    taken: bool,
    /// The energy the plan last set, to tell a person's from its own.
    sent: Option<f32>,
    /// The plan put the talking light on (a section of the House / Talking
    /// overlay, or an older plan's `talking` focus): its next section
    /// takes it off. A person's own Talking stays theirs.
    talking: bool,
}

/// Energy moves the plan doesn't send (a ramp's step under it).
const ENERGY_STEP: f32 = 0.02;

/// A relative strength as a level: `ghost` to `max`, a number, or
/// `{"absolute": n}`.
#[must_use]
pub fn strength_of(value: &serde_json::Value) -> Option<f32> {
    match value {
        serde_json::Value::String(word) => Some(match word.as_str() {
            "ghost" => 0.15,
            "soft" => 0.35,
            "accent" => 0.6,
            "hard" => 0.85,
            _ => 1.0,
        }),
        serde_json::Value::Number(n) => n.as_f64().map(|n| n.clamp(0.0, 1.0) as f32),
        serde_json::Value::Object(o) => o
            .get("absolute")
            .and_then(serde_json::Value::as_f64)
            .map(|n| n.clamp(0.0, 1.0) as f32),
        _ => None,
    }
}

impl PlanPlayer {
    /// A player of `plan` and `cues` (the desk's JSON; either may be empty
    /// or not read: it plays what reads).
    #[must_use]
    pub fn new(plan: &str, cues: &str) -> PlanPlayer {
        PlanPlayer {
            source: (plan.to_owned(), cues.to_owned()),
            plan: serde_json::from_str(plan).ok(),
            cues: serde_json::from_str(cues).ok(),
            ..PlanPlayer::default()
        }
    }

    /// Whether there is anything to play.
    #[must_use]
    pub fn plays(&self) -> bool {
        self.plan.is_some() || self.cues.is_some()
    }

    /// Follow plan: whatever a person took goes back to the plan, and the
    /// section's state is pressed again at the next tick.
    pub fn follow(&mut self) {
        self.taken = false;
        self.section = None;
    }

    /// The plan section playing at `clock`, and its span in beats.
    fn section_at(&self, clock: &Clock) -> Option<(usize, f64, f64, bool)> {
        let plan = self.plan.as_ref()?;
        plan.sections.iter().enumerate().find_map(|(n, s)| {
            span(s, clock)
                .filter(|(from, to)| clock.beat >= *from && clock.beat < *to)
                .map(|(from, to)| (n, from, to, s.bars.is_some()))
        })
    }

    /// What to press at `clock`, the busk showing `look`, `energy` and
    /// `focus` now.
    pub fn tick(&mut self, clock: &Clock, energy: f32) -> Vec<PlanAct> {
        let mut out = Vec::new();
        // Moved back (a seek, a loop): played again from here.
        if self.last_beat.is_some_and(|last| clock.beat + 0.25 < last) {
            self.fired.clear();
            self.section = None;
            out.extend(self.releases.drain(..).map(|(_, act)| act));
        }
        let from = self.last_beat.unwrap_or(clock.beat - 1e-6);
        // A person's energy: theirs until the next section.
        if self.sent.is_some_and(|sent| (sent - energy).abs() > 0.01) {
            self.taken = true;
        }
        let now = self.section_at(clock);
        if now.map(|(n, ..)| n) != self.section {
            self.taken = false;
            self.section = now.map(|(n, ..)| n);
            if let Some((n, start, end, _)) = now {
                out.extend(self.enter(n, clock, start, end));
            }
        } else if let Some((n, start, end, _)) = now
            && !self.taken
            && let Some(e) = self
                .plan
                .as_ref()
                .and_then(|p| p.sections.get(n))
                .and_then(|s| energy_at(s.energy.as_ref()?, clock, start, end))
            && self.sent.is_none_or(|sent| (sent - e).abs() >= ENERGY_STEP)
        {
            self.sent = Some(e);
            out.push(PlanAct::Energy(e));
        }
        if let Some((n, start, end, absolute)) = now {
            out.extend(self.timed(n, clock, from, start, end, absolute));
        }
        out.extend(self.cued(clock, from));
        let due: Vec<(f64, PlanAct)> = self.releases.iter().filter(|(at, _)| *at <= clock.beat).cloned().collect();
        self.releases.retain(|(at, _)| *at > clock.beat);
        out.extend(due.into_iter().map(|(_, act)| act));
        self.last_beat = Some(clock.beat);
        out
    }

    /// Entering plan section `n`: its look, energy and focus, its preset.
    fn enter(&mut self, n: usize, clock: &Clock, start: f64, end: f64) -> Vec<PlanAct> {
        let Some(plan) = self.plan.as_ref() else { return Vec::new() };
        let Some(section) = plan.sections.get(n) else { return Vec::new() };
        let library = Library::shared();
        let look = library.looks.get(&section.look);
        if look.is_some_and(|l| l.kind == "overlay") {
            // Talking over the look before it, which plays on.
            self.talking = true;
            return vec![PlanAct::Talking(true)];
        }
        let name = look.map_or_else(|| section.look.clone(), |l| l.name.clone());
        let energy = section.energy.as_ref().and_then(|e| energy_at(e, clock, start, end)).unwrap_or(0.5);
        let named = section
            .focus
            .as_deref()
            .or_else(|| look.and_then(|l| l.focus.get("default")).map(String::as_str));
        let talking = named.is_some_and(is_talking);
        let focus = named.filter(|f| !is_talking(f)).map(|f| focus_named(f).at());
        let mut out = vec![PlanAct::Look {
            look: section.look.clone(),
            name,
            energy,
            focus,
        }];
        if talking || self.talking {
            out.push(PlanAct::Talking(talking));
            self.talking = talking;
        }
        let preset = section.preset.clone().unwrap_or_else(|| plan.preset.clone());
        // A section's preset that isn't a preset is a variant of the song's.
        let (preset, variant) = if library.presets.contains_key(&preset) {
            (preset, None)
        } else {
            (plan.preset.clone(), Some(preset))
        };
        out.push(PlanAct::Preset { preset, variant });
        self.sent = Some(energy);
        out
    }

    /// The section's timed presses `from` (not included) to the clock.
    fn timed(&mut self, n: usize, clock: &Clock, from: f64, start: f64, end: f64, absolute: bool) -> Vec<PlanAct> {
        let Some(section) = self.plan.as_ref().and_then(|p| p.sections.get(n)).cloned() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (k, timed) in section.timed.iter().enumerate() {
            let Some(at) = at_in(&timed.at, clock, start, end, absolute) else {
                continue;
            };
            let key = format!("timed:{n}:{k}:{start}");
            if at > from && at <= clock.beat && self.fired.insert(key.clone()) {
                let fx = timed.fx.clone().or_else(|| section.fx.get(&timed.action).cloned());
                let strength = timed
                    .strength
                    .as_ref()
                    .and_then(|s| strength_of(&serde_json::Value::String(s.clone())));
                out.extend(self.press(key, &timed.action, fx, timed.length_beats, strength, timed.target.clone(), clock));
            }
        }
        out
    }

    /// The intent cues falling `from` (not included) to the clock.
    fn cued(&mut self, clock: &Clock, from: f64) -> Vec<PlanAct> {
        let Some(cues) = self.cues.clone() else { return Vec::new() };
        let mut out = Vec::new();
        for cue in &cues.cues {
            for at in cue_times(cue, clock, from) {
                let key = format!("cue:{}:{at}", cue.id);
                if at > from && at <= clock.beat && self.fired.insert(key) {
                    out.extend(self.cue(cue, clock));
                }
            }
        }
        out
    }

    /// A cue as the busk's presses: its event as an action, by role.
    fn cue(&mut self, cue: &Cue, clock: &Clock) -> Vec<PlanAct> {
        let beats = cue.duration_beats.or(cue.decay_beats);
        let strength = cue.strength.as_ref().and_then(strength_of);
        let tags = |words: &[&str]| {
            Some(FxChoice {
                tags: words.iter().map(|w| (*w).to_owned()).collect(),
                name: None,
            })
        };
        let (action, fx) = match cue.what.as_str() {
            "blackout" => {
                let beats = beats.unwrap_or(1.0).max(0.25);
                self.releases.push((clock.beat + f64::from(beats), PlanAct::Unhold(Hold::BlackOut)));
                return vec![PlanAct::Hold {
                    hold: Hold::BlackOut,
                    beats,
                }];
            }
            "stop" => ("stop", cue.fx.clone()),
            "build" => ("build", cue.fx.clone()),
            "swell" => ("ending", cue.fx.clone()),
            "move" => ("hit", cue.fx.clone().or_else(|| tags(&["beams", "move"]))),
            "pattern" => ("hit", cue.fx.clone().or_else(|| tags(&["fall", "climb", "towers"]))),
            // hit, stab, cut-except: a hit on the cue's roles.
            _ => ("hit", cue.fx.clone()),
        };
        self.press(cue.id.clone(), action, fx, beats, strength, cue.target.clone(), clock)
    }

    /// One press, and its letting go when it holds.
    #[allow(clippy::too_many_arguments, reason = "a press is these, as the plan writes them")]
    fn press(
        &mut self,
        id: String,
        action: &str,
        fx: Option<FxChoice>,
        beats: Option<f32>,
        strength: Option<f32>,
        target: Option<Target>,
        clock: &Clock,
    ) -> Vec<PlanAct> {
        let held = matches!(action, "fill" | "stop" | "stop-groove" | "ending");
        if held {
            let long = f64::from(beats.unwrap_or(clock.beats_per_bar as f32));
            self.releases.push((
                clock.beat + long,
                PlanAct::Release {
                    id: id.clone(),
                    action: action.to_owned(),
                },
            ));
        }
        // A hit is let go after its beats, else the generic Hit's decay (a
        // hit pressed and let go at once never reaches the rig).
        if action == "hit" {
            let decay = Library::shared()
                .actions
                .get("hit")
                .and_then(|h| h.timing.decay_beats)
                .unwrap_or(0.5);
            let long = f64::from(beats.unwrap_or(decay).max(0.05));
            self.releases.push((
                clock.beat + long,
                PlanAct::Release {
                    id: id.clone(),
                    action: action.to_owned(),
                },
            ));
        }
        vec![PlanAct::Action {
            id,
            action: action.to_owned(),
            fx,
            beats,
            strength,
            target,
        }]
    }
}

/// A plan section's span in song beats: its region of that name (the
/// first whose name is it, ignoring case), or its bars.
fn span(section: &PlanSection, clock: &Clock) -> Option<(f64, f64)> {
    if let Some(name) = &section.section {
        return clock
            .sections
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
            .map(|s| (s.start, s.end));
    }
    let [from, to] = section.bars?;
    let bpb = clock.beats_per_bar.max(1.0);
    Some(((f64::from(from) - 1.0) * bpb, f64::from(to) * bpb))
}

/// The energy a section's plan says at the clock: a level, or a ramp's
/// place across the section (stepped every `steps_every_bars`).
fn energy_at(energy: &Energy, clock: &Clock, start: f64, end: f64) -> Option<f32> {
    match energy {
        Energy::Level(level) => Some(level.clamp(0.0, 1.0)),
        Energy::Ramp {
            from,
            to,
            steps_every_bars,
        } => {
            let long = (end - start).max(1e-6);
            let mut through = ((clock.beat - start) / long).clamp(0.0, 1.0);
            if let Some(bars) = steps_every_bars.filter(|b| *b > 0) {
                let step = f64::from(bars) * clock.beats_per_bar.max(1.0);
                let steps = (long / step).ceil().max(1.0);
                through = (((clock.beat - start) / step).floor() / (steps - 1.0).max(1.0)).clamp(0.0, 1.0);
            }
            Some((from + (to - from) * through as f32).clamp(0.0, 1.0))
        }
    }
}

/// `bar.beat` (and `.fraction` of a beat: `33.1.5` the and of 1) as
/// (bar, beats into it).
fn bar_beat(at: &str) -> Option<(f64, f64)> {
    let mut parts = at.trim().split('.');
    let bar: f64 = parts.next()?.parse().ok()?;
    let beat: f64 = parts.next().map_or(Some(1.0), |b| b.parse().ok())?;
    let half: f64 = parts.next().map_or(Some(0.0), |f| format!("0.{f}").parse().ok())?;
    Some((bar, beat - 1.0 + half))
}

/// A timed press's beat: `bar.beat` from the section's start (absolute
/// bars for a bars section), `-bar.beat` from its end, `end`.
fn at_in(at: &str, clock: &Clock, start: f64, end: f64, absolute: bool) -> Option<f64> {
    let bpb = clock.beats_per_bar.max(1.0);
    if at.trim() == "end" {
        return Some(end - 0.25);
    }
    if let Some(back) = at.trim().strip_prefix('-') {
        let (bar, into) = bar_beat(back)?;
        return Some(end - bar * bpb + into);
    }
    let (bar, into) = bar_beat(at)?;
    Some(if absolute {
        (bar - 1.0) * bpb + into
    } else {
        start + (bar - 1.0) * bpb + into
    })
}

/// An absolute `bar.beat` on the song as a beat, from the clock's bar and
/// beat (the meter now).
fn song_beat(at: &str, clock: &Clock) -> Option<f64> {
    let (bar, into) = bar_beat(at)?;
    let bpb = clock.beats_per_bar.max(1.0);
    Some(clock.beat + (bar - clock.bar) * bpb + into)
}

/// The beats a cue falls on between `from` and the clock: its `at` times,
/// or a `follow` rule on the beat or every n bars within its sections. A
/// rule on drum pieces or markers isn't played here (it needs the session's
/// hits and markers; docs/ignition/README.md's status).
fn cue_times(cue: &Cue, clock: &Clock, from: f64) -> Vec<f64> {
    match &cue.when {
        When::At { at: AtTimes::One(at) } => song_beat(at, clock).into_iter().collect(),
        When::At { at: AtTimes::Many(all) } => all.iter().filter_map(|at| song_beat(at, clock)).collect(),
        When::Follow { follow } => {
            let within = follow
                .get("sections")
                .and_then(serde_json::Value::as_array)
                .map(|names| names.iter().filter_map(|n| n.as_str().map(str::to_owned)).collect::<Vec<_>>());
            let inside = |beat: f64| {
                within.as_ref().is_none_or(|names| {
                    clock
                        .sections
                        .iter()
                        .any(|s| beat >= s.start && beat < s.end && names.iter().any(|n| n.eq_ignore_ascii_case(&s.name)))
                })
            };
            let every = if follow
                .get("beat")
                .is_some_and(|b| b.as_bool() == Some(true) || b.as_f64().is_some())
            {
                follow.get("beat").and_then(serde_json::Value::as_f64).unwrap_or(1.0)
            } else if let Some(bars) = follow.get("bars").and_then(serde_json::Value::as_f64) {
                bars * clock.beats_per_bar.max(1.0)
            } else {
                return Vec::new();
            };
            let every = every.max(0.25);
            let mut out = Vec::new();
            let mut at = (from / every).floor() * every + every;
            while at <= clock.beat {
                if inside(at) {
                    out.push(at);
                }
                at += every;
            }
            out
        }
    }
}

/// The live FX kind a plan's action picks from.
#[must_use]
pub fn kind_of(action: &str) -> crate::live_fx::FxKind {
    use crate::live_fx::FxKind;
    match action {
        "fill" => FxKind::Fill,
        "build" => FxKind::Build,
        "stop" => FxKind::Stop,
        "ending" => FxKind::Final,
        _ => FxKind::Hit,
    }
}

/// A plan's act as the busk's presses, the ones a person would make
/// (`palette`: what its action picks from, the plan's pinned FX or the
/// look's band; a preset is the app's, written into the scheme, no press).
#[must_use]
pub fn as_presses(
    act: &PlanAct,
    busk: &crate::busk::Busk,
    palette: &[crate::live_fx::Tagged],
    at: f64,
    beats_per_bar: f64,
) -> Vec<crate::busk::BuskPress> {
    use crate::busk::{BuskPress, Change};
    match act {
        // A section's look, energy and focus land together, as AUTO's do.
        PlanAct::Look { name, energy, focus, .. } => {
            let mut changes = vec![Change::Look(Some(name.clone())), Change::Energy(*energy)];
            changes.extend(focus.map(Change::Focus));
            vec![BuskPress::Land(changes)]
        }
        PlanAct::Energy(energy) => vec![BuskPress::Change {
            change: Change::Energy(*energy),
            at,
        }],
        PlanAct::Preset { .. } => Vec::new(),
        PlanAct::Action { action, beats, .. } => {
            let Some(item) = crate::live_fx::next_fx(busk, kind_of(action), palette, at) else {
                return Vec::new();
            };
            match action.as_str() {
                "fill" => vec![BuskPress::Fill(Some(item.item))],
                "build" => {
                    let bars = beats.map(|b| (f64::from(b) / beats_per_bar.max(1.0)) as f32).or(Some(1.0));
                    vec![BuskPress::BuildLength(bars), BuskPress::Build { item: item.item, at }]
                }
                "stop" => vec![BuskPress::Stop { item: Some(item), at }],
                "stop-groove" => vec![BuskPress::Groove { down: true, at }],
                "ending" => vec![BuskPress::EndingDown {
                    swell: None,
                    final_hit: Some(item),
                    at,
                }],
                // Let go by the player after its decay (`PlanAct::Release`).
                _ => vec![BuskPress::Hit { item: Some(item), at }],
            }
        }
        PlanAct::Release { action, .. } => match action.as_str() {
            "fill" => vec![BuskPress::Fill(None)],
            "stop" => vec![BuskPress::Stop { item: None, at }],
            "stop-groove" => vec![BuskPress::Groove { down: false, at }],
            "ending" => vec![BuskPress::EndingUp { final_hit: None, at }],
            "hit" => vec![BuskPress::Hit { item: None, at }],
            _ => Vec::new(),
        },
        PlanAct::Hold { hold, .. } => {
            if busk.hold == Some(*hold) {
                Vec::new()
            } else {
                vec![BuskPress::Hold(*hold)]
            }
        }
        PlanAct::Unhold(hold) => {
            if busk.hold == Some(*hold) {
                vec![BuskPress::Hold(*hold)]
            } else {
                Vec::new()
            }
        }
        PlanAct::Talking(on) => {
            if busk.talking == *on {
                Vec::new()
            } else {
                vec![BuskPress::Talking]
            }
        }
    }
}
