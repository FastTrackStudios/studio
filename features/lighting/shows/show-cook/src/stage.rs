//! What the cue engine reads besides the cues: the patch (for the bytes),
//! the groups and the rig (for selections), the palettes, the profile's
//! effects, bundles and looks, and the venue's role bindings. Held as
//! values; [`Stage::show`] lends them as the `light_show::Show` every
//! cook reads.

use std::collections::HashMap;
use std::path::Path;

use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ChanId, FixtureLibrary};
use light_colour::Palettes;
use light_patch::{FixtureInfo, Group, Rig};
use light_show::profile::{Profile, VenueProfile};
use light_show::{Show, SpeedMasters};
use patch::{Placement, Quat, Vec3};
use serde::Deserialize;

/// Everything static a show plays against.
#[derive(Debug, Clone, Default)]
pub struct Stage {
    pub table: PatchTable,
    pub groups: Vec<Group>,
    pub rig: Rig,
    pub palettes: Palettes,
    /// What this venue calls each profile role.
    pub roles: VenueProfile,
    /// The effects, bundles and looks cues name.
    pub profile: Profile,
    /// The rest value of every patched attribute: what a released one
    /// falls to, and cue zero.
    pub defaults: HashMap<(ChanId, Attribute), f32>,
    /// Beam and gobo presets by name, for a lighting item's beam clips.
    pub beams: std::collections::BTreeMap<String, light_show::library::Beam>,
    /// Trick presets (MAtricks pool objects) by name, for a lighting
    /// item's effects: the profile's chains of tricks, or the show
    /// library's presets whole (tricks, phase, speed, direction).
    pub trick_presets: std::collections::BTreeMap<String, light_show::library::TrickPreset>,
    /// The show library's scenes by name (`show::Library::scenes`): what a
    /// set clip with no palettes of its own plays.
    pub scenes: std::collections::BTreeMap<String, lighting_item::Palettes>,
    /// The show's position palettes that aren't a point (a direction, or
    /// pan and tilt), by name: what a set's `position` plays when no focus
    /// point has the name (#1149).
    pub positions: std::collections::BTreeMap<String, palette::Position>,
    /// The effects that play per frame (the effect library's `frame` and
    /// `phaser` files), when the stage was given them: a clip naming one
    /// plays through it rather than a recipe.
    pub per_frame: Option<std::sync::Arc<dyn crate::per_frame::PerFrameEffects>>,
    /// What the song's per-frame effects hear (its hits, sections and
    /// levels), worked out when the song was loaded: `ctx.hits`,
    /// `ctx.section` and `ctx.audio`.
    pub music: Option<std::sync::Arc<crate::per_frame::Music>>,
}

/// Why a stage couldn't be read.
#[derive(Debug, thiserror::Error)]
pub enum StageError {
    #[error("reading {path}: {why}")]
    Read { path: String, why: std::io::Error },
    #[error("{path}: {why}")]
    Parse { path: String, why: serde_json::Error },
    #[error("the venue's role bindings: {0}")]
    Binding(String),
}

/// A venue file through `read`, `None` when it isn't there.
fn read_json<T: for<'de> Deserialize<'de>>(read: &light_show::show_file::ReadFile<'_>, path: &Path) -> Result<Option<T>, StageError> {
    let shown = path.display().to_string();
    let Some(text) = read(path) else { return Ok(None) };
    let text = text.map_err(|why| StageError::Read { path: shown.clone(), why })?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|why| StageError::Parse { path: shown, why })
}

fn missing(path: &Path) -> StageError {
    StageError::Read {
        path: path.display().to_string(),
        why: std::io::Error::from(std::io::ErrorKind::NotFound),
    }
}

/// A venue's `groups.json` entry: a label and channel ranges (`"1-48"`,
/// or a number).
#[derive(Debug, Deserialize)]
struct GroupRecord {
    label: String,
    #[serde(default)]
    channels: Vec<serde_json::Value>,
}

/// The channels a `groups.json` record's entries name.
#[must_use]
pub fn chans_of(entries: &[serde_json::Value]) -> Vec<ChanId> {
    let mut chans = Vec::new();
    for entry in entries {
        match entry {
            serde_json::Value::Number(n) => chans.extend(n.as_u64().and_then(|n| ChanId::try_from(n).ok())),
            serde_json::Value::String(text) => match text.split_once('-') {
                Some((from, to)) => {
                    if let (Ok(from), Ok(to)) = (from.trim().parse::<ChanId>(), to.trim().parse::<ChanId>()) {
                        chans.extend(from..=to);
                    }
                }
                None => chans.extend(text.trim().parse::<ChanId>().ok()),
            },
            _ => {}
        }
    }
    chans
}

