//! Patch changes that fire by themselves as a followed show plays, and the
//! owner's hand over them.
//!
//! A change point is a cue's section (found by its name and which of that
//! name it is, as the song document has them) and, for a cue whose patches
//! take turns, the turn. Only crossing one while the show plays fires it:
//! the same point seen again (the next tick, a resync) fires nothing. A
//! patch the owner plays by hand (the screen, the pedal, an agent) holds
//! until the next change point is crossed; a seek never fires over it.
//! Auto off fires nothing; back on, it waits for the next change point
//! ([`AutoPatches::resume_now`] plays the current one at once).

use super::Cue;

/// Where a followed song is, by its song document: the section (its name,
/// and which of that name from 1) and the bar inside it (from 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub section: String,
    pub nth: u32,
    pub bar: u32,
}

/// The cue sheet's name for the `nth` (from 1) section called `name`: the
/// name for a first, `"<name> (n)"` after.
#[must_use]
pub fn section_key(name: &str, nth: u32) -> String {
    let name = name.trim();
    if nth <= 1 { name.to_owned() } else { format!("{name} ({nth})") }
}

/// `name` split into its base and which of that name it is: `"Tag (2)"`
/// is `("Tag", 2)`, `"Tag"` is `("Tag", 1)`.
fn split_key(name: &str) -> (&str, u32) {
    let name = name.trim();
    name.strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
        .and_then(|(base, nth)| nth.parse::<u32>().ok().filter(|nth| *nth >= 1).map(|nth| (base.trim(), nth)))
        .unwrap_or((name, 1))
}

/// The cue of `cues` for section `name`'s `nth`: its own (`"Tag"` for the
/// first, `"Tag (2)"` for the second) and nothing else. A section with no
/// cue of its own holds the patch playing: no change is ever derived from
/// another section's name.
fn cue_of(cues: &[Cue], name: &str, nth: u32) -> Option<usize> {
    let name = name.trim();
    cues.iter().position(|cue| {
        let (base, each) = split_key(&cue.section);
        base.eq_ignore_ascii_case(name) && each == nth
    })
}

/// A change point: cue `cue` of a song's sheet, its turn `step` (0 for a
/// cue whose patch doesn't alternate), and the patch it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangePoint {
    pub cue: usize,
    pub step: u32,
    pub patch: String,
}

/// The change point a song whose cues are `cues` is at, at `spot`; none
/// where its section has no cue (the patch playing stays).
#[must_use]
pub fn change_point(cues: &[Cue], spot: &Spot) -> Option<ChangePoint> {
    let cue = cue_of(cues, &spot.section, spot.nth)?;
    let own = &cues[cue];
    let (step, patch) = match &own.alternate {
        Some(rule) if rule.every > 0 && !rule.with.is_empty() => {
            let step = spot.bar / rule.every;
            let turn = step as usize % (rule.with.len() + 1);
            (
                step,
                if turn == 0 {
                    own.patch.clone()
                } else {
                    rule.with[turn - 1].clone()
                },
            )
        }
        _ => (0, own.patch.clone()),
    };
    Some(ChangePoint { cue, step, patch })
}

/// A section of a song, as the song document has it: its name, which of
/// that name it is (from 1), its first bar in the song and how many bars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionSpan {
    pub name: String,
    pub nth: u32,
    pub bar: i32,
    pub bars: u32,
}

/// One patch change a song plays: where (the section, which of its name,
/// the bar in the song) and the patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub section: String,
    pub nth: u32,
    pub bar: i32,
    pub patch: String,
}

/// Every patch change a song whose cues are `cues` and whose sections are
/// `sections` plays, in time order: each section with a cue, and each turn
/// of an alternation. A change that plays the patch already playing is
/// still a change point (a hold by hand ends there).
#[must_use]
pub fn planned(cues: &[Cue], sections: &[SectionSpan]) -> Vec<Planned> {
    let mut out = Vec::new();
    for span in sections {
        let mut last = None;
        for bar in 0..span.bars.max(1) {
            let spot = Spot {
                section: span.name.clone(),
                nth: span.nth,
                bar,
            };
            let Some(point) = change_point(cues, &spot) else { break };
            if last == Some((point.cue, point.step)) {
                continue;
            }
            last = Some((point.cue, point.step));
            out.push(Planned {
                section: span.name.clone(),
                nth: span.nth,
                bar: span.bar + i32::try_from(bar).unwrap_or(0),
                patch: point.patch,
            });
        }
    }
    out
}

