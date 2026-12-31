//! What a player reaches for during a set, over the song and never in it:
//! its stems muted and trimmed (kept with the setlist's entry), a pad under
//! its end that carries into the next, and its tempo nudged.

use std::path::{Path, PathBuf};

use setlist::{Availability, EntryId, PerformAction, PerformError, Performance, SetlistStore as _, StemMix, Transition};
use song_key::Key;

use crate::{
    Engine, Inner, Performer, Playhead,
    moves::{self, End},
    plan_of, stage_error,
    within::LEAD,
};

/// How long a pad started by hand rises, and one left behind falls, seconds.
const PAD_FADE: f64 = 0.5;
/// How long before a song's end its last bar is looked for, seconds.
const NEAR_THE_END: f64 = 60.0;

/// The engine's side of it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Live {
    /// The speed asked for, till it's played.
    speed: Option<f64>,
    /// The frame it was put to the engine for.
    pub(crate) put: Option<u64>,
    pad: Option<Under>,
    /// The entry whose pad wouldn't play: not tried again.
    refused: Option<EntryId>,
}

/// The pad sounding.
#[derive(Debug, Clone, Copy)]
struct Under {
    entry: EntryId,
    /// Where in that song it rose, seconds.
    from: f64,
    /// It goes by itself, over so many milliseconds, once the next song
    /// starts; none: it was started by hand, and is stopped by hand.
    falls: Option<u32>,
}

impl<E: Engine> Performer<E> {
    /// `action`, one of these, allowed by the rule already (`performance`
    /// is what that made of it).
    pub(crate) fn live(
        &self,
        inner: &mut Inner,
        action: &PerformAction,
        mut performance: Performance,
    ) -> Result<Performance, PerformError> {
        match action {
            PerformAction::SetStemMute { stem, muted } => {
                self.mix_stem(inner, &mut performance, stem, |mix| mix.muted = *muted)?;
            }
            PerformAction::SetStemLevel { stem, db } => {
                // In range by the rule.
                self.mix_stem(inner, &mut performance, stem, |mix| mix.trim_tenths_db = (db * 10.0).round() as i16)?;
            }
            PerformAction::ResetStems => {
                performance.stems.clear();
                self.keep_stems(inner, &performance);
            }
            PerformAction::StartPad => {
                let file = self.pad_file(inner, performance.current).ok_or(PerformError::NoPad)?;
                self.engine
                    .play_pad(&file, 0, self.long(PAD_FADE))
                    .map_err(stage_error(&file.to_string_lossy()))?;
                inner.live.pad = Some(Under {
                    entry: performance.current,
                    from: 0.0,
                    falls: None,
                });
                performance.pad.on = true;
            }
            PerformAction::StopPad { fade_ms } => {
                self.engine.stop_pad(0, self.long(f64::from(*fade_ms) / 1000.0));
                inner.live.pad = None;
                performance.pad.on = false;
            }
            PerformAction::SetPadLevel { db } => self.engine.pad_level(*db),
            PerformAction::NudgeTempo { .. } | PerformAction::ResetTempo => {
                let speed = 1.0 + performance.nudge_percent / 100.0;
                if inner.live.put.take().is_some() {
                    self.engine.call_off();
                }
                if self.engine.playing() && self.engine.playhead().is_some() {
                    inner.live.speed = Some(speed);
                    self.put_speed(inner, &performance)?;
                } else {
                    inner.live.speed = None;
                    self.engine.set_speed(speed, 0).map_err(stage_error(""))?;
                }
            }
            _ => {}
        }
        Ok(performance)
    }

    fn long(&self, seconds: f64) -> u64 {
        (seconds * f64::from(self.engine.rate())) as u64
    }

    fn mix_stem(
        &self,
        inner: &mut Inner,
        performance: &mut Performance,
        stem: &str,
        change: impl FnOnce(&mut StemMix),
    ) -> Result<(), PerformError> {
        let mut mix = StemMix {
            stem: stem.trim().into(),
            muted: false,
            trim_tenths_db: 0,
        };
        let project = self.engine.project();
        if !project.tracks.all().iter().any(|track| mix.is(&track.name)) {
            return Err(PerformError::NoSuchStem { stem: stem.into() });
        }
        let at = performance.stems.iter().position(|other| other.is(stem));
        if let Some(at) = at {
            mix = performance.stems.remove(at);
        }
        change(&mut mix);
        if !mix.is_default() {
            performance.stems.insert(at.unwrap_or(performance.stems.len()), mix);
        }
        self.keep_stems(inner, performance);
        Ok(())
    }

