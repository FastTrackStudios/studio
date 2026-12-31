//! Songs, setlists, events and organizations as text: Styx, like a session's `.session`
//! (a person's and a team's files are `people-text`'s).
//! One field a line, in a fixed order, what's at its default left out,
//! ids written in the text, a `version` line first. Reading refuses with
//! the line and column of what's wrong.

use std::fmt::Write as _;

use people::{Org, OrgId, PersonKey, SeatId};
use setlist::{
    Date, Details, Entry, EntryId, Event, EventId, Hearing, Hears, Holder, ItemKind, Kind, Lineup, PatchOverride, Piece, Player, Position,
    PresetRef, Published, Recurrence, SeatRig, Setlist, SetlistId, ShowChoice, Slot, SlotItem, SongPlan, StemMix, Takes, TimeOfDay, Tracks,
    Transition, VenueId, VenueRef, Words,
};
use song::{Arrangement, PartChart, RelativePath, Song, SongId, Written};
use song_key::Key;
use styx_tree::{Payload, ScalarKind, Span, Value};

/// The format's version: the number on the `version` line. Version 1
/// (before events, lineups and people) is still read.
pub const VERSION: u32 = 2;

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
    #[error("it's version {found} of the format; this build reads versions 1 to {VERSION}")]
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
        Kind::Studio => "studio",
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
        ItemKind::Changeover => "changeover",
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
        stage,
        energy,
        colour: song_colour,
        notes,
        chart,
        parts,
    } = song;
    // A song's file didn't change in version 2: it's still written as 1.
    let mut out = String::from("// A song: Studio reads and writes it. Paths are from this file's folder.\nversion 1\n");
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
    if let Some(stage) = stage {
        line(&mut out, "stage", stage.name());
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
    if !parts.is_empty() {
        out.push_str("parts (\n");
        for one in parts {
            let _ = writeln!(out, "    {}", part_text(one)); // writing to a String never fails
        }
        out.push_str(")\n");
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
    }
    out
}

/// One part chart: `{seat sax, chart "Alto.kf", written eb, instead true}`,
/// a concert part and one given as well as the master chart leaving those
/// out.
fn part_text(part: &PartChart) -> String {
    let PartChart {
        seat,
        chart,
        written,
        instead,
    } = part;
    let mut fields = vec![format!("seat {}", text(seat)), format!("chart {}", quoted(chart.as_str()))];
    if *written != Written::Concert {
        fields.push(format!("written {}", written.name()));
    }
    if *instead {
        fields.push("instead true".into());
    }
    format!("{{{}}}", fields.join(", "))
}

