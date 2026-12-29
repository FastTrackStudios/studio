//! What the Media Bay shows and what each gesture sends, as plain values:
//! the files the session uses ([`uses`]), a row per file with what a scan
//! found of it ([`rows`]), sorted ([`sort`]) and filtered ([`filtered`]),
//! and the actions a press, a replacement and a removal ask for.

use std::collections::BTreeMap;

use actions::Action;
use item::{ItemAction, ItemId, Items};
use media::{Availability, MediaId, MediaInfo};
use project::ProjectState;
use timeline::{Pick, TimelineAction};
use track::TrackId;

/// What kind of media a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Audio,
    Video,
    Midi,
    Other,
}

impl Kind {
    /// What its column says.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Kind::Audio => "Audio",
            Kind::Video => "Video",
            Kind::Midi => "MIDI",
            Kind::Other => "Other",
        }
    }

    /// The kind a file's name says it is, by its extension.
    #[must_use]
    pub fn of_path(path: &str) -> Kind {
        let extension = path
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .unwrap_or_default();
        match extension.as_str() {
            "wav" | "wave" | "aif" | "aiff" | "flac" | "mp3" | "m4a" | "ogg" | "opus" | "caf" | "w64" | "rf64" => Kind::Audio,
            "mp4" | "mov" | "m4v" | "mkv" | "webm" | "avi" | "mxf" => Kind::Video,
            "mid" | "midi" => Kind::Midi,
            _ => Kind::Other,
        }
    }

    /// The kind of an item's media: its own kind's, else its file's.
    fn of_item(kind: &str, path: &str) -> Kind {
        match kind {
            "audio" => Kind::Audio,
            "video" => Kind::Video,
            "midi" => Kind::Midi,
            _ => Kind::of_path(path),
        }
    }
}

/// Where a file is used: the items playing it (as their own source or a
/// take's), and their tracks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub kind: Option<Kind>,
    pub items: Vec<ItemId>,
    pub tracks: Vec<TrackId>,
    /// Audio items playing it as their own source: what a replacement
    /// changes.
    pub audio: bool,
}

/// Every file the session's items play, by its id (`Media/Kick.wav`): an
/// item's own `source`, and each of its takes', and the guides stretched
/// ones keep their phase with.
#[must_use]
pub fn uses(project: &ProjectState) -> BTreeMap<String, Usage> {
    let mut uses: BTreeMap<String, Usage> = BTreeMap::new();
    for item in project.items.all() {
        let own = source_of(&item.data);
        let files = audio_item::sources([item]).filter(|path| !path.is_empty()).map(str::to_owned);
        for path in files {
            let usage = uses.entry(path.clone()).or_default();
            usage.kind.get_or_insert(Kind::of_item(&item.kind, &path));
            if !usage.items.contains(&item.id) {
                usage.items.push(item.id);
            }
            if !usage.tracks.contains(&item.track) {
                usage.tracks.push(item.track);
            }
            usage.audio |= item.kind == audio_item::KIND && own.as_deref() == Some(path.as_str());
        }
    }
    uses
}

/// The `source` field of an item's data, if it names one.
fn source_of(data: &item::KindData) -> Option<String> {
    match data.get(audio_item::SOURCE)? {
        item::KindValue::Text(path) if !path.is_empty() => Some(path.clone()),
        _ => None,
    }
}

/// What a look at one file found: whether it's here, its header, its size.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub availability: Availability,
    /// From its header (a WAV's); none for a file that isn't here or that
    /// can't be read without decoding.
    pub info: Option<Header>,
    /// Bytes on disk; none for a file that isn't here.
    pub size: Option<u64>,
}

/// What a file's header says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Header {
    pub seconds: f64,
    pub channels: u16,
    pub rate: u32,
}

impl From<MediaInfo> for Header {
    fn from(info: MediaInfo) -> Header {
        Header {
            seconds: info.frames as f64 / f64::from(info.rate.max(1)),
            channels: info.channels,
            rate: info.source_rate,
        }
    }
}

/// What a scan of the session's media found: every used file's facts, and
/// the files in its media folders nothing uses. None until the first scan
/// is done.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scan {
    pub files: BTreeMap<String, Facts>,
    pub unused: BTreeMap<String, Facts>,
    /// Whether a scan has been done.
    pub done: bool,
}

/// Whether a file is here, as a row says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum State {
    /// Not looked at yet.
    Checking,
    Online,
    /// Its file isn't here; its proxy plays.
    Proxy,
    Offline,
}