/// A venue's fixture record's placement and tags (what selections read).
#[derive(Debug, Deserialize)]
struct Hung {
    chan: Option<ChanId>,
    #[serde(default)]
    manufacturer: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    position: Option<Vec3>,
    quat: Option<Quat>,
}

impl Stage {
    /// Whether `chan` mixes its colour, so a red, green and blue sent to it is
    /// one: a colour wheel only knows what it was meant to be.
    #[must_use]
    pub fn mixes(&self, chan: fixture::ChanId) -> bool {
        self.table.by_chan(chan).is_none_or(|patched| {
            let mut channels = patched.map.channels.iter();
            channels.any(|(_, attr)| matches!(attr, fixture::Attribute::ColorAdd { .. }))
        })
    }

    /// A venue folder as old Studio's visualizer read it (`fixtures.json`,
    /// `groups.json`, `palettes.json`, the role bindings), with `profile`
    /// (an `.ig-profile`), its fixtures resolved through the fixture
    /// documents in `fixtures`.
    ///
    /// # Errors
    /// A file that's there and doesn't read.
    pub fn from_venue(dir: &Path, profile: &Path, fixtures: &light_fixture::Library) -> Result<Stage, StageError> {
        let text = std::fs::read_to_string(profile).map_err(|why| StageError::Binding(format!("{}: {why}", profile.display())))?;
        Stage::from_venue_text(dir, &text, fixtures)
    }

    /// [`Stage::from_venue`] with the profile's text (an installed Studio's
    /// own, `lighting_data::IGNITION_PROFILE`, has no file to read).
    ///
    /// # Errors
    /// A file that's there and doesn't read; the profile doesn't read.
    pub fn from_venue_text(dir: &Path, profile_text: &str, fixtures: &light_fixture::Library) -> Result<Stage, StageError> {
        Stage::from_venue_read(dir, profile_text, fixtures, &light_show::show_file::read_file)
    }

    /// [`Stage::from_venue_text`] with the venue's files read through
    /// `read` (a venue held in memory: a browser's, from Drive).
    ///
    /// # Errors
    /// As [`Stage::from_venue_text`]; `fixtures.json` missing.
    pub fn from_venue_read(
        dir: &Path,
        profile_text: &str,
        fixtures: &light_fixture::Library,
        read: &light_show::show_file::ReadFile<'_>,
    ) -> Result<Stage, StageError> {
        let records: Vec<VenueFixture> = read_json(read, &dir.join("fixtures.json"))?.ok_or_else(|| missing(&dir.join("fixtures.json")))?;
        let hung: Vec<Hung> = read_json(read, &dir.join("fixtures.json"))?.ok_or_else(|| missing(&dir.join("fixtures.json")))?;
        let groups: Vec<GroupRecord> = read_json(read, &dir.join("groups.json"))?.unwrap_or_default();
        let mut palettes: Palettes = read_json(read, &dir.join("palettes.json"))?.unwrap_or_default();
        let profile: Profile = Profile::parse(profile_text).map_err(|why| StageError::Binding(why.to_string()))?;
        let roles = light_show::show_file::load_venue_binding_from(dir, read).map_err(|why| StageError::Binding(why.to_string()))?;
        for colour in profile.colors.iter().chain(&roles.colors) {
            if palettes.color(&colour.name).is_none() {
                palettes.colors.push(colour.clone());
            }
        }
        // The profile's colour splits the venue lacks, read from the file's
        // own `splits` key (old viz `venue.rs:815-843`).
        for split in profile_splits(profile_text) {
            if !palettes.splits.iter().any(|s| s.name == split.name) {
                palettes.splits.push(split);
            }
        }
        alias_focus(&mut palettes, &roles);
        let rig = Rig::new(
            hung.into_iter()
                .filter_map(|f| {
                    Some(FixtureInfo {
                        chan: f.chan?,
                        placement: f
                            .position
                            .zip(f.quat)
                            .map(|(position, orientation)| Placement { position, orientation }),
                        manufacturer: f.manufacturer.unwrap_or_default(),
                        model: f.model.unwrap_or_default(),
                        tags: f.tags,
                    })
                })
                .collect(),
        );
        let table = PatchTable::from_venue(&records, fixtures);
        Ok(Stage {
            defaults: table.defaults(),
            table,
            groups: groups
                .into_iter()
                .map(|g| Group {
                    name: g.label,
                    chans: chans_of(&g.channels),
                })
                .collect(),
            rig,
            palettes,
            roles,
            trick_presets: chains_as_presets(&profile.tricks),
            profile,
            beams: std::collections::BTreeMap::new(),
            scenes: std::collections::BTreeMap::new(),
            positions: std::collections::BTreeMap::new(),
            per_frame: None,
            music: None,
        })
    }