    /// The stems heard so, and kept with the entry. A setlist that can't be
    /// written still hears them now; the store says why among its problems.
    fn keep_stems(&self, inner: &mut Inner, performance: &Performance) {
        self.engine.mix_stems(&performance.stems);
        let action = setlist::SetlistAction::SetEntryStems {
            setlist: performance.setlist.clone(),
            entry: performance.current,
            stems: performance.stems.clone(),
        };
        let entries = inner.resolved.as_mut().map(|resolved| &mut resolved.setlist.entries);
        let entry = entries.and_then(|entries| entries.iter_mut().find(|entry| entry.id == performance.current));
        if let (Ok(()), Some(setlist::Piece::Song { plan, .. })) = (self.store.execute(action), entry.map(|entry| &mut entry.piece)) {
            plan.stems.clone_from(&performance.stems);
        }
    }

    /// The song of `performance` is come to: its stems are its entry's, its
    /// tempo its own, and its pad is read ahead.
    pub(crate) fn arrive(&self, inner: &mut Inner, performance: &mut Performance) {
        performance.stems = inner
            .resolved
            .as_ref()
            .and_then(|resolved| plan_of(resolved.find(performance.current)?.0))
            .map(|plan| plan.stems.clone())
            .unwrap_or_default();
        self.own_speed(inner, performance.nudge_percent);
        performance.nudge_percent = 0.0;
        performance.pad.on = inner.live.pad.is_some();
        inner.live.refused = None;
        if let Some(file) = self.pad_file(inner, performance.current) {
            self.engine.prepare_pad(&file);
        }
    }

    fn own_speed(&self, inner: &mut Inner, nudged: f64) {
        let asked = inner.live.speed.take().is_some();
        inner.live.put = None;
        if asked || nudged != 0.0 {
            // An engine that can't was never asked to play another.
            let _ = self.engine.set_speed(1.0, 0);
        }
    }

    /// The setlist is closed: nothing of it goes on.
    pub(crate) fn leave_live(&self, inner: &mut Inner) {
        let nudged = inner
            .stage
            .performance
            .as_ref()
            .map_or(0.0, |performance| performance.nudge_percent);
        self.own_speed(inner, nudged);
        self.engine.mix_stems(&[]);
        self.engine.play_patches(&[]);
        self.engine.play_timecode(None, false);
        if inner.live.pad.is_some() {
            self.engine.stop_pad(0, self.long(PAD_FADE));
        }
        inner.live = Live::default();
    }

    /// The stems, patches and timecode of the song open as the setlist, edited,
    /// now has them.
    pub(crate) fn take_stems(&self, inner: &mut Inner, resolved: &setlist::Resolved) {
        let Some(performance) = inner.stage.performance.as_mut() else {
            return;
        };
        let plan = resolved.find(performance.current).and_then(|(entry, _)| plan_of(entry));
        self.engine.play_timecode(plan.and_then(|plan| plan.timecode), false);
        let Some(plan) = plan else { return };
        self.engine.play_patches(&plan.patches);
        if plan.stems != performance.stems {
            performance.stems.clone_from(&plan.stems);
            self.engine.mix_stems(&plan.stems);
        }
    }

    /// Whether something of these is to come as the song plays.
    pub(crate) fn is_live(inner: &Inner, performance: &Performance) -> bool {
        inner.live.speed.is_some() || inner.live.pad.is_some_and(|pad| pad.falls.is_some()) || Self::pad_comes(inner, performance).is_some()
    }

    /// How long the pad under the end of the song falls, ms, when its entry
    /// has it rise there and it hasn't.
    fn pad_comes(inner: &Inner, performance: &Performance) -> Option<u32> {
        let up = inner
            .live
            .pad
            .is_some_and(|pad| pad.entry == performance.current && pad.falls.is_some());
        if up || inner.live.refused == Some(performance.current) {
            return None;
        }
        let (entry, _) = inner.resolved.as_ref()?.find(performance.current)?;
        match entry.transition {
            Transition::Pad { fade_ms } if plan_of(entry)?.pad.is_some() => Some(fade_ms),
            _ => None,
        }
    }

