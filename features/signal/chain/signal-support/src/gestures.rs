//! Declarative footswitch gestures — the tap / hold / edge state machine
//! every rig's MIDI pedal handling needs, extracted from the guitar rig's
//! hand-rolled pump loop.
//!
//! A [`FootswitchMap`] declares which CCs are **gesture switches** (tap on
//! short release, a hold action at the hold threshold) and which are
//! **direct** slots (fire on press). The [`FootswitchEngine`] holds the
//! per-switch state (edge detection for momentary switches that repeat while
//! held, press timestamps, hold-fired latches); the backend feeds it drained
//! CCs + a per-tick [`poll_holds`](FootswitchEngine::poll_holds) and maps the
//! returned [`FootswitchAction`]s onto its own service calls.

use std::time::{Duration, Instant};

/// Which CCs and notes mean what — the rig's `midi.styx` projection.
#[derive(Clone, Debug, Default)]
pub struct FootswitchMap {
    /// Gesture switches, in switch order: `tap_ccs[i]` is switch `i`.
    pub tap_ccs: Vec<u32>,
    /// The same switches as notes: `tap_notes[i]` is switch `i` — Note On
    /// presses it, Note Off (or Note On at velocity 0) releases it. For
    /// pedals that send a note per switch (an AIRSTEP set to Note On on
    /// press, Note Off on release); tap and hold come from the timing, the
    /// same as for CCs.
    pub tap_notes: Vec<u32>,
    /// Direct slots: `(cc, slot)` — pressing `cc` fires `Direct(slot)`.
    pub direct: Vec<(u32, u32)>,
}

/// An action produced by the state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootswitchAction {
    /// Gesture switch `i` released before the hold threshold.
    Tap(usize),
    /// Gesture switch `i` crossed the hold threshold (fires once per press).
    Hold(usize),
    /// Direct slot pressed.
    Direct(u32),
    /// Momentary switch `i` went down (see [`FootswitchEngine::set_momentary`]).
    Press(usize),
    /// Momentary switch `i` came back up.
    Release(usize),
    /// Switch `i` held past the long-hold threshold (see
    /// [`FootswitchEngine::set_long_hold`]).
    LongHold(usize),
    /// Two switches pressed together and held (see
    /// [`FootswitchEngine::add_chord`]) — `(lower, higher)` switch index.
    Chord(usize, usize),
}

/// Two switches pressed within this of each other are pressed *together*.
const CHORD_WINDOW: Duration = Duration::from_millis(150);
/// …and held together this long, a chord.
const CHORD_HOLD: Duration = Duration::from_millis(300);

/// Per-switch gesture state. One per backend pump (thread-local scratch).
#[derive(Debug)]
pub struct FootswitchEngine {
    hold: Duration,
    /// Press timestamp per gesture switch (None = up).
    down: Vec<Option<Instant>>,
    /// Whether this press already fired its hold action.
    hold_fired: Vec<bool>,
    /// Last seen down-state per mapped control (gesture switches then direct
    /// slots) — edge detection, momentary switches repeat while held.
    cc_down: Vec<bool>,
    switches: usize,
    /// Switches that act only while held: `Press` down, `Release` up — no
    /// tap, no hold. Latched from `momentary_want` at each press, so a
    /// press always ends the way it began.
    momentary: Vec<bool>,
    momentary_want: Vec<bool>,
    /// Switches with a second, longer hold: their `Hold` waits for the
    /// release (so holding on can still become a `LongHold` without the
    /// `Hold` having fired), and `LongHold` fires at `long_hold`.
    long: Vec<bool>,
    long_hold: Duration,
    /// The switch pairs that make chords.
    chords: Vec<(usize, usize)>,
    /// Switches taken by a chord this press: no tap, hold or long hold of
    /// their own.
    chorded: Vec<bool>,
    /// Chords already fired this press.
    chord_fired: Vec<(usize, usize)>,
    /// Actions produced outside a press/release (a momentary taken back
    /// when its switch joins a chord), handed out by `poll_holds`.
    pending: Vec<FootswitchAction>,
}