/// Why the playing patch isn't the change point's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The owner played this patch (its rig id) by hand.
    Manual(String),
    /// Auto turned back on: waiting for the next change point.
    Resumed,
}

/// What a tick's place does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Play this patch.
    Fire(String),
    /// A new place, its patch held off by the owner's hand.
    Held,
    /// A new place, auto off.
    Off,
    /// No new change point.
    Nothing,
}

#[derive(Clone, Debug)]
struct Seen {
    song: u64,
    cue: usize,
    step: u32,
    seconds: f64,
    at_ms: f64,
    playing: bool,
}

/// Seconds a followed show may run ahead of the clock between two looks
/// and still be playing on (not a seek).
const SLACK_S: f64 = 1.0;

/// Automated patch changes: on or off, the owner's hold, the change point
/// last seen.
#[derive(Clone, Debug)]
pub struct AutoPatches {
    on: bool,
    held: Option<Hold>,
    last: Option<Seen>,
    /// The patch (rig id) of the change point the show is in.
    current: Option<String>,
    /// The patch last fired, so the rig playing it isn't the owner's hand.
    fired: Option<String>,
    /// The patch the rig was last seen playing.
    rig: Option<String>,
}

impl Default for AutoPatches {
    fn default() -> Self {
        AutoPatches {
            on: true,
            held: None,
            last: None,
            current: None,
            fired: None,
            rig: None,
        }
    }
}

impl AutoPatches {
    /// Whether programmed changes fire.
    #[must_use]
    pub fn on(&self) -> bool {
        self.on
    }

    /// What holds the playing patch off the change point's, if anything.
    #[must_use]
    pub fn held(&self) -> Option<&Hold> {
        self.held.as_ref()
    }

    /// The patch (rig id) of the change point the show is in, once seen.
    #[must_use]
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// Whether the change point the show is in is still to be seen.
    #[must_use]
    pub fn is_fresh(&self) -> bool {
        self.last.is_none()
    }

    /// The change point the show is in seen as if just come to: another rig
    /// is on that hasn't played it.
    pub fn again(&mut self) {
        self.last = None;
    }

    /// Another set is open, its songs numbered as the last one's: its first
    /// change point plays, whatever was picked by hand in the last.
    pub fn another_set(&mut self) {
        self.last = None;
        if matches!(self.held, Some(Hold::Manual(_))) {
            self.held = None;
        }
    }

    /// Auto on or off. Turned on, nothing plays until the next change
    /// point.
    pub fn set(&mut self, on: bool) {
        if on && !self.on {
            self.held = Some(Hold::Resumed);
        }
        if !on {
            self.held = None;
        }
        self.on = on;
    }

    /// Auto on, and the current change point's patch to play now (none
    /// until a change point is seen).
    pub fn resume_now(&mut self) -> Option<String> {
        self.on = true;
        self.held = None;
        self.fired.clone_from(&self.current);
        self.current.clone()
    }

    /// The set played `id` as it came to its place: when the rig is seen on
    /// it, it's nobody's hand.
    pub fn played(&mut self, id: &str) {
        self.fired = Some(id.to_owned());
    }

    /// The rig seen playing `id`: a change to a patch that wasn't fired is
    /// the owner's hand, held till the next change point.
    pub fn rig_plays(&mut self, id: &str) {
        if self.rig.as_deref() == Some(id) {
            return;
        }
        let first = self.rig.is_none();
        self.rig = Some(id.to_owned());
        if !first && self.on && self.fired.as_deref() != Some(id) {
            self.held = Some(Hold::Manual(id.to_owned()));
        }
    }

