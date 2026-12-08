//! Preparing the project open now with the golden template (old Studio's
//! prepare on open): the song's chart laid over it first when it has one
//! (`chart-apply`, so the guide covers the charted sections), then
//! `golden-template`'s pure `prepare`, given the media's audio and fresh
//! ids; all its actions run as one step (one undo).
//!
//! The chart is the one `.kf` file beside the song (old Studio's
//! `engine-runtime/src/client/prepare.rs:11` `chart_beside`: "if there is
//! exactly one. Two would be a guess, and a wrong chart is worse than
//! none"): reading it is this assembly's, laying it the library's.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use audio_item::AudioItem;
use golden_template::{Golden, Heard, ItemAudio};
use item::{Item, ItemId, Items};
use media::{MediaStore, MediaStoreRef};
use project::ProjectState;

/// An item's audio from the media store: its whole source, and where in
/// it the item plays.
struct Media<'a> {
    media: &'a MediaStoreRef,
    items: &'a Items,
}

impl Heard for Media<'_> {
    fn item(&self, id: ItemId) -> Option<ItemAudio> {
        let item: &Item = self.items.get(id)?;
        let audio = AudioItem::from_data(&item.data)?;
        // Loaded already when the project plays it; loaded here if not.
        let decoded = self.media.audio(audio.source.clone()).or_else(|| {
            self.media.load(audio.source.clone()).ok()?;
            self.media.audio(audio.source.clone())
        })?;
        let channels = (0..decoded.channel_count()).map(|n| decoded.channel(n).to_vec()).collect();
        Some(ItemAudio {
            rate: decoded.info.rate,
            source: channels,
            offset: item.offset,
            length: item.length * item.rate,
        })
    }
}

/// What preparing did: how many actions it ran as one step, what became
/// of the song's chart, and what it found and couldn't carry.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PrepareReport {
    pub actions: usize,
    pub chart: ChartNote,
    pub notes: Vec<String>,
}

/// Where preparing finds the song's chart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ChartSource {
    /// None: the song is prepared as it is.
    #[default]
    None,
    /// The one `.kf` beside the file or session folder opened (`path`).
    Beside(PathBuf),
    /// This Keyflow text.
    Text(String),
}

/// How to prepare: the chart, and the guide's options.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrepareOptions {
    pub chart: ChartSource,
    /// Only the reference comparison asks for anything but the default
    /// (old Studio's early MIDI placement, `guide::Options::old_placement`,
    /// to match its renders).
    pub guide: guide::Options,
}

impl PrepareOptions {
    /// Prepared with the chart beside `opened` (a file, or a session
    /// folder), if there's one.
    pub fn beside(opened: &Path) -> PrepareOptions {
        PrepareOptions {
            chart: ChartSource::Beside(opened.to_path_buf()),
            ..PrepareOptions::default()
        }
    }
}

/// What became of the song's chart when it was prepared. As JSON
/// `{"chart": "applied", "file": ..., "sections": 2, ...}`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "chart", rename_all = "snake_case")]
pub enum ChartNote {
    /// No chart: none asked for, or no `.kf` beside the song.
    NoChart,
    /// More than one `.kf` beside the song: none laid.
    SeveralCharts { files: Vec<String> },
    /// Laid over the song before its guide; with the synced lyrics
    /// beside it, when there's one `.lrc` there (`lyrics`).
    Applied {
        file: Option<String>,
        sections: u32,
        bpm: f64,
        song_start: f64,
        #[serde(default)]
        lyrics: Option<String>,
    },
    /// The song keeps this chart already (laid when it was prepared
    /// before): not laid again, so its sections and tempo as edited since
    /// stand.
    AlreadyLaid { file: Option<String> },
    /// The chart didn't read, or read with no bars (Keyflow reads almost
    /// any text, so a file that isn't a chart reads as one with no bars):
    /// nothing of it laid, the song prepared as it is.
    NotApplied { file: Option<String>, why: String },
}

/// The one file with `extension` in `folder`, if there's exactly one (old
/// Studio's `only_with_extension`: two would be a guess).
fn only_one(folder: &Path, extension: &str) -> Result<Option<PathBuf>, Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)))
        .collect();
    found.sort();
    match found.len() {
        0 => Ok(None),
        1 => Ok(found.pop()),
        _ => Err(found),
    }
}