    /// The project's own: its patch and fixture types, its groups and
    /// placements, its focus points, the roles its venue binds
    /// (`patch::Bindings`), and what its show carries of the profile (`show::Library`: effects, bundles,
    /// looks, tricks, colours, the venue's palettes). A library entry that
    /// doesn't read leaves the whole library out (the show plays its cues'
    /// own values and inline recipes, as one saved before it did).
    #[must_use]
    pub fn from_project(patch: &patch::Patch, library: &FixtureLibrary, show: &show::ShowDocument) -> Stage {
        let table = PatchTable::from_patch(patch, library);
        let rig = Rig::new(
            patch
                .fixtures()
                .map(|p| {
                    let fixture_type = library.get(&p.fixture.fixture_type);
                    FixtureInfo {
                        chan: p.fixture.chan,
                        placement: p.placement.clone(),
                        manufacturer: fixture_type.map(|t| t.manufacturer.clone()).unwrap_or_default(),
                        model: fixture_type.map(|t| t.model.clone()).unwrap_or_default(),
                        tags: p.tags.clone(),
                    }
                })
                .collect(),
        );
        let (mut profile, mut palettes) = light_show::contract::library_from_contract(&show.library).unwrap_or_default();
        let mut beams = light_show::contract::beams_from_contract(&show.library).unwrap_or_default();
        // The room's focus points over the library's, by name: a look's
        // `position: "Centre"` aims at the patch's Centre.
        for point in patch.focus_points() {
            let preset = light_colour::FocusPointPreset {
                name: point.name.clone(),
                target: point.at,
            };
            match palettes.focus.iter_mut().find(|f| f.name == point.name) {
                Some(was) => *was = preset,
                None => palettes.focus.push(preset),
            }
        }
        // The show's typed palettes over both, by name (#868).
        light_show::contract::lay_palettes(&show.palettes, &mut profile, &mut palettes, &mut beams);
        let positions = show
            .palettes
            .palettes
            .iter()
            .filter_map(|p| match &p.body {
                palette::Body::Position(position @ (palette::Position::Direction { .. } | palette::Position::PanTilt { .. })) => {
                    Some((p.name.clone(), *position))
                }
                _ => None,
            })
            .collect();
        let trick_presets = light_show::contract::trick_presets_from_contract(&show.library).unwrap_or_default();
        let scenes = show
            .library
            .scenes
            .iter()
            .filter_map(|(name, json)| Some((name.clone(), serde_json::from_str(&json.0).ok()?)))
            .collect();
        Stage {
            beams,
            trick_presets,
            scenes,
            defaults: table.defaults(),
            table,
            groups: patch.groups().to_vec(),
            rig,
            palettes,
            roles: light_show::contract::bindings_from_contract(patch.bindings()),
            profile,
            positions,
            per_frame: None,
            music: None,
        }
    }

    /// What a set clip's content plays: its own palettes, or, holding none,
    /// the library scene it names (none when the library has no such
    /// scene: it plays nothing). `None` for content that isn't a set.
    #[must_use]
    pub fn set_of<'a>(&'a self, content: &'a lighting_item::ClipContent) -> Option<&'a lighting_item::Palettes> {
        match content {
            lighting_item::ClipContent::Preset {
                kind: lighting_item::PresetKind::Set,
                name,
                palettes,
            } if palettes.is_empty() => self.scenes.get(name),
            other => other.set(),
        }
    }

    /// `lighting` with each set that holds no palettes and names no
    /// library scene but a profile look played as that look (a look clip):
    /// a desk's scene entry may name either (#1149: a show's looks pressed
    /// from a desk play as its look clips did).
    #[must_use]
    pub fn looks_named(&self, mut lighting: lighting_item::LightingItem) -> lighting_item::LightingItem {
        for clip in lighting.clips.values_mut() {
            if let lighting_item::ClipContent::Preset {
                kind: lighting_item::PresetKind::Set,
                name,
                palettes,
            } = &clip.content
                && palettes.is_empty()
                && !self.scenes.contains_key(name)
                && self.profile.looks.contains_key(name)
            {
                clip.content = lighting_item::ClipContent::Look { look: name.clone() };
            }
        }
        lighting
    }

