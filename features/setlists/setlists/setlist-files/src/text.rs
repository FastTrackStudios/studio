//! Songs, setlists and series as text: Styx, like a session's `.session`.
//! One field a line, in a fixed order, what's at its default left out,
//! ids written in the text, a `version` line first. Reading refuses with
//! the line and column of what's wrong.

use std::fmt::Write as _;

use setlist::{Date, Details, Entry, EntryId, Hearing, ItemKind, Kind, Piece, SeriesId, Series, Setlist, SetlistId, TimeOfDay, Transition};
use song::{Arrangement, RelativePath, Song, SongId};
use song_key::Key;
use styx_tree::{Payload, ScalarKind, Span, Value};

/// The format's version: the number on the `version` line.
pub const VERSION: u32 = 1;

/// Why text was refused, and where.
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
    #[error("it's version {found} of the format; this build reads version {VERSION}")]
    Version { found: String },
    #[error("there's no field called `{name}` here")]
    UnknownField { name: String },
    #[error("`{field}` is missing")]
    Missing { field: &'static str },
    #[error("expected {what}, found `{found}`")]
    Expected { what: &'static str, found: String },
    #[error("there are two entries numbered {id}")]
    Repeated { id: u64 },
    #[error("{why}")]
    Refused { why: String },
}

// ── writing ─────────────────────────────────────────────────────────────

/// Text, bare when it can be (letters, digits, `_ . - : +`, `#` only
/// first), quoted otherwise: `session-text`'s rule.
fn text(value: &str) -> String {
    let bare = !value.is_empty()
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "_.-:+#".contains(c))
        && !value[1..].contains('#')
        && !matches!(value, "true" | "false")
        // A bare number would read back as one: fine for text fields, but
        // keep what looks like a number quoted so a title "1999" stays text.
        && value.parse::<f64>().is_err();
    if bare { value.into() } else { quoted(value) }
}

fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32); // writing to a String never fails
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The shortest decimal that reads back as exactly `value`.
fn number(value: f64) -> String {
    let shown = format!("{value}");
    if shown == "-0" { "0".into() } else { shown }
}

fn colour(value: u32) -> String {
    format!("#{value:06x}")
}

fn date(value: Date) -> String {
    format!("{:04}-{:02}-{:02}", value.year, value.month, value.day)
}

fn time(value: TimeOfDay) -> String {
    format!("{:02}:{:02}", value.hour, value.minute)
}

/// `E`, `F#m`, `Bb`; `"G sharps"` when a natural root is spelled with
/// sharps (what the key's moves are spelled with).
fn key(value: Key) -> String {
    let mut out = String::from(value.root_name());
    if value.minor {
        out.push('m');
    }
    let natural = !out.contains(['#', 'b']);
    if natural && value.sharps {
        quoted(&format!("{out} sharps"))
    } else {
        out
    }
}

fn kind(value: Kind) -> &'static str {
    match value {
        Kind::Service => "service",
        Kind::Rehearsal => "rehearsal",
        Kind::Show => "show",
        Kind::Record => "record",
        Kind::Template => "template",
    }
}

fn item(value: ItemKind) -> &'static str {
    match value {
        ItemKind::Break => "break",
        ItemKind::Reading => "reading",
        ItemKind::Announcement => "announcement",
        ItemKind::Prayer => "prayer",
        ItemKind::Video => "video",
        ItemKind::Other => "other",
    }
}

const WEEKDAYS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

fn line(out: &mut String, name: &str, value: &str) {
    let _ = writeln!(out, "{name} {value}"); // writing to a String never fails
}

fn list(values: &[String]) -> String {
    format!("({})", values.join(" "))
}