/// The chart `source` names: its text and the file it's from, or the note
/// saying why there's none.
fn chart_text(source: &ChartSource) -> Result<(String, Option<PathBuf>), ChartNote> {
    let opened = match source {
        ChartSource::None => return Err(ChartNote::NoChart),
        ChartSource::Text(text) => return Ok((text.clone(), None)),
        ChartSource::Beside(opened) => opened,
    };
    let folder = if opened.is_dir() {
        opened.as_path()
    } else {
        opened.parent().unwrap_or(Path::new("."))
    };
    match only_one(folder, "kf") {
        Ok(None) => Err(ChartNote::NoChart),
        Ok(Some(one)) => std::fs::read_to_string(&one)
            .map(|text| (text, Some(one.clone())))
            .map_err(|why| ChartNote::NotApplied {
                file: Some(one.display().to_string()),
                why: why.to_string(),
            }),
        Err(several) => Err(ChartNote::SeveralCharts {
            files: several.iter().map(|path| path.display().to_string()).collect(),
        }),
    }
}

/// The chart laid over `state`: its actions (none when there's no chart to
/// lay) and the note saying what became of it.
fn lay_chart(
    state: &ProjectState,
    source: &ChartSource,
    title: &str,
    fresh: &mut dyn FnMut() -> u64,
) -> (Vec<project::ProjectAction>, ChartNote) {
    let (text, file) = match chart_text(source) {
        Ok(found) => found,
        Err(note) => return (Vec::new(), note),
    };
    let shown = file.as_ref().map(|path| path.display().to_string());
    if state.chart.text.as_deref() == Some(text.as_str()) {
        return (Vec::new(), ChartNote::AlreadyLaid { file: shown });
    }
    let title = match (title.trim(), &file) {
        ("", Some(path)) => path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default(),
        (title, _) => title.to_string(),
    };
    // The synced lyrics beside the chart file, if there's one `.lrc` there
    // (old Studio's `prepare.rs:135` `lrc_beside`); one that can't be read
    // is left out, as two are.
    let lrc = file
        .as_deref()
        .and_then(Path::parent)
        .and_then(|folder| only_one(folder, "lrc").ok().flatten())
        .and_then(|path| std::fs::read_to_string(&path).ok().map(|text| (path, text)));
    match chart_apply::apply_with_lyrics(&text, lrc.as_ref().map(|(_, text)| text.as_str()), &title, state, fresh) {
        Ok(laid) => (
            laid.actions,
            ChartNote::Applied {
                file: shown,
                sections: laid.applied.sections,
                bpm: laid.applied.bpm,
                song_start: laid.applied.song_start,
                lyrics: lrc.map(|(path, _)| path.display().to_string()),
            },
        ),
        Err(why) => (
            Vec::new(),
            ChartNote::NotApplied {
                file: shown,
                why: why.to_string(),
            },
        ),
    }
}

/// New ids for what preparing adds: random, none already in the project.
fn fresh(state: &ProjectState) -> impl FnMut() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(std::process::id().into());
    let mut next = hasher.finish() >> 16;
    let used: BTreeSet<u64> = state
        .tracks
        .all()
        .iter()
        .map(|t| t.id.0)
        .chain(state.routing.sends().iter().map(|s| s.id.0))
        .chain(state.items.all().iter().map(|i| i.id.0))
        .chain(state.marks.regions().iter().map(|r| r.id.0))
        .chain(state.marks.markers().iter().map(|m| m.id.0))
        .collect();
    move || loop {
        next = next.wrapping_add(1);
        if !used.contains(&next) {
            return next;
        }
    }
}

/// What preparing takes: its actions, as one step; what became of the
/// chart; what it noted.
pub struct Prepared {
    pub actions: Vec<project::ProjectAction>,
    pub chart: ChartNote,
    pub notes: Vec<String>,
}

/// The actions preparing `state` takes: the chart laid over it (old
/// Studio's `prepare::steps`, `rebuild_from_chart` before the guide), then
/// the golden template's on the song as the chart leaves it. `title` is
/// the song's, for its region when the chart has no title.
pub fn actions(
    state: &ProjectState,
    golden: &Golden,
    media: &MediaStoreRef,
    options: &PrepareOptions,
    title: &str,
) -> Result<Prepared, golden_template::PrepareError> {
    let mut fresh = fresh(state);
    let (mut actions, chart) = lay_chart(state, &options.chart, title, &mut fresh);
    let charted = state.apply_all(&actions)?;
    let heard = Media {
        media,
        items: &charted.items,
    };
    let prepared = golden_template::prepare_with(&charted, golden, &heard, &mut fresh, options.guide)?;
    actions.extend(prepared.actions);
    Ok(Prepared {
        actions,
        chart,
        notes: prepared.notes,
    })
}

/// The guide's actions alone, for the song as it is now.
pub fn regenerate_guide(
    state: &ProjectState,
    golden: &Golden,
    media: &MediaStoreRef,
) -> Result<Vec<project::ProjectAction>, golden_template::PrepareError> {
    let heard = Media {
        media,
        items: &state.items,
    };
    let mut fresh = fresh(state);
    golden_template::guide::regenerate(state, &mut fresh, golden, &heard)
}