impl State {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            State::Checking => "Checking",
            State::Online => "Online",
            State::Proxy => "Proxy",
            State::Offline => "Offline",
        }
    }
}

/// One file, as a row of the bay.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRow {
    /// Its id, the path the session names it by.
    pub id: String,
    /// Its file name, and the folder it's in.
    pub name: String,
    pub folder: String,
    pub kind: Kind,
    pub header: Option<Header>,
    pub size: Option<u64>,
    pub state: State,
    /// The items playing it, and their tracks; none for a file nothing uses.
    pub items: Vec<ItemId>,
    pub tracks: Vec<TrackId>,
    /// Audio items play it: it can be replaced.
    pub relinkable: bool,
}

impl MediaRow {
    #[must_use]
    pub fn used(&self) -> bool {
        !self.items.is_empty()
    }
}

/// Every file the session uses, then those of its media folders it
/// doesn't, with what `scan` found of each.
#[must_use]
pub fn rows(project: &ProjectState, scan: &Scan) -> Vec<MediaRow> {
    let row = |id: &str, facts: Option<&Facts>, usage: Usage| {
        let (folder, name) = id.rsplit_once('/').map_or((String::new(), id.to_owned()), |(folder, name)| {
            (folder.to_owned(), name.to_owned())
        });
        MediaRow {
            id: id.to_owned(),
            name,
            folder,
            kind: usage.kind.unwrap_or_else(|| Kind::of_path(id)),
            header: facts.and_then(|facts| facts.info),
            size: facts.and_then(|facts| facts.size),
            state: facts.map_or(State::Checking, |facts| match facts.availability {
                Availability::Here => State::Online,
                Availability::Proxy { .. } => State::Proxy,
                Availability::Offline => State::Offline,
            }),
            items: usage.items,
            tracks: usage.tracks,
            relinkable: usage.audio,
        }
    };
    let used = uses(project);
    let mut rows: Vec<MediaRow> = used.iter().map(|(id, usage)| row(id, scan.files.get(id), usage.clone())).collect();
    rows.extend(
        scan.unused
            .iter()
            .filter(|(id, _)| !used.contains_key(*id))
            .map(|(id, facts)| row(id, Some(facts), Usage::default())),
    );
    rows
}

/// The folder most of `rows`' files are in: not said on each of them.
#[must_use]
pub fn usual_folder(rows: &[MediaRow]) -> String {
    let mut held: BTreeMap<&str, usize> = BTreeMap::new();
    for row in rows {
        *held.entry(&row.folder).or_default() += 1;
    }
    held.into_iter()
        .max_by_key(|(_, files)| *files)
        .map_or_else(String::new, |(folder, _)| folder.to_owned())
}

/// Where a file is, beside its name: nothing for one in the `usual`
/// folder, else the end of its path.
#[must_use]
pub fn place(folder: &str, usual: &str) -> String {
    if folder == usual {
        return String::new();
    }
    let parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        [.., above, last] if parts.len() > 2 => format!("…/{above}/{last}"),
        _ => folder.to_owned(),
    }
}

/// What a row can be sorted by: its columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Column {
    Name,
    Kind,
    Length,
    Channels,
    Rate,
    Size,
    Uses,
    State,
}

impl Column {
    pub const ALL: [Column; 8] = [
        Column::Name,
        Column::Kind,
        Column::Length,
        Column::Channels,
        Column::Rate,
        Column::Size,
        Column::Uses,
        Column::State,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Kind => "Kind",
            Column::Length => "Length",
            Column::Channels => "Ch",
            Column::Rate => "Rate",
            Column::Size => "Size",
            Column::Uses => "Used",
            Column::State => "State",
        }
    }
}