/// A song's file. Every field is written or, at its default, left out.
pub fn song_to_text(song: &Song) -> String {
    let Song {
        id,
        title,
        artist,
        writers,
        ccli,
        session,
        arrangements,
        key: song_key,
        tempo,
        length,
        tags,
        energy,
        colour: song_colour,
        notes,
        chart,
    } = song;
    let mut out = format!("// A song: Studio reads and writes it. Paths are from this file's folder.\nversion {VERSION}\n");
    line(&mut out, "id", &text(&id.0));
    line(&mut out, "title", &quoted(title));
    if let Some(artist) = artist {
        line(&mut out, "artist", &quoted(artist));
    }
    if !writers.is_empty() {
        line(&mut out, "writers", &list(&writers.iter().map(|w| quoted(w)).collect::<Vec<_>>()));
    }
    if let Some(ccli) = ccli {
        line(&mut out, "ccli", &quoted(ccli));
    }
    match session {
        Some(session) => line(&mut out, "session", &quoted(session.as_str())),
        None => line(&mut out, "session", "@none"),
    }
    if !arrangements.is_empty() {
        let shown: Vec<String> = arrangements
            .iter()
            .map(|Arrangement { name, session }| format!("{{name {}, session {}}}", quoted(name), quoted(session.as_str())))
            .collect();
        out.push_str("arrangements (\n");
        for one in shown {
            let _ = writeln!(out, "    {one}");
        }
        out.push_str(")\n");
    }
    if let Some(value) = song_key {
        line(&mut out, "key", &key(*value));
    }
    if let Some(bpm) = tempo {
        line(&mut out, "tempo", &number(*bpm));
    }
    if let Some(seconds) = length {
        line(&mut out, "length", &number(*seconds));
    }
    if !tags.is_empty() {
        line(&mut out, "tags", &list(&tags.iter().map(|t| quoted(t)).collect::<Vec<_>>()));
    }
    if *energy != 0 {
        line(&mut out, "energy", &energy.to_string());
    }
    if let Some(value) = song_colour {
        line(&mut out, "colour", &colour(*value));
    }
    if let Some(chart) = chart {
        line(&mut out, "chart", &quoted(chart.as_str()));
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
    }
    out
}

/// A setlist's file.
pub fn setlist_to_text(setlist: &Setlist) -> String {
    let Setlist { id, name, details, entries } = setlist;
    let Details {
        kind: set_kind,
        date: set_date,
        starts,
        call,
        venue,
        notes,
        size,
        colour: set_colour,
        series,
        from,
        hear,
    } = details;
    let mut out = format!("// A setlist: Studio reads and writes it. Songs are named by their id.\nversion {VERSION}\n");
    line(&mut out, "id", &text(&id.0));
    line(&mut out, "name", &quoted(name));
    if *set_kind != Kind::default() {
        line(&mut out, "kind", kind(*set_kind));
    }
    if let Some(value) = set_date {
        line(&mut out, "date", &date(*value));
    }
    if let Some(value) = starts {
        line(&mut out, "starts", &time(*value));
    }
    if let Some(value) = call {
        line(&mut out, "call", &time(*value));
    }
    if !venue.is_empty() {
        line(&mut out, "venue", &quoted(venue));
    }
    if *size != 0 {
        line(&mut out, "size", &size.to_string());
    }
    if let Some(value) = set_colour {
        line(&mut out, "colour", &colour(*value));
    }
    if let Some(value) = series {
        line(&mut out, "series", &text(&value.0));
    }
    if let Some(value) = from {
        line(&mut out, "from", &text(&value.0));
    }
    if *hear == Hearing::Reference {
        line(&mut out, "hear", "reference");
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
    }
    out.push_str("entries (\n");
    for entry in entries {
        let _ = writeln!(out, "    {}", entry_text(entry));
    }
    out.push_str(")\n");
    out
}

fn entry_text(entry: &Entry) -> String {
    let Entry {
        id,
        piece,
        notes,
        colour: entry_colour,
        transition,
    } = entry;
    let mut fields = vec![format!("id {}", id.0)];
    match piece {
        Piece::Song {
            song,
            title,
            arrangement,
            key: entry_key,
            tempo,
            part,
        } => {
            fields.push(format!("song {}", text(&song.0)));
            if !title.is_empty() {
                fields.push(format!("title {}", quoted(title)));
            }
            if let Some(name) = arrangement {
                fields.push(format!("arrangement {}", quoted(name)));
            }
            if let Some(value) = entry_key {
                fields.push(format!("key {}", key(*value)));
            }
            if let Some(bpm) = tempo {
                fields.push(format!("tempo {}", number(*bpm)));
            }
            if let Some(part) = part {
                fields.push(format!("from {}", number(part.start)));
                fields.push(format!("to {}", number(part.end)));
            }
        }
        Piece::Section { name } => fields.push(format!("section {}", quoted(name))),
        Piece::Item { item: kind, title, length } => {
            fields.push(format!("item {}", item(*kind)));
            fields.push(format!("title {}", quoted(title)));
            if let Some(seconds) = length {
                fields.push(format!("length {}", number(*seconds)));
            }
        }
    }
    if *transition == Transition::Segue {
        fields.push("transition segue".into());
    }
    if let Some(value) = entry_colour {
        fields.push(format!("colour {}", colour(*value)));
    }
    if !notes.is_empty() {
        fields.push(format!("notes {}", quoted(notes)));
    }
    format!("{{{}}}", fields.join(", "))
}