    /// The stage as the cue engine reads it, at the speeds given.
    #[must_use]
    pub fn show<'a>(&'a self, speeds: &'a SpeedMasters) -> Show<'a> {
        Show {
            groups: &self.groups,
            palettes: &self.palettes,
            rig: &self.rig,
            speeds,
            roles: &self.roles,
            library: &self.profile.effects,
            bundles: &self.profile.bundles,
            looks: &self.profile.looks,
            named_tricks: &self.profile.tricks,
            trick_presets: &self.trick_presets,
            ..Show::new(&self.groups, &self.rig)
        }
    }
}

/// A profile's named chains of tricks as trick presets of only their
/// tricks.
fn chains_as_presets(
    chains: &std::collections::BTreeMap<String, Vec<light_patch::tricks::Trick>>,
) -> std::collections::BTreeMap<String, light_show::library::TrickPreset> {
    chains
        .iter()
        .map(|(name, tricks)| {
            let preset = light_show::library::TrickPreset {
                tricks: tricks.clone(),
                ..light_show::library::TrickPreset::default()
            };
            (name.clone(), preset)
        })
        .collect()
}

/// The colour splits a profile file carries under its own `splits` key
/// (`Profile` doesn't read them); none for a file that's missing or
/// doesn't parse (old viz `venue.rs:815-843`).
fn profile_splits(raw: &str) -> Vec<light_colour::ColorSplit> {
    #[derive(Deserialize, Default)]
    struct Splits {
        #[serde(default)]
        splits: Vec<light_colour::ColorSplit>,
    }
    serde_json::from_str::<Splits>(raw).ok().unwrap_or_default().splits
}

/// Each focus role the venue binds, published under the profile's name
/// for it beside the venue's own point; an alias never overwrites, and a
/// binding naming a point the venue lacks adds nothing (old viz
/// `venue.rs:861-894`, `alias_focus`).
fn alias_focus(palettes: &mut Palettes, roles: &VenueProfile) {
    for (role, own_name) in &roles.focus {
        if palettes.focus.iter().any(|f| &f.name == role) {
            continue;
        }
        let Some(target) = palettes.focus.iter().find(|f| &f.name == own_name).map(|f| f.target) else {
            continue;
        };
        palettes.focus.push(light_colour::FocusPointPreset {
            name: role.clone(),
            target,
        });
    }
}

/// What a venue folder and a profile hold, as the project holds it: the
/// fixture types its fixtures are (resolved from their documents), the
/// patch (each fixture's type and the mode the room's spacing says, its
/// addresses, placement, label, gel and tags; the groups; the role
/// bindings), and the profile's playable part with the venue's palettes
/// (what [`Stage::from_venue`] merges) for the show to carry.
pub struct VenueProject {
    pub fixtures: FixtureLibrary,
    pub patch: patch::Patch,
    pub library: show::Library,
    /// Records a project can't hold yet: a lamp of a fixture patched lamp by
    /// lamp (`cell`), by channel.
    pub not_carried: Vec<ChanId>,
    /// Fixtures left out because no fixture type of `documents` is theirs
    /// (or none of its modes fits their footprint): channel, maker, model.
    pub unknown: Vec<(ChanId, String, String)>,
}

/// A venue folder and a profile, as a project's fixture types, patch (its
/// focus points the venue's palettes', its bindings the profile's roles
/// bound as the venue binds them) and show library.
///
/// # Errors
/// A file that's there and doesn't read.
pub fn venue_project(dir: &Path, profile: &Path, documents: &light_fixture::Library) -> Result<VenueProject, StageError> {
    let text = std::fs::read_to_string(profile).map_err(|why| StageError::Binding(format!("{}: {why}", profile.display())))?;
    venue_project_text(dir, &text, documents)
}

/// [`venue_project`] with the profile's text.
///
/// # Errors
/// A file that's there and doesn't read; the profile doesn't read.
pub fn venue_project_text(dir: &Path, profile_text: &str, documents: &light_fixture::Library) -> Result<VenueProject, StageError> {
    venue_project_read(dir, profile_text, documents, &light_show::show_file::read_file)
}

