//! The session as text: `<name>.session`, the readable, scriptable file a
//! session folder holds beside its history. Written from the project on
//! save ([`to_text`]); read back ([`from_text`]); imported as the actions
//! that take the project as it is to the project the text describes
//! ([`import`]), run as one step.
//!
//! The syntax is [Styx](https://styx.bearcove.eu): one section per part of
//! the project, one line per thing in it, every thing with an id written
//! with it, fields at their defaults left out. Times are seconds (the
//! contracts keep seconds, not bars), gains are dB when the dB reads back
//! as exactly the same gain and the exact factor when it doesn't.
//!
//! ```text
//! version 1
//! tempo {bpm 120, signature 4/4}
//! tracks (
//!     {id 1, name Drums, gain -6dB, pan -0.5}
//! )
//! items (
//!     {id 10, track 1, kind audio, at 1, length 2, data {source "kick.wav"}}
//! )
//! ```
//!
//! Not written: what isn't the document's. Presence and the view
//! (`timeline`: the playhead, the selection, the zoom) are never saved.

mod diff;
mod digest;
pub mod light_show;
mod mirror;
mod read;
pub mod together;
mod words;
mod write;

use std::collections::BTreeSet;

use automation::Target;
use effect_chains::Owner as Chain;
use item::ItemId;
use project::{ProjectAction, ProjectError, ProjectState, lanes::Owner};
use routing::{Destination, Send, SendId};
use track::TrackId;

pub use diff::changes;
pub use digest::{Digest, Part, digest};
pub use read::{Kind, Place};
pub use write::{quoted, to_text};

/// A contract value written as the session writes one too deep to lay out
/// by hand (a signal chain, a preset's block or layer): its exact serde
/// form, one Styx value, keys in the session's order. [`value_of`] reads it
/// back; a preset file and a session read a chain the same way.
pub fn value_text<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq>(value: &T) -> String {
    mirror::json(&mirror::exact_form(value))
}

/// A value [`value_text`] wrote, read through its type's own rules.
///
/// # Errors
///
/// What isn't a value it writes, or what the type refuses, said.
pub fn value_of<T: serde::de::DeserializeOwned>(value: &styx_tree::Value) -> Result<T, String> {
    let why = |unread: mirror::Unread<'_>| match unread {
        mirror::Unread::Here(_, what) => format!("it isn't {what}"),
        mirror::Unread::Refused(why) => why,
    };
    let form = mirror::to_json(value).map_err(why)?;
    mirror::read(form).map_err(why)
}

/// The format's version: the number on the text's `version` line.
pub const VERSION: u32 = 1;

/// Why session text was refused, and where.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("line {line}, column {column}: {problem}")]
pub struct TextError {
    pub line: u32,
    pub column: u32,
    pub problem: Problem,
}