/// `rows` in order of `column`, rising or falling, then by name; a row
/// with no value there (a length not known yet) last either way.
pub fn sort(rows: &mut [MediaRow], column: Column, rising: bool) {
    use std::cmp::Ordering;
    let number = |row: &MediaRow| -> Option<f64> {
        match column {
            Column::Length => row.header.map(|header| header.seconds),
            Column::Channels => row.header.map(|header| f64::from(header.channels)),
            Column::Rate => row.header.map(|header| f64::from(header.rate)),
            Column::Size => row.size.map(|size| size as f64),
            Column::Name | Column::Kind | Column::Uses | Column::State => Some(0.0),
        }
    };
    let way = |order: Ordering| if rising { order } else { order.reverse() };
    rows.sort_by(|a, b| {
        let order = match (number(a), number(b)) {
            (Some(_), None) => return Ordering::Less,
            (None, Some(_)) => return Ordering::Greater,
            (None, None) => Ordering::Equal,
            (Some(x), Some(y)) => match column {
                Column::Name => way(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                Column::Kind => way(a.kind.cmp(&b.kind)),
                Column::Uses => way(a.items.len().cmp(&b.items.len())),
                Column::State => way(a.state.cmp(&b.state)),
                Column::Length | Column::Channels | Column::Rate | Column::Size => way(x.total_cmp(&y)),
            },
        };
        order
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Which rows the bay shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Show {
    All,
    Audio,
    Video,
    Midi,
    /// Files in the media folders nothing uses.
    Unused,
    /// Files the session uses that aren't here.
    Offline,
}

impl Show {
    pub const ALL: [Show; 6] = [Show::All, Show::Audio, Show::Video, Show::Midi, Show::Unused, Show::Offline];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Show::All => "All",
            Show::Audio => "Audio",
            Show::Video => "Video",
            Show::Midi => "MIDI",
            Show::Unused => "Unused",
            Show::Offline => "Offline",
        }
    }

    fn keeps(self, row: &MediaRow) -> bool {
        match self {
            Show::All => true,
            Show::Audio => row.kind == Kind::Audio,
            Show::Video => row.kind == Kind::Video,
            Show::Midi => row.kind == Kind::Midi,
            Show::Unused => !row.used(),
            Show::Offline => row.used() && row.state == State::Offline,
        }
    }
}

/// The rows `show` keeps whose path holds `text`, ignoring case.
#[must_use]
pub fn filtered(rows: &[MediaRow], text: &str, show: Show) -> Vec<MediaRow> {
    let text = text.trim().to_lowercase();
    rows.iter()
        .filter(|row| show.keeps(row) && (text.is_empty() || row.id.to_lowercase().contains(&text)))
        .cloned()
        .collect()
}

/// The items playing `row`'s file, selected (and nothing else). Nothing
/// for a file nothing uses.
#[must_use]
pub fn select_items(row: &MediaRow) -> Option<Action> {
    row.used().then(|| {
        TimelineAction::SelectItems {
            items: row.items.clone(),
            how: Pick::Only,
        }
        .into()
    })
}

/// Every audio item of `items` playing `from` plays `to` instead: one step,
/// undone as one. It's another recording, so the old one's tuned notes go.
/// Nothing when no audio item plays it, or `to` is `from`.
#[must_use]
pub fn replace(items: &Items, from: &MediaRow, to: &str) -> Vec<Action> {
    if !from.relinkable || to.is_empty() || to == from.id {
        return Vec::new();
    }
    let (from, to) = (MediaId(from.id.clone()), MediaId(to.to_owned()));
    audio_item::replaced(items, &from, &to).into_iter().map(Into::into).collect()
}

/// The items playing `row`'s file taken out of the session: one step,
/// undone as one. The file stays on disk.
#[must_use]
pub fn remove_from_project(row: &MediaRow) -> Vec<Action> {
    row.items.iter().map(|id| ItemAction::RemoveItem { id: *id }.into()).collect()
}

/// The path `row`'s file has once renamed `name`, in its own folder,
/// keeping its extension when `name` gives none. None for an empty name,
/// one with a folder in it, or the name it has.
#[must_use]
pub fn renamed(row: &MediaRow, name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return None;
    }
    let extension = row.name.rsplit_once('.').map(|(_, extension)| extension);
    let name = match (name.rsplit_once('.'), extension) {
        (Some(_), _) | (None, None) => name.to_owned(),
        (None, Some(extension)) => format!("{name}.{extension}"),
    };
    let path = if row.folder.is_empty() {
        name
    } else {
        format!("{}/{name}", row.folder)
    };
    (path != row.id).then_some(path)
}

/// `seconds` as a clock: `3:25.4`, `1:02:03`.
#[must_use]
pub fn clock(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let (whole, tenth) = (tenths / 10, tenths % 10);
    let (hours, minutes, secs) = (whole / 3600, whole / 60 % 60, whole % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}.{tenth}")
    }
}

/// `bytes` as a person reads a size: `210 MB`, `1.4 GB`.
#[must_use]
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// A rate as a person reads it: `48 kHz`, `44.1 kHz`.
#[must_use]
pub fn rate(hz: u32) -> String {
    if hz.is_multiple_of(1000) {
        format!("{} kHz", hz / 1000)
    } else {
        format!("{:.1} kHz", f64::from(hz) / 1000.0)
    }
}