/// A series' file.
pub fn series_to_text(series: &Series) -> String {
    let Series {
        id,
        name,
        days,
        size,
        room,
        starts,
        call,
        colour: series_colour,
    } = series;
    let mut out = format!("// A recurring event: its meetings are setlists.\nversion {VERSION}\n");
    line(&mut out, "id", &text(&id.0));
    line(&mut out, "name", &quoted(name));
    let days: Vec<String> = days.iter().map(|day| WEEKDAYS[usize::from(*day) % 7].to_string()).collect();
    line(&mut out, "days", &list(&days));
    if *size != 0 {
        line(&mut out, "size", &size.to_string());
    }
    if !room.is_empty() {
        line(&mut out, "room", &quoted(room));
    }
    if let Some(value) = starts {
        line(&mut out, "starts", &time(*value));
    }
    if let Some(value) = call {
        line(&mut out, "call", &time(*value));
    }
    if let Some(value) = series_colour {
        line(&mut out, "colour", &colour(*value));
    }
    out
}

// ── reading ─────────────────────────────────────────────────────────────

type Result<T> = std::result::Result<T, TextError>;

struct Reader<'t> {
    text: &'t str,
}

/// A block's fields, each taken once.
struct Fields<'v> {
    entries: Vec<(&'v str, Option<Span>, &'v Value, bool)>,
    span: Option<Span>,
}

impl<'v> Fields<'v> {
    fn take(&mut self, name: &str) -> Option<&'v Value> {
        let entry = self.entries.iter_mut().find(|(field, _, _, used)| *field == name && !*used)?;
        entry.3 = true;
        Some(entry.2)
    }
}

fn shown(value: &Value) -> String {
    match (&value.tag, &value.payload) {
        (_, Some(Payload::Scalar(scalar))) => scalar.text.clone(),
        (Some(tag), _) => format!("@{}", tag.name),
        (None, Some(Payload::Sequence(_))) => "a list".into(),
        (None, Some(Payload::Object(_))) => "a block".into(),
        (None, None) => "nothing".into(),
    }
}

impl<'t> Reader<'t> {
    fn error(&self, span: Option<Span>, problem: Problem) -> TextError {
        let at = span.map_or(0, |span| span.start as usize).min(self.text.len());
        let before = &self.text[..at];
        let line = before.matches('\n').count() as u32 + 1;
        let column = before.rsplit('\n').next().map_or(0, |last| last.chars().count()) as u32 + 1;
        TextError { line, column, problem }
    }

    fn expected(&self, value: &Value, what: &'static str) -> TextError {
        self.error(value.span, Problem::Expected { what, found: shown(value) })
    }

    fn refused(&self, value: &Value, why: impl ToString) -> TextError {
        self.error(value.span, Problem::Refused { why: why.to_string() })
    }

