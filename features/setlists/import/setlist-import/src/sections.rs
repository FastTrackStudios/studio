//! A song's sections in keyflow's colours, as old Studio coloured them when
//! it opened a session (`engine-runtime/src/section_colors.rs` at
//! `6985ad98f`): each region on the SECTIONS ruler lane, or on none,
//! coloured by the kind of section its name says it is (`Verse 1` a verse,
//! `PRE-CH 2` a pre-chorus, `pre chorus` one too), in its kind's bright
//! shade (`section_type_color`); a count-in in the `COUNT-IN` marker's
//! colour. A region whose name names no kind is left as it is. The song
//! progress bar and the ruler draw a region in its own colour.
//!
//! The owner's REAPER projects carry no region colours, so without this
//! every section is the look's plain one.

use chord_chart::sections::{SectionType, colors_for_section_type};
use marker::{Marks, Region};
use project::{Parts, ProjectState};

/// The ruler lane sections are on (`chart_apply::SECTIONS_LANE`, old `CoreLane::Sections`).
const SECTIONS_LANE: u32 = chart_apply::SECTIONS_LANE;

/// The count-in's colour, `0xRRGGBB` (old `MarkerKind::CountIn`, `chart-apply`'s `COUNT-IN`).
const COUNT_IN: u32 = 0x00EC_4899;

/// The kind of section a region's name says it is (old
/// `parse_region_section_type`): its first word (a trailing `:` aside),
/// else the whole name, else the spellings real regions carry.
pub fn kind_of(name: &str) -> Option<SectionType> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut token = trimmed.split_whitespace().next()?;
    if let Some(bare) = token.strip_suffix(':') {
        token = bare;
    }
    SectionType::parse(token)
        .ok()
        .or_else(|| SectionType::parse(trimmed).ok())
        .or_else(|| loosely(trimmed))
}

/// Old `parse_loose`: a region named for two things is named for the first
/// (`pre chorus/drum solo`); a bare `PRE` is a pre-chorus; `pre chorus` is
/// `pre-chorus` (joined before the trailing word is tried, or it would read
/// as a chorus); only then the trailing word (`drum solo` a solo).
fn loosely(trimmed: &str) -> Option<SectionType> {
    let head = trimmed.split('/').next().unwrap_or(trimmed).trim();
    if head.is_empty() {
        return None;
    }
    if head.eq_ignore_ascii_case("pre") {
        return SectionType::parse("pre-chorus").ok();
    }
    let hyphenated = head.split_whitespace().collect::<Vec<_>>().join("-");
    if let Ok(parsed) = SectionType::parse(&hyphenated) {
        return Some(parsed);
    }
    if head != trimmed
        && let Ok(parsed) = SectionType::parse(head)
    {
        return Some(parsed);
    }
    let last = head.split_whitespace().last()?;
    if last == head {
        return None;
    }
    SectionType::parse(last).ok()
}

/// A kind's colour, `0xRRGGBB` (old `section_type_color`): its palette's
/// bright shade; a count-in the count-in marker's.
#[must_use]
pub fn colour_of(kind: &SectionType) -> u32 {
    if matches!(kind, SectionType::CountIn) {
        return COUNT_IN;
    }
    let bright = colors_for_section_type(kind).bright;
    (u32::from(bright.r()) << 16) | (u32::from(bright.g()) << 8) | u32::from(bright.b())
}

/// `project` with its sections coloured by kind, and how many changed.
#[must_use]
pub fn coloured(project: &ProjectState) -> (ProjectState, usize) {
    let mut changed = 0;
    let regions: Vec<Region> = project
        .marks
        .regions()
        .iter()
        .map(|region| {
            let on_sections = region.lane.is_none_or(|lane| lane == SECTIONS_LANE);
            match kind_of(&region.name).filter(|_| on_sections).map(|kind| colour_of(&kind)) {
                Some(colour) if region.color != Some(colour) => {
                    changed += 1;
                    Region {
                        color: Some(colour),
                        ..region.clone()
                    }
                }
                _ => region.clone(),
            }
        })
        .collect();
    if changed == 0 {
        return (project.clone(), 0);
    }
    let mut parts = Parts::from(project.clone());
    parts.marks = Marks::from_parts(project.marks.markers().to_vec(), regions, project.marks.lanes().to_vec());
    (ProjectState::from(parts), changed)
}
