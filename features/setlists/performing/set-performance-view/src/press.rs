//! What a press on the page asks for: one plain function a control.

use call::{CallAction, CallKind};
use setlist::{EntryId, MOST_NUDGE_PERCENT, PerformAction, StopWhen, When};

use crate::model::{Cue, Section, Shown, Stem, Where};

/// What the host is asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Perform(PerformAction),
    /// The transport's metronome, for a song without a click of its own.
    Metronome(bool),
    /// A call to the band, on every screen.
    Call(CallAction),
    /// The Show page: the set checked, locked and recorded.
    Show,
}

/// How long a finger stays down for a press to count as a hold, ms.
pub const HOLD_MS: f64 = 500.0;
/// How long a stop fades, ms; the song's own end needs none.
pub const FADE_MS: u32 = 500;
/// A press on a stem's or the pad's level, dB.
const LEVEL_STEP: f64 = 1.0;
/// A press on the tempo, percent.
const NUDGE_STEP: f64 = 0.5;

/// A section: when the one playing ends; held, now. The one that's queued
/// already is called off.
pub fn section(shown: &Shown, section: &Section, held: bool) -> PerformAction {
    if section.queued && !held {
        return PerformAction::CancelQueued;
    }
    PerformAction::JumpToSection {
        section: section.region,
        when: if held || !shown.playing { When::Now } else { When::EndOfSection },
    }
}

/// The section playing round and round, or on from there.
pub fn vamp(shown: &Shown) -> PerformAction {
    if shown.vamping {
        PerformAction::ReleaseVamp
    } else {
        PerformAction::VampSection
    }
}

pub fn play(shown: &Shown) -> Option<PerformAction> {
    (!shown.playing).then_some(PerformAction::PlaySetlist)
}

/// Stop at `when`. Now needs a hold: none for a press.
pub fn stop(when: StopWhen, held: bool) -> Option<PerformAction> {
    if when == StopWhen::Now && !held {
        return None;
    }
    let fade_ms = if when == StopWhen::EndOfSong { 0 } else { FADE_MS };
    Some(PerformAction::StopSetAt { when, fade_ms })
}

/// To another song: while one plays, only a hold; the one loaded: nothing.
pub fn song(shown: &Shown, entry: EntryId, held: bool) -> Option<PerformAction> {
    let current = shown.songs.iter().any(|song| song.current && song.entry == entry);
    (!current && (held || !shown.playing)).then_some(PerformAction::GoToSong { entry })
}

/// A call in its kind's own words, where it's due by itself.
pub fn call(kind: CallKind) -> Ask {
    Ask::Call(CallAction::Say {
        kind,
        text: None,
        lands_at: None,
    })
}

/// None where the song itself has it muted.
pub fn cue(cue: &Cue) -> Option<Ask> {
    if cue.silent {
        return None;
    }
    Some(match &cue.stem {
        Some(stem) => Ask::Perform(PerformAction::SetStemMute {
            stem: stem.clone(),
            muted: cue.on,
        }),
        None => Ask::Metronome(!cue.on),
    })
}

pub fn stem(stem: &Stem) -> Option<PerformAction> {
    (!stem.silent).then(|| PerformAction::SetStemMute {
        stem: stem.name.clone(),
        muted: !stem.muted,
    })
}

fn stepped(db: f64, up: bool) -> f64 {
    let by = if up { LEVEL_STEP } else { -LEVEL_STEP };
    (db + by).clamp(-60.0, 12.0)
}

pub fn stem_level(stem: &Stem, up: bool) -> PerformAction {
    PerformAction::SetStemLevel {
        stem: stem.name.clone(),
        db: stepped(stem.db, up),
    }
}

pub fn pad(shown: &Shown) -> PerformAction {
    if shown.pad.on {
        PerformAction::StopPad { fade_ms: 2_000 }
    } else {
        PerformAction::StartPad
    }
}

pub fn pad_level(shown: &Shown, up: bool) -> PerformAction {
    PerformAction::SetPadLevel {
        db: stepped(shown.pad.level_db, up),
    }
}

pub fn nudge(shown: &Shown, up: bool) -> PerformAction {
    let by = if up { NUDGE_STEP } else { -NUDGE_STEP };
    let percent = (shown.nudge + by).clamp(-MOST_NUDGE_PERCENT, MOST_NUDGE_PERCENT);
    if percent == 0.0 {
        PerformAction::ResetTempo
    } else {
        PerformAction::NudgeTempo { percent }
    }
}

/// Whether the section playing can be gone round, repeated or left.
pub fn in_a_section(shown: &Shown) -> bool {
    shown.sections.iter().any(|section| section.at == Where::Now)
}
