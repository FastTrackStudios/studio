//! Building the golden fixture from its source: shared by `just golden`
//! (`examples/build.rs`, which writes it) and the test that the committed
//! fixture is what the importer makes today (`src/tests.rs`). Not part of
//! the library: it needs the old-session importer, a dev-dependency.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use project::{ProjectAction, ProjectState};
use rpp::{reapeaks::ReaPeaks, sessionpeaks};

pub mod chart;
pub mod harmony;
pub mod keys;
pub mod orchestra;
pub mod orchestra_session;
pub mod score;
pub mod tidy;

/// Where the owner's "Going Home" arrangement is read from by default
/// (`GOLDEN_GOING_HOME` names another): his own score, used with his leave.
pub const DEFAULT_GOING_HOME: &str = "/home/cody/Downloads/Orchestral Scores/GOING HOME - Dvorak New World Symphony 1.6 mxml.mxl";

/// The scores in the fixture: the public-domain passage, and his arrangement as kept (no lyrics).
pub const ODE_TO_JOY: &str = "scores/ode-to-joy.musicxml";
pub const FANFARE: &str = "scores/fanfare.musicxml";
pub const GOING_HOME: &str = "scores/going-home.musicxml";

/// `text` without its lyrics: every `<lyric>` element taken out whole.
pub fn without_lyrics(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("<lyric") {
        let tag_end = rest[at..].find('>').map_or(rest.len(), |end| at + end);
        // `<lyric>` or `<lyric ...>`, not `<lyrics...`: the next letter ends the name.
        let next = rest[at + "<lyric".len()..].chars().next();
        if !matches!(next, Some(' ' | '>' | '/' | '\n' | '\t')) {
            out.push_str(&rest[..at + 1]);
            rest = &rest[at + 1..];
            continue;
        }
        out.push_str(&rest[..at]);
        let self_closing = rest[..=tag_end.min(rest.len() - 1)].ends_with("/>");
        rest = if self_closing {
            &rest[tag_end + 1..]
        } else {
            rest[at..]
                .find("</lyric>")
                .map_or("", |close| &rest[at + close + "</lyric>".len()..])
        };
    }
    out.push_str(rest);
    out
}

/// Where the owner's machines keep the source (read only, never written).
pub const DEFAULT_SOURCE: &str =
    "/run/media/AudioHaven/Project/Crescendum-Rockstars-SESSIONS-2026-10-08/Crescendum/unbreakable/unbreakable.comped.session";

/// The source session: [`golden_session::SOURCE_ENV`], else [`DEFAULT_SOURCE`].
pub fn source() -> PathBuf {
    std::env::var_os(golden_session::SOURCE_ENV).map_or_else(|| PathBuf::from(DEFAULT_SOURCE), PathBuf::from)
}

/// The fixture as the importer makes it.
pub struct Built {
    /// The session text, uncompressed.
    pub text: String,
    /// Each played media file's peak file, by media id: its middle and coarse levels.
    pub peaks: BTreeMap<String, Vec<u8>>,
    /// The project, for a report.
    pub project: ProjectState,
    /// What the importer couldn't carry, counted by kind.
    pub not_carried: BTreeMap<String, usize>,
    /// The harmony the keys follow, as `fixture/harmony.txt` keeps it.
    pub harmony: String,
    /// Whether the harmony was read from the audio (else from the fixture).
    pub harmony_heard: bool,
    /// His "Going Home", without its lyrics, as `scores/going-home.musicxml` keeps it.
    pub going_home: String,
    /// Score parts the orchestra has no track for, by score.
    pub left_out: Vec<(String, Vec<String>)>,
}

