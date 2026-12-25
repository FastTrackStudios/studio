//! The busk played for its holder (the app's window, a browser's page):
//! what its clock needs, AUTO's thinking over the desk, a library look
//! taken up. Each gives the drives to do.

use crate::auto::{Act, Heard};
use crate::busk::{Busk, BuskPress, Change, Drive};
use crate::desk::PhoneDesk;
use crate::library_looks::focus_named;
use crate::live_fx::FxKind;

/// What AUTO is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoAsk {
    /// Its next thought.
    Think,
    /// The queued look now (GO in auto).
    Go,
    /// Another pick.
    Reroll,
}

impl Busk {
    /// Whether anything here runs on time, so [`Busk::tick`] is due.
    #[must_use]
    pub fn ticking(&self) -> bool {
        self.auto
            || self.build.as_ref().is_some_and(|b| b.running())
            || self.groove.is_some()
            || !self.due.is_empty()
            || self.pending_at.is_some()
    }

    /// AUTO over `desk` at `at` (milliseconds), in the song's `section`
    /// when it's playing one: what it asks of the desk.
    pub fn auto_play(&mut self, desk: &PhoneDesk, ask: AutoAsk, at: f64, section: Option<i64>) -> Vec<Drive> {
        // Not over what a person has the stage doing: an ending on its way, a
        // stop, a hold. Its bars are counted again after.
        if matches!(ask, AutoAsk::Think) && (self.hold.is_some() || self.ending_on() || self.ending_due() || self.freezing()) {
            let filling = self.planner.let_go();
            let gone = filling.map(|item| Act::Fill { item, down: false });
            return self.act(gone.into_iter().collect(), at);
        }
        let looks: Vec<String> = desk.looks.iter().map(|l| l.name.clone()).collect();
        let playing = self.look.clone();
        let choices = |kind| desk.choices_at(kind, playing.as_deref(), self.energy);
        let (hits, builds, fills) = (choices(FxKind::Hit), choices(FxKind::Build), choices(FxKind::Fill));
        let heard = Heard {
            now: at,
            beat: self.beat,
            bpm: self.bpm,
            beats_a_bar: self.beats_a_bar,
            section,
            look: playing.as_deref(),
            energy: self.energy,
            looks: &looks,
            hits: &hits,
            builds: &builds,
            fills: &fills,
        };
        let roll = (at / 997.0).fract();
        let acts = match ask {
            AutoAsk::Think => self.planner.tick(&heard, roll),
            AutoAsk::Go => self.planner.fire(&heard, roll),
            AutoAsk::Reroll => self.planner.reroll(&looks, playing.as_deref(), self.energy, roll),
        };
        self.act(acts, at)
    }

    /// AUTO's acts, done as presses.
    pub(crate) fn act(&mut self, acts: Vec<Act>, at: f64) -> Vec<Drive> {
        let mut drives = Vec::new();
        for one in acts {
            let press = match one {
                Act::Queue { .. } => continue,
                Act::Fire { look, energy } => BuskPress::Land(vec![Change::Look(Some(look)), Change::Energy(energy)]),
                Act::Hit(item) => {
                    drives.extend(self.press(BuskPress::Hit { item: Some(item), at }));
                    // Let go in a moment: down and up at once is no hit.
                    if let Some(item) = self.hit.take() {
                        self.schedule(at + 250.0, Drive::Hit { item, down: false });
                    }
                    continue;
                }
                Act::Build { item, bars } => {
                    // The length a person set stays theirs.
                    let long = f64::from(bars) * self.beats_a_bar / crate::live_fx::BEATS_A_BAR;
                    let theirs = self.build_length.replace(long as f32);
                    drives.extend(self.press(BuskPress::Build { item, at }));
                    self.build_length = theirs;
                    self.auto_build = true;
                    continue;
                }
                Act::Fill { item, down: true } => BuskPress::Fill(Some(item)),
                // Its own alone, and what a person queued stays queued.
                Act::Fill { item, down: false } => {
                    if self.fill.as_ref() == Some(&item) {
                        self.fill = None;
                        drives.push(Drive::Fill { item, down: false });
                    }
                    continue;
                }
            };
            drives.extend(self.press(press));
        }
        drives
    }

    /// Library look `id` taken up as a person's press would (GO MODE holds
    /// it like any look), at the focus it opens on; an overlay (House /
    /// Talking) turns Talking on and off.
    pub fn take_library_look(&mut self, id: &str, at: f64) -> Vec<Drive> {
        let Some(look) = ignition_library::Library::shared().looks.get(id) else {
            return Vec::new();
        };
        if look.kind == "overlay" {
            return self.press(BuskPress::Talking);
        }
        if self.auto {
            self.planner.manual(at, self.bpm);
        }
        let focus = look.focus.get("default").map_or(1.0, |f| focus_named(f).at());
        let mut drives = Vec::new();
        for change in [Change::Look(Some(look.name.clone())), Change::Focus(focus)] {
            drives.extend(self.press(BuskPress::Change { change, at }));
        }
        drives
    }
}
