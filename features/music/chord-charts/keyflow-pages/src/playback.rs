//! Hearing the chart: what's played ([`heard`]: the chart's MIDI item
//! voiced for the piano, on its song's tempo map, and the reference
//! recording it's played along with) and what plays it
//! ([`Playback`]: the app's piano on the sound card, made by its assembly).
//! The window asks; it never touches a device.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use chart_midi::band::Players;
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
    /// The mix between the piano and the reference: 0 the reference alone,
    /// 1 the piano alone, both full in the middle.
    fn mix(&self, piano: f32);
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

/// What's heard: the chart's MIDI item voiced for the piano, and the tempo
/// map its seconds are on.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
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
    /// The bass and drums playing along, on the item's own place
    /// (`chart_midi::band`); none: neither does.
    pub band: Option<Item>,
}

impl Heard {
    /// Whether a melody is played beside the chords.
    #[must_use]
    pub fn has_melody(&self) -> bool {
        midi_item::MidiItem::of(&self.item).is_some_and(|notes| notes.notes.values().any(|note| note.channel >= chart_midi::MELODY_CHANNEL))
    }

    /// This, heard from `chart`, with `players` playing along; as it is with
    /// neither, or while the chart's text doesn't read.
    #[must_use]
    pub fn joined_by(self, players: Players, chart: &OpenChart) -> Heard {
        if players == Players::default() {
            return self;
        }
        let text = chart
            .song
            .as_ref()
            .and_then(|song| song.chart.text.as_deref())
            .unwrap_or(&chart.text);
        let read = keyflow_lang::text::chart::read_chart(text).ok().zip(chart_apply::layout(text).ok());
        let band = read.map(|(chart, layout)| Item {
            data: chart_midi::band::band(&chart, &layout.bars, players).write_into(&self.item.data),
            ..self.item.clone()
        });
        Heard { band, ..self }
    }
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
    let project = &*project;
    let item = chart_editing::chart_item(project).ok_or("the chart has no MIDI to play")?;
    let notation = midi_item::MidiItem::of(item).ok_or("the chart's item isn't MIDI")?;
    let voiced = chart_midi::piano::piano(&notation);
    let folder = Path::new(&chart.from).parent().unwrap_or(Path::new(""));
    let references = match &chart.song {
        Some(song) => song_references(song, folder),
        None => media_reference(chart, folder).into_iter().collect(),
    };
    Ok(Heard {
        item: Item {
            data: voiced.write_into(&item.data),
            ..item.clone()
        },
        tempo: project.tempo.clone(),
        references,
        count_in: count_in(project),
        click: false,
        looped: None,
        band: None,
    })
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
    let mut item = audio.item(item::ItemId(u64::MAX - 1), track::TrackId(u64::MAX - 1), start.max(0.0), 3_600.0);
    item.offset = (-start).max(0.0);
    Some(Reference {
        item,
        file: resolved(&media, folder),
    })
}