/// A setlist's file.
pub fn setlist_to_text(setlist: &Setlist) -> String {
    let Setlist {
        id,
        name,
        details,
        entries,
    } = setlist;
    let Details {
        kind: set_kind,
        date: set_date,
        starts,
        call,
        venue,
        notes,
        size,
        colour: set_colour,
        event,
        from,
        hear,
        lineup,
        published,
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
    if let Some(value) = event {
        line(&mut out, "event", &text(&value.0));
    }
    if let Some(value) = from {
        line(&mut out, "from", &text(&value.0));
    }
    match hear {
        Hearing::Stems => {}
        Hearing::Reference => line(&mut out, "hear", "reference"),
        Hearing::ReferenceWithGuide => line(&mut out, "hear", "reference-with-guide"),
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
    }
    if let Some(Published {
        revision,
        date: when,
        by,
        note,
    }) = published
    {
        let mut parts = vec![format!("revision {revision}")];
        parts.extend(when.map(|when| format!("date {}", date(when))));
        parts.extend(by.as_ref().map(|by| format!("by {}", text(&by.0))));
        if !note.is_empty() {
            parts.push(format!("note {}", quoted(note)));
        }
        line(&mut out, "published", &format!("{{{}}}", parts.join(", ")));
    }
    lineup_text(&mut out, "lineup", "players", lineup);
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
            artist,
            arrangement,
            key: entry_key,
            tempo,
            part,
            plan,
        } => {
            fields.push(format!("song {}", text(&song.0)));
            if !title.is_empty() {
                fields.push(format!("title {}", quoted(title)));
            }
            if let Some(artist) = artist {
                fields.push(format!("artist {}", quoted(artist)));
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
            plan_text(&mut fields, plan);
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
    match transition {
        Transition::Stop => {}
        Transition::Segue => fields.push("transition segue".into()),
        Transition::Pad { fade_ms } => fields.push(format!("transition pad, pad-fade-ms {fade_ms}")),
    }
    if let Some(value) = entry_colour {
        fields.push(format!("colour {}", colour(*value)));
    }
    if !notes.is_empty() {
        fields.push(format!("notes {}", quoted(notes)));
    }
    format!("{{{}}}", fields.join(", "))
}

/// This date's choices for a song, each at its default left out: `click
/// false, tracks ("Keys" "BGVs"), rigs ({seat guitar, library user, preset
/// "Chains/Lead"}), show busk, words none, capo 2, count-in 1`.
fn plan_text(fields: &mut Vec<String>, plan: &SongPlan) {
    let SongPlan {
        album,
        hears: Hears { click, guide, tracks },
        rigs,
        show,
        words,
        capo,
        count_in,
        reference,
        stems,
        patches,
        timecode,
        pad,
    } = plan;
    for (key, value) in [
        ("gap-ms", album.gap_ms),
        ("crossfade-ms", album.crossfade_ms),
        ("fade-in-ms", album.fade_in_ms),
        ("fade-out-ms", album.fade_out_ms),
    ] {
        if value != 0 {
            fields.push(format!("{key} {value}"));
        }
    }
    for (key, value) in [
        ("drive-tenths-db", album.drive_tenths_db),
        ("other-drive", album.other_drive),
        ("other-trim", album.other_trim),
        ("other-ceiling", album.other_ceiling),
        ("ceiling-tenths-db", album.ceiling_tenths_db),
    ] {
        if let Some(value) = value {
            fields.push(format!("{key} {value}"));
        }
    }
    if album.trim_tenths_db != 0 {
        fields.push(format!("trim-tenths-db {}", album.trim_tenths_db));
    }
    for (key, chain) in ["master-a", "master-b"].into_iter().zip(&album.masters) {
        if !chain.is_empty() {
            fields.push(format!("{key} {}", quoted(chain)));
        }
    }
    if album.version_b {
        fields.push("version-b true".into());
    }
    if !album.isrc.is_empty() {
        fields.push(format!("isrc {}", quoted(&album.isrc)));
    }
    if !click {
        fields.push("click false".into());
    }
    if !guide {
        fields.push("guide false".into());
    }
    match tracks {
        Tracks::All => {}
        Tracks::None => fields.push("tracks none".into()),
        Tracks::Only { groups } => fields.push(format!("tracks {}", list(&groups.iter().map(|g| quoted(g)).collect::<Vec<_>>()))),
    }
    if !rigs.is_empty() {
        let rig = |SeatRig { seat, preset }: &SeatRig| {
            let (library, path) = (text(&preset.library), quoted(preset.path.as_str()));
            format!("{{seat {}, library {library}, preset {path}}}", text(&seat.0))
        };
        fields.push(format!("rigs {}", list(&rigs.iter().map(rig).collect::<Vec<_>>())));
    }
    match show {
        ShowChoice::FromSong => {}
        ShowChoice::None => fields.push("show none".into()),
        ShowChoice::Generated => fields.push("show generated".into()),
        ShowChoice::Busk => fields.push("show busk".into()),
    }
    match words {
        Words::Lyrics => {}
        Words::None => fields.push("words none".into()),
        Words::LyricsAndTitles => fields.push("words lyrics-and-titles".into()),
    }
    if *capo != 0 {
        fields.push(format!("capo {capo}"));
    }
    if let Some(bars) = count_in {
        fields.push(format!("count-in {bars}"));
    }
    if !reference.is_empty() {
        fields.push(format!("reference {}", quoted(reference)));
    }
    if !stems.is_empty() {
        let stem = |mix: &StemMix| {
            let muted = if mix.muted { ", muted true" } else { "" };
            let trim = if mix.trim_tenths_db == 0 {
                String::new()
            } else {
                format!(", trim-tenths-db {}", mix.trim_tenths_db)
            };
            format!("{{stem {}{muted}{trim}}}", quoted(&mix.stem))
        };
        fields.push(format!("stems {}", list(&stems.iter().map(stem).collect::<Vec<_>>())));
    }
    if !patches.is_empty() {
        let patch = |patch: &PatchOverride| {
            let channel = patch.channel.map(|channel| format!(", channel {channel}")).unwrap_or_default();
            let bank = patch.bank.map(|bank| format!(", bank {bank}")).unwrap_or_default();
            format!("{{track {}{channel}{bank}, program {}}}", quoted(&patch.track), patch.program)
        };
        fields.push(format!("patches {}", list(&patches.iter().map(patch).collect::<Vec<_>>())));
    }
    if let Some(at) = timecode {
        fields.push(format!("timecode {}", quoted(&at.to_string())));
    }
    if let Some(pad) = pad {
        fields.push(format!("pad {}", quoted(pad.as_str())));
    }
}

fn holder_text(holder: &Holder) -> String {
    match holder.from {
        Takes::Start => format!("{{person {}}}", text(&holder.person.0)),
        Takes::At { entry } => format!("{{person {}, at {}}}", text(&holder.person.0), entry.0),
        Takes::Undecided => format!("{{person {}, at later}}", text(&holder.person.0)),
    }
}

fn position_text(position: &Position) -> String {
    let Position {
        seat,
        number,
        label,
        holders,
        songs,
        notes,
    } = position;
    let mut fields = vec![format!("seat {}", text(&seat.0))];
    if *number != 0 {
        fields.push(format!("number {number}"));
    }
    if !label.is_empty() {
        fields.push(format!("label {}", quoted(label)));
    }
    let then = match holders.split_first() {
        Some((first, rest)) if first.from == Takes::Start => {
            fields.push(format!("person {}", text(&first.person.0)));
            rest
        }
        Some(_) | None => holders.as_slice(),
    };
    if !then.is_empty() {
        fields.push(format!("then {}", list(&then.iter().map(holder_text).collect::<Vec<_>>())));
    }
    if !songs.is_empty() {
        fields.push(format!(
            "songs {}",
            list(&songs.iter().map(|id| id.0.to_string()).collect::<Vec<_>>())
        ));
    }
    if !notes.is_empty() {
        fields.push(format!("notes {}", quoted(notes)));
    }
    format!("{{{}}}", fields.join(", "))
}

fn player_text(player: &Player) -> String {
    let mut fields = vec![format!("person {}", text(&player.person.0))];
    if !player.monitor.is_empty() {
        fields.push(format!("monitor {}", quoted(&player.monitor)));
    }
    if !player.notes.is_empty() {
        fields.push(format!("notes {}", quoted(&player.notes)));
    }
    format!("{{{}}}", fields.join(", "))
}

/// A lineup as two blocks, each left out when empty.
fn lineup_text(out: &mut String, positions: &str, players: &str, lineup: &Lineup) {
    let mut block = |name: &str, lines: Vec<String>| {
        if lines.is_empty() {
            return;
        }
        let _ = writeln!(out, "{name} (");
        for one in lines {
            let _ = writeln!(out, "    {one}");
        }
        out.push_str(")\n");
    };
    block(positions, lineup.positions.iter().map(position_text).collect());
    block(players, lineup.players.iter().map(player_text).collect());
}

fn slot_item_text(one: &SlotItem) -> String {
    match one {
        SlotItem::Set { setlist } => format!("{{set {}}}", text(&setlist.0)),
        SlotItem::Open { name } => format!("{{open {}}}", quoted(name)),
        SlotItem::Item { item: kind, title, length } => match length {
            Some(seconds) => format!("{{item {}, title {}, length {}}}", item(*kind), quoted(title), number(*seconds)),
            None => format!("{{item {}, title {}}}", item(*kind), quoted(title)),
        },
    }
}

fn slot_text(slot: &Slot) -> String {
    let Slot {
        starts,
        ends,
        items,
        notes,
    } = slot;
    let mut fields = Vec::new();
    if let Some(value) = starts {
        fields.push(format!("starts {}", time(*value)));
    }
    if let Some(value) = ends {
        fields.push(format!("ends {}", time(*value)));
    }
    fields.push(format!("items {}", list(&items.iter().map(slot_item_text).collect::<Vec<_>>())));
    if !notes.is_empty() {
        fields.push(format!("notes {}", quoted(notes)));
    }
    format!("{{{}}}", fields.join(", "))
}

/// An event's file: a dated one, an occurrence, or a recurring one.
pub fn event_to_text(event: &Event) -> String {
    let Event {
        id,
        name,
        date: event_date,
        doors,
        call,
        starts,
        ends,
        venue,
        notes,
        tech,
        monitors,
        colour: event_colour,
        recurs,
        of,
        term,
        org,
        crew,
        order,
    } = event;
    let mut out = format!("// An event: Studio reads and writes it. Setlists are named by their id.\nversion {VERSION}\n");
    line(&mut out, "id", &text(&id.0));
    line(&mut out, "name", &quoted(name));
    if let Some(value) = event_date {
        line(&mut out, "date", &date(*value));
    }
    for (key, value) in [("doors", doors), ("call", call), ("starts", starts), ("ends", ends)] {
        if let Some(value) = value {
            line(&mut out, key, &time(*value));
        }
    }
    match venue {
        VenueRef { id: None, name } if !name.is_empty() => line(&mut out, "venue", &quoted(name)),
        VenueRef { id: Some(id), name } if name.is_empty() => line(&mut out, "venue", &format!("{{id {}}}", text(&id.0))),
        VenueRef { id: Some(id), name } => line(&mut out, "venue", &format!("{{id {}, name {}}}", text(&id.0), quoted(name))),
        VenueRef { id: None, .. } => {}
    }
    if !monitors.is_empty() {
        line(&mut out, "monitors", &list(&monitors.iter().map(|m| quoted(m)).collect::<Vec<_>>()));
    }
    if let Some(value) = event_colour {
        line(&mut out, "colour", &colour(*value));
    }
    if let Some(Recurrence { days, size }) = recurs {
        let days: Vec<String> = days.iter().map(|day| WEEKDAYS[usize::from(*day) % 7].to_string()).collect();
        line(&mut out, "recurs", &list(&days));
        if *size != 0 {
            line(&mut out, "size", &size.to_string());
        }
    }
    if let Some(value) = of {
        line(&mut out, "of", &text(&value.0));
    }
    if !term.is_empty() {
        line(&mut out, "term", &quoted(term));
    }
    if let Some(value) = org {
        line(&mut out, "org", &text(&value.0));
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
    }
    if !tech.is_empty() {
        line(&mut out, "tech", &quoted(tech));
    }
    lineup_text(&mut out, "crew", "crew-players", crew);
    if !order.is_empty() {
        out.push_str("order (\n");
        for slot in order {
            let _ = writeln!(out, "    {}", slot_text(slot));
        }
        out.push_str(")\n");
    }
    out
}

/// An organization's file.
pub fn org_to_text(org: &Org) -> String {
    let Org { id, name, admins, notes } = org;
    let mut out = format!("// An organization: Studio reads it. People are named by their key.\nversion {VERSION}\n");
    line(&mut out, "id", &text(&id.0));
    line(&mut out, "name", &quoted(name));
    if !admins.is_empty() {
        line(&mut out, "admins", &list(&admins.iter().map(|p| text(&p.0)).collect::<Vec<_>>()));
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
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

    /// `true` or `false`, bare.
    fn flag(&self, value: &Value, what: &'static str) -> Result<bool> {
        match self.scalar(value, what)? {
            ("true", ScalarKind::Bare) => Ok(true),
            ("false", ScalarKind::Bare) => Ok(false),
            _ => Err(self.expected(value, what)),
        }
    }

    fn written(&self, value: &Value) -> Result<Written> {
        const WHAT: &str = "a transposition (concert, bb, eb, f)";
        Written::named(self.scalar(value, WHAT)?.0).ok_or_else(|| self.expected(value, WHAT))
    }

    fn part(&self, value: &Value) -> Result<PartChart> {
        let mut fields = self.fields(value, "a part chart ({seat bass, chart \"Bass.kf\"})")?;
        let seat = self.text(self.required(&mut fields, "seat")?)?;
        let chart = self.path(self.required(&mut fields, "chart")?)?;
        let written = fields.take("written").map(|v| self.written(v)).transpose()?.unwrap_or_default();
        let instead = fields
            .take("instead")
            .map(|v| self.flag(v, "true or false"))
            .transpose()?
            .unwrap_or(false);
        self.finish(fields)?;
        Ok(PartChart {
            seat,
            chart,
            written,
            instead,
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
    if !(1..=VERSION).any(|known| reader.text(version).is_ok_and(|found| found == known.to_string())) {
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
        if let Some(v) = fields.take("stage") {
            let name = reader.text(v)?;
            song.stage = Some(song::Stage::named(&name).ok_or_else(|| {
                reader.refused(
                    v,
                    "not a stage: one of writing, recording, editing, mixing, mastering, approval, complete, released, archived",
                )
            })?);
        }
        if let Some(v) = fields.take("energy") {
            song.energy = reader.whole(v, "an energy (1 to 5)")?;
        }
        song.colour = fields.take("colour").map(|v| reader.colour(v)).transpose()?;
        song.chart = fields.take("chart").map(|v| reader.path(v)).transpose()?;
        if let Some(v) = fields.take("parts") {
            song.parts = reader
                .sequence(v, "a list of part charts ({seat bass, chart \"Bass.kf\"})")?
                .iter()
                .map(|one| reader.part(one))
                .collect::<Result<_>>()?;
        }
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
                "studio" | "record" => Kind::Studio,
                "template" => Kind::Template,
                _ => {
                    return Err(reader.expected(v, "a kind (service, rehearsal, show, record, template)"));
                }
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
        // `series` is version 1's word for a recurring event.
        details.event = fields
            .take("event")
            .or_else(|| fields.take("series"))
            .map(|v| reader.text(v).map(EventId))
            .transpose()?;
        details.from = fields.take("from").map(|v| reader.text(v).map(SetlistId)).transpose()?;
        if let Some(v) = fields.take("hear") {
            details.hear = match reader.scalar(v, "how it's heard")?.0 {
                "stems" => Hearing::Stems,
                "reference" => Hearing::Reference,
                "reference-with-guide" => Hearing::ReferenceWithGuide,
                _ => {
                    return Err(reader.expected(v, "how it's heard (stems, reference, reference-with-guide)"));
                }
            };
        }
        if let Some(v) = fields.take("notes") {
            details.notes = reader.text(v)?;
        }
        if let Some(v) = fields.take("published") {
            let mut stamp = reader.fields(v, "a publish ({revision 1, date 2027-03-07, by tess-vale, note \"…\"})")?;
            let revision = reader.whole(reader.required(&mut stamp, "revision")?, "a revision (1, 2, …)")?;
            let date = stamp.take("date").map(|v| reader.date(v)).transpose()?;
            let by = stamp.take("by").map(|v| reader.text(v).map(PersonKey)).transpose()?;
            let note = stamp.take("note").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
            reader.finish(stamp)?;
            details.published = Some(Published { revision, date, by, note });
        }
        details.lineup = read_lineup(reader, fields, "lineup", "players")?;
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
        let setlist = Setlist {
            id,
            name,
            details,
            entries,
        };
        setlist.check().map_err(|why| reader.refused(id_value, why))?;
        setlist
            .details
            .lineup
            .check(Some(&setlist.entries), |_| true, &[])
            .map_err(|why| reader.refused(id_value, why))?;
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
            artist: fields.take("artist").map(|v| reader.text(v)).transpose()?,
            arrangement: fields.take("arrangement").map(|v| reader.text(v)).transpose()?,
            key: fields.take("key").map(|v| reader.key(v)).transpose()?,
            tempo: fields.take("tempo").map(|v| reader.number(v, "a tempo in BPM")).transpose()?,
            part: match (fields.take("from"), fields.take("to")) {
                (None, None) => None,
                (Some(from), Some(to)) => {
                    let part = setlist::Part {
                        start: reader.number(from, "where its part starts, seconds")?,
                        end: reader.number(to, "where its part ends, seconds")?,
                    };
                    if !part.is_valid() {
                        return Err(reader.expected(to, "a part's end after its start (seconds, from 0)"));
                    }
                    Some(part)
                }
                (Some(only), None) | (None, Some(only)) => {
                    return Err(reader.expected(only, "a part as both `from` and `to`"));
                }
            },
            plan: read_plan(reader, &mut fields)?,
        }
    } else if let Some(section) = fields.take("section") {
        Piece::Section {
            name: reader.text(section)?,
        }
    } else if let Some(kind) = fields.take("item") {
        let item = reader.item(kind)?;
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
            "pad" => Transition::Pad {
                fade_ms: match fields.take("pad-fade-ms") {
                    Some(v) => reader.whole(v, "milliseconds")?,
                    None => 0,
                },
            },
            _ => return Err(reader.expected(v, "a transition (stop, segue or pad)")),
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

/// What [`plan_text`] writes; each field not there is at its default.
fn read_plan(reader: &Reader<'_>, fields: &mut Fields<'_>) -> Result<SongPlan> {
    let mut plan = SongPlan::default();
    let album = &mut plan.album;
    for (key, into) in [
        ("gap-ms", &mut album.gap_ms),
        ("crossfade-ms", &mut album.crossfade_ms),
        ("fade-in-ms", &mut album.fade_in_ms),
        ("fade-out-ms", &mut album.fade_out_ms),
    ] {
        if let Some(v) = fields.take(key) {
            *into = reader.whole(v, "milliseconds")?;
        }
    }
    for (key, into) in [
        ("drive-tenths-db", &mut album.drive_tenths_db),
        ("other-drive", &mut album.other_drive),
        ("other-trim", &mut album.other_trim),
        ("other-ceiling", &mut album.other_ceiling),
        ("ceiling-tenths-db", &mut album.ceiling_tenths_db),
    ] {
        if let Some(v) = fields.take(key) {
            let (n, _) = reader.scalar(v, "tenths of a decibel")?;
            *into = Some(n.parse().map_err(|_| reader.expected(v, "tenths of a decibel"))?);
        }
    }
    if let Some(v) = fields.take("trim-tenths-db") {
        let (n, _) = reader.scalar(v, "tenths of a decibel")?;
        album.trim_tenths_db = n.parse().map_err(|_| reader.expected(v, "tenths of a decibel"))?;
    }
    for (key, chain) in ["master-a", "master-b"].into_iter().zip(&mut album.masters) {
        if let Some(value) = fields.take(key) {
            *chain = reader.text(value)?;
        }
    }
    if let Some(v) = fields.take("version-b") {
        album.version_b = reader.flag(v, "true or false")?;
    }
    album.isrc = fields.take("isrc").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
    if let Some(v) = fields.take("click") {
        plan.hears.click = reader.flag(v, "true or false")?;
    }
    if let Some(v) = fields.take("guide") {
        plan.hears.guide = reader.flag(v, "true or false")?;
    }
    if let Some(v) = fields.take("tracks") {
        const WHAT: &str = "the tracks that play (all, none, or a list of names)";
        plan.hears.tracks = match reader.scalar(v, WHAT) {
            Ok(("all", _)) => Tracks::All,
            Ok(("none", _)) => Tracks::None,
            Ok(_) => return Err(reader.expected(v, WHAT)),
            Err(_) => Tracks::Only { groups: reader.texts(v)? },
        };
    }
    if let Some(v) = fields.take("rigs") {
        for one in reader.sequence(v, "a list of rigs")? {
            let mut rig = reader.fields(one, "a rig ({seat guitar, library user, preset \"Chains/Lead\"})")?;
            let seat = SeatId(reader.text(reader.required(&mut rig, "seat")?)?);
            let library = reader.text(reader.required(&mut rig, "library")?)?;
            let path = reader.path(reader.required(&mut rig, "preset")?)?;
            reader.finish(rig)?;
            plan.rigs.push(SeatRig {
                seat,
                preset: PresetRef { library, path },
            });
        }
    }
    if let Some(v) = fields.take("show") {
        const WHAT: &str = "its lights (song, generated, busk, none)";
        plan.show = match reader.scalar(v, WHAT)?.0 {
            "song" => ShowChoice::FromSong,
            "generated" => ShowChoice::Generated,
            "busk" => ShowChoice::Busk,
            "none" => ShowChoice::None,
            _ => return Err(reader.expected(v, WHAT)),
        };
    }
    if let Some(v) = fields.take("words") {
        const WHAT: &str = "what's projected (lyrics, lyrics-and-titles, none)";
        plan.words = match reader.scalar(v, WHAT)?.0 {
            "lyrics" => Words::Lyrics,
            "lyrics-and-titles" => Words::LyricsAndTitles,
            "none" => Words::None,
            _ => return Err(reader.expected(v, WHAT)),
        };
    }
    if let Some(v) = fields.take("capo") {
        plan.capo = reader.whole(v, "a fret")?;
    }
    plan.count_in = fields.take("count-in").map(|v| reader.whole(v, "a number of bars")).transpose()?;
    plan.reference = fields.take("reference").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
    if let Some(v) = fields.take("stems") {
        for one in reader.sequence(v, "a list of stems")? {
            let mut mix = reader.fields(one, "a stem ({stem \"Keys\", muted true, trim-tenths-db -30})")?;
            let stem = reader.text(reader.required(&mut mix, "stem")?)?;
            let muted = mix
                .take("muted")
                .map(|v| reader.flag(v, "true or false"))
                .transpose()?
                .unwrap_or(false);
            let trim_tenths_db = match mix.take("trim-tenths-db") {
                Some(v) => {
                    let (n, _) = reader.scalar(v, "tenths of a decibel")?;
                    n.parse().map_err(|_| reader.expected(v, "tenths of a decibel"))?
                }
                None => 0,
            };
            reader.finish(mix)?;
            plan.stems.push(StemMix {
                stem,
                muted,
                trim_tenths_db,
            });
        }
    }
    if let Some(v) = fields.take("timecode") {
        let text = reader.text(v)?;
        plan.timecode = Some(text.parse().map_err(|why: setlist::NotATimecode| reader.refused(v, why))?);
    }
    if let Some(v) = fields.take("patches") {
        for one in reader.sequence(v, "a list of patches")? {
            let mut patch = reader.fields(one, "a patch ({track \"Keys\", channel 1, bank 128, program 12})")?;
            let track = reader.text(reader.required(&mut patch, "track")?)?;
            let channel = patch.take("channel").map(|v| reader.whole(v, "a channel, 1 to 16")).transpose()?;
            let bank = patch.take("bank").map(|v| reader.whole(v, "a bank, 0 to 16383")).transpose()?;
            let program = reader.whole(reader.required(&mut patch, "program")?, "a program, 0 to 127")?;
            reader.finish(patch)?;
            plan.patches.push(PatchOverride {
                track,
                channel,
                bank,
                program,
            });
        }
    }
    plan.pad = fields.take("pad").map(|v| reader.path(v)).transpose()?;
    Ok(plan)
}

impl Reader<'_> {
    /// `venue "Hall B"`, or `venue {id hall-b, name "Hall B"}`.
    fn venue(&self, value: &Value) -> Result<VenueRef> {
        if let Ok(name) = self.text(value) {
            return Ok(VenueRef::named(&name));
        }
        let mut fields = self.fields(value, "a venue (\"Hall B\" or {id hall-b, name \"Hall B\"})")?;
        let id = fields.take("id").map(|v| self.text(v).map(VenueId)).transpose()?;
        let name = fields.take("name").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        self.finish(fields)?;
        Ok(VenueRef { id, name })
    }

    fn item(&self, value: &Value) -> Result<ItemKind> {
        Ok(match self.scalar(value, "a kind of item")?.0 {
            "break" => ItemKind::Break,
            "reading" => ItemKind::Reading,
            "announcement" => ItemKind::Announcement,
            "prayer" => ItemKind::Prayer,
            "video" => ItemKind::Video,
            "changeover" => ItemKind::Changeover,
            "other" => ItemKind::Other,
            _ => {
                return Err(self.expected(
                    value,
                    "a kind of item (break, reading, announcement, prayer, video, changeover, other)",
                ));
            }
        })
    }

    fn weekdays(&self, value: &Value) -> Result<Vec<u8>> {
        let mut days = Vec::new();
        for day in self.sequence(value, "a list of weekdays (sunday wednesday)")? {
            let (word, _) = self.scalar(day, "a weekday")?;
            let at = WEEKDAYS
                .iter()
                .position(|name| name.eq_ignore_ascii_case(word))
                .ok_or_else(|| self.expected(day, "a weekday (sunday … saturday)"))?;
            days.push(at as u8);
        }
        Ok(days)
    }

    fn holder(&self, value: &Value) -> Result<Holder> {
        let mut fields = self.fields(value, "a holder ({person sam} or {person lee, at 3} or {person lee, at later})")?;
        let person = PersonKey(self.text(self.required(&mut fields, "person")?)?);
        let from = match fields.take("at") {
            None => Takes::Start,
            Some(at) if self.scalar(at, "a song entry's number, or later")?.0 == "later" => Takes::Undecided,
            Some(at) => Takes::At {
                entry: EntryId(self.whole(at, "a song entry's number, or later")?),
            },
        };
        self.finish(fields)?;
        Ok(Holder { person, from })
    }

    fn position(&self, value: &Value) -> Result<Position> {
        let mut fields = self.fields(value, "a position ({seat guitar, number 2, person sam})")?;
        let seat = SeatId(self.text(self.required(&mut fields, "seat")?)?);
        let number = fields
            .take("number")
            .map(|v| self.whole(v, "a seat's number (1 to 255)"))
            .transpose()?
            .unwrap_or(0);
        let label = fields.take("label").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        let mut holders = Vec::new();
        if let Some(person) = fields.take("person") {
            holders.push(Holder {
                person: PersonKey(self.text(person)?),
                from: Takes::Start,
            });
        }
        if let Some(then) = fields.take("then") {
            for one in self.sequence(then, "a list of holders ({person lee, at 3})")? {
                holders.push(self.holder(one)?);
            }
        }
        let mut songs = Vec::new();
        if let Some(v) = fields.take("songs") {
            for one in self.sequence(v, "a list of song entries' numbers (2 4)")? {
                songs.push(EntryId(self.whole(one, "a song entry's number")?));
            }
        }
        let notes = fields.take("notes").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        self.finish(fields)?;
        Ok(Position {
            seat,
            number,
            label,
            holders,
            songs,
            notes,
        })
    }

    fn player(&self, value: &Value) -> Result<Player> {
        let mut fields = self.fields(value, "a player ({person sam, monitor \"IEM 1\"})")?;
        let person = PersonKey(self.text(self.required(&mut fields, "person")?)?);
        let monitor = fields.take("monitor").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        let notes = fields.take("notes").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        self.finish(fields)?;
        Ok(Player { person, monitor, notes })
    }

    fn slot(&self, value: &Value) -> Result<Slot> {
        let mut fields = self.fields(value, "a slot ({starts 18:30, ends 19:00, items ({set band-1a})})")?;
        let starts = fields.take("starts").map(|v| self.time(v)).transpose()?;
        let ends = fields.take("ends").map(|v| self.time(v)).transpose()?;
        let mut items = Vec::new();
        if let Some(v) = fields.take("items") {
            for one in self.sequence(v, "a list of what's in the slot")? {
                items.push(self.slot_item(one)?);
            }
        }
        let notes = fields.take("notes").map(|v| self.text(v)).transpose()?.unwrap_or_default();
        self.finish(fields)?;
        Ok(Slot {
            starts,
            ends,
            items,
            notes,
        })
    }

    fn slot_item(&self, value: &Value) -> Result<SlotItem> {
        const WHAT: &str = "a set ({set band-1a}), an open set ({open \"Band 2b\"}) or an item ({item changeover, title \"Switch over\"})";
        let mut fields = self.fields(value, WHAT)?;
        let out = if let Some(set) = fields.take("set") {
            SlotItem::Set {
                setlist: SetlistId(self.text(set)?),
            }
        } else if let Some(open) = fields.take("open") {
            SlotItem::Open { name: self.text(open)? }
        } else if let Some(kind) = fields.take("item") {
            SlotItem::Item {
                item: self.item(kind)?,
                title: self.text(self.required(&mut fields, "title")?)?,
                length: fields.take("length").map(|v| self.number(v, "a length in seconds")).transpose()?,
            }
        } else {
            return Err(self.expected(value, WHAT));
        };
        self.finish(fields)?;
        Ok(out)
    }
}

/// A lineup from its two blocks (each may be left out).
fn read_lineup(reader: &Reader<'_>, fields: &mut Fields<'_>, positions: &str, players: &str) -> Result<Lineup> {
    let mut lineup = Lineup::default();
    if let Some(v) = fields.take(positions) {
        for one in reader.sequence(v, "a list of positions")? {
            lineup.positions.push(reader.position(one)?);
        }
    }
    if let Some(v) = fields.take(players) {
        for one in reader.sequence(v, "a list of players")? {
            lineup.players.push(reader.player(one)?);
        }
    }
    Ok(lineup)
}

/// An event from its file's text.
pub fn event_from_text(text: &str) -> Result<Event> {
    parse(text, |reader, fields| {
        let id_value = reader.required(fields, "id")?;
        let mut event = Event::named(&reader.text(id_value)?, &reader.text(reader.required(fields, "name")?)?);
        event.date = fields.take("date").map(|v| reader.date(v)).transpose()?;
        event.doors = fields.take("doors").map(|v| reader.time(v)).transpose()?;
        event.call = fields.take("call").map(|v| reader.time(v)).transpose()?;
        event.starts = fields.take("starts").map(|v| reader.time(v)).transpose()?;
        event.ends = fields.take("ends").map(|v| reader.time(v)).transpose()?;
        if let Some(v) = fields.take("venue") {
            event.venue = reader.venue(v)?;
        }
        if let Some(v) = fields.take("monitors") {
            event.monitors = reader.texts(v)?;
        }
        event.colour = fields.take("colour").map(|v| reader.colour(v)).transpose()?;
        if let Some(v) = fields.take("recurs") {
            event.recurs = Some(Recurrence {
                days: reader.weekdays(v)?,
                size: fields
                    .take("size")
                    .map(|v| reader.whole(v, "a number of songs"))
                    .transpose()?
                    .unwrap_or(0),
            });
        }
        event.of = fields.take("of").map(|v| reader.text(v).map(EventId)).transpose()?;
        event.org = fields.take("org").map(|v| reader.text(v).map(OrgId)).transpose()?;
        event.term = fields.take("term").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
        event.notes = fields.take("notes").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
        event.tech = fields.take("tech").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
        event.crew = read_lineup(reader, fields, "crew", "crew-players")?;
        if let Some(v) = fields.take("order") {
            for one in reader.sequence(v, "a show order: a list of slots")? {
                event.order.push(reader.slot(one)?);
            }
        }
        event.check().map_err(|why| reader.refused(id_value, why))?;
        event
            .crew
            .check(None, |_| true, &event.monitors)
            .map_err(|why| reader.refused(id_value, why))?;
        Ok(event)
    })
}

/// An old series' file (`<id>.series`, version 1): the recurring event it
/// was. Written back as an event.
pub fn series_from_text(text: &str) -> Result<Event> {
    parse(text, |reader, fields| {
        let id_value = reader.required(fields, "id")?;
        let mut event = Event::named(&reader.text(id_value)?, &reader.text(reader.required(fields, "name")?)?);
        let days = reader.weekdays(reader.required(fields, "days")?)?;
        let size = fields
            .take("size")
            .map(|v| reader.whole(v, "a number of songs"))
            .transpose()?
            .unwrap_or(0);
        event.recurs = Some(Recurrence { days, size });
        event.venue = VenueRef::named(&fields.take("room").map(|v| reader.text(v)).transpose()?.unwrap_or_default());
        event.starts = fields.take("starts").map(|v| reader.time(v)).transpose()?;
        event.call = fields.take("call").map(|v| reader.time(v)).transpose()?;
        event.colour = fields.take("colour").map(|v| reader.colour(v)).transpose()?;
        event.check().map_err(|why| reader.refused(id_value, why))?;
        Ok(event)
    })
}

/// An organization from its file's text.
pub fn org_from_text(text: &str) -> Result<Org> {
    parse(text, |reader, fields| {
        let id_value = reader.required(fields, "id")?;
        let org = Org {
            id: OrgId(reader.text(id_value)?),
            name: reader.text(reader.required(fields, "name")?)?,
            admins: fields
                .take("admins")
                .map(|v| reader.texts(v))
                .transpose()?
                .unwrap_or_default()
                .into_iter()
                .map(PersonKey)
                .collect(),
            notes: fields.take("notes").map(|v| reader.text(v)).transpose()?.unwrap_or_default(),
        };
        org.check().map_err(|why| reader.refused(id_value, why))?;
        Ok(org)
    })
}
