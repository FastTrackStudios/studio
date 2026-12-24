//! What the stage reads, and from where.
//!
//! The files are laid out as `lighting-data`'s `data/` folder is, under a
//! root the reader knows: in an org's Drive, `Studio/Lighting/`; for the
//! made-up library, `stage/data/` beside the page (`just web-stage` copies
//! it there).
//!
//! ```text
//! venues/<venue>/venue.ig-venue, fixtures.json, room.json, …, model/
//! profiles/<profile>.ig-profile
//! gdtf/index.json, gdtf/*.gdtf, gdtf/aliases.json   (index: the folder's .gdtf paths)
//! goldens/<show>.frames.zz                          (a recording)
//! ```
//!
//! A folder can't be listed over plain HTTP, so the fixture profiles are
//! named by `gdtf/index.json` (a JSON list of paths under `gdtf/`); a Drive
//! reader answers it by listing the folder.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;

use stage_3d::Venue;
use stage_3d::camera::Cameras;
use stage_3d::gdtf_geometry::GdtfLibrary;
use stage_3d::recording::Recording;
use stage_3d::venue::VenueFiles;

/// The venue Ignition's stage opens on: Room 138, the recital's.
pub const VENUE: &str = "room138-cbu";

/// The recording played while nothing else lights the rig: a show recorded
/// in Room 138 (`out-of-the-black`), its rate and universes.
pub const RECORDING: (&str, u32, &[u16]) = ("goldens/out-of-the-black.frames.zz", 40, &[1]);

/// One file's bytes, by its path under the root.
pub type ReadFuture = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>>>>;

/// Where the stage's files come from: a path under the root to its bytes.
#[derive(Clone)]
pub struct StageReader {
    read: Rc<dyn Fn(String) -> ReadFuture>,
    /// Where the venue's `model/` folder is served, as a URL the browser
    /// fetches the room's glTF from (Bevy's asset reader): `None`, the room
    /// is drawn from `room.json`'s boxes.
    pub model_base: Option<String>,
}

impl StageReader {
    /// A reader over `read`, the room's model served under `model_base`.
    pub fn new(read: impl Fn(String) -> ReadFuture + 'static, model_base: Option<String>) -> StageReader {
        StageReader {
            read: Rc::new(read),
            model_base,
        }
    }

    /// The file at `path` under the root.
    ///
    /// # Errors
    ///
    /// It isn't there or doesn't read (the reader's words).
    pub async fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        (self.read)(path.to_owned()).await
    }

    async fn text(&self, path: &str) -> Result<String, String> {
        String::from_utf8(self.read(path).await?).map_err(|why| format!("{path}: {why}"))
    }

    async fn optional(&self, path: &str) -> Option<String> {
        self.text(path).await.ok()
    }
}

impl PartialEq for StageReader {
    fn eq(&self, other: &StageReader) -> bool {
        Rc::ptr_eq(&self.read, &other.read) && self.model_base == other.model_base
    }
}

impl std::fmt::Debug for StageReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StageReader")
            .field("model_base", &self.model_base)
            .finish_non_exhaustive()
    }
}

/// The venue's own look (`venue.ig-venue`'s `look`), as `visualizer-3d` reads it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    pub haze: Option<f32>,
    pub exposure: Option<f32>,
    pub ambient: Option<f32>,
    pub output: Option<f32>,
}

/// Everything the stage starts from.
pub struct StageFiles {
    /// The venue's name, as the tab says it.
    pub name: String,
    pub venue: Venue,
    /// The fixture profiles; none, each fixture drawn from its category's mesh.
    pub gdtf: Option<GdtfLibrary>,
    pub cameras: Cameras,
    pub look: Look,
    /// The recording, if it read.
    pub recording: Option<Recording>,
    /// Where the room's model is served, when the venue has one.
    pub model: Option<String>,
    /// The venue's documents as read, by path (`venues/<venue>/fixtures.json`),
    /// and the profile's: what Ignition's engine reads the venue from.
    pub texts: std::collections::BTreeMap<String, String>,
    pub profile: Option<String>,
}

