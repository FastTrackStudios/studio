//! Hearing the song: what's played ([`heard`]: the project itself, its own
//! tracks and its chart on a piano beside them, and how it's practised) and
//! what plays it ([`Playback`]: Session's engine, made by the app).
//! The window asks; it never touches a device.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use chart_playback::Plays;

use item::Item;
use project::ProjectState;
use tempo_map::TempoMap;

use crate::chart::OpenChart;

/// What Keyflow plays through. The app's assembly makes one (the piano on
/// the sound card); a window with none is silent.
pub trait Playback {
    /// Play `heard` from now on (the chart changed): the notes under the
    /// playhead carry on.
    fn follow(&self, heard: &Heard);
    /// Play from `seconds` on the song's timeline.
    fn play(&self, seconds: f64);
    fn stop(&self);
    /// Where the playhead is, seconds, while it plays; none when stopped.
    fn position(&self) -> Option<f64>;
    /// Why nothing will be heard, if so (no piano, no sound card), said in
    /// the status line.
    fn silent(&self) -> Option<String>;
    /// How loud the chart's piano is beside the song's own tracks: 1 as it
    /// is, 0 silent.
    fn level(&self, piano: f32);
    /// `pitches` (MIDI numbers) heard together for a moment, about half a
    /// second, in place of what was struck last: a note just written, a chord
    /// pressed. The playhead stays where it is, and while the chart plays
    /// nothing comes of it.
    fn strike(&self, pitches: &[u8]) {
        let _ = pitches;
    }
}

/// A recording played along with the chart: an audio item on the song's
/// timeline and the file it plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub item: Item,
    pub file: PathBuf,
}

/// A [`Playback`] handed to the window: equal to itself only.
#[derive(Clone)]
pub struct Player(pub Rc<dyn Playback>);

impl PartialEq for Player {
    fn eq(&self, other: &Player) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What's heard: the song, its chart on a piano beside its own tracks, and
/// how it's practised. Every time in it is the song's own, in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// The song as it's played. A chart alone is a song of its chart, made
    /// in memory, with the recording it names.
    pub song: Arc<ProjectState>,
    /// The folder the song's media is under.
    pub folder: PathBuf,
    /// Where the song ends.
    pub ends: f64,
    /// How fast it's played: 1 is the song's own tempo.
    pub speed: f64,
    /// What of the chart the piano plays.
    pub plays: Plays,
    /// The chart's MIDI, voiced for the piano (a browser's, until it plays
    /// the song itself).
    pub item: Item,
    pub tempo: TempoMap,
    /// The song's reference recordings (a session's reference tracks, a
    /// chart's `\media`), each on the timeline.
    pub references: Vec<Reference>,
    /// The count-in, clicked on its beats: from and to, seconds.
    pub count_in: Option<(f64, f64)>,
    /// A click on every beat of the song, not only the count-in's.
    pub click: bool,
    /// What is played round and round: from and to, seconds.
    pub looped: Option<(f64, f64)>,
}

impl Heard {
    /// Whether a melody is played beside the chords.
    #[must_use]
    pub fn has_melody(&self) -> bool {
        midi_item::MidiItem::of(&self.item).is_some_and(|notes| notes.notes.values().any(|note| note.channel >= chart_midi::MELODY_CHANNEL))
    }

    /// A song with nothing in it: what a chart that says nothing yet plays.
    #[must_use]
    pub fn nothing() -> Heard {
        Heard {
            song: Arc::default(),
            folder: PathBuf::new(),
            ends: 0.0,
            speed: 1.0,
            plays: Plays::All,
            item: midi_item::MidiItem::new().item(item::ItemId(0), track::TrackId(0), 0.0, 0.0),
            tempo: tempo_map::TempoMap::default(),
            references: Vec::new(),
            count_in: None,
            click: false,
            looped: None,
        }
    }

    /// Whether anything but the chart plays: the piano has something to be
    /// level with.
    #[must_use]
    pub fn has_tracks(&self) -> bool {
        self.song.items.all().iter().any(|item| item.kind == audio_item::KIND)
    }
}

/// How long the last chord rings on, seconds.
const RINGS: f64 = 1.5;

/// Whether `at` is past the last bar of `page` that plays, its sound too.
#[must_use]
pub fn is_over(page: &chart::ChartPage, at: f64) -> bool {
    let end = page.bars().flat_map(|bar| &bar.plays).map(|(_, end)| *end).fold(0.0_f64, f64::max);
    end > 0.0 && at > end + RINGS
}

/// The song `chart` is of: its session's, else the chart laid out as one,
/// as Session lays a chart over a new song.
///
/// # Errors
///
/// The text doesn't read.
pub fn song_of(chart: &OpenChart) -> Result<Cow<'_, ProjectState>, String> {
    if let Some(song) = &chart.song {
        return Ok(Cow::Borrowed(song));
    }
    let mut next = 1_u64;
    let applied = chart_apply::apply(&chart.text, &chart.title, &ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .map_err(|why| why.to_string())?;
    ProjectState::default()
        .apply_all(&applied.actions)
        .map(Cow::Owned)
        .map_err(|why| why.to_string())
}

