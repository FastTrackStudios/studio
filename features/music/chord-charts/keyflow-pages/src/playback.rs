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
        let notes = chart_editing::chart_item(&self.song).and_then(midi_item::MidiItem::of);
        notes.is_some_and(|notes| notes.notes.values().any(|note| note.channel >= chart_midi::MELODY_CHANNEL))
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
/// as a song (as Session lays a chart over a new song).
///
/// # Errors
///
/// The text doesn't read, or it has no chords to play.
pub fn heard(chart: &OpenChart) -> Result<Heard, String> {
    let project = song_of(chart)?;
    let folder = Path::new(&chart.from).parent().unwrap_or(Path::new("")).to_owned();
    let (song, ends) = match (&chart.song, chart_editing::chart_item(&project)) {
        // A song whose chart isn't written yet plays all the same.
        (Some(song), Some(_)) => ((**song).clone(), song.end()),
        (Some(song), None) if song.items.all().iter().any(|item| item.kind == audio_item::KIND) => ((**song).clone(), song.end()),
        // The recording may run on after its chart.
        (None, Some(item)) => (with_recording(&project, recording(chart)), item.end()),
        (_, None) => return Err("the chart has no MIDI to play".to_owned()),
    };
    Ok(Heard {
        song: Arc::new(song),
        folder,
        ends,
        speed: 1.0,
        plays: Plays::All,
        count_in: count_in(&project),
        click: false,
        looped: None,
    })
}

/// `song`, a chart's own, with the recording it names on a track of its own.
fn with_recording(song: &ProjectState, recording: Option<Item>) -> ProjectState {
    let Some(recording) = recording else { return song.clone() };
    let track = recording.track;
    let made: [project::ProjectAction; 2] = [
        track::TrackAction::AddTrack {
            track: track::Track::new(track, "Reference"),
        }
        .into(),
        item::ItemAction::AddItem { item: recording }.into(),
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

/// The id of a chart's recording and of its track: far from those the chart
/// is laid out with, and one a JSON number holds.
const RECORDING: u64 = 1 << 52;

/// A chart's own recording (`\media = "song.mp3"`, beside the chart),
/// placed so its `\downbeat` (seconds into it) is bar 1: as long as an
/// hour, the player cutting it to the recording's own length.
fn recording(chart: &OpenChart) -> Option<Item> {
    let parsed = keyflow_lang::text::chart::read_chart(&chart.text).ok()?;
    let media = parsed.settings.media.clone()?;
    let downbeat = parsed.settings.downbeat.unwrap_or(0.0);
    let bar_one = chart.page().ok()?.bars().next()?.plays.first()?.0;
    let start = bar_one - downbeat;
    let audio = audio_item::AudioItem::new(media);
    let mut item = audio.item(item::ItemId(RECORDING), track::TrackId(RECORDING), start.max(0.0), 3_600.0);
    item.offset = (-start).max(0.0);
    Some(item)
}