    /// Once every few milliseconds: the nudge put for its bar as it nears,
    /// the pad risen and let go.
    pub(crate) fn keep_live(&self, inner: &mut Inner) -> Result<(), PerformError> {
        let Some(mut performance) = inner.stage.performance.clone() else {
            return Ok(());
        };
        if !Self::is_live(inner, &performance) {
            return Ok(());
        }
        let Some(head) = self.engine.playhead() else { return Ok(()) };
        if !self.engine.playing() {
            if let Some(speed) = inner.live.speed.take() {
                inner.live.put = None;
                self.engine.set_speed(speed, 0).map_err(stage_error(""))?;
            }
            return Ok(());
        }
        match inner.live.put {
            Some(frame) if head.clock >= frame => {
                (inner.live.speed, inner.live.put) = (None, None);
                self.queue_again(inner, &performance)?;
            }
            // Called off by somebody's own move: asked again.
            Some(_) if !head.moving => inner.live.put = None,
            Some(_) | None => {}
        }
        self.put_speed(inner, &performance)?;
        self.keep_pad(inner, &mut performance, &head);
        inner.stage.performance = Some(performance);
        Ok(())
    }

    /// The speed asked for put to the engine for the next bar line, once
    /// that's near and nothing else is about to move the playhead.
    fn put_speed(&self, inner: &mut Inner, performance: &Performance) -> Result<(), PerformError> {
        let (Some(speed), None, None) = (inner.live.speed, inner.live.put, inner.moving.frame) else {
            return Ok(());
        };
        let Some(head) = self.engine.playhead().filter(|head| !head.moving) else {
            return Ok(());
        };
        let here = self.here(&head);
        let until = |at| moves::until(head.seconds, head.round, at).map(|left| left / head.rate.max(f64::EPSILON));
        let Some(left) = until(here.landing(End::Bar).at) else {
            return Ok(());
        };
        // A move of the song's own comes first.
        let busy = performance.queued.as_ref().and_then(|queued| {
            let fade = match queued.to {
                setlist::MoveTo::Stop { fade_ms } => f64::from(fade_ms) / 1000.0,
                _ => 0.0,
            };
            until(queued.lands_at).map(|to_it| to_it - fade < left + 2.0 * LEAD)
        });
        if left > LEAD || busy == Some(true) {
            return Ok(());
        }
        let frame = head.clock + self.frames(&head, left * head.rate);
        self.engine.set_speed(speed, frame).map_err(stage_error(""))?;
        inner.live.put = Some(frame);
        Ok(())
    }

    fn keep_pad(&self, inner: &mut Inner, performance: &mut Performance, head: &Playhead) {
        let current = performance.current;
        if let Some(Under {
            entry,
            from,
            falls: Some(fade_ms),
        }) = inner.live.pad
            && (entry != current || head.seconds + 2.0 * LEAD < from)
        {
            // The next song (or this one again): let go on its first bar.
            let begins = render::song_start(&self.engine.project().marks);
            let left = (begins - head.seconds).max(0.0);
            if left <= LEAD * head.rate {
                let fade = self.long(f64::from(fade_ms) / 1000.0);
                self.engine.stop_pad(head.clock + self.frames(head, left), fade);
                inner.live.pad = None;
                performance.pad.on = false;
            }
            return;
        }
        let Some(fade_ms) = Self::pad_comes(inner, performance) else {
            return;
        };
        let end = self.ends_at(inner, performance).unwrap_or_else(|| self.span_of(inner, current).end);
        if performance.vamping.is_some() || head.seconds >= end || end - head.seconds > NEAR_THE_END {
            return;
        }
        let from = self.here(head).bars_before(end, 1);
        let left = (from - head.seconds).max(0.0);
        if left > LEAD * head.rate {
            return;
        }
        // One started by hand goes on as this one.
        if inner.live.pad.is_none() {
            let frame = head.clock + self.frames(head, left);
            let rises = self.frames(head, end - head.seconds - left);
            let played = self
                .pad_file(inner, current)
                .ok_or_else(|| "its file isn't here".to_string())
                .and_then(|file| self.engine.play_pad(&file, frame, rises));
            if let Err(why) = played {
                tracing::warn!(%why, "the pad under the song's end isn't played");
                inner.live.refused = Some(current);
                return;
            }
        }
        inner.live.pad = Some(Under {
            entry: current,
            from,
            falls: Some(fade_ms),
        });
        performance.pad.on = true;
    }