    fn scalar<'v>(&self, value: &'v Value, what: &'static str) -> Result<(&'v str, ScalarKind)> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Scalar(scalar))) => Ok((scalar.text.as_str(), scalar.kind)),
            _ => Err(self.expected(value, what)),
        }
    }

    fn text(&self, value: &Value) -> Result<String> {
        Ok(self.scalar(value, "text")?.0.to_string())
    }

    fn number(&self, value: &Value, what: &'static str) -> Result<f64> {
        let (text, kind) = self.scalar(value, what)?;
        match kind {
            ScalarKind::Bare => text.parse().map_err(|_| self.expected(value, what)),
            ScalarKind::Quoted | ScalarKind::Raw | ScalarKind::Heredoc => Err(self.expected(value, what)),
        }
    }

    fn whole<T: TryFrom<u64>>(&self, value: &Value, what: &'static str) -> Result<T> {
        let (text, _) = self.scalar(value, what)?;
        text.parse::<u64>()
            .ok()
            .and_then(|n| T::try_from(n).ok())
            .ok_or_else(|| self.expected(value, what))
    }

    fn path(&self, value: &Value) -> Result<RelativePath> {
        RelativePath::new(&self.text(value)?).map_err(|why| self.refused(value, why))
    }

    fn colour(&self, value: &Value) -> Result<u32> {
        let (text, _) = self.scalar(value, "a colour (#rrggbb)")?;
        text.strip_prefix('#')
            .filter(|hex| hex.len() == 6)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .ok_or_else(|| self.expected(value, "a colour (#rrggbb)"))
    }

    fn date(&self, value: &Value) -> Result<Date> {
        const WHAT: &str = "a date (2026-12-06)";
        let (text, _) = self.scalar(value, WHAT)?;
        let mut parts = text.split('-');
        let parsed = (|| {
            let date = Date {
                year: parts.next()?.parse().ok()?,
                month: parts.next()?.parse().ok()?,
                day: parts.next()?.parse().ok()?,
            };
            (parts.next().is_none() && date.is_valid()).then_some(date)
        })();
        parsed.ok_or_else(|| self.expected(value, WHAT))
    }

    fn time(&self, value: &Value) -> Result<TimeOfDay> {
        const WHAT: &str = "a time of day (10:30)";
        let (text, _) = self.scalar(value, WHAT)?;
        text.split_once(':')
            .and_then(|(hour, minute)| {
                let time = TimeOfDay {
                    hour: hour.parse().ok()?,
                    minute: minute.parse().ok()?,
                };
                time.is_valid().then_some(time)
            })
            .ok_or_else(|| self.expected(value, WHAT))
    }

    fn key(&self, value: &Value) -> Result<Key> {
        const WHAT: &str = "a key (E, F#m, Bb)";
        let (text, _) = self.scalar(value, WHAT)?;
        let (name, sharps_spelled) = match text.strip_suffix(" sharps") {
            Some(name) => (name, true),
            None => (text, false),
        };
        let (name, minor) = match name.strip_suffix('m') {
            Some(root) => (root, true),
            None => (name, false),
        };
        let (root, sharps) = Key::parse_root(name).ok_or_else(|| self.expected(value, WHAT))?;
        Ok(Key {
            root,
            minor,
            sharps: sharps || sharps_spelled,
        })
    }

    fn texts(&self, value: &Value) -> Result<Vec<String>> {
        self.sequence(value, "a list ( … )")?.iter().map(|one| self.text(one)).collect()
    }

    fn sequence<'v>(&self, value: &'v Value, what: &'static str) -> Result<&'v [Value]> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Sequence(sequence))) => Ok(&sequence.items),
            _ => Err(self.expected(value, what)),
        }
    }

    fn fields<'v>(&self, value: &'v Value, what: &'static str) -> Result<Fields<'v>> {
        match &value.payload {
            Some(Payload::Object(object)) if value.tag.is_none() => {
                let mut entries = Vec::new();
                for entry in &object.entries {
                    let name = self.scalar(&entry.key, "a field name")?.0;
                    entries.push((name, entry.key.span, &entry.value, false));
                }
                Ok(Fields { entries, span: value.span })
            }
            _ => Err(self.expected(value, what)),
        }
    }

    fn required<'v>(&self, fields: &mut Fields<'v>, name: &'static str) -> Result<&'v Value> {
        fields
            .take(name)
            .ok_or_else(|| self.error(fields.span, Problem::Missing { field: name }))
    }

    fn finish(&self, fields: Fields<'_>) -> Result<()> {
        match fields.entries.iter().find(|(.., used)| !used) {
            Some((name, at, ..)) => Err(self.error(*at, Problem::UnknownField { name: name.to_string() })),
            None => Ok(()),
        }
    }
}

/// Parse `text` and hand its top-level fields, version checked, to `read`.
fn parse<T>(text: &str, read: impl FnOnce(&Reader<'_>, &mut Fields<'_>) -> Result<T>) -> Result<T> {
    let reader = Reader { text };
    let root = styx_tree::parse(text).map_err(|why| {
        let span = match &why {
            styx_tree::BuildError::Parse(_, span) => Some(*span),
            styx_tree::BuildError::UnexpectedEvent(_) | styx_tree::BuildError::UnclosedStructure | styx_tree::BuildError::EmptyDocument => {
                Some(Span {
                    start: text.len() as u32,
                    end: text.len() as u32,
                })
            }
        };
        reader.error(span, Problem::Syntax { why: why.to_string() })
    })?;
    let mut fields = reader.fields(&root, "a file of fields")?;
    let version = reader.required(&mut fields, "version")?;
    if reader.text(version)? != VERSION.to_string() {
        return Err(reader.error(version.span, Problem::Version { found: shown(version) }));
    }
    let out = read(&reader, &mut fields)?;
    reader.finish(fields)?;
    Ok(out)
}

