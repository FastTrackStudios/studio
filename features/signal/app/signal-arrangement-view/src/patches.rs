//! The Patches lane's maths. A cue sheet names each patch change by the
//! section it starts at, the way it was made from the session: its
//! regions in order, `END` dropped, a name met again numbered (`Chorus`,
//! `Chorus (2)`). [`parts`] names a song's sections so, a cue is on the
//! part of its name ([`placed`]), and an edit is the cue sheet it makes:
//! [`add`], [`move_to`], [`delete`], [`set_patch`]; or, for the host's one
//! way of editing the sheet, the [`CueEdit`]s that make it ([`edits`]). A
//! refused edit is `None`; the sheet stays as it is.

use signal_cues::{Cue, CueEdit};
use song_base::Section;
use timeline_lanes::{Item, Lane};

/// The lane's height, pixels.
pub const HEIGHT: f64 = 40.0;
/// The page a patch change is drawn with.
pub const PAGE: &str = "item.lighting";
/// The lane's name.
pub const LANE: &str = "Patch";

/// One of a song's sections as the cue sheet names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// `sections` as the cue sheet names them: in time order, `END` dropped, a
/// name met again numbered from 2.
#[must_use]
pub fn parts(sections: &[Section]) -> Vec<Part> {
    let mut sorted: Vec<&Section> = sections
        .iter()
        .filter(|section| !section.name.trim().eq_ignore_ascii_case("END"))
        .collect();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut seen: Vec<(String, usize)> = Vec::new();
    sorted
        .into_iter()
        .map(|section| {
            let base = section.name.trim().to_owned();
            let count = match seen.iter_mut().find(|(name, _)| *name == base) {
                Some((_, count)) => {
                    *count += 1;
                    *count
                }
                None => {
                    seen.push((base.clone(), 1));
                    1
                }
            };
            let name = if count == 1 { base } else { format!("{base} ({count})") };
            Part {
                name,
                start: section.start,
                end: section.end,
            }
        })
        .collect()
}

/// The part `at` (seconds) is in.
#[must_use]
pub fn part_at(parts: &[Part], at: f64) -> Option<usize> {
    parts.iter().position(|part| part.start <= at && at < part.end)
}

/// The part cue `cue` is on: its section's name, any case.
#[must_use]
pub fn part_of(parts: &[Part], cue: &Cue) -> Option<usize> {
    let wanted = cue.section.trim();
    parts
        .iter()
        .position(|part| part.name == wanted)
        .or_else(|| parts.iter().position(|part| part.name.eq_ignore_ascii_case(wanted)))
}

/// Each cue's part (`None`: its section isn't in the song), by the cue's
/// place in the sheet.
#[must_use]
pub fn placed(cues: &[Cue], parts: &[Part]) -> Vec<Option<usize>> {
    cues.iter().map(|cue| part_of(parts, cue)).collect()
}

/// The cue on part `part`, if one is.
#[must_use]
pub fn cue_on(cues: &[Cue], parts: &[Part], part: usize) -> Option<usize> {
    placed(cues, parts).iter().position(|on| *on == Some(part))
}

/// The cue in force at `at`: the one on the last part with a cue that
/// starts at or before it; before the first, the first cue.
#[must_use]
pub fn cue_at(cues: &[Cue], parts: &[Part], at: f64) -> Option<usize> {
    let on = placed(cues, parts);
    let started = on
        .iter()
        .enumerate()
        .filter_map(|(cue, part)| part.map(|part| (cue, parts[part].start)))
        .filter(|(_, start)| *start <= at)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(cue, _)| cue);
    started.or_else(|| {
        on.iter()
            .enumerate()
            .filter_map(|(cue, part)| part.map(|part| (cue, parts[part].start)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(cue, _)| cue)
    })
}

/// The lane of `cues` on `parts`: each placed cue an item over its part,
/// named by its patch, coloured by `colour` (of the patch).
#[must_use]
pub fn lane(cues: &[Cue], parts: &[Part], colour: &dyn Fn(&str) -> Option<u32>) -> Lane {
    let items = placed(cues, parts)
        .into_iter()
        .zip(cues)
        .filter_map(|(part, cue)| {
            let part = &parts[part?];
            Some(Item {
                start: part.start,
                length: (part.end - part.start).max(0.0),
                name: cue.patch.clone(),
                colour: colour(&cue.patch),
                page: PAGE,
                muted: false,
                fill: None,
                wave: None,
            })
        })
        .collect();
    Lane {
        name: LANE.into(),
        height: HEIGHT,
        colour: None,
        items,
    }
}