/// What `chart` sounds like: a song's chart item, else the chart laid out
/// as a song (as Session lays a chart over a new song), its MIDI voiced
/// for the piano (`chart_midi::piano`).
///
/// # Errors
///
/// The text doesn't read, or it has no chords to play.
pub fn heard(chart: &OpenChart) -> Result<Heard, String> {
    let project = song_of(chart)?;
    let folder = Path::new(&chart.from).parent().unwrap_or(Path::new("")).to_owned();
    let empty = || midi_item::MidiItem::new().item(item::ItemId(0), track::TrackId(0), 0.0, project.end());
    let chart_item = match chart_editing::chart_item(&project) {
        Some(item) => Cow::Borrowed(item),
        // A song whose chart isn't written yet plays all the same.
        None if project.items.all().iter().any(|item| item.kind == audio_item::KIND) => Cow::Owned(empty()),
        None => return Err("the chart has no MIDI to play".to_owned()),
    };
    let item = &*chart_item;
    let notation = midi_item::MidiItem::of(item).ok_or("the chart's item isn't MIDI")?;
    let voiced = chart_midi::piano::piano(&notation);
    let (song, ends, references) = match &chart.song {
        Some(song) => ((**song).clone(), song.end(), song_references(song, &folder)),
        None => {
            let recording = media_reference(chart, &folder);
            let song = with_recording(&project, recording.as_ref());
            // The recording may run on after its chart.
            (song, item.end(), recording.into_iter().collect())
        }
    };
    let project = &*project;
    Ok(Heard {
        song: Arc::new(song),
        folder,
        ends,
        speed: 1.0,
        plays: Plays::All,
        item: Item {
            data: voiced.write_into(&item.data),
            ..item.clone()
        },
        tempo: project.tempo.clone(),
        references,
        count_in: count_in(project),
        click: false,
        looped: None,
    })
}

/// `song`, a chart's own, with the recording it names on a track of its own.
fn with_recording(song: &ProjectState, recording: Option<&Reference>) -> ProjectState {
    let Some(recording) = recording else { return song.clone() };
    let track = recording.item.track;
    let made: [project::ProjectAction; 2] = [
        track::TrackAction::AddTrack {
            track: track::Track::new(track, "Reference"),
        }
        .into(),
        item::ItemAction::AddItem {
            item: recording.item.clone(),
        }
        .into(),
    ];
    song.apply_all(&made).unwrap_or_else(|_| song.clone())
}

/// Where `song` counts in: from its count-in mark (its start, with none)
/// to where the song starts. `None`: nothing before the song.
fn count_in(song: &ProjectState) -> Option<(f64, f64)> {
    let at = |name: &str| {
        song.marks
            .markers()
            .iter()
            .find(|mark| mark.name.trim().eq_ignore_ascii_case(name))
            .map(|mark| mark.at)
    };
    let (from, to) = (at(chart_apply::COUNT_IN).unwrap_or(0.0), at(chart_apply::SONG_START)?);
    (to > from).then_some((from, to))
}

/// `path` as a file: itself when absolute, else under `folder`.
fn resolved(path: &str, folder: &Path) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() { path.to_owned() } else { folder.join(path) }
}

/// A song's reference recordings: the audio items on its reference tracks
/// (`Reference`, tagged `+G:REFERENCE`), their media under the session's
/// folder.
fn song_references(song: &ProjectState, folder: &Path) -> Vec<Reference> {
    song_base::reference_tracks(&song.tracks)
        .into_iter()
        .flat_map(|track| song.items.on(track))
        .filter(|item| !item.muted)
        .filter_map(|item| {
            let audio = audio_item::AudioItem::from_data(&item.data)?;
            Some(Reference {
                item: item.clone(),
                file: resolved(&audio.source.0, folder),
            })
        })
        .collect()
}

/// The id of a chart's recording and of its track: far from those the chart
/// is laid out with, and one a JSON number holds.
const RECORDING: u64 = 1 << 52;

/// A chart's own recording (`\media = "song.mp3"`, beside the chart),
/// placed so its `\downbeat` (seconds into it) is bar 1: as long as an
/// hour, the player cutting it to the recording's own length.
fn media_reference(chart: &OpenChart, folder: &Path) -> Option<Reference> {
    let parsed = keyflow_lang::text::chart::read_chart(&chart.text).ok()?;
    let media = parsed.settings.media.clone()?;
    let downbeat = parsed.settings.downbeat.unwrap_or(0.0);
    let bar_one = chart.page().ok()?.bars().next()?.plays.first()?.0;
    let start = bar_one - downbeat;
    let audio = audio_item::AudioItem::new(media.clone());
    let mut item = audio.item(item::ItemId(RECORDING), track::TrackId(RECORDING), start.max(0.0), 3_600.0);
    item.offset = (-start).max(0.0);
    Some(Reference {
        item,
        file: resolved(&media, folder),
    })
}
