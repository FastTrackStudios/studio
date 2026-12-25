//! **A session paired with a venue** (#1149, the owner: "pair any session
//! with any venue with minimal adjustments"; `features/lighting/WIRING.md`,
//! "A session and its venue"). The session holds the show and the link
//! (`show.venue`, a venue's name among Studio's or its folder's path);
//! the venue holds the rig. Where the show is played, read or drawn, the
//! paired venue stands in for the rig: its fixture types, its patch
//! (places, groups, focus points, the profile's bindings) and the position
//! and beam palettes it offers ([`rig`], [`paired`]).
//!
//! A name the show uses that the venue lacks: a group plays as the role of
//! that name where the venue binds one, a position palette as the focus
//! role of that name; else it plays nothing and is an [`Unmapped`]
//! finding. A session that copied a venue in is brought to the pairing by
//! [`migration`]: its copy dropped, its differences from the venue
//! reported.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use fixture::{ChanId, FixtureLibrary};
use palette::{Body, Palette, PaletteKind, Position, Target};
use patch::{Group, Patch, Selection};
use project::{ProjectAction, ProjectState};
use serde::Serialize;

/// A venue read for pairing: its rig and what it offers the show.
#[derive(Debug, Clone)]
pub struct Venue {
    /// Its folder.
    pub dir: PathBuf,
    /// Its name (the folder's).
    pub name: String,
    pub fixtures: FixtureLibrary,
    /// Its patch as a project holds one (a second group of a name left
    /// out, a group's member that isn't there dropped).
    pub patch: Patch,
    /// The palettes in its terms: each focus point as a position palette,
    /// its beam presets.
    pub palettes: Vec<Palette>,
    /// The profile's colours and splits, which a session takes in once.
    pub colours: Vec<Palette>,
    /// The rest of the profile's library (effects, looks, tricks): a
    /// session's own once it has none.
    pub library: show::Library,
    /// What was changed to make the patch.
    pub notes: Vec<String>,
    /// Fixtures left out because no fixture type Studio knows is theirs:
    /// channel, maker, model.
    pub unknown: Vec<(ChanId, String, String)>,
    /// Its safety (`safety.json`, where it has one): the fixtures held to
    /// a level, where its moving heads may point and its cap on a strobe's
    /// rate.
    pub safety: VenueSafety,
    /// What its `safety.json` says that couldn't be read or isn't allowed,
    /// and what plays instead.
    pub safety_error: Option<String>,
    /// Why its files don't read now: this is the venue as it last did.
    pub stale: Option<String>,
    /// The profile's fallback chains: a role it leaves unbound plays as the
    /// first of these it binds (`Towers` → `Back`).
    pub role_fallbacks: BTreeMap<String, Vec<String>>,
}

/// A venue's part of the safety rules: who's protected, where its moving
/// heads may point, and its strobe ceiling (`safety.json`: `{"protected":
/// [...], "movement": [...], "venue_ceiling_hz": 10}`, each optional).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VenueSafety {
    pub protected: Vec<light_safety::Protected>,
    pub movement: Vec<light_safety::MovementLimit>,
    pub venue_ceiling_hz: Option<f32>,
}

/// A `safety.json` as written.
#[derive(serde::Deserialize)]
struct WrittenSafety {
    #[serde(default)]
    protected: Vec<light_safety::Protected>,
    /// Each limit read on its own: one that doesn't read is no reason to lose
    /// the venue.
    #[serde(default)]
    movement: serde_json::Value,
    #[serde(default)]
    venue_ceiling_hz: Option<f32>,
}

/// A `safety.json` read: what plays, what was brought into range, and what
/// couldn't be read or isn't allowed.
struct ReadSafety {
    safety: VenueSafety,
    notes: Vec<String>,
    error: Option<String>,
}

impl VenueSafety {
    /// `text` (a `safety.json`), made what `light_safety` allows. A ceiling
    /// or a level past its range is brought to the end of it (the same bytes),
    /// and levels the wrong way round are turned, each with a note. A movement
    /// limit that can't be played keeps the heads it names dark, and is an
    /// error said; so is one that doesn't name any.
    fn read(text: &str) -> Result<ReadSafety, String> {
        let written: WrittenSafety = serde_json::from_str(text).map_err(|why| why.to_string())?;
        let mut notes = Vec::new();
        let mut within = |what: &str, value: f32, most: f32| {
            let held = value.clamp(0.0, most);
            if held.to_bits() != value.to_bits() {
                notes.push(format!("safety.json: {what} of {value} is outside 0 to {most}: {held}"));
            }
            held
        };
        let venue_ceiling_hz = written
            .venue_ceiling_hz
            .map(|hz| within("a strobe ceiling", hz, light_safety::DMX_MAX_FLASH_HZ));
        let mut protected = written.protected;
        for p in &mut protected {
            p.min_level = within("a protected level", p.min_level, 1.0);
            p.max_level = within("a protected level", p.max_level, 1.0);
        }
        for p in protected.iter_mut().filter(|p| p.min_level > p.max_level) {
            notes.push(format!(
                "safety.json: a protected minimum of {} is above its maximum of {}: held between the two",
                p.min_level, p.max_level
            ));
            std::mem::swap(&mut p.min_level, &mut p.max_level);
        }
        let (movement, wrong) = read_movement(written.movement);
        Ok(ReadSafety {
            safety: VenueSafety {
                protected,
                movement,
                venue_ceiling_hz,
            },
            notes,
            error: (!wrong.is_empty()).then(|| wrong.join("; ")),
        })
    }

    /// `show`'s rules with the venue's part in place of its own; its strobe
    /// rule stays as the show has it (the clamp takes the lower of the two).
    fn over(&self, show: &light_safety::SafetyRules) -> Result<light_safety::SafetyRules, light_safety::SafetyError> {
        use light_safety::SafetyAction as Z;
        [
            Z::SetProtected {
                protected: self.protected.clone(),
            },
            Z::SetMovement {
                movement: self.movement.clone(),
            },
            Z::SetVenueCeiling {
                hz: self.venue_ceiling_hz.unwrap_or(light_safety::DEFAULT_MAX_HZ),
            },
        ]
        .iter()
        .try_fold(show.clone(), |rules, action| rules.apply(action))
        .map(|rules| light_safety::SafetyRules {
            strobe: show.strobe,
            ..rules
        })
    }
}

/// The movement limits of a `safety.json`, and what's wrong with those that
/// can't be played: the heads such a one names have nowhere to point, so they
/// stay dark.
fn read_movement(written: serde_json::Value) -> (Vec<light_safety::MovementLimit>, Vec<String>) {
    let (mut limits, mut wrong) = (Vec::new(), Vec::new());
    let written = match written {
        serde_json::Value::Null => return (limits, wrong),
        serde_json::Value::Array(written) => written,
        other => {
            wrong.push(format!("movement isn't a list of limits ({other}): no head is limited"));
            return (limits, wrong);
        }
    };
    for (n, limit) in (1..).zip(written) {
        let target = limit
            .get("target")
            .cloned()
            .and_then(|target| serde_json::from_value::<Selection>(target).ok());
        let read = serde_json::from_value::<light_safety::MovementLimit>(limit)
            .map_err(|why| why.to_string())
            .and_then(|limit| {
                let alone = light_safety::SafetyAction::SetMovement { movement: vec![limit] };
                light_safety::SafetyRules::default()
                    .apply(&alone)
                    .map(|rules| rules.movement)
                    .map_err(|why| why.to_string())
            });
        match (read, target) {
            (Ok(limit), _) => limits.extend(limit),
            (Err(why), Some(target)) => {
                wrong.push(format!("movement limit {n}: {why}: the heads it names are kept dark"));
                limits.extend(nowhere(&target));
            }
            (Err(why), None) => wrong.push(format!(
                "movement limit {n}: {why}: it names no heads that can be read, so none are limited by it"
            )),
        }
    }
    (limits, wrong)
}

/// Two limits with nothing in common: no aim is in both.
fn nowhere(target: &Selection) -> [light_safety::MovementLimit; 2] {
    [0.0, 1.0].map(|deg| light_safety::MovementLimit {
        target: target.clone(),
        pan: Some(light_safety::Turn {
            from_deg: deg,
            to_deg: deg,
        }),
        tilt: None,
        max_deg_per_second: None,
        keep_out: Vec::new(),
    })
}

/// Why a venue couldn't be paired.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
pub enum PairError {
    #[error("no venue {venue}: give a venue folder's path, or one of Studio's venues by name ({known})")]
    NoVenue { venue: String, known: String },
    #[error("venue {venue} doesn't read: {why}")]
    Unreadable { venue: String, why: String },
    /// The venue plays, but not every rule its `safety.json` has.
    #[error("venue {venue}'s safety.json: {why}")]
    Safety { venue: String, why: String },
}

/// Studio's venues: where a venue is found by name.
#[must_use]
pub fn venues() -> PathBuf {
    lighting_data::root().join("data/venues")
}