/// Build the fixture from the old session at `source`, working in `scratch`.
///
/// The source is copied into `scratch` and opened there (old Studio's file
/// is a database, and opening one can write beside it); its media folder
/// is only read: each played file's own peak cache (REAPER's, or old
/// Studio's), which must be current.
///
/// # Errors
/// The source isn't there, doesn't open, or a played file has no current peaks.
pub fn rebuild(source: &Path, scratch: &Path) -> Result<Built, String> {
    let song = source.parent().ok_or("the source has no folder")?;
    let name = source.file_name().ok_or("the source has no name")?;
    let copy_folder = scratch.join(song.file_name().unwrap_or(name));
    std::fs::create_dir_all(&copy_folder).map_err(|why| format!("{}: {why}", copy_folder.display()))?;
    let copy = copy_folder.join(name);
    std::fs::copy(source, &copy).map_err(|why| format!("copying {}: {why}", source.display()))?;
    // Its write-ahead log, when it has one with something in it.
    for suffix in ["-wal", "-shm"] {
        let mut beside = source.as_os_str().to_owned();
        beside.push(suffix);
        let beside = PathBuf::from(beside);
        if std::fs::metadata(&beside).is_ok_and(|meta| meta.len() > 0) {
            let mut to = copy.as_os_str().to_owned();
            to.push(suffix);
            std::fs::copy(&beside, PathBuf::from(to)).map_err(|why| format!("copying {}: {why}", beside.display()))?;
        }
    }
    // Media ids come out relative to the copy's folder, which stands where
    // the song's does: `Media/…`, and `../set in stone/Media/…` for the
    // drums, tracked in the sibling song's folder.
    let opened = old_session::open(&copy, &copy_folder).map_err(|why| format!("opening {}: {why}", copy.display()))?;
    let band = ProjectState::default()
        .apply_all(&opened.actions)
        .map_err(|why| format!("building the project: {why}"))?;
    // The harmony: from the bass's audio where it is, else as kept.
    let (chords, harmony_heard) = match harmony::read(&band, song) {
        Ok(chords) => (chords, true),
        Err(why) => {
            let kept = golden_session::fixture_folder().join(harmony::FILE);
            let text = std::fs::read_to_string(&kept)
                .map_err(|read| format!("the harmony: the audio didn't read ({why}) and {}: {read}", kept.display()))?;
            (harmony::from_text(&text)?, false)
        }
    };
    let mut ids = Ids::after(&band);
    let mut added = keys::actions(&band, &chords, &mut ids);
    // The song's key: D minor (his guitar plan's), from its start.
    added.push(ProjectAction::SongKey(song_key::SongKeyAction::SetKeyChange {
        change: song_key::KeyChange {
            at: harmony::SONG.0,
            key: song_key::Key {
                root: 2,
                minor: true,
                sharps: false,
            },
        },
    }));
    let with_keys = band.apply_all(&added).map_err(|why| format!("adding the keys and synths: {why}"))?;
    // The orchestra: the public-domain passage, then his arrangement.
    let fixture = golden_session::fixture_folder();
    let fanfare = score::read(&fixture.join(FANFARE))?;
    let ode = score::read(&fixture.join(ODE_TO_JOY))?;
    let going_home_text = match std::env::var_os("GOLDEN_GOING_HOME").map_or_else(|| PathBuf::from(DEFAULT_GOING_HOME), PathBuf::from) {
        path if path.is_file() => without_lyrics(&score::file_text(&path)?),
        _ => std::fs::read_to_string(fixture.join(GOING_HOME))
            .map_err(|why| format!("Going Home: not at its source and {}: {why}", fixture.join(GOING_HOME).display()))?,
    };
    let going_home = score::parse(&going_home_text)?;
    let (mut orchestral, tracks) = orchestra::tracks(&mut ids);
    let mut marks = with_keys
        .marks
        .markers()
        .iter()
        .map(|m| m.id.0)
        .chain(with_keys.marks.regions().iter().map(|r| r.id.0))
        .max()
        .unwrap_or(0);
    let mut left_out = Vec::new();
    let mut at = harmony::SONG.1 + 2.0 * harmony::BAR;
    for (score, region, bars) in [
        (&fanfare, "Fanfare", 4),
        (&ode, "Ode to Joy (Beethoven, orchestrated here)", 8),
        (&going_home, "Going Home", 16),
    ] {
        let (actions, laid) = orchestra::lay(
            &orchestra::Placement {
                score,
                region,
                bars_per_item: bars,
                at,
            },
            &tracks,
            &mut ids,
            &mut marks,
        );
        orchestral.extend(actions);
        left_out.push((region.to_owned(), laid.left_out));
        at = laid.end + 2.0;
    }
    let with_orchestra = with_keys
        .apply_all(&orchestral)
        .map_err(|why| format!("adding the orchestra: {why}"))?;
    // As the owner lays it out: one guide, keys and synths after the
    // guitars, the orchestra after them, references and buses last; the
    // added tracks in the golden template's colours.
    let tidied = tidy::actions(&with_orchestra, &golden_template::golden());
    let tidy = with_orchestra
        .apply_all(&tidied)
        .map_err(|why| format!("tidying the session: {why}"))?;
    // The song's chart: its sections, the harmony's chords (his session has none).
    let project = tidy
        .apply_all(&[chart::action(&tidy, &chords)])
        .map_err(|why| format!("charting the song: {why}"))?;
    let mut not_carried = BTreeMap::new();
    for entry in &opened.not_carried {
        let what = serde_json_kind(&entry.what);
        *not_carried.entry(what).or_insert(0) += 1;
    }
    let text = session_text::to_text(&project);
    let mut peaks = BTreeMap::new();
    let mut stale = Vec::new();
    for id in golden_session::played_media(&project) {
        let file = song.join(&id);
        match sessionpeaks::read_any(&file).filter(|(_, cache)| sessionpeaks::is_current(cache, &file)) {
            Some((_, cache)) => {
                peaks.insert(id, coarse(&cache).to_bytes());
            }
            None => stale.push(file.display().to_string()),
        }
    }
    if !stale.is_empty() {
        return Err(format!(
            "{} played files have no current peaks (open the song in REAPER or old Studio once to build them):\n  {}",
            stale.len(),
            stale.join("\n  ")
        ));
    }
    Ok(Built {
        text,
        peaks,
        project,
        not_carried,
        harmony: harmony::to_text(&chords),
        harmony_heard,
        going_home: going_home_text,
        left_out,
    })
}