/// A patch change of `patch` added on part `part`. Placed before the first
/// cue on a later part (else after the last placed one), so the sheet stays
/// in time order. Refused when the part isn't one or has a cue already.
#[must_use]
pub fn add(cues: &[Cue], parts: &[Part], part: usize, patch: &str) -> Option<Vec<Cue>> {
    let named = parts.get(part)?;
    if cue_on(cues, parts, part).is_some() || patch.trim().is_empty() {
        return None;
    }
    let at = insertion(cues, parts, part);
    let mut next = cues.to_vec();
    next.insert(
        at,
        Cue {
            section: named.name.clone(),
            patch: patch.trim().to_owned(),
            alternate: None,
        },
    );
    Some(next)
}

/// Where a cue on part `part` goes in `cues`: before the first cue on a
/// later part, else after the last placed one.
fn insertion(cues: &[Cue], parts: &[Part], part: usize) -> usize {
    let on = placed(cues, parts);
    on.iter()
        .position(|each| each.is_some_and(|each| each > part))
        .unwrap_or_else(|| on.iter().rposition(Option::is_some).map_or(cues.len(), |last| last + 1))
}

/// A gesture on the lane, as the edit asks it.
#[derive(Debug, Clone, PartialEq)]
pub enum Gesture {
    /// A change of `patch` added on part `part`.
    Add { part: usize, patch: String },
    /// Cue `cue` playing `patch`.
    Patch { cue: usize, patch: String },
    /// Cue `cue` moved to part `part`.
    Move { cue: usize, part: usize },
    /// Cue `cue` gone.
    Delete { cue: usize },
}

/// The cue sheet edits that make `gesture` (applied in order, they give
/// what [`add`], [`set_patch`], [`move_to`] and [`delete`] give), or `None`
/// when it's refused.
#[must_use]
pub fn edits(cues: &[Cue], parts: &[Part], gesture: &Gesture) -> Option<Vec<CueEdit>> {
    match gesture {
        Gesture::Add { part, patch } => {
            add(cues, parts, *part, patch)?;
            Some(vec![CueEdit::Add {
                at: insertion(cues, parts, *part),
                section: parts[*part].name.clone(),
                patch: patch.trim().to_owned(),
            }])
        }
        Gesture::Patch { cue, patch } => {
            set_patch(cues, *cue, patch)?;
            Some(vec![CueEdit::SetPatch {
                section: *cue,
                patch: patch.trim().to_owned(),
            }])
        }
        Gesture::Delete { cue } => {
            delete(cues, *cue)?;
            Some(vec![CueEdit::Delete { section: *cue }])
        }
        Gesture::Move { cue, part } => {
            move_to(cues, parts, *cue, *part)?;
            let to = insertion(&delete(cues, *cue)?, parts, *part);
            Some(vec![
                CueEdit::Rename {
                    section: *cue,
                    name: parts[*part].name.clone(),
                },
                CueEdit::Move { from: *cue, to },
            ])
        }
    }
}

/// Cue `cue` taken out. Refused when there's no such cue.
#[must_use]
pub fn delete(cues: &[Cue], cue: usize) -> Option<Vec<Cue>> {
    (cue < cues.len()).then(|| {
        cues.iter()
            .enumerate()
            .filter(|(each, _)| *each != cue)
            .map(|(_, cue)| cue.clone())
            .collect()
    })
}

/// Cue `cue` moved to part `part`, its patch kept. Refused when there's no
/// such cue or part, or the part has another cue.
#[must_use]
pub fn move_to(cues: &[Cue], parts: &[Part], cue: usize, part: usize) -> Option<Vec<Cue>> {
    let moved = cues.get(cue)?;
    if part_of(parts, moved) == Some(part) {
        return None;
    }
    add(&delete(cues, cue)?, parts, part, &moved.patch)
}

/// Cue `cue` playing `patch` instead. Refused when there's no such cue or
/// it plays that already.
#[must_use]
pub fn set_patch(cues: &[Cue], cue: usize, patch: &str) -> Option<Vec<Cue>> {
    let patch = patch.trim();
    if cues.get(cue)?.patch == patch || patch.is_empty() {
        return None;
    }
    let mut next = cues.to_vec();
    next[cue].patch = patch.to_owned();
    Some(next)
}

/// The patches to offer: `known` (the profile's), then any a cue plays
/// that isn't among them, each once.
#[must_use]
pub fn offered(known: &[String], cues: &[Cue]) -> Vec<String> {
    let mut offered: Vec<String> = Vec::new();
    for patch in known.iter().map(String::as_str).chain(cues.iter().map(|cue| cue.patch.as_str())) {
        if !offered.iter().any(|each| each.eq_ignore_ascii_case(patch)) {
            offered.push(patch.to_owned());
        }
    }
    offered
}

#[cfg(test)]
mod tests;