/// The folder of venue `venue`: a folder's path, else one of Studio's
/// venues by name.
///
/// # Errors
/// Neither has a venue (`fixtures.json`).
pub fn find(venue: &str) -> Result<PathBuf, PairError> {
    let all = venues();
    [PathBuf::from(venue), all.join(venue)]
        .into_iter()
        .find(|dir| !venue.is_empty() && dir.join("fixtures.json").is_file())
        .ok_or_else(|| {
            let mut known: Vec<String> = std::fs::read_dir(&all)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().join("fixtures.json").is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            known.sort();
            PairError::NoVenue {
                venue: venue.to_string(),
                known: if known.is_empty() {
                    "none here by name".to_string()
                } else {
                    known.join(", ")
                },
            }
        })
}

/// When each file of `dir` was last written: a venue read again when it
/// changes.
fn stamp(dir: &Path) -> Vec<(String, Option<SystemTime>, u64)> {
    let mut files: Vec<(String, Option<SystemTime>, u64)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file()
                .then(|| (e.file_name().to_string_lossy().into_owned(), meta.modified().ok(), meta.len()))
        })
        .collect();
    files.sort();
    files
}

type Cache = Mutex<HashMap<(PathBuf, String), (Vec<(String, Option<SystemTime>, u64)>, Arc<Venue>)>>;

/// Venue `venue` (a name or a path) read with `profile` (an `.ig-profile`'s
/// path; Studio's own when empty or not a file), once until its files
/// change.
///
/// # Errors
/// There's no such venue, or it doesn't read.
pub fn read(venue: &str, profile: &str) -> Result<Arc<Venue>, PairError> {
    let dir = find(venue)?;
    let key = (dir.clone(), profile.to_string());
    let now = stamp(&dir);
    let cache = cache();
    if let Some((at, read)) = cache.lock().unwrap_or_else(PoisonError::into_inner).get(&key)
        && *at == now
    {
        return Ok(read.clone());
    }
    let last = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
        .map(|(_, venue)| venue.clone());
    let read = match (read_uncached(&dir, profile, last.as_deref()), last) {
        (Ok(read), _) => Arc::new(read),
        // A file saved with a mistake in it while the venue plays: the rig
        // stays as it last read, and says so, until the file is put right.
        (Err(PairError::Unreadable { why, .. }), Some(last)) => Arc::new(Venue {
            stale: Some(why),
            ..(*last).clone()
        }),
        (Err(why), _) => return Err(why),
    };
    cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, (now, read.clone()));
    Ok(read)
}

fn cache() -> &'static Cache {
    // layout:allow(static) — a read of the venue's files keyed by their stamps: the same answer as reading them, only faster
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Cache::default)
}

/// `venue` as it last read, its folder gone (`why`: a disk unplugged, a
/// folder synced away) while it plays: the rig stays, and says so.
fn last_read(venue: &str, profile: &str, why: PairError) -> Result<Arc<Venue>, PairError> {
    if !matches!(why, PairError::NoVenue { .. }) {
        return Err(why);
    }
    let read = cache().lock().unwrap_or_else(PoisonError::into_inner);
    [PathBuf::from(venue), venues().join(venue)]
        .into_iter()
        .find_map(|dir| read.get(&(dir, profile.to_owned())))
        .map(|(_, last)| {
            Arc::new(Venue {
                stale: Some("its folder isn't there".to_owned()),
                ..(**last).clone()
            })
        })
        .ok_or(why)
}

/// `last`: the venue as it last read, for what its `safety.json` said.
fn read_uncached(dir: &Path, profile: &str, last: Option<&Venue>) -> Result<Venue, PairError> {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let fail = |why: String| PairError::Unreadable { venue: name.clone(), why };
    let text = match std::path::Path::new(profile) {
        path if !profile.is_empty() && path.is_file() => std::fs::read_to_string(path).map_err(|why| fail(why.to_string()))?,
        _ => lighting_data::IGNITION_PROFILE.to_string(),
    };
    let documents = light_fixture::Library::from_texts(lighting_data::FIXTURES, lighting_data::ALIASES);
    let made = show_cook::stage::venue_project_text(dir, &text, &documents).map_err(|why| fail(why.to_string()))?;
    let (mut fixtures, mut unknown) = (made.fixtures, made.unknown);
    let mut patch = made.patch;
    let typed_here = local_types(dir, &mut fixtures, &mut patch, &mut unknown).map_err(fail)?;
    let (patch, mut notes) = patch.buildable();
    notes.extend(typed_here);
    let (library, typed) = light_show::contract::split_library(&made.library).map_err(|why| fail(why.to_string()))?;
    let (mut palettes, colours): (Vec<Palette>, Vec<Palette>) = typed.palettes.into_iter().partition(venue_owned);
    // Its beam presets (`beams.json`: name to `{"values": [[attribute,
    // level], …]}`, the library's form): raw fixture channels, the venue's.
    if let Ok(text) = std::fs::read_to_string(dir.join("beams.json")) {
        let beams: BTreeMap<String, palette::Beam> = serde_json::from_str(&text).map_err(|why| fail(format!("beams.json: {why}")))?;
        for (beam, body) in beams {
            palettes.retain(|p| !(p.kind() == PaletteKind::Beam && p.name == beam));
            palettes.push(Palette::new(beam, Body::Beam(body)));
        }
    }
    let written = lighting_data::read_if_there(&dir.join("safety.json"))
        .map_err(|why| why.to_string())
        .and_then(|text| text.map(|text| VenueSafety::read(&text)).transpose());
    let (safety, safety_error) = match written {
        Ok(Some(read)) => {
            notes.extend(read.notes);
            notes.extend(read.error.iter().map(|why| format!("safety.json: {why}")));
            (read.safety, read.error)
        }
        Ok(None) => (VenueSafety::default(), None),
        // It has rules and nobody can say which: the fixtures it last
        // protected still are, and the strobes held to the lowest anyone asks.
        Err(why) => {
            let last = last.map(|venue| venue.safety.clone()).unwrap_or_default();
            let ceiling = last
                .venue_ceiling_hz
                .map_or(light_safety::BROADCAST_MAX_HZ, |hz| hz.min(light_safety::BROADCAST_MAX_HZ));
            (
                VenueSafety {
                    venue_ceiling_hz: Some(ceiling),
                    ..last
                },
                Some(why),
            )
        }
    };
    let role_fallbacks = role_fallbacks(&text);
    Ok(Venue {
        dir: dir.to_path_buf(),
        name,
        fixtures,
        patch,
        palettes,
        colours,
        library,
        notes,
        unknown,
        safety,
        safety_error,
        stale: None,
        role_fallbacks,
    })
}

/// A profile's roles' fallback chains, by role (those with one).
fn role_fallbacks(profile: &str) -> BTreeMap<String, Vec<String>> {
    #[derive(serde::Deserialize)]
    struct Roles {
        #[serde(default)]
        roles: Vec<light_show::profile::Role>,
    }
    serde_json::from_str::<Roles>(profile)
        .map(|p| {
            p.roles
                .into_iter()
                .filter(|r| !r.fallback.is_empty())
                .map(|r| (r.name, r.fallback))
                .collect()
        })
        .unwrap_or_default()
}

/// The first role `role`'s chain reaches that `bound` has (breadth first,
/// each role once), and what it is bound to.
fn through_fallback<'b>(
    role: &str,
    chains: &BTreeMap<String, Vec<String>>,
    bound: &'b BTreeMap<String, Selection>,
) -> Option<(String, &'b Selection)> {
    let mut queue: std::collections::VecDeque<&String> = chains.get(role).map(|c| c.iter().collect()).unwrap_or_default();
    let mut seen: Vec<&str> = vec![role];
    while let Some(next) = queue.pop_front() {
        if seen.contains(&next.as_str()) {
            continue;
        }
        if let Some(selection) = bound.get(next) {
            return Some((next.clone(), selection));
        }
        seen.push(next);
        queue.extend(chains.get(next).into_iter().flatten());
    }
    None
}

/// Whether `palette` is in a venue's terms, never a session's: a focus
/// point (metres in the room) or a beam preset (raw fixture channels: a
/// slot of these fixtures' gobo wheel, a level of their white emitter).
#[must_use]
pub fn venue_owned(palette: &Palette) -> bool {
    matches!(palette.body, Body::Position(Position::FocusPoint { .. }) | Body::Beam(_))
}

/// The show's link to its venue, if it has one: `show.venue`.
#[must_use]
pub fn link(project: &ProjectState) -> Option<&str> {
    Some(project.show.venue.as_str()).filter(|v| !v.is_empty())
}

/// `project`'s paired venue, read (cached: a stat of its files): its patch
/// and fixture types, for what draws or reads the rig every frame and needs
/// nothing of the show. `None` unpaired, or when the venue doesn't read.
#[must_use]
pub fn venue(project: &ProjectState) -> Option<Arc<Venue>> {
    read(link(project)?, &project.show.profile).ok()
}

