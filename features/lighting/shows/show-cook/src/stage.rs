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

fn read<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, StageError> {
    let shown = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|why| StageError::Read { path: shown.clone(), why })?;
    serde_json::from_str(&text).map_err(|why| StageError::Parse { path: shown, why })
}

/// A venue's `groups.json` entry: a label and channel ranges (`"1-48"`,
/// or a number).
#[derive(Debug, Deserialize)]
struct GroupRecord {
    label: String,
    #[serde(default)]
    channels: Vec<serde_json::Value>,
}

fn chans_of(entries: &[serde_json::Value]) -> Vec<ChanId> {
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
    /// A venue folder as old Studio's visualizer read it (`fixtures.json`,
    /// `groups.json`, `palettes.json`, the role bindings), with `profile`
    /// (an `.ig-profile`), its fixtures resolved through the fixture
    /// documents in `fixtures`.
    ///
    /// # Errors
    /// A file that's there and doesn't read.
    pub fn from_venue(dir: &Path, profile: &Path, fixtures: &light_fixture::Library) -> Result<Stage, StageError> {
        let records: Vec<VenueFixture> = read(&dir.join("fixtures.json"))?;
        let hung: Vec<Hung> = read(&dir.join("fixtures.json"))?;
        let groups: Vec<GroupRecord> = if dir.join("groups.json").is_file() { read(&dir.join("groups.json"))? } else { Vec::new() };
        let mut palettes: Palettes = if dir.join("palettes.json").is_file() { read(&dir.join("palettes.json"))? } else { Palettes::default() };
        let profile: Profile = Profile::load(profile).map_err(|why| StageError::Binding(why.to_string()))?;
        let roles = light_show::show_file::load_venue_binding(dir).map_err(|why| StageError::Binding(why.to_string()))?;
        for colour in profile.colors.iter().chain(&roles.colors) {
            if palettes.color(&colour.name).is_none() {
                palettes.colors.push(colour.clone());
            }
        }
        let rig = Rig::new(
            hung.into_iter()
                .filter_map(|f| {
                    Some(FixtureInfo {
                        chan: f.chan?,
                        placement: f.position.zip(f.quat).map(|(position, orientation)| Placement { position, orientation }),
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
            profile,
        })
    }

    /// The project's own: its patch and fixture types, its groups and
    /// placements, and `profile` for the effects cues name. No role
    /// bindings: the project holds none yet.
    #[must_use]
    pub fn from_project(patch: &patch::Patch, library: &FixtureLibrary, profile: Profile) -> Stage {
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
        let mut palettes = Palettes::default();
        palettes.colors.clone_from(&profile.colors);
        Stage {
            defaults: table.defaults(),
            table,
            groups: patch.groups().to_vec(),
            rig,
            palettes,
            roles: VenueProfile::default(),
            profile,
        }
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
            ..Show::new(&self.groups, &self.rig)
        }
    }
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