    /// The file of `entry`'s pad: in the song's folder or the nearest
    /// folder it's in that has it; of a folder, the one in the key the song
    /// is played in.
    fn pad_file(&self, inner: &Inner, entry: EntryId) -> Option<PathBuf> {
        let (entry, found) = inner.resolved.as_ref()?.find(entry)?;
        let plan = plan_of(entry)?;
        let (pad, Availability::Here { folder, key: own, .. }) = (plan.pad.as_ref()?, found) else {
            return None;
        };
        let named = match &entry.piece {
            setlist::Piece::Song { key, .. } => *key,
            _ => None,
        };
        let place = Path::new(folder)
            .ancestors()
            .map(|folder| folder.join(pad.as_str()))
            .find(|place| place.exists())?;
        if !place.is_dir() {
            return Some(place);
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(place).ok()?.filter_map(|file| Some(file.ok()?.path())).collect();
        files.sort();
        let key = named.or(*own).or_else(|| self.engine.project().key.key())?;
        let names: Vec<_> = files
            .iter()
            .map(|file| if file.is_file() { file.file_stem() } else { None })
            .map(|name| name.map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
            .collect();
        in_key(&names, key).map(|at| files.swap_remove(at))
    }
}

/// Which of `names` is the pad in `key`: one named by it, else by its
/// tonic, else (a minor key) by its relative major's.
fn in_key(names: &[String], key: Key) -> Option<usize> {
    let keys: Vec<Option<(u8, bool)>> = names.iter().map(|name| key_named(name)).collect();
    let relative = (key.root + if key.minor { 3 } else { 9 }) % 12;
    let of = |wanted| keys.iter().position(|is| *is == Some(wanted));
    of((key.root, key.minor))
        .or_else(|| of((relative, !key.minor)))
        .or_else(|| of((key.root, !key.minor)))
}

/// The key a file name begins with: "C", "Eb pad", "F#m", "A minor 2".
fn key_named(name: &str) -> Option<(u8, bool)> {
    let name = name.trim();
    let mut chars = name.chars();
    let letter = chars.next()?;
    let natural = [9, 11, 0, 2, 4, 5, 7].get((letter.to_ascii_uppercase() as usize).checked_sub('A' as usize)?)?;
    let mut rest = chars.as_str();
    let mut root = *natural;
    for (sign, step) in [("#", 1), ("♯", 1), ("b", 11), ("♭", 11)] {
        if let Some(after) = rest.strip_prefix(sign) {
            (root, rest) = ((root + step) % 12, after);
            break;
        }
    }
    let word: String = rest
        .trim_start_matches([' ', '_', '-'])
        .chars()
        .take_while(|c| c.is_alphabetic())
        .collect();
    let apart = !rest.starts_with(char::is_alphabetic);
    let minor = matches!(word.to_lowercase().as_str(), "m" | "min" | "minor") && word != "M";
    // A word that only begins with a note's letter ("Bright") is no key.
    (apart || minor || matches!(word.to_lowercase().as_str(), "maj" | "major")).then_some((root, minor))
}

#[cfg(test)]
#[test]
fn a_pads_file_is_the_one_named_by_the_key() {
    let named = |name: &str| key_named(name);
    assert_eq!(named("C"), Some((0, false)));
    assert_eq!(named("Eb pad"), Some((3, false)));
    assert_eq!(named("F#m"), Some((6, true)));
    assert_eq!(named("A minor 2"), Some((9, true)));
    assert_eq!(named("Bb_minor"), Some((10, true)));
    assert_eq!((named("Bright"), named("Drone"), named("")), (None, None, None));
    let names = ["A", "C pad", "D minor", "Warm"].map(String::from);
    let key = |root, minor| Key {
        root,
        minor,
        sharps: false,
    };
    assert_eq!(in_key(&names, key(0, false)), Some(1));
    assert_eq!(
        in_key(&names, key(9, true)),
        Some(1),
        "its relative major before the major on its tonic"
    );
    assert_eq!(in_key(&names, key(5, false)), Some(2), "its relative minor");
    assert_eq!(in_key(&names, key(6, false)), None);
}
