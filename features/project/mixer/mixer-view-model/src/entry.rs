//! Typed entry: what someone types over a readout, as the action it asks
//! for. No action of its own: a typed level is a `SetVolume`, a typed pan
//! a `SetPan`, a typed trim a `SetTrim`, a typed send a `SetSendLevel`, typed notes a `SetNotes`, a typed
//! name a `RenameTrack`.
//!
//! - A level: `-6`, `-6.5dB`, `-inf` (silence) or `0` (unity) set it; a
//!   leading `+` or `--` moves it by that much from where it is (`+3`,
//!   `--3`, so a typed `-3` is always a level, never a move).
//! - A pan: `C` (or `0`), `30L`, `30R`, or −100 to 100.
//! - A trim: dB, set (`-6`) or moved (`+3`, `--3`).

use mixer::{MAX_GAIN, MAX_NOTES, MAX_TRIM, MIN_TRIM, MixerAction, StripId};
use track::TrackAction;

use crate::{Edit, Strip, hit::Entry};

/// Why typed text can't be used.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum Typed {
    #[error("nothing was typed")]
    Empty,
    #[error("that isn't a number")]
    NotANumber,
    #[error("that's beyond the control's range")]
    OutOfRange,
    #[error("the master has no such thing")]
    NotOnTheMaster,
    #[error("that's longer than a control holds")]
    TooLong,
}

/// A number, and whether it moves the value rather than setting it.
fn amount(text: &str) -> Result<(f64, bool), Typed> {
    let text = text.trim();
    let text = text.strip_suffix("dB").or_else(|| text.strip_suffix("db")).unwrap_or(text).trim();
    if text.is_empty() {
        return Err(Typed::Empty);
    }
    let (relative, number) = if let Some(rest) = text.strip_prefix("--") {
        (true, format!("-{rest}"))
    } else if let Some(rest) = text.strip_prefix('+') {
        (true, rest.to_owned())
    } else {
        (false, text.to_owned())
    };
    match number.trim() {
        "-inf" | "-∞" if !relative => Ok((f64::NEG_INFINITY, false)),
        number => number
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| (n, relative))
            .ok_or(Typed::NotANumber),
    }
}

/// The gain a typed level asks for, from `gain` now.
pub fn level(text: &str, gain: f64) -> Result<f64, Typed> {
    let (db, relative) = amount(text)?;
    let now = if gain > 0.0 { 20.0 * gain.log10() } else { f64::NEG_INFINITY };
    let db = if relative { now + db } else { db };
    let gain = if db == f64::NEG_INFINITY { 0.0 } else { 10f64.powf(db / 20.0) };
    if gain.is_nan() || gain > MAX_GAIN * (1.0 + 1e-9) {
        return Err(Typed::OutOfRange);
    }
    Ok(gain.min(MAX_GAIN))
}

/// The pan a typed pan asks for, −1 to 1.
pub fn pan(text: &str) -> Result<f64, Typed> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Typed::Empty);
    }
    let upper = text.to_ascii_uppercase();
    let (number, side) = match upper.as_str() {
        "C" => return Ok(0.0),
        _ if upper.ends_with('L') => (&text[..text.len() - 1], -1.0),
        _ if upper.ends_with('R') => (&text[..text.len() - 1], 1.0),
        _ => (text, 1.0),
    };
    let percent = number
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or(Typed::NotANumber)?;
    let pan = side * percent / 100.0;
    if !(-1.0..=1.0).contains(&pan) || (side < 0.0 || upper.ends_with('R')) && percent < 0.0 {
        return Err(Typed::OutOfRange);
    }
    Ok(pan)
}

/// The trim, dB, a typed trim asks for, from `db` now.
pub fn trim(text: &str, db: f64) -> Result<f64, Typed> {
    let (typed, relative) = amount(text)?;
    let db = if relative { db + typed } else { typed };
    if !(MIN_TRIM..=MAX_TRIM).contains(&db) {
        return Err(Typed::OutOfRange);
    }
    Ok(db)
}

/// A level as it's typed: `-6.0`, `-inf`.
pub(crate) fn level_text(gain: f64) -> String {
    if gain <= 0.0 {
        "-inf".to_owned()
    } else {
        format!("{:.1}", 20.0 * gain.log10())
    }
}

/// What `entry` on `strip` holds now, as it's typed: what a field over it
/// starts with (`-6.0`, `-inf`, `C`, `30L`, `+1.5`, the name, the notes),
/// read back by [`typed`] as the same value.
#[must_use]
pub fn shown(entry: Entry, strip: &Strip) -> String {
    match entry {
        Entry::Volume => level_text(strip.volume),
        Entry::Pan => {
            let percent = (strip.pan.clamp(-1.0, 1.0) * 100.0).round();
            if percent == 0.0 {
                "C".to_owned()
            } else if percent < 0.0 {
                format!("{}L", -percent)
            } else {
                format!("{percent}R")
            }
        }
        Entry::Send(_) => strip.send.as_ref().map(|send| level_text(send.gain)).unwrap_or_default(),
        // A leading `+` moves a trim: a positive one is written without it.
        Entry::Trim => format!("{:.1}", strip.trim),
        Entry::Name => strip.name.clone(),
        Entry::Notes => strip.notes.clone().unwrap_or_default(),
    }
}

/// What typing `text` over `entry` on `strip` asks for.
pub fn typed(entry: Entry, strip: &Strip, text: &str) -> Result<Edit, Typed> {
    let track = || match strip.id {
        StripId::Track(id) => Ok(id),
        StripId::Master(_) => Err(Typed::NotOnTheMaster),
    };
    Ok(match entry {
        Entry::Volume => MixerAction::SetVolume {
            id: strip.id,
            gain: level(text, strip.volume)?,
        }
        .into(),
        Entry::Pan => MixerAction::SetPan {
            id: strip.id,
            pan: pan(text)?,
        }
        .into(),
        Entry::Trim => MixerAction::SetTrim {
            id: track()?,
            db: trim(text, strip.trim)?,
        }
        .into(),
        Entry::Send(id) => {
            let now = strip.send.as_ref().filter(|send| send.id == id).map_or(1.0, |send| send.gain);
            crate::sends::set_level(id, level(text, now)?)
        }
        Entry::Name => {
            let name = text.trim();
            if name.is_empty() {
                return Err(Typed::Empty);
            }
            TrackAction::RenameTrack {
                id: track()?,
                name: name.to_owned(),
            }
            .into()
        }
        Entry::Notes => {
            if text.chars().count() > MAX_NOTES {
                return Err(Typed::TooLong);
            }
            let notes = (!text.trim().is_empty()).then(|| text.to_owned());
            MixerAction::SetNotes { id: track()?, notes }.into()
        }
    })
}