/// The rig a show plays on: its paired venue's, or (unpaired) the
/// session's own.
#[derive(Debug, Clone)]
pub struct Rig<'a> {
    pub patch: Cow<'a, Patch>,
    pub fixtures: Cow<'a, FixtureLibrary>,
    /// The show with the venue's palettes laid over its own by name.
    pub show: Cow<'a, show::ShowDocument>,
    /// The safety rules played: the show's, with the venue's protected
    /// fixtures, movement limits and strobe ceiling.
    pub safety: Cow<'a, light_safety::SafetyRules>,
    /// The venue paired, read.
    pub venue: Option<Arc<Venue>>,
    /// Why the paired venue couldn't be read (the session's own rig then,
    /// if it has one), or which of its safety rules couldn't be played.
    pub error: Option<PairError>,
    /// What the show names that the venue answers only through a role, or
    /// not at all.
    pub unmapped: Vec<Unmapped>,
}

/// A name the show uses that the paired venue lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unmapped {
    /// `group`, `role`, `fixtures` (channel numbers), or a palette's kind:
    /// `colour`, `position`, `beam`, `intensity`, `fx`.
    pub kind: &'static str,
    pub name: String,
    /// What uses it: a desk column, a lane or a clip, by name.
    pub used_by: Vec<String>,
    /// What it plays as instead (`role Movers`, `focus role Audience`), if
    /// anything: none means it plays nothing.
    pub fallback: Option<String>,
}

/// `project`'s rig: its paired venue's ([`read`] with the show's profile),
/// with the fallbacks for names it lacks; unpaired, the session's own.
#[must_use]
pub fn rig(project: &ProjectState) -> Rig<'_> {
    let own = |error| Rig {
        patch: Cow::Borrowed(&project.patch),
        fixtures: Cow::Borrowed(&project.fixtures),
        show: Cow::Borrowed(&project.show),
        safety: Cow::Borrowed(&project.safety),
        venue: None,
        error,
        unmapped: Vec::new(),
    };
    let Some(link) = link(project) else { return own(None) };
    let venue = match read(link, &project.show.profile).or_else(|why| last_read(link, &project.show.profile, why)) {
        Ok(venue) => venue,
        // Its ceiling isn't known: held to the lowest anyone asks.
        Err(why) => {
            return Rig {
                safety: Cow::Owned(light_safety::SafetyRules {
                    venue_ceiling_hz: project.safety.venue_ceiling_hz.min(light_safety::BROADCAST_MAX_HZ),
                    ..project.safety.clone()
                }),
                ..own(Some(why))
            };
        }
    };
    let mut show = project.show.clone();
    for palette in &venue.palettes {
        let at = show
            .palettes
            .palettes
            .iter()
            .position(|p| p.kind() == palette.kind() && p.name == palette.name);
        match at {
            Some(at) => show.palettes.palettes[at] = palette.clone(),
            None => show.palettes.palettes.push(palette.clone()),
        }
    }
    if show.library.is_empty() {
        show.library = venue.library.clone();
    }
    let (patch, palettes, unmapped) = fallbacks(
        &venue.patch,
        &venue.fixtures,
        &show,
        project,
        &venue.palettes,
        &venue.role_fallbacks,
    );
    show.palettes.palettes.extend(palettes);
    // Made what's allowed as the venue was read, so never refused here.
    let safety = venue.safety.over(&project.safety).unwrap_or_else(|_| project.safety.clone());
    let holds_nobody = (!venue.safety.protected.is_empty() || !venue.safety.movement.is_empty())
        .then(|| nobody_held(&venue.safety, &show_cook::Stage::from_project(&patch, &venue.fixtures, &show)))
        .flatten();
    let why: Vec<String> = venue.safety_error.iter().cloned().chain(holds_nobody).collect();
    let stale = venue.stale.as_ref().map(|why| PairError::Unreadable {
        venue: venue.name.clone(),
        why: format!("{why}: it plays as it last read"),
    });
    let error = stale.or_else(|| {
        (!why.is_empty()).then(|| PairError::Safety {
            venue: venue.name.clone(),
            why: why.join("; "),
        })
    });
    Rig {
        patch: Cow::Owned(patch),
        fixtures: Cow::Owned(venue.fixtures.clone()),
        show: Cow::Owned(show),
        safety: Cow::Owned(safety),
        venue: Some(venue),
        error,
        unmapped,
    }
}

/// The rules of `safety` that name something the rig hasn't got (a group
/// spelled another way, one renamed since): they hold nobody there, which
/// nobody would see until a head points at someone.
fn nobody_held(safety: &VenueSafety, stage: &show_cook::Stage) -> Option<String> {
    let none = |selection: &Selection| light_patch::selection::resolve_with(selection, &stage.groups, &stage.rig, &stage.roles).is_empty();
    let missing = |rule: &str, target: &Selection| {
        let mut names = Vec::new();
        named(target, &mut |part, name| {
            if none(part) {
                names.push(name.to_owned());
            }
        });
        if names.is_empty() && none(target) {
            return Some(format!("a {rule} names no fixture the rig has: it holds nobody"));
        }
        (!names.is_empty()).then(|| {
            format!(
                "a {rule} names {}, which the rig hasn't got: it holds nobody there",
                names.join(", ")
            )
        })
    };
    let why: Vec<String> = safety
        .movement
        .iter()
        .filter_map(|limit| missing("movement limit", &limit.target))
        .chain(safety.protected.iter().filter_map(|kept| missing("protected range", &kept.target)))
        .collect();
    (!why.is_empty()).then(|| why.join("; "))
}

/// Every group, role, tag and model `selection` picks from by name.
fn named(selection: &Selection, each: &mut impl FnMut(&Selection, &str)) {
    match selection {
        Selection::Group(name) | Selection::Role(name) | Selection::Tag(name) | Selection::Model(name) => each(selection, name),
        Selection::Union(parts) | Selection::Intersect(parts) => parts.iter().for_each(|part| named(part, each)),
        // What's taken away needn't be there.
        Selection::Except { of, .. } | Selection::Where { of, .. } | Selection::Order { of, .. } => named(of, each),
        _ => {}
    }
}

/// `project` as its paired venue makes it: [`rig`]'s patch, fixture types
/// and show in place of the session's (the session itself as it is when
/// unpaired). What reads a project whole (the lens, a picture) reads this.
#[must_use]
pub fn paired(project: &ProjectState) -> Cow<'_, ProjectState> {
    let rig = rig(project);
    if rig.venue.is_none() {
        return Cow::Borrowed(project);
    }
    let mut next = project.clone();
    next.patch = rig.patch.into_owned();
    next.fixtures = rig.fixtures.into_owned();
    next.show = rig.show.into_owned();
    next.safety = rig.safety.into_owned();
    Cow::Owned(next)
}

/// The word a palette kind is named by in an [`Unmapped`] finding.
fn kind_word(kind: PaletteKind) -> &'static str {
    match kind {
        PaletteKind::Colour => "colour",
        PaletteKind::Position => "position",
        PaletteKind::Beam => "beam",
        PaletteKind::Intensity => "intensity",
        PaletteKind::Fx => "fx",
    }
}