/// What was wrong with the text.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Problem {
    #[error("it isn't Styx: {why}")]
    Syntax { why: String },
    #[error("This song was made with a newer Session. This version doesn't understand {what}.")]
    Newer { what: String },
    #[error("This song was made with a newer Session. It's version {found} of the format; this build reads version {VERSION}")]
    Version { found: String },
    #[error("there's no field or section called `{name}` here")]
    UnknownField { name: String },
    #[error("`{field}` is missing")]
    Missing { field: &'static str },
    #[error("expected {what}, found `{found}`")]
    Expected { what: &'static str, found: String },
    #[error("there are two of {what} {id}")]
    Repeated { what: &'static str, id: u64 },
    #[error("the project can't hold this {what} as written: {why}")]
    NotKept { what: &'static str, why: &'static str },
    #[error("this {what}'s {field} is {found}, and it goes from {least} to {most}")]
    OutOfRange {
        what: &'static str,
        field: &'static str,
        found: String,
        least: String,
        most: String,
    },
    /// Its `effects` lines and a signal chain, or two signal chains: the
    /// first of them is on line `first`.
    #[error("the effects of one track (or item, or master) are written in two places, here and on line {first}: put them in one")]
    EffectsTwice { first: u32 },
    #[error("this {what} doesn't read: {why}")]
    Invalid { what: &'static str, why: String },
    #[error("refused: {why}")]
    Refused { why: ProjectError },
}

/// Read session text into the project it describes. An entry with no id
/// gets the next free one.
pub fn from_text(text: &str) -> Result<ProjectState, TextError> {
    let read = read::read(text, &ProjectState::default())?;
    kept(&read, &ProjectState::default())
}

/// The actions that take `current` to the project `text` describes:
/// nothing for what's the same, the contract's own edit for a changed
/// field, a removal for what the text no longer has, an addition for what
/// it newly has. Run them as one step: one undo.
pub fn import(text: &str, current: &ProjectState) -> Result<Vec<ProjectAction>, TextError> {
    // What the text can't say (an item whose track is gone) isn't taken
    // out for not being in it.
    let placed = &*current.in_place();
    let read = read::read(text, current)?;
    let target = kept(&read, placed)?;
    Ok(changes(placed, &target))
}

/// The project the parts make, refused at the first thing the contracts'
/// rules drop or change: a track in a loop of folders, a gain out of range,
/// an item on a track that isn't there. What hangs on something the text
/// removed from `current` (a removed track's items, sends, effects and
/// envelopes) goes with it, as the contract's removal takes it.
fn kept(read: &read::Read, current: &ProjectState) -> Result<ProjectState, TextError> {
    let mut parts = read.parts.clone();
    let tracks: BTreeSet<TrackId> = parts.tracks.iter().map(|entry| entry.track.id).collect();
    let track_gone = |id: TrackId| current.tracks.get(id).is_some() && !tracks.contains(&id);
    parts.items.retain(|item| !track_gone(item.track));
    parts.mixing.reference = parts.mixing.reference.filter(|track| !track_gone(*track));
    let items: BTreeSet<ItemId> = parts.items.iter().map(|item| item.id).collect();
    let item_gone = |id: ItemId| current.items.get(id).is_some() && !items.contains(&id);
    let sends: BTreeSet<SendId> = parts.sends.iter().map(|send| send.id).collect();
    let send_gone = |send: &Send| {
        let to = match send.to {
            Destination::Track { track, .. } => track_gone(track),
            Destination::Hardware { .. } => false,
        };
        track_gone(send.from) || to
    };
    let block_ids = |owned: &effect_chains::OwnedChain| -> Vec<u64> {
        owned
            .chain
            .lanes
            .iter()
            .flat_map(|layer| layer.blocks.iter().filter_map(|block| block.id.parse().ok()))
            .collect()
    };
    let blocks: BTreeSet<u64> = parts.effects.iter().flat_map(block_ids).collect();
    let chain_gone = |chain: Chain| match chain {
        Chain::Track(track) | Chain::Input(track) => track_gone(track),
        Chain::Item(item) => item_gone(item) || current.items.get(item).is_some_and(|item| track_gone(item.track)),
        Chain::Master | Chain::Monitoring | Chain::Mastering => false,
    };
    let target_gone = |address: &parameters::Address| match &Target::from_address(address).unwrap_or(Target::MasterVolume) {
        Target::SendVolume(send) | Target::SendPan(send) | Target::SendMute(send) => {
            !sends.contains(send) || parts.sends.iter().any(|s| s.id == *send && send_gone(s))
        }
        Target::ItemVolume(item)
        | Target::ItemPan(item)
        | Target::ItemMute(item)
        | Target::ItemPitch(item)
        | Target::TakeVolume { item, .. } => item_gone(*item),
        Target::Parameter { slot, .. } => {
            !blocks.contains(&slot.0)
                || parts
                    .effects
                    .iter()
                    .any(|owned| chain_gone(owned.owner) && block_ids(owned).contains(&slot.0))
        }
        Target::MasterVolume | Target::MasterPan => false,
        Target::Volume(_)
        | Target::VolumePreFx(_)
        | Target::Pan(_)
        | Target::PanPreFx(_)
        | Target::Width(_)
        | Target::WidthPreFx(_)
        | Target::Mute(_)
        | Target::Other { .. } => automation::track_of(address).is_some_and(track_gone),
    };
    let project = ProjectState::from(parts.clone());
    let parts = &parts;
    let at = |kind: Kind, id: u64| read.places.get(&(kind, id)).copied().unwrap_or_default();
    let refuse = |place: Place, what: &'static str, why: &'static str| TextError {
        line: place.line,
        column: place.column,
        problem: Problem::NotKept { what, why },
    };
    for entry in &parts.tracks {
        let id = entry.track.id;
        if project.tracks.get(id) != Some(&entry.track) {
            return Err(refuse(
                at(Kind::Track, id.0),
                "track",
                "its parent isn't a track, or makes a loop of folders",
            ));
        }
        if project.timebases.track(id) != entry.timebase {
            return Err(refuse(at(Kind::Track, id.0), "track", "its timebase isn't one"));
        }
        if project.mixer.strip(id) != entry.strip {
            let place = at(Kind::Track, id.0);
            return Err(match out_of_range("track", &entry.strip) {
                Some(problem) => TextError {
                    line: place.line,
                    column: place.column,
                    problem,
                },
                None => refuse(place, "track", "an input, an output or a pan law isn't one there is"),
            });
        }
        if *project.mixer.ports(id) != entry.ports {
            return Err(refuse(
                at(Kind::Track, id.0),
                "track",
                "it names a MIDI port beside no device's number, or one with no id or name",
            ));
        }
    }
    if project.mixer.master != parts.master {
        return Err(match out_of_range("master", &parts.master) {
            Some(problem) => TextError {
                line: read.master.line,
                column: read.master.column,
                problem,
            },
            None => refuse(
                read.master,
                "master",
                "it arms, monitors or has an input, or a pan law isn't one there is",
            ),
        });
    }
    for item in &parts.items {
        if !project.tracks.get(item.track).is_some() {
            return Err(refuse(at(Kind::Item, item.id.0), "item", "its track isn't there"));
        }
        if project.items.get(item.id) != Some(item) || !item.is_valid() {
            return Err(refuse(
                at(Kind::Item, item.id.0),
                "item",
                "it's off the timeline, empty, its fades don't fit, or its lane isn't one of its track's",
            ));
        }
    }
    for marker in parts.marks.markers() {
        if !marker.at.is_finite() {
            return Err(refuse(at(Kind::Marker, marker.id.0), "marker", "its time isn't a time"));
        }
    }
    if parts.marks.markers().len() + parts.marks.regions().len() != read.places.keys().filter(|(kind, _)| *kind == Kind::Marker).count() {
        let place = read
            .places
            .iter()
            .find(|((kind, id), _)| {
                *kind == Kind::Marker
                    && project.marks.marker(marker::MarkId(*id)).is_none()
                    && project.marks.region(marker::MarkId(*id)).is_none()
            })
            .map(|(_, place)| *place)
            .unwrap_or_default();
        return Err(refuse(
            place,
            "marker or region",
            "its times aren't times, or a region ends before it starts",
        ));
    }
    for send in parts.sends.iter().filter(|send| !send_gone(send)) {
        if project.routing.send(send.id) != Some(send) {
            return Err(refuse(
                at(Kind::Send, send.id.0),
                "send",
                "a track isn't there, it makes a feedback loop, or a value is out of range",
            ));
        }
    }
    let written_at = |owned| at(Kind::Effect, block_ids(owned).first().copied().unwrap_or_default());
    for (n, owned) in parts.effects.iter().enumerate().filter(|(_, owned)| !chain_gone(owned.owner)) {
        if project.effects.chain(owned.owner) != Some(&owned.chain) {
            let place = written_at(owned);
            let refused = |problem| TextError {
                line: place.line,
                column: place.column,
                problem,
            };
            if let Some(first) = parts.effects[..n].iter().find(|first| first.owner == owned.owner) {
                let first = written_at(first).line;
                return Err(refused(Problem::EffectsTwice { first }));
            }
            if let Err(why) = owned.chain.check() {
                let why = effect_chains::EffectsError::from(why).into();
                return Err(refused(Problem::Refused { why }));
            }
            return Err(refuse(
                place,
                "effect",
                "what it's on isn't there, it names no effect, a value is out of range, or its chain breaks the chain's rules",
            ));
        }
    }
    let owner_gone = |owner: Owner| match owner {
        Owner::Track(track) => track_gone(track),
        Owner::Item(item) => !items.contains(&item) && current.items.get(item).is_some(),
    };
    for owned in parts.compings.iter().filter(|owned| !owner_gone(owned.owner)) {
        if project.compings.get(owned.owner) != Some(&owned.comping) {
            let place = read.owners.get(&owned.owner).copied().unwrap_or_default();
            return Err(refuse(place, "comping", "its track or item isn't there"));
        }
    }
    if project.mixer.settings() != parts.mixing || project.groups.ganging != parts.groups.ganging {
        return Err(refuse(
            read.mixing,
            "mixer's settings",
            "a pan law or an output is out of range, or its reference is no track here",
        ));
    }
    for (id, group, place) in &read.groups {
        let mut written = group.clone();
        // Members on tracks the text removed go with them, as the contract's removal takes them.
        written.members.retain(|track, _| !track_gone(*track));
        if project.groups.get(*id) != Some(&written) {
            return Err(refuse(
                *place,
                "group",
                "its slot isn't 1 to 128, a member's track isn't there, it makes a VCA loop, or it links nothing it names",
            ));
        }
    }
    for (id, snapshot, place) in &read.snapshots {
        if project.snapshots.get(*id) != Some(snapshot) {
            return Err(refuse(*place, "mix snapshot", "it isn't kept as written"));
        }
    }
    for (written, place) in &read.editing {
        let mut written = written.clone();
        // A track the text removed leaves its edit group, as the contract's removal takes it.
        written.tracks.retain(|t| !track_gone(t.track));
        let normal = editing::Editing::from_groups([written.clone()]);
        let normal = normal.group(written.id).expect("one group made");
        let whole = normal.tracks.len() == written.tracks.len()
            && normal.events.len() == written.events.len()
            && normal.zones.len() == written.zones.len();
        if !whole || project.editing.group(written.id) != Some(normal) {
            return Err(refuse(
                *place,
                "edit group",
                "a track isn't there or is in another group, a lane isn't its track's, or an event or zone isn't one",
            ));
        }
    }
    for envelope in parts.envelopes.iter().filter(|envelope| !target_gone(&envelope.target)) {
        // As the loader keeps it: points in time order, numbered, an old
        // per-envelope mode folded away.
        let normal = automation::Automation::from_envelopes([envelope.clone()]);
        if normal.get(envelope.id).is_none() || project.automation.get(envelope.id) != normal.get(envelope.id) {
            return Err(refuse(
                at(Kind::Envelope, envelope.id.0),
                "envelope",
                "what it moves isn't there, another envelope moves it, or a point is out of range",
            ));
        }
    }
    kept_patch(read, current, &project)?;
    kept_extras(read, current, &project)?;
    // An audition in progress isn't written: the text leaves it running.
    let mut project = project;
    let groups = project.mix_variants.all().map(|(id, group)| {
        let mut group = group.clone();
        group.audition = current.mix_variants.get(id).and_then(|now| now.audition.clone());
        (id, group)
    });
    project.mix_variants = mix_variants::MixVariants::from_parts(groups.collect::<Vec<_>>(), project.mix_variants.active);
    Ok(auditions_kept(project, current))
}

/// The first of `strip`'s numbers past where the mixer goes: what it is,
/// and how far it may go.
fn out_of_range(what: &'static str, strip: &mixer::Strip) -> Option<Problem> {
    let level = |gain: f64| match gain {
        0.0 => "-inf dB".into(),
        gain if gain > 0.0 => format!("{:.2} dB", 20.0 * gain.log10()),
        gain => write::number(gain),
    };
    let trim = |db: f64| format!("{} dB", write::number(db));
    let say: [(_, _, _, _, &dyn Fn(f64) -> String); 6] = [
        ("gain", strip.gain, 0.0, mixer::MAX_GAIN, &level),
        ("pan", strip.pan, -1.0, 1.0, &write::number),
        ("width", strip.width, -1.0, 1.0, &write::number),
        ("trim", strip.trim, mixer::MIN_TRIM, mixer::MAX_TRIM, &trim),
        ("left pan", strip.dual.left, -1.0, 1.0, &write::number),
        ("right pan", strip.dual.right, -1.0, 1.0, &write::number),
    ];
    let past = say.into_iter().find(|(_, value, least, most, _)| !(least..=most).contains(&value));
    past.map(|(field, value, least, most, said)| Problem::OutOfRange {
        what,
        field,
        found: said(value),
        least: said(least),
        most: said(most),
    })
}

/// `project` with each lane auditioned in `current` still an audition,
/// where the text has the same choice under it.
fn auditions_kept(project: ProjectState, current: &ProjectState) -> ProjectState {
    use comping::CompingAction;
    use project::lanes::LaneAction;
    current.compings.all().iter().fold(project, |project, held| {
        let (owner, now) = (held.owner, &held.comping);
        if now.auditioned().is_none() || project.comping(owner).choice() != now.choice() {
            return project;
        }
        let audition = CompingAction::AuditionLane { lane: now.auditioned() };
        // The lane is gone from the text: the choice is heard.
        project.apply(&LaneAction { owner, action: audition }.into()).unwrap_or(project)
    })
}

/// What hangs on a track, an item or an envelope the project hasn't got
/// is refused (unless the text itself removed it from `current`, when it
/// goes with it): track marks, comp holds, levelers and leveled items,
/// automation items, render-live tracks; and a group of mix variants or a
/// comp hold the contract would read differently.
fn kept_extras(read: &read::Read, current: &ProjectState, project: &ProjectState) -> Result<(), TextError> {
    let refuse = |key: String, what: &'static str, why: &'static str| {
        let Place { line, column } = read.lighting.get(&key).copied().unwrap_or_default();
        TextError {
            line,
            column,
            problem: Problem::NotKept { what, why },
        }
    };
    let track_gone = |track: TrackId| current.tracks.get(track).is_some() && project.tracks.get(track).is_none();
    let item_gone = |item: ItemId| current.items.get(item).is_some() && project.items.get(item).is_none();
    let parts = &read.parts;
    for (track, marks) in parts.track_marks.tracks().filter(|(track, _)| !track_gone(*track)) {
        if project.track_marks.of(track) != Some(marks) {
            let id = marks.regions.iter().map(|r| r.id).chain(marks.markers.iter().map(|m| m.id)).next();
            let key = id.map_or_else(String::new, |id| format!("track mark {}", id.0));
            return Err(refuse(key, "track mark", "its track isn't there"));
        }
    }
    for (group, holds) in parts.comp_holds.iter().filter(|(track, _)| !track_gone(**track)) {
        if project.comp_holds.get(group) != Some(holds) {
            return Err(refuse(
                format!("comp holds {}", group.0),
                "comp holds",
                "its group's track isn't there, or nothing is held",
            ));
        }
    }
    for (track, leveler) in parts.levelers.tracks().filter(|(track, _)| !track_gone(*track)) {
        let mut expected = leveler.clone();
        expected.items.retain(|item, _| !item_gone(*item));
        if project.levelers.leveler(track) != Some(&expected) {
            return Err(refuse(
                format!("leveler {}", track.0),
                "leveler",
                "its track isn't there, or an item it levels isn't on it",
            ));
        }
    }
    let envelope_gone = |envelope| current.automation.get(envelope).is_some() && project.automation.get(envelope).is_none();
    for item in parts.automation_items.items().iter().filter(|item| !envelope_gone(item.envelope)) {
        if project.automation_items.item(item.id) != Some(item) {
            return Err(refuse(
                format!("automation item {}", item.id.0),
                "automation item",
                "its envelope isn't there",
            ));
        }
    }
    if let Some(track) = parts
        .live_tracks
        .tracks()
        .find(|track| !track_gone(*track) && !project.live_tracks.is_live(*track))
    {
        let _ = track;
        return Err(refuse("live tracks".into(), "live track", "a track it names isn't there"));
    }
    let owner_gone = |owner: note_map::MapOwner| match owner {
        note_map::MapOwner::Track(track) => track_gone(track),
        note_map::MapOwner::Item(item) => item_gone(item),
    };
    for (owner, map) in parts.note_maps.all().filter(|(owner, _)| !owner_gone(*owner)) {
        if project.note_maps.get(owner) != Some(map) {
            return Err(refuse(
                format!("note names {}", owner.key()),
                "note names",
                "the track or item they're of isn't there",
            ));
        }
    }
    if parts
        .safety
        .actions()
        .iter()
        .try_fold(light_safety::SafetyRules::default(), |rules, action| rules.apply(action))
        .as_ref()
        != Ok(&parts.safety)
    {
        return Err(refuse(
            "light safety".into(),
            "light safety",
            "a strobe ceiling above the venue's (or the venue's above 22 Hz), a level outside 0 to 1, a minimum above its maximum, or a value below zero",
        ));
    }
    if parts
        .declared
        .actions()
        .iter()
        .try_fold(show::Declarations::default(), |declared, action| declared.apply(action))
        .as_ref()
        != Ok(&parts.declared)
    {
        return Err(refuse(
            "declared findings".into(),
            "declared finding",
            "one with no kind, an id of 0 or the same id twice, or a span that isn't one",
        ));
    }
    if let project::SongTracks::Own(template) = &parts.song_tracks
        && template.check().is_err()
    {
        return Err(refuse(
            "track template".into(),
            "track template",
            "one with no tracks, a track with no name, or one that goes to a track it doesn't have",
        ));
    }
    if parts.seek_preroll.ms > project::MAX_SEEK_PREROLL_MS {
        return Err(refuse("seek pre-roll".into(), "seek pre-roll", "one longer than a second"));
    }
    // The show's palettes as their own actions make them: a name taken
    // twice in a kind, a body out of range, or a slot naming nothing is refused.
    match parts
        .show
        .palettes
        .actions()
        .iter()
        .try_fold(palette::Palettes::default(), |palettes, action| palettes.apply(action))
    {
        Ok(rebuilt) if rebuilt == parts.show.palettes => {}
        Ok(_) => return Err(refuse("show".into(), "palettes", "they don't rebuild as written")),
        Err(why) => {
            use palette::PaletteError as E;
            let why = match why {
                E::Duplicate { .. } | E::DuplicateScheme { .. } => "a name used twice in a kind, or two schemes of one name",
                E::BadBody { .. } | E::NoName => "a palette with no name, or a colour or a level outside 0 to 1",
                E::Unknown { .. } | E::UnknownScheme { .. } | E::WrongKind { .. } => {
                    "a scheme's slot naming no colour palette, or the scheme in use missing"
                }
                E::StillUsed { .. } => "a colour named by what doesn't keep it",
            };
            return Err(refuse("show".into(), "palettes", why));
        }
    }
    // The show's desk as its own actions make it: a column or entry name or
    // number twice, or an entry its column's family can't hold, is refused.
    if parts
        .show
        .desk
        .actions()
        .iter()
        .try_fold(playback::Desk::default(), |desk, action| desk.apply(action))
        .as_ref()
        != Ok(&parts.show.desk)
    {
        return Err(refuse(
            "show".into(),
            "desk",
            "a column or an entry named or numbered twice, or an entry its column's family can't hold",
        ));
    }
    for (id, group) in parts.mix_variants.all() {
        let mut ours = project.mix_variants.get(id).cloned();
        if let Some(ours) = &mut ours {
            ours.audition = None;
        }
        if ours.as_ref() != Some(group) {
            return Err(refuse(
                format!("variant group {}", id.0),
                "mix variant group",
                "the contract keeps it differently (a repeated name or id)",
            ));
        }
    }
    Ok(())
}

/// The patch as written, refused at the first fixture, group or focus
/// point the patch's own actions couldn't make (a type or mode the fixture
/// types lack, an address past a universe, a hang that isn't a rotation, a
/// group of fixtures that aren't there), with the patch's reason. What's
/// unchanged from `current` is left as it is: a venue may load with a type
/// it doesn't know, and keep it.
fn kept_patch(read: &read::Read, current: &ProjectState, project: &ProjectState) -> Result<(), TextError> {
    use patch::{Patch, PatchAction as P};
    let refuse = |key: String, why: patch::PatchError| {
        let Place { line, column } = read.lighting.get(&key).copied().unwrap_or_default();
        TextError {
            line,
            column,
            problem: Problem::Refused { why: why.into() },
        }
    };
    let library = &project.fixtures;
    for patched in project.patch.fixtures() {
        let chan = patched.fixture.chan;
        if current.patch.get(chan) == Some(patched) && current.fixtures.check_fixture(&patched.fixture).is_err() {
            continue;
        }
        Patch::default()
            .apply(
                library,
                &P::AddFixture {
                    fixture: patched.fixture.clone(),
                    address: None,
                    force: true,
                },
            )
            .and_then(|made| {
                made.apply(
                    library,
                    &P::SetAddresses {
                        chan,
                        addresses: patched.addresses.clone(),
                        force: true,
                    },
                )
            })
            .and_then(|made| {
                made.apply(
                    library,
                    &P::SetPlacement {
                        chan,
                        placement: patched.placement.clone(),
                    },
                )
            })
            .map_err(|why| refuse(format!("fixture {chan}"), why))?;
    }
    let fixtures = Patch::from_parts("", project.patch.fixtures().cloned(), [], []);
    for group in project.patch.groups() {
        let same = |chan: &u32| current.patch.get(*chan).is_some() == project.patch.get(*chan).is_some();
        if current.patch.groups().contains(group) && group.chans.iter().all(same) {
            continue;
        }
        fixtures
            .apply(library, &P::AddFixtureGroup { group: group.clone() })
            .map_err(|why| refuse(format!("fixture group {}", group.name), why))?;
    }
    for point in project
        .patch
        .focus_points()
        .iter()
        .filter(|point| !current.patch.focus_points().contains(point))
    {
        Patch::default()
            .apply(library, &P::SetFocusPoint { point: point.clone() })
            .map_err(|why| refuse(format!("focus point {}", point.name), why))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