/// `cache` with only its middle and coarse levels (20 and 1 a second): the
/// fine one (300 a second) is fifteen times the rest and only a close zoom
/// draws from it. REAPER also writes sections after the ladder whose
/// divisor is negative (read as about 4.29e9 samples a peak): not mip
/// levels the arrangement draws, and most of a file's bytes; left out.
pub fn coarse(cache: &ReaPeaks) -> ReaPeaks {
    let fine = rpp::reapeaks::fine_spp(cache.samplerate) as u32;
    let ladder = [fine * 15, fine * 300];
    ReaPeaks {
        levels: cache
            .levels
            .iter()
            .filter(|level| ladder.contains(&level.samples_per_peak))
            .cloned()
            .collect(),
        ..cache.clone()
    }
}

/// The kind of a not-carried entry: its variant's name.
fn serde_json_kind(what: &old_session::What) -> String {
    format!("{what:?}").split([' ', '(', '{']).next().unwrap_or_default().to_owned()
}

/// New ids, above every one the import used.
pub struct Ids {
    track: u64,
    item: u64,
    block: u64,
}

impl Ids {
    pub fn after(project: &ProjectState) -> Ids {
        Ids {
            track: project.tracks.all().iter().map(|track| track.id.0).max().unwrap_or(0) + 1,
            item: project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1,
            // A block's id is the project's to number: unique across every chain.
            block: project
                .effects
                .chains()
                .iter()
                .flat_map(|owned| {
                    owned
                        .chain
                        .lanes
                        .iter()
                        .flat_map(|lane| lane.blocks.iter().filter_map(|block| block.id.parse::<u64>().ok()))
                })
                .max()
                .unwrap_or(0)
                + 1,
        }
    }

    pub fn track(&mut self) -> track::TrackId {
        self.track += 1;
        track::TrackId(self.track - 1)
    }

    pub fn item(&mut self) -> item::ItemId {
        self.item += 1;
        item::ItemId(self.item - 1)
    }

    pub fn block(&mut self) -> String {
        self.block += 1;
        (self.block - 1).to_string()
    }
}

/// A placeholder instrument: the built-in synth, shaped toward the
/// instrument a pack will play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patch {
    Piano,
    Pad,
    Arp,
    Flute,
    Oboe,
    Clarinet,
    Bassoon,
    Horns,
    Trumpet,
    Trombone,
    BassTrombone,
    Tuba,
    Timpani,
    Percussion,
    Harp,
    Violin1,
    Violin2,
    Viola,
    Cello,
    Contrabass,
}