/// The venue `venue` and what it needs, read through `reader`.
///
/// # Errors
///
/// A required venue document doesn't read or parse (the words). Missing
/// profiles, cameras or recording are not errors: the stage draws without
/// them.
pub async fn load(reader: &StageReader, venue: &str) -> Result<StageFiles, String> {
    let dir = format!("venues/{venue}");
    let file = |name: &str| format!("{dir}/{name}");
    let manifest_text = reader.optional(&file("venue.ig-venue")).await;
    let manifest: serde_json::Value = manifest_text
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    let profile_name = manifest
        .get("profile")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("ignition")
        .to_ascii_lowercase();
    let files = VenueFiles {
        fixtures: reader.text(&file("fixtures.json")).await?,
        room: reader.text(&file("room.json")).await?,
        screens: reader.text(&file("screens.json")).await?,
        props: reader.text(&file("props.json")).await?,
        groups: reader.optional(&file("groups.json")).await,
        palettes: reader.optional(&file("palettes.json")).await,
        profile: reader.optional(&file("profile.json")).await,
        areas: reader.optional(&file("areas.json")).await,
        profile_document: reader.optional(&format!("profiles/{profile_name}.ig-profile")).await,
        dmx: manifest.get("dmx").cloned(),
        layer: None,
    };
    let mut built = Venue::from_files(&files).map_err(|why| format!("the venue {venue} doesn't read: {why}"))?;
    let mut texts = std::collections::BTreeMap::new();
    for (name, text) in [
        ("venue.ig-venue", manifest_text.as_ref()),
        ("fixtures.json", Some(&files.fixtures)),
        ("groups.json", files.groups.as_ref()),
        ("palettes.json", files.palettes.as_ref()),
        ("profile.json", files.profile.as_ref()),
        ("areas.json", files.areas.as_ref()),
    ] {
        if let Some(text) = text {
            texts.insert(file(name), text.clone());
        }
    }
    let profile = files.profile_document.clone();
    let mut model = None;
    if let Some(raw) = reader.optional(&file("environment.json")).await {
        match stage_3d::environment::Environment::from_json(&raw) {
            Ok(mut environment) => {
                if let Some(edits) = reader.optional(&file("environment.edits.json")).await {
                    let _ = environment.apply_edits(&edits);
                }
                model = reader.model_base.as_ref().map(|base| format!("{base}/{dir}/model"));
                environment.dir = model.clone().map(PathBuf::from);
                built.environment = Some(environment);
            }
            Err(why) => tracing::warn!(venue, %why, "stage-web: the environment doesn't read; the room is drawn from its boxes"),
        }
    }
    let (min, max) = built.bounds();
    let cameras = reader
        .optional(&file("cameras.json"))
        .await
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| Cameras::builtin(min, max));
    let gdtf = profiles(reader).await;
    let recording = match reader
        .read(RECORDING.0)
        .await
        .and_then(|packed| Recording::from_packed(&packed, RECORDING.1, RECORDING.2))
    {
        Ok(recording) => Some(recording),
        Err(why) => {
            tracing::warn!(%why, "stage-web: no recording");
            None
        }
    };
    let name = manifest.get("name").and_then(serde_json::Value::as_str).unwrap_or(venue).to_owned();
    Ok(StageFiles {
        name,
        venue: built,
        gdtf,
        cameras,
        look: look(&manifest),
        recording,
        model,
        texts,
        profile,
    })
}

/// The fixture profiles `gdtf/index.json` names, fetched together.
async fn profiles(reader: &StageReader) -> Option<GdtfLibrary> {
    let index: Vec<String> = match reader.text("gdtf/index.json").await.map(|raw| serde_json::from_str(&raw)) {
        Ok(Ok(index)) => index,
        _ => {
            tracing::warn!("stage-web: no gdtf/index.json; each fixture draws from its category's mesh");
            return None;
        }
    };
    let reads = index.iter().filter(|name| name.ends_with(".gdtf")).map(|name| async move {
        let path = format!("gdtf/{name}");
        reader.read(&path).await.map(|bytes| (PathBuf::from(format!("/{path}")), bytes))
    });
    let files: Vec<(PathBuf, Vec<u8>)> = join_all(reads).await.into_iter().filter_map(Result::ok).collect();
    let aliases = reader.optional("gdtf/aliases.json").await;
    let library = GdtfLibrary::from_archives(files, aliases.as_deref());
    (!library.is_empty()).then_some(library)
}

/// Every future, run together, their outputs in order.
async fn join_all<F: Future>(futures: impl Iterator<Item = F>) -> Vec<F::Output> {
    futures_util::future::join_all(futures).await
}

fn look(manifest: &serde_json::Value) -> Look {
    let number = |key: &str| {
        #[expect(clippy::cast_possible_truncation, reason = "a look's dials are small")]
        manifest
            .get("look")
            .and_then(|look| look.get(key))
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32)
    };
    Look {
        haze: number("haze"),
        exposure: number("exposure"),
        ambient: number("ambient"),
        output: number("output"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The checkout's lighting data as a reader, the way the page's
    /// made-up library serves it.
    fn checkout() -> StageReader {
        let root = lighting_data::root().join("data");
        StageReader::new(
            move |path: String| {
                let root = root.clone();
                Box::pin(async move {
                    if path == "gdtf/index.json" {
                        let mut names: Vec<String> = std::fs::read_dir(root.join("gdtf"))
                            .map_err(|why| why.to_string())?
                            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                            .filter(|name| name.ends_with(".gdtf"))
                            .collect();
                        names.sort();
                        return Ok(serde_json::to_vec(&names).unwrap_or_default());
                    }
                    std::fs::read(root.join(&path)).map_err(|why| format!("{path}: {why}"))
                })
            },
            Some("/stage/data".to_owned()),
        )
    }

    #[test]
    fn room_138_reads_with_its_profiles_model_and_recording() {
        let files = pollster::block_on(load(&checkout(), VENUE)).expect("the venue reads");
        assert_eq!(files.name, "Room 138 - CBU");
        assert!(!files.venue.fixtures.is_empty());
        assert!(
            files.gdtf.as_ref().is_some_and(|gdtf| !gdtf.is_empty()),
            "the profiles read from memory"
        );
        assert_eq!(files.model.as_deref(), Some("/stage/data/venues/room138-cbu/model"));
        assert!(files.recording.as_ref().is_some_and(|recording| recording.frames() > 0));
        assert_eq!(files.look.haze, Some(0.35));
    }

    #[test]
    fn a_missing_venue_is_refused_by_name() {
        let refused = pollster::block_on(load(&checkout(), "nowhere")).err().unwrap_or_default();
        assert!(refused.contains("fixtures.json"), "{refused}");
    }
}