/// A song from its file's text.
pub fn song_from_text(text: &str) -> Result<Song> {
    parse(text, |reader, fields| {
        let id_value = reader.required(fields, "id")?;
        let id = SongId(reader.text(id_value)?);
        let title = reader.text(reader.required(fields, "title")?)?;
        let mut song = Song::titled(&title);
        song.id = id;
        song.artist = fields.take("artist").map(|v| reader.text(v)).transpose()?;
        if let Some(v) = fields.take("writers") {
            song.writers = reader.texts(v)?;
        }
        song.ccli = fields.take("ccli").map(|v| reader.text(v)).transpose()?;
        let session = reader.required(fields, "session")?;
        song.session = match &session.tag {
            Some(tag) if tag.name == "none" && session.payload.is_none() => None,
            _ => Some(reader.path(session)?),
        };
        if let Some(v) = fields.take("arrangements") {
            for one in reader.sequence(v, "a list of arrangements ({name Live, session Live})")? {
                let mut arrangement = reader.fields(one, "an arrangement ({name Live, session Live})")?;
                let name = reader.text(reader.required(&mut arrangement, "name")?)?;
                let session = reader.path(reader.required(&mut arrangement, "session")?)?;
                reader.finish(arrangement)?;
                song.arrangements.push(Arrangement { name, session });
            }
        }
        song.key = fields.take("key").map(|v| reader.key(v)).transpose()?;
        song.tempo = fields.take("tempo").map(|v| reader.number(v, "a tempo in BPM")).transpose()?;
        song.length = fields.take("length").map(|v| reader.number(v, "a length in seconds")).transpose()?;
        if let Some(v) = fields.take("tags") {
            song.tags = reader.texts(v)?;
        }
        if let Some(v) = fields.take("energy") {
            song.energy = reader.whole(v, "an energy (1 to 5)")?;
        }
        song.colour = fields.take("colour").map(|v| reader.colour(v)).transpose()?;
        song.chart = fields.take("chart").map(|v| reader.path(v)).transpose()?;
        if let Some(v) = fields.take("notes") {
            song.notes = reader.text(v)?;
        }
        song.check().map_err(|why| reader.refused(id_value, why))?;
        Ok(song)
    })
}

/// A setlist from its file's text.
pub fn setlist_from_text(text: &str) -> Result<Setlist> {
    parse(text, |reader, fields| {
        let id_value = reader.required(fields, "id")?;
        let id = SetlistId(reader.text(id_value)?);
        let name = reader.text(reader.required(fields, "name")?)?;
        let mut details = Details::default();
        if let Some(v) = fields.take("kind") {
            details.kind = match reader.scalar(v, "a kind")?.0 {
                "service" => Kind::Service,
                "rehearsal" => Kind::Rehearsal,
                "show" => Kind::Show,
                "record" => Kind::Record,
                "template" => Kind::Template,
                _ => return Err(reader.expected(v, "a kind (service, rehearsal, show, record, template)")),
            };
        }
        details.date = fields.take("date").map(|v| reader.date(v)).transpose()?;
        details.starts = fields.take("starts").map(|v| reader.time(v)).transpose()?;
        details.call = fields.take("call").map(|v| reader.time(v)).transpose()?;
        if let Some(v) = fields.take("venue") {
            details.venue = reader.text(v)?;
        }
        if let Some(v) = fields.take("size") {
            details.size = reader.whole(v, "a number of songs")?;
        }
        details.colour = fields.take("colour").map(|v| reader.colour(v)).transpose()?;
        details.series = fields.take("series").map(|v| reader.text(v).map(SeriesId)).transpose()?;
        details.from = fields.take("from").map(|v| reader.text(v).map(SetlistId)).transpose()?;
        if let Some(v) = fields.take("hear") {
            details.hear = match reader.scalar(v, "how it's heard")?.0 {
                "stems" => Hearing::Stems,
                "reference" => Hearing::Reference,
                _ => return Err(reader.expected(v, "how it's heard (stems, reference)")),
            };
        }
        if let Some(v) = fields.take("notes") {
            details.notes = reader.text(v)?;
        }
        let mut entries: Vec<Entry> = Vec::new();
        if let Some(v) = fields.take("entries") {
            for one in reader.sequence(v, "a list of entries")? {
                let entry = read_entry(reader, one)?;
                if entries.iter().any(|e| e.id == entry.id) {
                    return Err(reader.error(one.span, Problem::Repeated { id: entry.id.0 }));
                }
                entries.push(entry);
            }
        }
        let setlist = Setlist { id, name, details, entries };
        setlist.check().map_err(|why| reader.refused(id_value, why))?;
        Ok(setlist)
    })
}