/// [`venue_project_text`] with the venue's files read through `read` (a
/// venue held in memory).
///
/// # Errors
/// As [`venue_project_text`]; `fixtures.json` missing.
pub fn venue_project_read(
    dir: &Path,
    profile_text: &str,
    documents: &light_fixture::Library,
    read: &light_show::show_file::ReadFile<'_>,
) -> Result<VenueProject, StageError> {
    #[derive(Deserialize)]
    struct Extra {
        #[serde(default)]
        label: String,
        #[serde(default)]
        gel: String,
        #[serde(default)]
        name: String,
        /// The mode it's patched in, where one was chosen
        /// (`patch.set_type` on a paired session); else from its model
        /// and the room it has on the wire.
        #[serde(default)]
        mode: String,
    }
    let records: Vec<VenueFixture> = read_json(read, &dir.join("fixtures.json"))?.ok_or_else(|| missing(&dir.join("fixtures.json")))?;
    let hung: Vec<Hung> = read_json(read, &dir.join("fixtures.json"))?.ok_or_else(|| missing(&dir.join("fixtures.json")))?;
    let extra: Vec<Extra> = read_json(read, &dir.join("fixtures.json"))?.ok_or_else(|| missing(&dir.join("fixtures.json")))?;
    let groups: Vec<GroupRecord> = read_json(read, &dir.join("groups.json"))?.unwrap_or_default();
    let stage = Stage::from_venue_read(dir, profile_text, documents, read)?;
    let gaps = dmx_encode::table::address_gaps(&records);
    let mut types: Vec<fixture::FixtureType> = Vec::new();
    let mut fixtures = Vec::new();
    let not_carried = Vec::new();
    let mut unknown = Vec::new();
    for (((record, hung), extra), gap) in records.iter().zip(&hung).zip(&extra).zip(gaps) {
        let (Some(chan), Some(address)) = (record.chan, record.address()) else {
            continue;
        };
        let (manufacturer, model) = if record.wired_as.is_empty() {
            (record.manufacturer.as_deref().unwrap_or(""), record.model.as_deref().unwrap_or(""))
        } else {
            ("", record.wired_as.as_str())
        };
        let chosen = |document: &light_fixture::FixtureType| document.modes.contains_key(&extra.mode).then_some(extra.mode.as_str());
        let Some(mode) = documents
            .find(manufacturer, model)
            .and_then(|document| Some((document, chosen(document).or_else(|| document.mode_for(model, gap))?)))
        else {
            unknown.push((chan, manufacturer.to_string(), model.to_string()));
            continue;
        };
        let (document, mode) = mode;
        let resolved = document.resolved();
        if !types.iter().any(|t| t.name == resolved.name) {
            types.push(resolved);
        }
        let mut addresses = vec![address];
        addresses.extend(record.mirrors.iter().copied());
        fixtures.push(patch::Patched {
            addresses,
            placement: hung
                .position
                .zip(hung.quat)
                .map(|(position, orientation)| Placement { position, orientation }),
            label: extra.label.clone(),
            gel: extra.gel.clone(),
            tags: hung.tags.clone(),
            cell: record.cell,
            ..patch::Patched::new(fixture::Fixture {
                chan,
                fixture_type: document.console_name.clone(),
                mode: mode.to_string(),
                name: extra.name.clone(),
            })
        });
    }
    let (library, _) = FixtureLibrary::from_types(types);
    let groups = groups.into_iter().map(|g| Group {
        name: g.label,
        chans: chans_of(&g.channels),
    });
    let focus = stage.palettes.focus.iter().map(|f| patch::FocusPoint {
        name: f.name.clone(),
        at: f.target,
    });
    let patch = patch::Patch::from_parts(
        dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        fixtures,
        groups,
        focus,
    )
    .set_bindings(&light_show::contract::bindings_to_contract(&stage.roles))
    .map_err(|why| StageError::Binding(why.to_string()))?;
    Ok(VenueProject {
        fixtures: library,
        patch,
        library: light_show::contract::library_to_contract(&stage.profile, Some(&stage.palettes)),
        not_carried,
        unknown,
    })
}

/// The speed masters a show starts with: `Tap` and `Song` at 120 (as old
/// Studio's playback seeded them); `Song` follows the tempo as it plays.
#[must_use]
pub fn default_speeds() -> SpeedMasters {
    let mut speeds = SpeedMasters::new();
    speeds.insert("Tap".to_string(), 120.0);
    speeds.insert("Song".to_string(), 120.0);
    speeds
}