impl Patch {
    /// The patch's name, as its block shows it.
    pub fn name(self) -> &'static str {
        match self {
            Patch::Piano => "Grand Piano",
            Patch::Pad => "Warm Pad",
            Patch::Arp => "Pluck Arp",
            Patch::Flute => "Flute",
            Patch::Oboe => "Oboe",
            Patch::Clarinet => "Clarinet",
            Patch::Bassoon => "Bassoon",
            Patch::Horns => "Horns",
            Patch::Trumpet => "Trumpet",
            Patch::Trombone => "Trombone",
            Patch::BassTrombone => "Bass Trombone",
            Patch::Tuba => "Tuba",
            Patch::Timpani => "Timpani",
            Patch::Percussion => "Orchestral Percussion",
            Patch::Harp => "Harp",
            Patch::Violin1 => "Violin 1",
            Patch::Violin2 => "Violin 2",
            Patch::Viola => "Viola",
            Patch::Cello => "Cello",
            Patch::Contrabass => "Contrabass",
        }
    }

    /// The synth's values for it (`synth::id`'s keys, in their own units).
    fn values(self) -> Vec<(&'static str, f64)> {
        use synth::id;
        match self {
            // A struck, decaying tone: fast attack, long decay, little sustain.
            Patch::Piano => vec![
                (id::AMP_ATTACK, 0.002),
                (id::AMP_DECAY, 1.8),
                (id::AMP_SUSTAIN, 0.15),
                (id::AMP_RELEASE, 0.5),
                (id::CUTOFF, 4_000.0),
                (id::RESONANCE, 0.1),
            ],
            // Slow in, slow out, dark.
            Patch::Pad => vec![
                (id::AMP_ATTACK, 0.6),
                (id::AMP_DECAY, 1.0),
                (id::AMP_SUSTAIN, 0.85),
                (id::AMP_RELEASE, 1.5),
                (id::CUTOFF, 1_800.0),
                (id::RESONANCE, 0.2),
            ],
            // Short and bright.
            Patch::Arp => vec![
                (id::AMP_ATTACK, 0.001),
                (id::AMP_DECAY, 0.18),
                (id::AMP_SUSTAIN, 0.0),
                (id::AMP_RELEASE, 0.12),
                (id::CUTOFF, 2_500.0),
                (id::RESONANCE, 0.45),
                (id::ENVELOPE_AMOUNT, 0.6),
            ],
            // Winds: breathed in, held, a soft top.
            Patch::Flute | Patch::Oboe | Patch::Clarinet | Patch::Bassoon => {
                let cutoff = match self {
                    Patch::Flute => 5_000.0,
                    Patch::Oboe => 3_500.0,
                    Patch::Clarinet => 2_400.0,
                    _ => 1_200.0,
                };
                vec![
                    (id::AMP_ATTACK, 0.04),
                    (id::AMP_DECAY, 0.3),
                    (id::AMP_SUSTAIN, 0.85),
                    (id::AMP_RELEASE, 0.15),
                    (id::CUTOFF, cutoff),
                    (id::VIBRATO_RATE, 5.0),
                    (id::VIBRATO_DEPTH, 0.1),
                ]
            }
            // Brass: the filter opening on each note.
            Patch::Horns | Patch::Trumpet | Patch::Trombone | Patch::BassTrombone | Patch::Tuba => {
                let cutoff = match self {
                    Patch::Trumpet => 3_000.0,
                    Patch::Horns => 1_400.0,
                    Patch::Trombone => 1_800.0,
                    _ => 900.0,
                };
                vec![
                    (id::AMP_ATTACK, 0.03),
                    (id::AMP_SUSTAIN, 0.9),
                    (id::AMP_RELEASE, 0.2),
                    (id::CUTOFF, cutoff),
                    (id::FILTER_ATTACK, 0.08),
                    (id::FILTER_SUSTAIN, 0.5),
                    (id::ENVELOPE_AMOUNT, 0.5),
                ]
            }
            // Struck: no sustain.
            Patch::Timpani | Patch::Percussion | Patch::Harp => {
                let decay = match self {
                    Patch::Timpani => 1.5,
                    Patch::Harp => 2.5,
                    _ => 0.4,
                };
                vec![
                    (id::AMP_ATTACK, 0.001),
                    (id::AMP_DECAY, decay),
                    (id::AMP_SUSTAIN, 0.0),
                    (id::AMP_RELEASE, decay / 2.0),
                    (id::CUTOFF, 2_000.0),
                ]
            }
            // Bowed: slow in, vibrato.
            Patch::Violin1 | Patch::Violin2 | Patch::Viola | Patch::Cello | Patch::Contrabass => {
                let cutoff = match self {
                    Patch::Violin1 | Patch::Violin2 => 4_500.0,
                    Patch::Viola => 3_000.0,
                    Patch::Cello => 2_000.0,
                    _ => 1_000.0,
                };
                vec![
                    (id::AMP_ATTACK, 0.12),
                    (id::AMP_SUSTAIN, 0.9),
                    (id::AMP_RELEASE, 0.35),
                    (id::CUTOFF, cutoff),
                    (id::VIBRATO_RATE, 5.5),
                    (id::VIBRATO_DEPTH, 0.15),
                ]
            }
        }
    }
}

/// What every placeholder's block is called after its patch: what to look
/// for when the real packs come (#831, #988, #996), and swap.
pub const AWAITING: &str = "(awaiting pack)";

/// `track`'s instrument: one lane, the built-in synth (`fts:synth`) with
/// `patch`'s values, named "<patch> (awaiting pack)". Swapping to a pack is
/// one chain replacement on the track: this block for the pack's.
pub fn placeholder_chain(track: track::TrackId, patch: Patch, block: String) -> ProjectAction {
    let block = signal::Block {
        name: format!("{} {AWAITING}", patch.name()),
        params: patch.values().into_iter().map(|(key, value)| (key.to_owned(), value)).collect(),
        ..signal::Block::new(block, signal::BlockKind::Signal("synth".into()))
    };
    let chain = signal::Chain::serial(patch.name(), vec![block]);
    ProjectAction::Effects(effect_chains::EffectsAction {
        owner: effect_chains::Owner::Track(track),
        action: signal::ChainAction::ReplaceChain { chain },
    })
}