fn read_entry(reader: &Reader<'_>, value: &Value) -> Result<Entry> {
    const WHAT: &str = "an entry ({id 1, song know-me} or {id 2, section \"Act II\"} or {id 3, item break, title Break})";
    let mut fields = reader.fields(value, WHAT)?;
    let id = EntryId(reader.whole(reader.required(&mut fields, "id")?, "an entry's number")?);
    let piece = if let Some(song) = fields.take("song") {
        Piece::Song {
            song: SongId(reader.text(song)?),
            title: fields.take("title").map(|v| reader.text(v)).transpose()?.unwrap_or_default(),
            arrangement: fields.take("arrangement").map(|v| reader.text(v)).transpose()?,
            key: fields.take("key").map(|v| reader.key(v)).transpose()?,
            tempo: fields.take("tempo").map(|v| reader.number(v, "a tempo in BPM")).transpose()?,
            part: match (fields.take("from"), fields.take("to")) {
                (None, None) => None,
                (Some(from), Some(to)) => {
                    let part = setlist::Part { start: reader.number(from, "where its part starts, seconds")?, end: reader.number(to, "where its part ends, seconds")? };
                    if !part.is_valid() {
                        return Err(reader.expected(to, "a part's end after its start (seconds, from 0)"));
                    }
                    Some(part)
                }
                (Some(only), None) | (None, Some(only)) => return Err(reader.expected(only, "a part as both `from` and `to`")),
            },
        }
    } else if let Some(section) = fields.take("section") {
        Piece::Section { name: reader.text(section)? }
    } else if let Some(kind) = fields.take("item") {
        let item = match reader.scalar(kind, "a kind of item")?.0 {
            "break" => ItemKind::Break,
            "reading" => ItemKind::Reading,
            "announcement" => ItemKind::Announcement,
            "prayer" => ItemKind::Prayer,
            "video" => ItemKind::Video,
            "other" => ItemKind::Other,
            _ => return Err(reader.expected(kind, "a kind of item (break, reading, announcement, prayer, video, other)")),
        };
        Piece::Item {
            item,
            title: reader.text(reader.required(&mut fields, "title")?)?,
            length: fields.take("length").map(|v| reader.number(v, "a length in seconds")).transpose()?,
        }
    } else {
        return Err(reader.expected(value, WHAT));
    };
    let transition = match fields.take("transition") {
        None => Transition::Stop,
        Some(v) => match reader.scalar(v, "a transition")?.0 {
            "stop" => Transition::Stop,
            "segue" => Transition::Segue,
            _ => return Err(reader.expected(v, "a transition (stop or segue)")),
        },
    };
    let colour = fields.take("colour").map(|v| reader.colour(v)).transpose()?;
    let notes = fields.take("notes").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
    reader.finish(fields)?;
    Ok(Entry {
        id,
        piece,
        notes,
        colour,
        transition,
    })
}

/// A series from its file's text.
pub fn series_from_text(text: &str) -> Result<Series> {
    parse(text, |reader, fields| {
        let id_value = reader.required(fields, "id")?;
        let id = SeriesId(reader.text(id_value)?);
        let name = reader.text(reader.required(fields, "name")?)?;
        let days_value = reader.required(fields, "days")?;
        let mut days = Vec::new();
        for day in reader.sequence(days_value, "a list of weekdays (sunday wednesday)")? {
            let (word, _) = reader.scalar(day, "a weekday")?;
            let at = WEEKDAYS
                .iter()
                .position(|name| name.eq_ignore_ascii_case(word))
                .ok_or_else(|| reader.expected(day, "a weekday (sunday … saturday)"))?;
            days.push(at as u8);
        }
        let series = Series {
            id,
            name,
            days,
            size: fields.take("size").map(|v| reader.whole(v, "a number of songs")).transpose()?.unwrap_or(0),
            room: fields.take("room").map(|v| reader.text(v)).transpose()?.unwrap_or_default(),
            starts: fields.take("starts").map(|v| reader.time(v)).transpose()?,
            call: fields.take("call").map(|v| reader.time(v)).transpose()?,
            colour: fields.take("colour").map(|v| reader.colour(v)).transpose()?,
        };
        series.check().map_err(|why| reader.refused(id_value, why))?;
        Ok(series)
    })
}