/// Every name `project`'s show uses for whom it lights and what it shows:
/// (kind, name, user) for a group, a role, channel numbers, and every
/// palette by its kind (`colour`, `position`, `beam`, `intensity`, `fx`),
/// from its desk's columns and entries, its lighting items' lanes and
/// clips, and the library scenes either presses or plays (their contents).
fn names(project: &ProjectState, show: &show::ShowDocument) -> Vec<(&'static str, String, String)> {
    fn of(target: &Target, user: &str, out: &mut Vec<(&'static str, String, String)>) {
        match target {
            Target::Group(name) => out.push(("group", name.clone(), user.to_string())),
            Target::Role(name) => out.push(("role", name.clone(), user.to_string())),
            Target::Fixtures(chans) => out.extend(chans.iter().map(|chan| ("fixtures", chan.to_string(), user.to_string()))),
            Target::Union(all) => all.iter().for_each(|t| of(t, user, out)),
            Target::Half { of: inner, .. } => of(inner, user, out),
            Target::Tag(_) => {}
        }
    }
    fn set(palettes: &lighting_item::Palettes, user: &str, out: &mut Vec<(&'static str, String, String)>) {
        for (kind, name) in [
            (PaletteKind::Colour, &palettes.colour),
            (PaletteKind::Position, &palettes.position),
            (PaletteKind::Beam, &palettes.beam),
        ] {
            if let Some(name) = name {
                out.push((kind_word(kind), name.clone(), user.to_string()));
            }
        }
    }
    let mut out = Vec::new();
    let mut scenes: Vec<(String, String)> = Vec::new();
    for column in &show.desk.columns {
        let user = format!("desk column {}", column.name);
        if let Some(target) = &column.target {
            of(target, &user, &mut out);
        }
        for entry in &column.entries {
            match &entry.content {
                playback::Content::Palette { palette } => out.push((
                    kind_word(palette.kind),
                    palette.name.clone(),
                    format!("{user}, entry {}", entry.name),
                )),
                playback::Content::Scene { scene } => scenes.push((scene.clone(), format!("{user}, entry {}", entry.name))),
                _ => {}
            }
        }
    }
    for item in project.items.all().iter().filter(|item| item.kind == lighting_item::KIND) {
        let Some(read) = lighting_item::LightingItem::from_data(&item.data) else {
            continue;
        };
        for lane in &read.lanes {
            if let Some(target) = &lane.target {
                of(target, &format!("lane {}", lane.name), &mut out);
            }
        }
        for clip in read.clips.values() {
            let user = format!(
                "clip {} on lane {}",
                clip.id.0,
                read.lanes.iter().find(|l| l.id == clip.lane).map_or("?", |l| l.name.as_str())
            );
            if let Some(target) = &clip.target {
                of(target, &user, &mut out);
            }
            if let lighting_item::ClipContent::Preset { kind, name, palettes } = &clip.content {
                match kind {
                    lighting_item::PresetKind::Colour => out.push(("colour", name.clone(), user.clone())),
                    lighting_item::PresetKind::Position => out.push(("position", name.clone(), user.clone())),
                    lighting_item::PresetKind::Beam => out.push(("beam", name.clone(), user.clone())),
                    // A set holding no palettes of its own is the library's
                    // scene of its name.
                    lighting_item::PresetKind::Set if *palettes == lighting_item::Palettes::default() => {
                        scenes.push((name.clone(), user.clone()))
                    }
                    lighting_item::PresetKind::Set => {}
                }
                set(palettes, &user, &mut out);
            }
        }
    }
    // The scenes pressed or played: what they hold.
    let mut seen = BTreeSet::new();
    for (scene, user) in scenes {
        let Some(json) = show.library.scenes.get(&scene) else { continue };
        let Ok(palettes) = serde_json::from_str::<lighting_item::Palettes>(&json.0) else {
            continue;
        };
        if seen.insert((scene.clone(), user.clone())) {
            set(&palettes, &format!("scene {scene}, by {user}"), &mut out);
        }
    }
    out
}

/// The venue's `patch` with a group for each group name the show uses that
/// it lacks but binds as a role (that role's fixtures), and a position
/// palette for each position name it lacks that's one of its focus roles;
/// what stays unmapped.
fn fallbacks(
    patch: &Patch,
    fixtures: &FixtureLibrary,
    show: &show::ShowDocument,
    project: &ProjectState,
    offered: &[Palette],
    chains: &BTreeMap<String, Vec<String>>,
) -> (Patch, Vec<Palette>, Vec<Unmapped>) {
    type Found = BTreeMap<(&'static str, String), (BTreeSet<String>, Option<String>)>;
    let mut found: Found = BTreeMap::new();
    let mut groups: Vec<Group> = patch.groups().to_vec();
    let mut palettes: Vec<Palette> = Vec::new();
    let mut bindings = patch.bindings().clone();
    let bound = bindings.roles.clone();
    // The room, for a role bound to more than a group by name.
    let room = std::cell::OnceCell::new();
    let chans_of = |selection: &Selection, groups: &[Group]| -> Option<Vec<ChanId>> {
        match selection {
            Selection::Group(name) => groups.iter().find(|g| &g.name == name).map(|g| g.chans.clone()),
            Selection::Chans(chans) => Some(chans.clone()),
            _ => {
                let room: &show_cook::Stage = room.get_or_init(|| show_cook::Stage::from_project(patch, fixtures, show));
                let chans = light_patch::selection::resolve_with(selection, &room.groups, &room.rig, &room.roles);
                (!chans.is_empty()).then_some(chans)
            }
        }
    };
    for (kind, name, user) in names(project, show) {
        let fallback = match kind {
            "group" if groups.iter().any(|g| g.name == name) => continue,
            "group" => match bound.get(&name).and_then(|selection| chans_of(selection, &groups)) {
                Some(chans) => {
                    groups.push(Group { name: name.clone(), chans });
                    Some(format!("role {name}"))
                }
                // A role this venue lacks, played as its fallback's.
                None => {
                    match through_fallback(&name, chains, &bound).and_then(|(via, selection)| Some((via, chans_of(selection, &groups)?))) {
                        Some((via, chans)) => {
                            groups.push(Group { name: name.clone(), chans });
                            Some(format!("role {via} (for {name})"))
                        }
                        None => None,
                    }
                }
            },
            "role" if bound.contains_key(&name) => continue,
            "role" => match through_fallback(&name, chains, &bound) {
                Some((via, selection)) => {
                    bindings.roles.insert(name.clone(), selection.clone());
                    Some(format!("role {via} (for {name})"))
                }
                None => None,
            },
            "fixtures" if name.parse::<ChanId>().is_ok_and(|chan| patch.get(chan).is_some()) => continue,
            "fixtures" => None,
            "position" if palettes.iter().any(|p| p.name == name) => continue,
            "colour" | "position" | "beam" | "intensity" | "fx" => {
                let kind = match kind {
                    "colour" => PaletteKind::Colour,
                    "position" => PaletteKind::Position,
                    "beam" => PaletteKind::Beam,
                    "intensity" => PaletteKind::Intensity,
                    _ => PaletteKind::Fx,
                };
                let offered = offered.iter().any(|p| p.kind() == kind && p.name == name);
                let slot = kind == PaletteKind::Colour && show.palettes.schemes.iter().any(|scheme| scheme.slots.contains_key(&name));
                match show.palettes.get(kind, &name) {
                    // The venue's, or the show's own of a kind that's the
                    // show's: it plays.
                    Some(_) if offered => continue,
                    Some(own) if !venue_owned(own) => continue,
                    // The session's own copy of a venue's palette the venue
                    // lacks: it plays, and is said (the venue should hold it).
                    Some(_) => Some("the session's own copy: add it to the venue".to_string()),
                    None if slot => continue,
                    None if kind == PaletteKind::Position => match bindings
                        .focus
                        .get(&name)
                        .and_then(|point| patch.focus_points().iter().find(|p| &p.name == point))
                    {
                        Some(point) => {
                            palettes.push(Palette::new(
                                name.clone(),
                                Body::Position(Position::FocusPoint {
                                    x: point.at.x,
                                    y: point.at.y,
                                    z: point.at.z,
                                }),
                            ));
                            Some(format!("focus role {name}"))
                        }
                        None => None,
                    },
                    None => None,
                }
            }
            _ => continue,
        };
        let entry = found.entry((kind, name)).or_insert_with(|| (BTreeSet::new(), fallback.clone()));
        entry.0.insert(user);
        if entry.1.is_none() {
            entry.1 = fallback;
        }
    }
    let rebuilt = Patch::from_parts(
        patch.venue.clone(),
        patch.fixtures().cloned(),
        groups,
        patch.focus_points().iter().cloned(),
    );
    let rebuilt = rebuilt.set_bindings(&bindings).unwrap_or_else(|_| patch.clone());
    let unmapped = found
        .into_iter()
        .map(|((kind, name), (users, fallback))| Unmapped {
            kind,
            name,
            used_by: users.into_iter().collect(),
            fallback,
        })
        .collect();
    (rebuilt, palettes, unmapped)
}

/// What [`migration`] does to a session that copied a venue in.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Migration {
    /// The venue paired (its name, or the path given).
    pub venue: String,
    /// The steps: the link set, the copy's patch, fixture types and
    /// venue-owned palettes removed. One undo step.
    #[serde(skip)]
    pub actions: Vec<ProjectAction>,
    /// Every way the copy differed from the venue, in words.
    pub differences: Vec<String>,
    /// The venue-owned palettes kept in the session because the show uses
    /// them and the venue lacks them (never dropped silently): each to add
    /// to the venue.
    pub kept: Vec<String>,
    /// What was dropped, counted: fixtures, fixture types, groups, focus
    /// points, palettes.
    pub dropped: BTreeMap<&'static str, usize>,
}

/// The venue a session that copied one in was copied from: its link, else
/// the copy's own venue name, where either is a venue.
#[must_use]
pub fn venue_of(project: &ProjectState) -> Option<String> {
    link(project)
        .map(str::to_string)
        .or_else(|| Some(project.patch.venue.clone()).filter(|v| !v.is_empty() && find(v).is_ok()))
}

/// Whether `project` holds anything of a venue's: a patch, fixture types or
/// a venue-owned palette.
#[must_use]
pub fn holds_a_venue(project: &ProjectState) -> bool {
    project.patch.fixtures().next().is_some()
        || !project.patch.groups().is_empty()
        || !project.patch.focus_points().is_empty()
        || !project.patch.bindings().is_empty()
        || project.fixtures.types().next().is_some()
        || project.show.palettes.palettes.iter().any(venue_owned)
        || !project.safety.protected.is_empty()
        || !project.safety.movement.is_empty()
        || (project.safety.venue_ceiling_hz - light_safety::DEFAULT_MAX_HZ).abs() > f32::EPSILON
}

/// The steps that pair `project` with `venue` (its link, given or the
/// copy's own) and drop what it copied of a venue: the patch, the fixture
/// types, every venue-owned palette; each difference between the copy and
/// the venue reported. Nothing when it holds no copy and is paired already.
///
/// # Errors
/// The venue isn't there or doesn't read.
pub fn migration(project: &ProjectState, venue: &str) -> Result<Migration, PairError> {
    let read = read(venue, &project.show.profile)?;
    let mut out = Migration {
        venue: venue.to_string(),
        ..Migration::default()
    };
    // The link last: on a paired session what puts a venue's part back is
    // refused, and the steps that drop the copy come first.
    let link = (project.show.venue != venue).then(|| show::ShowAction::SetShowVenue { venue: venue.to_string() }.into());
    if !holds_a_venue(project) {
        out.actions.extend(link);
        return Ok(out);
    }
    out.differences = differences(project, &read);
    let copy = &project.patch;
    out.dropped.insert("fixtures", copy.fixtures().count());
    out.dropped.insert("fixture types", project.fixtures.types().count());
    out.dropped.insert("groups", copy.groups().len());
    out.dropped.insert("focus points", copy.focus_points().len());
    if copy.fixtures().next().is_some()
        || project.fixtures.types().next().is_some()
        || !copy.groups().is_empty()
        || !copy.focus_points().is_empty()
        || !copy.bindings().is_empty()
        || !copy.venue.is_empty()
    {
        out.actions
            .extend(project.rig_actions(&FixtureLibrary::default(), &Patch::default()));
    }
    // A venue-owned palette the venue offers too is the copy: dropped. One
    // the venue lacks that the show uses is kept, so the show plays as it
    // did, and said (`kept`): the venue should hold it. One nothing uses
    // and the venue lacks is dropped, and said.
    let used: BTreeSet<(String, String)> = names(project, &project.show)
        .into_iter()
        .map(|(kind, name, _)| (kind.to_string(), name))
        .collect();
    let owned: Vec<&Palette> = project.show.palettes.palettes.iter().filter(|p| venue_owned(p)).collect();
    let mut dropped = 0;
    for palette in owned {
        let offered = read.palettes.iter().any(|p| p.kind() == palette.kind() && p.name == palette.name);
        if !offered && used.contains(&(kind_word(palette.kind()).to_string(), palette.name.clone())) {
            out.kept.push(format!(
                "{} palette {}: the show uses it and the venue lacks it, kept in the session until the venue holds it",
                kind_word(palette.kind()),
                palette.name
            ));
            continue;
        }
        dropped += 1;
        out.actions.push(
            palette::PaletteAction::RemovePalette {
                kind: palette.kind(),
                name: palette.name.clone(),
            }
            .into(),
        );
    }
    out.dropped.insert("palettes", dropped);
    // The safety rules' venue part: its protected fixtures, where its heads
    // may point and its ceiling.
    if !project.safety.protected.is_empty() {
        out.dropped.insert("protected fixtures", project.safety.protected.len());
        out.actions
            .push(light_safety::SafetyAction::SetProtected { protected: Vec::new() }.into());
    }
    if !project.safety.movement.is_empty() {
        out.dropped.insert("movement limits", project.safety.movement.len());
        out.actions
            .push(light_safety::SafetyAction::SetMovement { movement: Vec::new() }.into());
    }
    if (project.safety.venue_ceiling_hz - light_safety::DEFAULT_MAX_HZ).abs() > f32::EPSILON {
        out.actions.push(
            light_safety::SafetyAction::SetVenueCeiling {
                hz: light_safety::DEFAULT_MAX_HZ,
            }
            .into(),
        );
    }
    out.actions.extend(link);
    Ok(out)
}

/// How a session's copy of a venue differs from the venue, in words.
fn differences(project: &ProjectState, venue: &Venue) -> Vec<String> {
    let (copy, real) = (&project.patch, &venue.patch);
    let mut out = Vec::new();
    for patched in copy.fixtures() {
        let chan = patched.fixture.chan;
        match real.get(chan) {
            None => out.push(format!(
                "fixture {chan} ({}) is in the session's copy and not in the venue",
                patched.fixture.name
            )),
            Some(there) if there.addresses != patched.addresses => out.push(format!(
                "fixture {chan} ({}): the copy patched it at {:?}, the venue at {:?}",
                patched.fixture.name, patched.addresses, there.addresses
            )),
            Some(there) if there.placement != patched.placement => out.push(format!(
                "fixture {chan} ({}): the copy hung it elsewhere than the venue",
                patched.fixture.name
            )),
            Some(there) if there.fixture != patched.fixture => out.push(format!(
                "fixture {chan}: the copy's {} {}/{}, the venue's {} {}/{}",
                there.fixture.name,
                patched.fixture.fixture_type,
                patched.fixture.mode,
                there.fixture.name,
                there.fixture.fixture_type,
                there.fixture.mode
            )),
            Some(_) => {}
        }
    }
    for patched in real.fixtures().filter(|p| copy.get(p.fixture.chan).is_none()) {
        out.push(format!(
            "fixture {} ({}) is in the venue and wasn't in the session's copy",
            patched.fixture.chan, patched.fixture.name
        ));
    }
    for group in copy.groups() {
        match real.groups().iter().find(|g| g.name == group.name) {
            None => out.push(format!("group {} is in the session's copy and not in the venue", group.name)),
            Some(there) if there.chans != group.chans => out.push(format!(
                "group {}: the copy holds {:?}, the venue {:?}",
                group.name, group.chans, there.chans
            )),
            Some(_) => {}
        }
    }
    for group in real.groups().iter().filter(|g| !copy.groups().iter().any(|c| c.name == g.name)) {
        out.push(format!("group {} is in the venue and wasn't in the session's copy", group.name));
    }
    for point in copy.focus_points() {
        match real.focus_points().iter().find(|p| p.name == point.name) {
            None => out.push(format!("focus point {} is in the session's copy and not in the venue", point.name)),
            Some(there) if there.at != point.at => out.push(format!(
                "focus point {}: the copy's {:?}, the venue's {:?}",
                point.name, point.at, there.at
            )),
            Some(_) => {}
        }
    }
    if copy.bindings() != real.bindings() && !copy.bindings().is_empty() {
        out.push("the copy's role bindings differ from the venue's profile".to_string());
    }
    if project.safety.protected != venue.safety.protected && !project.safety.protected.is_empty() {
        out.push(format!("the session protected {} fixture selection(s), the venue's safety.json {}: the venue's kept (add them to its safety.json to keep them)", project.safety.protected.len(), venue.safety.protected.len()));
    }
    if project.safety.movement != venue.safety.movement && !project.safety.movement.is_empty() {
        out.push(format!("the session limited where {} fixture selection(s) may point, the venue's safety.json {}: the venue's kept (add them to its safety.json to keep them)", project.safety.movement.len(), venue.safety.movement.len()));
    }
    if (project.safety.venue_ceiling_hz - light_safety::DEFAULT_MAX_HZ).abs() > f32::EPSILON
        && venue.safety.venue_ceiling_hz != Some(project.safety.venue_ceiling_hz)
    {
        out.push(format!(
            "the session's strobe ceiling {} Hz, the venue's {}: the venue's kept",
            project.safety.venue_ceiling_hz,
            venue
                .safety
                .venue_ceiling_hz
                .map_or_else(|| "none".to_string(), |hz| format!("{hz} Hz"))
        ));
    }
    for palette in project.show.palettes.palettes.iter().filter(|p| venue_owned(p)) {
        match venue.palettes.iter().find(|p| p.kind() == palette.kind() && p.name == palette.name) {
            None => out.push(format!(
                "{} palette {} is the session's own and not the venue's",
                kind_word(palette.kind()),
                palette.name
            )),
            Some(there) if there.body != palette.body => out.push(format!(
                "{:?} palette {}: the copy's {:?}, the venue's {:?}",
                palette.kind(),
                palette.name,
                palette.body,
                there.body
            )),
            Some(_) => {}
        }
    }
    out
}

/// Venue `venue`'s focus point `name` set at `at` (its `palettes.json`, the
/// one of that name moved): the venue edited, never a session. Every session
/// paired with it aims there the next time the venue is read.
///
/// # Errors
/// The venue isn't there, or its palettes don't read or write.
pub fn set_focus_point(venue: &str, name: &str, at: patch::Vec3) -> Result<(), PairError> {
    edit_focus(venue, |focus| {
        let point = serde_json::json!({ "name": name, "target": { "x": at.x, "y": at.y, "z": at.z } });
        match focus.iter_mut().find(|p| p["name"] == name) {
            Some(there) => {
                there["target"] = point["target"].clone();
            }
            None => focus.push(point),
        }
        Ok(())
    })
}

/// Venue `venue`'s focus point `name` taken out; `Ok(false)` when it had none.
///
/// # Errors
/// The venue isn't there, or its palettes don't read or write.
pub fn remove_focus_point(venue: &str, name: &str) -> Result<bool, PairError> {
    let mut found = false;
    edit_focus(venue, |focus| {
        let before = focus.len();
        focus.retain(|p| p["name"] != name);
        found = focus.len() != before;
        Ok(())
    })?;
    Ok(found)
}

/// `venue`'s `palettes.json` focus points edited by `edit` and written back.
fn edit_focus(venue: &str, edit: impl FnOnce(&mut Vec<serde_json::Value>) -> Result<(), PairError>) -> Result<(), PairError> {
    let dir = find(venue)?;
    let path = dir.join("palettes.json");
    let fail = |why: String| PairError::Unreadable {
        venue: venue.to_string(),
        why,
    };
    let mut palettes: serde_json::Value = match lighting_data::read_if_there(&path).map_err(|why| fail(format!("palettes.json: {why}")))? {
        Some(text) => serde_json::from_str(&text).map_err(|why| fail(format!("palettes.json: {why}")))?,
        None => serde_json::json!({}),
    };
    let object = palettes
        .as_object_mut()
        .ok_or_else(|| fail("palettes.json isn't an object".into()))?;
    let focus = object.entry("focus").or_insert_with(|| serde_json::json!([]));
    let list = focus
        .as_array_mut()
        .ok_or_else(|| fail("palettes.json's focus isn't a list".into()))?;
    edit(list)?;
    let text = serde_json::to_string_pretty(&palettes).map_err(|why| fail(why.to_string()))?;
    lighting_data::replace(&path, &format!("{text}\n")).map_err(|why| fail(format!("{}: {why}", path.display())))
}

/// Venue `venue`'s beam preset `name` set to `values` (its `beams.json`,
/// the one of that name replaced): the venue edited, never a session.
///
/// # Errors
/// The venue isn't there, or its beams don't read or write.
pub fn set_beam(venue: &str, name: &str, values: &[(fixture::Attribute, f32)]) -> Result<(), PairError> {
    let body = serde_json::to_value(palette::Beam { values: values.to_vec() }).map_err(|why| PairError::Unreadable {
        venue: venue.to_string(),
        why: why.to_string(),
    })?;
    edit_beams(venue, |beams| {
        beams.insert(name.to_string(), body);
    })
}

/// Venue `venue`'s beam preset `name` taken out; `Ok(false)` when it had none.
///
/// # Errors
/// The venue isn't there, or its beams don't read or write.
pub fn remove_beam(venue: &str, name: &str) -> Result<bool, PairError> {
    let mut found = false;
    edit_beams(venue, |beams| found = beams.remove(name).is_some())?;
    Ok(found)
}

/// `venue`'s `beams.json` edited by `edit` and written back.
fn edit_beams(venue: &str, edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) -> Result<(), PairError> {
    let dir = find(venue)?;
    let path = dir.join("beams.json");
    let fail = |why: String| PairError::Unreadable {
        venue: venue.to_string(),
        why,
    };
    let mut beams: serde_json::Value = match lighting_data::read_if_there(&path).map_err(|why| fail(format!("beams.json: {why}")))? {
        Some(text) => serde_json::from_str(&text).map_err(|why| fail(format!("beams.json: {why}")))?,
        None => serde_json::json!({}),
    };
    edit(beams.as_object_mut().ok_or_else(|| fail("beams.json isn't an object".into()))?);
    let text = serde_json::to_string_pretty(&beams).map_err(|why| fail(why.to_string()))?;
    lighting_data::replace(&path, &format!("{text}\n")).map_err(|why| fail(format!("{}: {why}", path.display())))
}

/// The venue files a rig edit writes ([`write_patch`]): what undo puts back.
pub const RIG_FILES: [&str; 6] = [
    "fixtures.json",
    "groups.json",
    "palettes.json",
    "profile.json",
    "safety.json",
    TYPES,
];

/// A venue's own fixture types (`fixture.add_type` and `replace_type` on a
/// paired session): a list of resolved types, each over the documents'
/// type of its name, or a new one its fixtures can be patched as.
pub const TYPES: &str = "fixture-types.json";

/// A venue's rig files' texts by name (`None`: it has none).
pub type RigFiles = Vec<(&'static str, Option<String>)>;

/// Venue `venue`'s rig files as they are now (each [`RIG_FILES`]' text, or
/// `None` where it has none): taken before an edit, so undo can put them
/// back with [`restore`].
///
/// # Errors
/// The venue isn't there, or a file of it is and doesn't read (undo would
/// take it for one the venue never had, and delete it).
pub fn snapshot(venue: &str) -> Result<(PathBuf, RigFiles), PairError> {
    let dir = find(venue)?;
    let files = texts(&dir, RIG_FILES)?;
    Ok((dir, files))
}

/// The files `names` of the venue in `dir`, each one's text (`None`: it has
/// none).
///
/// # Errors
/// One is there and doesn't read.
pub fn texts(dir: &Path, names: impl IntoIterator<Item = &'static str>) -> Result<RigFiles, PairError> {
    names
        .into_iter()
        .map(|name| match lighting_data::read_if_there(&dir.join(name)) {
            Ok(text) => Ok((name, text)),
            Err(why) => Err(PairError::Unreadable {
                venue: dir.display().to_string(),
                why: format!("{name}: {why}"),
            }),
        })
        .collect()
}

/// A [`snapshot`]'s files written back (one it had none of, taken out).
///
/// # Errors
/// A file doesn't write.
pub fn restore(dir: &Path, files: &[(&'static str, Option<String>)]) -> Result<(), PairError> {
    let fail = |why: String| PairError::Unreadable {
        venue: dir.display().to_string(),
        why,
    };
    for (name, text) in files {
        let path = dir.join(name);
        match text {
            Some(text) => lighting_data::replace(&path, text).map_err(|why| fail(format!("{}: {why}", path.display())))?,
            None if path.is_file() => std::fs::remove_file(&path).map_err(|why| fail(format!("{}: {why}", path.display())))?,
            None => {}
        }
    }
    Ok(())
}

/// Every selection of the group `from` in `value` made one of `to`; whether
/// there was any.
fn rename_group(value: &mut serde_json::Value, from: &str, to: &str) -> bool {
    match value {
        serde_json::Value::Object(map) => {
            let mut any = false;
            for (key, value) in map.iter_mut() {
                if key == "Group" && value.as_str().is_some_and(|name| name == from) {
                    *value = to.into();
                    any = true;
                } else {
                    any |= rename_group(value, from, to);
                }
            }
            any
        }
        serde_json::Value::Array(list) => list.iter_mut().fold(false, |any, value| rename_group(value, from, to) || any),
        _ => false,
    }
}

/// Venue `venue`'s files made to hold `after` where it differs from
/// `before` (both its patch, `after` with a `patch.*` action applied): each
/// fixture's record in `fixtures.json` edited in place (its address,
/// mirrors, place, type and mode, name, label, gel, tags, cell; a new one
/// added, a removed one taken out, every key the patch doesn't hold kept),
/// `groups.json` written when the groups changed, the focus points in
/// `palettes.json`. The venue edited, never a session.
///
/// # Errors
/// The venue isn't there, or its files don't read or write.
pub fn write_patch(venue: &str, before: &Patch, after: &Patch) -> Result<(), PairError> {
    let dir = find(venue)?;
    let fail = |why: String| PairError::Unreadable {
        venue: venue.to_string(),
        why,
    };
    let read = |name: &str| -> Result<serde_json::Value, PairError> {
        match lighting_data::read_if_there(&dir.join(name)).map_err(|why| fail(format!("{name}: {why}")))? {
            Some(text) => serde_json::from_str(&text).map_err(|why| fail(format!("{name}: {why}"))),
            None => Ok(serde_json::json!([])),
        }
    };
    let write = |name: &str, value: &serde_json::Value| -> Result<(), PairError> {
        let text = serde_json::to_string_pretty(value).map_err(|why| fail(why.to_string()))?;
        lighting_data::replace(&dir.join(name), &format!("{text}\n")).map_err(|why| fail(format!("{name}: {why}")))
    };
    let changed: Vec<&patch::Patched> = after.fixtures().filter(|p| before.get(p.fixture.chan) != Some(*p)).collect();
    let removed: Vec<ChanId> = before
        .fixtures()
        .map(|p| p.fixture.chan)
        .filter(|chan| after.get(*chan).is_none())
        .collect();
    if !changed.is_empty() || !removed.is_empty() {
        let mut records = read("fixtures.json")?;
        let list = records.as_array_mut().ok_or_else(|| fail("fixtures.json isn't a list".into()))?;
        let at = |list: &[serde_json::Value], chan: ChanId| list.iter().position(|r| r["chan"].as_u64() == Some(u64::from(chan)));
        // A fixture renumbered: its one record moves to the new number.
        let added: Vec<ChanId> = changed
            .iter()
            .map(|p| p.fixture.chan)
            .filter(|chan| before.get(*chan).is_none())
            .collect();
        if let ([from], [to]) = (removed.as_slice(), added.as_slice())
            && let Some(i) = at(list, *from)
        {
            list[i]["chan"] = serde_json::json!(to);
        } else {
            list.retain(|r| {
                !r["chan"]
                    .as_u64()
                    .is_some_and(|chan| removed.iter().any(|gone| u64::from(*gone) == chan))
            });
        }
        for patched in &changed {
            let i = match at(list, patched.fixture.chan) {
                Some(i) => i,
                None => {
                    list.push(serde_json::json!({ "chan": patched.fixture.chan }));
                    list.len() - 1
                }
            };
            let record = list[i]
                .as_object_mut()
                .ok_or_else(|| fail("a fixtures.json record isn't an object".into()))?;
            fill_record(record, patched, before.get(patched.fixture.chan));
        }
        // A record that names no mode plays in the widest that fits before
        // the next address: a neighbour moved or gone would change it, so
        // each says the mode it has.
        let spaced = |p: &&patch::Patched| before.get(p.fixture.chan).map(|was| &was.addresses) != Some(&p.addresses);
        if !removed.is_empty() || changed.iter().any(spaced) {
            for record in list.iter_mut().filter_map(serde_json::Value::as_object_mut) {
                let chan = record
                    .get("chan")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|c| ChanId::try_from(c).ok());
                let unsaid = record.get("mode").and_then(serde_json::Value::as_str).is_none_or(str::is_empty);
                if let Some(now) = chan.and_then(|chan| after.get(chan)).filter(|_| unsaid) {
                    record.insert("mode".into(), serde_json::json!(now.fixture.mode));
                }
            }
        }
        write("fixtures.json", &records)?;
    }
    if before.groups() != after.groups() {
        let old = read("groups.json")?;
        let old: &[serde_json::Value] = old.as_array().map_or(&[], Vec::as_slice);
        // A fixture off the wire isn't in the rig: its place in the group
        // stays, for when it's back.
        let records = read("fixtures.json")?;
        let off_the_wire = |chan: &ChanId| {
            before.get(*chan).is_none()
                && after.get(*chan).is_none()
                && records
                    .as_array()
                    .is_some_and(|list| list.iter().any(|r| r["chan"].as_u64() == Some(u64::from(*chan))))
        };
        let recorded = |record: &serde_json::Value| show_cook::stage::chans_of(record["channels"].as_array().map_or(&[], Vec::as_slice));
        let known = |name: &str, patch: &Patch| patch.groups().iter().any(|group| group.name == name);
        let mut groups: Vec<serde_json::Value> = Vec::new();
        for group in after.groups() {
            let was = before.groups().iter().find(|was| was.name == group.name).or_else(|| {
                // Renamed: the one with its fixtures that isn't there any more.
                before
                    .groups()
                    .iter()
                    .find(|was| was.chans == group.chans && !known(&was.name, after))
            });
            let record = was.and_then(|was| old.iter().find(|r| r["label"] == was.name.as_str()));
            let mut now = record.cloned().unwrap_or_else(|| serde_json::json!({}));
            now["label"] = serde_json::json!(group.name);
            let held = record.map(recorded).unwrap_or_default();
            if record.is_none() || !held.iter().filter(|chan| !off_the_wire(*chan)).eq(&group.chans) {
                let mut chans = group.chans.clone();
                // After the one it was recorded after: a group's order is data.
                for (i, chan) in held.iter().enumerate().filter(|(_, chan)| off_the_wire(*chan)) {
                    if !chans.contains(chan) {
                        let before = held[..i].iter().rev().find_map(|held| chans.iter().position(|c| c == held));
                        chans.insert(before.map_or(0, |at| at + 1), *chan);
                    }
                }
                now["channels"] = serde_json::json!(chans.iter().map(ToString::to_string).collect::<Vec<_>>());
            }
            groups.push(now);
        }
        // The venue's roles and its safety follow a group to its new name.
        let renamed: Vec<(&str, &str)> = after
            .groups()
            .iter()
            .filter(|group| !known(&group.name, before))
            .filter_map(|group| {
                let was = before
                    .groups()
                    .iter()
                    .find(|was| was.chans == group.chans && !known(&was.name, after))?;
                Some((was.name.as_str(), group.name.as_str()))
            })
            .collect();
        // Both read before anything's written: one that doesn't read refuses
        // the rename whole.
        let mut following = Vec::new();
        for file in ["profile.json", "safety.json"].into_iter().filter(|_| !renamed.is_empty()) {
            let mut value = read(file)?;
            if renamed.iter().filter(|(from, to)| rename_group(&mut value, from, to)).count() > 0 {
                following.push((file, value));
            }
        }
        write("groups.json", &serde_json::Value::Array(groups))?;
        for (file, value) in following {
            write(file, &value)?;
        }
    }
    for point in after.focus_points().iter().filter(|p| !before.focus_points().contains(p)) {
        set_focus_point(venue, &point.name, point.at)?;
    }
    for point in before
        .focus_points()
        .iter()
        .filter(|p| !after.focus_points().iter().any(|a| a.name == p.name))
    {
        remove_focus_point(venue, &point.name)?;
    }
    Ok(())
}

/// `record` (a `fixtures.json` record) made to say what `patched` does,
/// where it differs from `was` (all of it for a new one).
fn fill_record(record: &mut serde_json::Map<String, serde_json::Value>, patched: &patch::Patched, was: Option<&patch::Patched>) {
    use serde_json::json;
    let differs = |pick: &dyn Fn(&patch::Patched) -> serde_json::Value| was.is_none_or(|was| pick(was) != pick(patched));
    let text = |record: &mut serde_json::Map<String, serde_json::Value>, key: &str, value: &str| {
        if value.is_empty() {
            record.remove(key);
        } else {
            record.insert(key.into(), json!(value));
        }
    };
    if differs(&|p| json!(p.addresses)) {
        match patched.addresses.split_first() {
            Some((first, mirrors)) => {
                record.insert("universe".into(), json!(first.universe));
                record.insert("address".into(), json!(first.start_channel));
                record.insert(
                    "global_address".into(),
                    json!((u32::from(first.universe).saturating_sub(1)) * 512 + u32::from(first.start_channel)),
                );
                record.insert("patched".into(), json!(true));
                if mirrors.is_empty() {
                    record.remove("mirrors");
                } else {
                    record.insert("mirrors".into(), json!(mirrors));
                }
            }
            None => {
                for key in ["universe", "address", "global_address", "mirrors"] {
                    record.remove(key);
                }
                record.insert("patched".into(), json!(false));
            }
        }
    }
    if differs(&|p| json!(p.placement)) {
        match &patched.placement {
            Some(placement) => {
                let q = placement.orientation;
                record.insert("position".into(), json!(placement.position));
                record.insert("quat".into(), json!(q));
                // The hang is stored twice: the angles kept with the
                // quaternion (ZYX, degrees), never one without the other.
                let x = (2.0 * (q.w * q.x + q.y * q.z)).atan2(1.0 - 2.0 * (q.x * q.x + q.y * q.y));
                let y = (2.0 * (q.w * q.y - q.z * q.x)).clamp(-1.0, 1.0).asin();
                let z = (2.0 * (q.w * q.z + q.x * q.y)).atan2(1.0 - 2.0 * (q.y * q.y + q.z * q.z));
                record.insert(
                    "eulers".into(),
                    json!({ "x": x.to_degrees(), "y": y.to_degrees(), "z": z.to_degrees() }),
                );
            }
            None => {
                for key in ["position", "quat", "eulers"] {
                    record.remove(key);
                }
            }
        }
    }
    if differs(&|p| json!([p.fixture.fixture_type, p.fixture.mode])) {
        record.insert("wired_as".into(), json!(patched.fixture.fixture_type));
        record.insert("mode".into(), json!(patched.fixture.mode));
        if !record.contains_key("model") {
            record.insert("model".into(), json!(patched.fixture.fixture_type));
        }
    }
    if differs(&|p| json!(p.fixture.name)) {
        text(record, "name", &patched.fixture.name);
    }
    if differs(&|p| json!(p.label)) {
        text(record, "label", &patched.label);
    }
    if differs(&|p| json!(p.gel)) {
        text(record, "gel", &patched.gel);
    }
    if differs(&|p| json!(p.tags)) {
        record.insert("tags".into(), json!(patched.tags));
    }
    if differs(&|p| json!(p.cell)) {
        match patched.cell {
            Some(cell) => record.insert("cell".into(), json!(cell)),
            None => record.remove("cell"),
        };
    }
}

/// The venue's own types ([`TYPES`]) laid over `fixtures`, and each record
/// left out for want of a type that one of them is now patched into
/// `patch` (its address, place, names, tags, groups). Says what it did.
fn local_types(
    dir: &Path,
    fixtures: &mut FixtureLibrary,
    patch: &mut Patch,
    unknown: &mut Vec<(ChanId, String, String)>,
) -> Result<Vec<String>, String> {
    use fixture::FixtureAction;
    let Ok(text) = std::fs::read_to_string(dir.join(TYPES)) else {
        return Ok(Vec::new());
    };
    let types: Vec<fixture::FixtureType> = serde_json::from_str(&text).map_err(|why| format!("{TYPES}: {why}"))?;
    let own: Vec<String> = types.iter().map(|kind| kind.name.clone()).collect();
    let mut notes = Vec::new();
    for fixture_type in types {
        let name = fixture_type.name.clone();
        let action = if fixtures.get(&name).is_some() {
            FixtureAction::ReplaceType {
                name: name.clone(),
                fixture_type,
            }
        } else {
            FixtureAction::AddType { fixture_type }
        };
        match fixtures.apply(&action) {
            Ok(next) => *fixtures = next,
            Err(why) => notes.push(format!("{TYPES}: {name} left out: {why}")),
        }
    }
    let records: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("fixtures.json")).unwrap_or_default()).unwrap_or_default();
    // A record that names one of them plays it, not a shipped type of a name
    // like it, nor the shipped one it replaces.
    let room: Vec<dmx_encode::table::VenueFixture> = records
        .iter()
        .map(|record| serde_json::from_value(record.clone()).unwrap_or_default())
        .collect();
    let gaps = dmx_encode::table::address_gaps(&room);
    for (record, gap) in records.iter().zip(&gaps) {
        let playing = record["chan"].as_u64().and_then(|chan| patch.get(ChanId::try_from(chan).ok()?));
        let Some(made) = patched_of(record, fixtures, playing.map(|now| now.fixture.mode.as_str()), *gap) else {
            continue;
        };
        let (chan, wanted) = (made.fixture.chan, &made.fixture);
        let said = records
            .iter()
            .find(|r| r["chan"].as_u64() == Some(u64::from(chan)))
            .is_some_and(|r| r["mode"].as_str() == Some(wanted.mode.as_str()));
        let Some(now) = patch.get(chan).map(|now| &now.fixture) else {
            continue;
        };
        let other = now.fixture_type != wanted.fixture_type;
        if !own.contains(&wanted.fixture_type) || !(other || said && now.mode != wanted.mode) {
            continue;
        }
        let set = patch::PatchAction::SetType {
            chan,
            fixture_type: wanted.fixture_type.clone(),
            mode: wanted.mode.clone(),
            force: true,
        };
        match patch.apply(fixtures, &set) {
            Ok(next) => *patch = next,
            Err(why) => notes.push(format!("fixture {chan} as {}: {why}", wanted.fixture_type)),
        }
    }
    if unknown.iter().all(|(_, _, model)| fixtures.get(model).is_none()) {
        return Ok(notes);
    }
    // Their groups hold them already, as the venue's file names them.
    let typed: Vec<ChanId> = unknown
        .iter()
        .filter(|(_, _, model)| fixtures.get(model).is_some())
        .map(|(chan, _, _)| *chan)
        .collect();
    for chan in typed {
        let Some((record, gap)) = records.iter().zip(&gaps).find(|(r, _)| r["chan"].as_u64() == Some(u64::from(chan))) else {
            continue;
        };
        let Some(made) = patched_of(record, fixtures, None, *gap) else {
            continue;
        };
        let mut next = patch.apply(
            fixtures,
            &patch::PatchAction::AddFixture {
                fixture: made.fixture.clone(),
                address: None,
                force: true,
            },
        );
        for edit in [
            patch::PatchAction::SetAddresses {
                chan,
                addresses: made.addresses.clone(),
                force: true,
            },
            patch::PatchAction::SetPlacement {
                chan,
                placement: made.placement.clone(),
            },
            patch::PatchAction::SetLabel {
                chan,
                label: made.label.clone(),
            },
            patch::PatchAction::SetGel {
                chan,
                gel: made.gel.clone(),
            },
            patch::PatchAction::SetTags {
                chan,
                tags: made.tags.clone(),
            },
            patch::PatchAction::SetCell { chan, cell: made.cell },
        ] {
            next = next.and_then(|p| p.apply(fixtures, &edit));
        }
        match next {
            Ok(next) => {
                *patch = next;
                unknown.retain(|(c, _, _)| *c != chan);
                notes.push(format!(
                    "fixture {chan} patched as the venue's own type {}",
                    made.fixture.fixture_type
                ));
            }
            Err(why) => notes.push(format!("fixture {chan} as {}: {why}", made.fixture.fixture_type)),
        }
    }
    Ok(notes)
}

/// A `fixtures.json` record as a patched fixture of a type `fixtures` has
/// (its `wired_as`, else its `model`). In its `mode`; else in the one it's
/// `playing`, the one its name ends with, the widest that fits in `gap`
/// channels, or the widest, of those the type has.
fn patched_of(record: &serde_json::Value, fixtures: &FixtureLibrary, playing: Option<&str>, gap: Option<u16>) -> Option<patch::Patched> {
    let text = |key: &str| record[key].as_str().unwrap_or_default().to_string();
    let named = if text("wired_as").is_empty() {
        text("model")
    } else {
        text("wired_as")
    };
    let kind = fixtures.get(&named)?;
    let has = |mode: &str| kind.modes.keys().find(|name| *name == mode);
    let widest = |room: u16| {
        let fits = kind.modes.iter().filter(|(_, mode)| mode.channels.footprint <= room);
        fits.max_by_key(|(_, mode)| mode.channels.footprint).map(|(name, _)| name)
    };
    let mode = has(&text("mode"))
        .or_else(|| has(playing?))
        .or_else(|| {
            let named = named.to_lowercase();
            kind.modes
                .keys()
                .find(|name| !name.is_empty() && named.ends_with(&format!(" {}", name.to_lowercase())))
        })
        .or_else(|| widest(gap?))
        .or_else(|| widest(u16::MAX))?
        .clone();
    let chan = ChanId::try_from(record["chan"].as_u64()?).ok()?;
    let first = record["universe"].as_u64().zip(record["address"].as_u64()).and_then(|(u, a)| {
        Some(patch::DmxAddress {
            universe: u16::try_from(u).ok()?,
            start_channel: u16::try_from(a).ok()?,
        })
    });
    let mirrors: Vec<patch::DmxAddress> = serde_json::from_value(record["mirrors"].clone()).unwrap_or_default();
    let placement = serde_json::from_value::<patch::Vec3>(record["position"].clone())
        .ok()
        .zip(serde_json::from_value::<patch::Quat>(record["quat"].clone()).ok())
        .map(|(position, orientation)| patch::Placement { position, orientation });
    Some(patch::Patched {
        addresses: first.into_iter().chain(mirrors).collect(),
        placement,
        label: text("label"),
        gel: text("gel"),
        tags: serde_json::from_value(record["tags"].clone()).unwrap_or_default(),
        cell: record["cell"].as_u64().and_then(|c| u8::try_from(c).ok()),
        ..patch::Patched::new(fixture::Fixture {
            chan,
            fixture_type: kind.name.clone(),
            mode,
            name: text("name"),
        })
    })
}

/// Venue `venue`'s own types ([`TYPES`]) with `fixture_type` set (the one
/// named `replacing`, or of its own name, replaced; else added): the venue
/// edited, never a session.
///
/// # Errors
/// The venue isn't there, or its types don't read or write.
pub fn write_type(venue: &str, replacing: &str, fixture_type: &fixture::FixtureType) -> Result<(), PairError> {
    let dir = find(venue)?;
    let path = dir.join(TYPES);
    let fail = |why: String| PairError::Unreadable {
        venue: venue.to_string(),
        why,
    };
    let mut types: Vec<fixture::FixtureType> = match lighting_data::read_if_there(&path).map_err(|why| fail(format!("{TYPES}: {why}")))? {
        Some(text) => serde_json::from_str(&text).map_err(|why| fail(format!("{TYPES}: {why}")))?,
        None => Vec::new(),
    };
    types.retain(|t| {
        fixture::normalize(&t.name) != fixture::normalize(replacing)
            && fixture::normalize(&t.name) != fixture::normalize(&fixture_type.name)
    });
    types.push(fixture_type.clone());
    let text = serde_json::to_string_pretty(&types).map_err(|why| fail(why.to_string()))?;
    lighting_data::replace(&path, &format!("{text}\n")).map_err(|why| fail(format!("{}: {why}", path.display())))
}