    /// A rig made (at a start, Load, a song's own rig) playing `id` first:
    /// nobody's hand. Seen as it's made, not at the next change point's
    /// tick, so a patch picked before that tick is the owner's hand. A
    /// rig that says nothing yet (`""`) is seen at that tick instead.
    pub fn rig_made(&mut self, id: &str) {
        self.rig = (!id.is_empty()).then(|| id.to_owned());
    }

    /// The show at `point` (its patch as a rig id) of song `song`,
    /// `seconds` in, `playing` or not, at `now_ms` on a clock that only
    /// goes on: what to do.
    pub fn at(&mut self, song: u64, point: &ChangePoint, seconds: f64, playing: bool, now_ms: f64) -> Change {
        let seen = Seen {
            song,
            cue: point.cue,
            step: point.step,
            seconds,
            at_ms: now_ms,
            playing,
        };
        let last = self.last.replace(seen);
        if let Some(last) = &last
            && (last.song, last.cue, last.step) == (song, point.cue, point.step)
        {
            return Change::Nothing;
        }
        let crossed = last.as_ref().is_some_and(|last| {
            let ran = (now_ms - last.at_ms).max(0.0) / 1e3;
            // A new song's start is a change point; in a song, only playing
            // on through one is.
            last.song != song
                || (playing && last.playing && seconds >= last.seconds - 0.05 && seconds - last.seconds <= ran * 1.25 + SLACK_S)
        });
        self.current = Some(point.patch.clone());
        if !self.on {
            return Change::Off;
        }
        if crossed {
            self.held = None;
        } else if self.held.is_some() {
            return Change::Held;
        }
        self.fired = Some(point.patch.clone());
        Change::Fire(point.patch.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Alternate;

    /// The set's first patch, played as it opened, holds nothing: a show
    /// joined in the chorus plays the chorus's. One picked by hand does.
    #[test]
    fn a_patch_the_set_played_isnt_the_players_hand() {
        let chorus = ChangePoint {
            cue: 2,
            step: 0,
            patch: "a/chorus".into(),
        };
        for by_the_set in [true, false] {
            let mut auto = AutoPatches::default();
            auto.rig_made("a/start");
            if by_the_set {
                auto.played("a/intro");
            }
            auto.rig_plays("a/intro");
            let fired = auto.at(1, &chorus, 60.0, true, 0.0) == Change::Fire("a/chorus".into());
            assert_eq!(fired, by_the_set);
        }
    }

    /// The next set's first song has the last one's number: it still plays
    /// its patch, though another was picked by hand before.
    #[test]
    fn another_set_starts_with_its_own_patch() {
        let first = |patch: &str| ChangePoint {
            cue: 0,
            step: 0,
            patch: patch.into(),
        };
        let mut auto = AutoPatches::default();
        assert_eq!(auto.at(1, &first("a"), 0.0, true, 0.0), Change::Fire("a".into()));
        auto.rig_plays("a");
        auto.rig_plays("mine");
        auto.another_set();
        assert_eq!(auto.at(1, &first("b"), 0.0, true, 50.0), Change::Fire("b".into()));
    }

    fn cue(section: &str, patch: &str) -> Cue {
        Cue {
            section: section.into(),
            patch: patch.into(),
            alternate: None,
        }
    }

    fn spot(section: &str, nth: u32, bar: u32) -> Spot {
        Spot {
            section: section.into(),
            nth,
            bar,
        }
    }

    fn point(cue: usize, patch: &str) -> ChangePoint {
        ChangePoint {
            cue,
            step: 0,
            patch: patch.into(),
        }
    }

    #[test]
    fn a_repeated_section_finds_its_own_cue() {
        let cues = [cue("Intro", "a"), cue("Tag", "b"), cue("Chorus", "c"), cue("Tag (2)", "d")];
        let at = |name, nth| change_point(&cues, &spot(name, nth, 0)).map(|point| point.patch);
        assert_eq!(at("Tag", 1).as_deref(), Some("b"));
        assert_eq!(at("tag", 2).as_deref(), Some("d"));
        assert_eq!(at("Tag", 3), None, "numbered repeats, and no third: the patch stays");
        assert_eq!(at("Bridge", 1), None);
        let plain = [cue("Verse", "v"), cue("Chorus", "c")];
        assert_eq!(
            change_point(&plain, &spot("Verse", 2, 0)),
            None,
            "a second Verse with no cue of its own holds: nothing from the name"
        );
        assert_eq!(section_key("Tag", 1), "Tag");
        assert_eq!(section_key(" Tag ", 3), "Tag (3)");
    }

    #[test]
    fn a_songs_changes_are_its_sections_and_their_turns() {
        let verse = Cue {
            alternate: Some(Alternate {
                every: 2,
                with: vec!["Funk".into()],
            }),
            ..cue("Verse 1", "Ambient")
        };
        let cues = [cue("Intro", "Funk"), verse, cue("Chorus", "Funk")];
        let span = |name: &str, bar, bars| SectionSpan {
            name: name.into(),
            nth: 1,
            bar,
            bars,
        };
        let plan = planned(
            &cues,
            &[
                span("Intro", 3, 8),
                span("Verse 1", 11, 6),
                span("Chorus", 17, 8),
                span("END", 25, 2),
            ],
        );
        let said: Vec<(i32, &str)> = plan.iter().map(|each| (each.bar, each.patch.as_str())).collect();
        assert_eq!(said, [(3, "Funk"), (11, "Ambient"), (13, "Funk"), (15, "Ambient"), (17, "Funk")]);
    }

    #[test]
    fn patches_take_turns_every_n_bars_inside_a_section() {
        let verse = Cue {
            alternate: Some(Alternate {
                every: 2,
                with: vec!["Funk".into()],
            }),
            ..cue("Verse 1", "Ambient")
        };
        let cues = [cue("Intro", "Funk"), verse];
        let at = |bar| change_point(&cues, &spot("Verse 1", 1, bar)).expect("a cue");
        assert_eq!((at(0).step, at(0).patch.as_str()), (0, "Ambient"));
        assert_eq!((at(1).step, at(1).patch.as_str()), (0, "Ambient"));
        assert_eq!((at(2).step, at(2).patch.as_str()), (1, "Funk"));
        assert_eq!((at(4).step, at(4).patch.as_str()), (2, "Ambient"));
        assert_eq!(at(15).patch, "Funk");
    }

    /// A show playing through `points` one second apart, each fired or not.
    fn play(auto: &mut AutoPatches, from: f64, points: &[(usize, &str)]) -> Vec<Change> {
        points
            .iter()
            .enumerate()
            .map(|(at, (cue, patch))| {
                let seconds = from + at as f64;
                auto.at(1, &point(*cue, patch), seconds, true, seconds * 1e3)
            })
            .collect()
    }

    #[test]
    fn a_change_point_fires_once_and_not_again_on_the_next_tick() {
        let mut auto = AutoPatches::default();
        assert_eq!(
            play(&mut auto, 0.0, &[(0, "a"), (0, "a"), (1, "b"), (1, "b")]),
            [Change::Fire("a".into()), Change::Nothing, Change::Fire("b".into()), Change::Nothing]
        );
    }

    #[test]
    fn an_override_holds_until_the_next_change_point() {
        let mut auto = AutoPatches::default();
        auto.rig_plays("a");
        assert_eq!(auto.at(1, &point(0, "a"), 0.0, true, 0.0), Change::Fire("a".into()));
        auto.rig_plays("a");
        auto.rig_plays("lead");
        assert_eq!(auto.held(), Some(&Hold::Manual("lead".into())));
        assert_eq!(
            auto.at(1, &point(0, "a"), 0.5, true, 500.0),
            Change::Nothing,
            "the next tick re-asserts nothing"
        );
        // A seek back into the same song, another section: held.
        assert_eq!(
            auto.at(1, &point(2, "c"), 40.0, true, 600.0),
            Change::Held,
            "a seek doesn't fire over the hold"
        );
        assert_eq!(
            auto.at(1, &point(2, "c"), 40.5, true, 1_100.0),
            Change::Nothing,
            "a resync of the same place fires nothing"
        );
        // Played on into the next change point: it fires, and the hold is gone.
        assert_eq!(auto.at(1, &point(3, "d"), 41.0, true, 1_600.0), Change::Fire("d".into()));
        assert_eq!(auto.held(), None);
        auto.rig_plays("d");
        assert_eq!(auto.held(), None, "the fired patch landing isn't the owner's hand");
    }

    /// A patch picked by hand after the rig is made and before the first
    /// tick that sees the show: held, not taken for the patch the rig was
    /// made with (the section's cue fired over it).
    #[test]
    fn a_pick_before_the_first_tick_holds_the_first_change_point() {
        let mut auto = AutoPatches::default();
        auto.rig_made("clean");
        auto.rig_plays("crunch");
        assert_eq!(auto.held(), Some(&Hold::Manual("crunch".into())));
        assert_eq!(auto.at(1, &point(0, "clean"), 0.0, true, 0.0), Change::Held);
    }

    /// What a rig is made playing is nobody's hand: the first change point
    /// fires.
    #[test]
    fn a_rig_made_holds_nothing() {
        let mut auto = AutoPatches::default();
        auto.rig_made("crunch");
        auto.rig_plays("crunch");
        assert_eq!(auto.held(), None);
        assert_eq!(auto.at(1, &point(0, "clean"), 0.0, true, 0.0), Change::Fire("clean".into()));
    }

    #[test]
    fn a_seek_with_no_hold_plays_the_place() {
        let mut auto = AutoPatches::default();
        assert_eq!(auto.at(1, &point(0, "a"), 0.0, false, 0.0), Change::Fire("a".into()));
        assert_eq!(auto.at(1, &point(4, "e"), 90.0, false, 100.0), Change::Fire("e".into()));
    }

    #[test]
    fn off_fires_nothing_and_on_waits_for_the_next_change_point() {
        let mut auto = AutoPatches::default();
        auto.set(false);
        assert!(
            play(&mut auto, 0.0, &[(0, "a"), (1, "b"), (2, "c")])
                .iter()
                .all(|change| *change == Change::Off || *change == Change::Nothing)
        );
        assert_eq!(auto.current(), Some("c"));
        auto.set(true);
        assert_eq!(auto.held(), Some(&Hold::Resumed));
        assert_eq!(
            auto.at(1, &point(2, "c"), 2.5, true, 2_500.0),
            Change::Nothing,
            "back on, the place it's in doesn't jump"
        );
        assert_eq!(auto.at(1, &point(5, "x"), 60.0, true, 2_600.0), Change::Held, "nor a seek");
        assert_eq!(
            auto.at(1, &point(6, "y"), 61.0, true, 3_600.0),
            Change::Fire("y".into()),
            "the next change point does"
        );
    }

    #[test]
    fn on_now_plays_the_current_change_point() {
        let mut auto = AutoPatches::default();
        auto.set(false);
        let _ = play(&mut auto, 0.0, &[(0, "a"), (1, "b")]);
        assert_eq!(auto.resume_now().as_deref(), Some("b"));
        assert!(auto.on() && auto.held().is_none());
    }

    #[test]
    fn a_new_song_is_a_change_point() {
        let mut auto = AutoPatches::default();
        auto.rig_plays("a");
        let _ = auto.at(1, &point(3, "a"), 100.0, true, 0.0);
        auto.rig_plays("lead");
        assert_eq!(auto.at(2, &point(0, "intro"), 0.0, true, 500.0), Change::Fire("intro".into()));
    }

    #[test]
    fn alternating_turns_are_change_points() {
        let mut auto = AutoPatches::default();
        let turn = |step: u32, patch: &str| ChangePoint {
            cue: 1,
            step,
            patch: patch.into(),
        };
        assert_eq!(auto.at(1, &turn(0, "amb"), 0.0, true, 0.0), Change::Fire("amb".into()));
        auto.rig_plays("amb");
        auto.rig_plays("lead");
        assert_eq!(
            auto.at(1, &turn(1, "funk"), 1.0, true, 1_000.0),
            Change::Fire("funk".into()),
            "the hold lasts to the next turn"
        );
    }
}