impl FootswitchEngine {
    /// `switches` gesture switches + up to `directs` direct slots, firing
    /// holds at `hold` (the pedalboard convention is 500 ms).
    #[must_use]
    pub fn new(switches: usize, directs: usize, hold: Duration) -> Self {
        Self {
            hold,
            down: vec![None; switches],
            hold_fired: vec![false; switches],
            cc_down: vec![false; switches + directs],
            switches,
            momentary: vec![false; switches],
            momentary_want: vec![false; switches],
            long: vec![false; switches],
            long_hold: Duration::from_secs(2),
            chords: Vec::new(),
            chorded: vec![false; switches],
            chord_fired: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// Switches `a` and `b` pressed together and held make a
    /// [`FootswitchAction::Chord`] — and neither does its own tap or hold.
    pub fn add_chord(&mut self, a: usize, b: usize) {
        let pair = (a.min(b), a.max(b));
        if !self.chords.contains(&pair) {
            self.chords.push(pair);
        }
    }

    /// Give switch `sw` a long hold at `after`: a release between the hold
    /// and the long hold is its `Hold`, holding on to `after` is its
    /// `LongHold` (and nothing else).
    pub fn set_long_hold(&mut self, sw: usize, after: Duration) {
        if let Some(slot) = self.long.get_mut(sw) {
            *slot = true;
        }
        self.long_hold = after;
    }

    /// Which gesture switches have a long hold, in switch order (missing =
    /// not) — the per-switch form of [`set_long_hold`](Self::set_long_hold),
    /// for switches whose job changes (switch 5 stepping through a song's
    /// parts keeps its tuner on the long hold).
    pub fn set_long_holds(&mut self, flags: &[bool]) {
        for (sw, slot) in self.long.iter_mut().enumerate() {
            *slot = flags.get(sw).copied().unwrap_or(false);
        }
    }

    /// Which gesture switches are momentary, in switch order (missing =
    /// not). A switch changed while it is held finishes that press the way
    /// it started.
    pub fn set_momentary(&mut self, flags: &[bool]) {
        for (sw, slot) in self.momentary_want.iter_mut().enumerate() {
            *slot = flags.get(sw).copied().unwrap_or(false);
        }
    }

    /// Feed one drained CC. Returns the action it completes, if any (a
    /// gesture press returns nothing — its Tap/Hold comes on release or via
    /// [`poll_holds`](Self::poll_holds)).
    pub fn on_cc(&mut self, map: &FootswitchMap, cc: u8, value: u8) -> Option<FootswitchAction> {
        self.on_cc_at(map, cc, value, Instant::now())
    }

    /// [`on_cc`](Self::on_cc) at `now`: time as a parameter, for whoever
    /// replays or tests gestures.
    pub fn on_cc_at(&mut self, map: &FootswitchMap, cc: u8, value: u8, now: Instant) -> Option<FootswitchAction> {
        let gesture = map.tap_ccs.iter().position(|c| *c == u32::from(cc));
        let direct = map
            .direct
            .iter()
            .find(|(dc, _)| *dc == u32::from(cc))
            .map(|(_, slot)| *slot);
        self.edge(gesture, direct, value > 0, now)
    }

    /// Feed one note: `down` for Note On, `false` for Note Off (a Note On at
    /// velocity 0 is a Note Off — the caller folds that in). Same gestures as
    /// [`on_cc`](Self::on_cc): tap on a short release, hold at the threshold.
    pub fn on_note(
        &mut self,
        map: &FootswitchMap,
        note: u8,
        down: bool,
    ) -> Option<FootswitchAction> {
        self.on_note_at(map, note, down, Instant::now())
    }

    /// [`on_note`](Self::on_note) at `now`.
    pub fn on_note_at(&mut self, map: &FootswitchMap, note: u8, down: bool, now: Instant) -> Option<FootswitchAction> {
        let gesture = map.tap_notes.iter().position(|n| *n == u32::from(note));
        self.edge(gesture, None, down, now)
    }

    /// Whether the switch `note` maps to is down — for resolving a Note On at
    /// velocity 0, which pedals send both as a *press* (an AIRSTEP set to
    /// Note On/Note Off with velocity 0 sends `90 n 00` then `80 n 00`) and,
    /// per the MIDI spec, as a *release*. Read against the switch's own
    /// state, it is a press when up and a release when down — right for both.
    #[must_use]
    pub fn note_switch_is_down(&self, map: &FootswitchMap, note: u8) -> bool {
        map.tap_notes
            .iter()
            .position(|n| *n == u32::from(note))
            .is_some_and(|i| self.cc_down.get(i).copied().unwrap_or(false))
    }

    /// A press or release of gesture switch `gesture` / direct slot `direct`.
    fn edge(
        &mut self,
        gesture: Option<usize>,
        direct: Option<u32>,
        down: bool,
        now: Instant,
    ) -> Option<FootswitchAction> {
        let idx = gesture.or_else(|| direct.map(|s| self.switches + s as usize))?;
        let idx = idx.min(self.cc_down.len().saturating_sub(1));
        if down == self.cc_down[idx] {
            return None; // momentary repeat — not an edge
        }
        self.cc_down[idx] = down;
        if down {
            if let Some(sw) = gesture.filter(|&sw| sw < self.switches) {
                self.momentary[sw] = self.momentary_want[sw];
                // Its chord partner went down just before: pressed together.
                for &(a, b) in &self.chords {
                    let partner = if a == sw {
                        b
                    } else if b == sw {
                        a
                    } else {
                        continue;
                    };
                    let with = self.down.get(partner).copied().flatten();
                    if with.is_some_and(|t| now.saturating_duration_since(t) <= CHORD_WINDOW) {
                        for x in [sw, partner] {
                            self.chorded[x] = true;
                            self.hold_fired[x] = true;
                        }
                        // A momentary already down gives its press back.
                        if self.momentary[partner] {
                            self.pending.push(FootswitchAction::Release(partner));
                        }
                    }
                }
                if self.chorded[sw] {
                    self.down[sw] = Some(now);
                    return None;
                }
            }
        } else if let Some(sw) = gesture.filter(|&sw| sw < self.switches && self.chorded[sw]) {
            // A chord's switch coming up does nothing of its own; the chord
            // is over when both are.
            self.down[sw] = None;
            self.chorded[sw] = false;
            self.chord_fired.retain(|&(a, b)| a != sw && b != sw);
            return None;
        }
        match gesture {
            Some(sw) if sw < self.switches && self.momentary[sw] => {
                // Held-only: the press is the action, the release undoes it.
                if down {
                    self.down[sw] = Some(now);
                    self.hold_fired[sw] = true; // no hold for a momentary
                    Some(FootswitchAction::Press(sw))
                } else {
                    self.down[sw] = None;
                    Some(FootswitchAction::Release(sw))
                }
            }
            Some(sw) if sw < self.switches => {
                if down {
                    self.down[sw] = Some(now);
                    self.hold_fired[sw] = false;
                    None
                } else {
                    let held_for = self.down[sw].map(|t| now.saturating_duration_since(t));
                    let tapped = !self.hold_fired[sw];
                    self.down[sw] = None;
                    if tapped && self.long[sw] && held_for.is_some_and(|d| d >= self.hold) {
                        // Released between the hold and the long hold.
                        return Some(FootswitchAction::Hold(sw));
                    }
                    tapped.then_some(FootswitchAction::Tap(sw))
                }
            }
            _ => down.then_some(FootswitchAction::Direct(direct?)),
        }
    }

    /// Fire due holds — call once per pump tick. Each returned `Hold(i)`
    /// fires at most once per press.
    pub fn poll_holds(&mut self) -> Vec<FootswitchAction> {
        self.poll_holds_at(Instant::now())
    }

    /// [`poll_holds`](Self::poll_holds) at `now`.
    pub fn poll_holds_at(&mut self, now: Instant) -> Vec<FootswitchAction> {
        let since = |t: Instant| now.saturating_duration_since(t);
        let mut fired = std::mem::take(&mut self.pending);
        for &(a, b) in &self.chords {
            let (Some(ta), Some(tb)) = (self.down[a], self.down[b]) else {
                continue;
            };
            if self.chorded[a]
                && self.chorded[b]
                && !self.chord_fired.contains(&(a, b))
                && since(ta).min(since(tb)) >= CHORD_HOLD
            {
                self.chord_fired.push((a, b));
                fired.push(FootswitchAction::Chord(a, b));
            }
        }
        for sw in 0..self.switches {
            if let Some(t) = self.down[sw] {
                if self.long[sw] {
                    // Its hold comes on release; only the long hold fires here.
                    if !self.hold_fired[sw] && since(t) >= self.long_hold {
                        self.hold_fired[sw] = true;
                        fired.push(FootswitchAction::LongHold(sw));
                    }
                } else if !self.hold_fired[sw] && since(t) >= self.hold {
                    self.hold_fired[sw] = true;
                    fired.push(FootswitchAction::Hold(sw));
                }
            }
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> FootswitchMap {
        FootswitchMap {
            tap_ccs: vec![101, 102, 103, 104, 105],
            tap_notes: vec![1, 2, 3, 4, 5],
            direct: (0..5).map(|i| (106 + i, i)).collect(),
        }
    }

    fn engine() -> FootswitchEngine {
        FootswitchEngine::new(5, 5, Duration::from_millis(500))
    }

    #[test]
    fn short_press_taps_on_release() {
        let (m, mut e) = (map(), engine());
        assert_eq!(e.on_cc(&m, 101, 127), None);
        assert_eq!(e.on_cc(&m, 101, 0), Some(FootswitchAction::Tap(0)));
    }

    #[test]
    fn momentary_repeats_are_not_edges() {
        let (m, mut e) = (map(), engine());
        assert_eq!(e.on_cc(&m, 102, 127), None);
        // Held switch repeating its down value: no edge, no action.
        assert_eq!(e.on_cc(&m, 102, 127), None);
        assert_eq!(e.on_cc(&m, 102, 0), Some(FootswitchAction::Tap(1)));
        // Repeated release is not an edge either.
        assert_eq!(e.on_cc(&m, 102, 0), None);
    }

    #[test]
    fn hold_fires_once_and_suppresses_the_tap() {
        let m = map();
        let mut e = FootswitchEngine::new(5, 5, Duration::from_millis(0));
        assert_eq!(e.on_cc(&m, 103, 127), None);
        assert_eq!(e.poll_holds(), vec![FootswitchAction::Hold(2)]);
        // Only once per press.
        assert_eq!(e.poll_holds(), Vec::new());
        // The release after a fired hold is not a tap.
        assert_eq!(e.on_cc(&m, 103, 0), None);
    }

    #[test]
    fn direct_slots_fire_on_press_only() {
        let (m, mut e) = (map(), engine());
        assert_eq!(e.on_cc(&m, 108, 127), Some(FootswitchAction::Direct(2)));
        assert_eq!(e.on_cc(&m, 108, 0), None);
    }

    #[test]
    fn a_note_pedal_taps_and_holds_like_a_cc_pedal() {
        let m = map();
        let mut e = engine();
        assert_eq!(e.on_note(&m, 2, true), None);
        assert_eq!(e.on_note(&m, 2, false), Some(FootswitchAction::Tap(1)));

        let mut e = FootswitchEngine::new(5, 5, Duration::from_millis(0));
        assert_eq!(e.on_note(&m, 5, true), None);
        assert_eq!(e.poll_holds(), vec![FootswitchAction::Hold(4)]);
        assert_eq!(e.on_note(&m, 5, false), None);
    }

    #[test]
    fn a_note_and_its_cc_are_the_same_switch() {
        // Note 1 pressed, CC 101 released: one switch, one tap — a pedal
        // mapped both ways cannot double-fire.
        let (m, mut e) = (map(), engine());
        assert_eq!(e.on_note(&m, 1, true), None);
        assert_eq!(e.on_cc(&m, 101, 0), Some(FootswitchAction::Tap(0)));
    }

    #[test]
    fn a_velocity_zero_note_on_presses_when_up_and_releases_when_down() {
        // AIRSTEP with velocity 0: `90 02 00` then `80 02 00`.
        let (m, mut e) = (map(), engine());
        let down = !e.note_switch_is_down(&m, 2);
        assert!(down, "an up switch takes a velocity-0 Note On as a press");
        assert_eq!(e.on_note(&m, 2, down), None);
        assert_eq!(e.on_note(&m, 2, false), Some(FootswitchAction::Tap(1)));
        // And the spec's convention — velocity 0 *is* the release.
        assert_eq!(e.on_note(&m, 3, true), None);
        let down = !e.note_switch_is_down(&m, 3);
        assert!(!down, "a down switch takes it as the release");
        assert_eq!(e.on_note(&m, 3, down), Some(FootswitchAction::Tap(2)));
    }

    #[test]
    fn a_momentary_switch_presses_and_releases_without_tap_or_hold() {
        let m = map();
        let mut e = FootswitchEngine::new(5, 5, Duration::from_millis(0));
        e.set_momentary(&[false, true]);
        assert_eq!(e.on_note(&m, 2, true), Some(FootswitchAction::Press(1)));
        assert_eq!(e.poll_holds(), Vec::new(), "no hold while held");
        assert_eq!(e.on_note(&m, 2, false), Some(FootswitchAction::Release(1)));
        // The other switches still tap.
        assert_eq!(e.on_note(&m, 1, true), None);
        assert_eq!(e.on_note(&m, 1, false), Some(FootswitchAction::Tap(0)));
    }

    #[test]
    fn a_switch_made_momentary_while_held_finishes_as_it_began() {
        let (m, mut e) = (map(), engine());
        assert_eq!(e.on_cc(&m, 101, 127), None);
        e.set_momentary(&[true]);
        assert_eq!(e.on_cc(&m, 101, 0), Some(FootswitchAction::Tap(0)));
        assert_eq!(e.on_cc(&m, 101, 127), Some(FootswitchAction::Press(0)));
    }

    #[test]
    fn a_long_hold_switch_holds_on_release_and_long_holds_when_held_on() {
        // Time is a parameter: the test moves its own clock, no sleeping.
        let mut now = Instant::now();
        let m = map();
        let mut e = FootswitchEngine::new(5, 5, Duration::from_millis(0));
        e.set_long_hold(2, Duration::from_millis(40));
        // Past the hold, released before the long hold: its Hold, on release.
        assert_eq!(e.on_note_at(&m, 3, true, now), None);
        assert_eq!(e.poll_holds_at(now), Vec::new(), "no hold while still down");
        assert_eq!(e.on_note_at(&m, 3, false, now), Some(FootswitchAction::Hold(2)));
        // Held on past the long hold: LongHold, and nothing on release.
        assert_eq!(e.on_note_at(&m, 3, true, now), None);
        now += Duration::from_millis(50);
        assert_eq!(e.poll_holds_at(now), vec![FootswitchAction::LongHold(2)]);
        assert_eq!(e.on_note_at(&m, 3, false, now), None);
        // A quick tap is still a tap.
        let mut e = FootswitchEngine::new(5, 5, Duration::from_millis(500));
        e.set_long_hold(2, Duration::from_secs(2));
        assert_eq!(e.on_note_at(&m, 3, true, now), None);
        assert_eq!(e.on_note_at(&m, 3, false, now), Some(FootswitchAction::Tap(2)));
    }

    #[test]
    fn two_switches_pressed_together_and_held_make_a_chord_and_nothing_else() {
        // Time is a parameter: the test moves its own clock, no sleeping.
        let mut now = Instant::now();
        let m = map();
        let mut e = engine();
        e.add_chord(3, 4);
        assert_eq!(e.on_note_at(&m, 4, true, now), None);
        assert_eq!(e.on_note_at(&m, 5, true, now), None);
        assert_eq!(e.poll_holds_at(now), Vec::new(), "not yet held");
        now += CHORD_HOLD + Duration::from_millis(20);
        assert_eq!(e.poll_holds_at(now), vec![FootswitchAction::Chord(3, 4)]);
        assert_eq!(e.poll_holds_at(now), Vec::new(), "once per press");
        // Neither taps on the way up, nor holds.
        assert_eq!(e.on_note_at(&m, 4, false, now), None);
        assert_eq!(e.on_note_at(&m, 5, false, now), None);
        // Afterwards each is its own switch again.
        assert_eq!(e.on_note_at(&m, 4, true, now), None);
        assert_eq!(e.on_note_at(&m, 4, false, now), Some(FootswitchAction::Tap(3)));
    }

    #[test]
    fn a_chord_released_early_does_nothing() {
        let (m, mut e) = (map(), engine());
        e.add_chord(0, 1);
        assert_eq!(e.on_note(&m, 1, true), None);
        assert_eq!(e.on_note(&m, 2, true), None);
        assert_eq!(e.on_note(&m, 1, false), None);
        assert_eq!(e.on_note(&m, 2, false), None);
        assert_eq!(e.poll_holds(), Vec::new());
    }

    #[test]
    fn a_momentary_in_a_chord_gives_its_press_back() {
        let (m, mut e) = (map(), engine());
        e.add_chord(0, 1);
        e.set_momentary(&[false, true]);
        assert_eq!(e.on_note(&m, 2, true), Some(FootswitchAction::Press(1)));
        assert_eq!(e.on_note(&m, 1, true), None);
        assert_eq!(e.poll_holds(), vec![FootswitchAction::Release(1)]);
    }

    #[test]
    fn switches_pressed_apart_are_not_a_chord() {
        // Time is a parameter: the test moves its own clock, no sleeping.
        let mut now = Instant::now();
        let (m, mut e) = (map(), engine());
        e.add_chord(3, 4);
        assert_eq!(e.on_note_at(&m, 4, true, now), None);
        now += CHORD_WINDOW + Duration::from_millis(30);
        assert_eq!(e.on_note_at(&m, 5, true, now), None);
        assert_eq!(e.on_note_at(&m, 5, false, now), Some(FootswitchAction::Tap(4)));
    }

    #[test]
    fn unmapped_notes_are_ignored() {
        let (m, mut e) = (map(), engine());
        assert_eq!(e.on_note(&m, 60, true), None);
    }

    #[test]
    fn unmapped_ccs_are_ignored() {
        let (m, mut e) = (map(), engine());
        assert_eq!(e.on_cc(&m, 64, 127), None);
    }
}
