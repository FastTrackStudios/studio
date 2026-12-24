//! What changed in a setlist between two of its revisions (or since the
//! last publish): what a band is told when it's published again.

use std::fmt::Display;

use people::PersonKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use setlist::{
    Date, Details, Entry, EntryId, Lineup, Piece, Position, SeatRig, Setlist, SetlistError, SetlistId, Setlists, ShowChoice, SongPlan,
    Takes, Tracks, Words,
};

use crate::{clock, name_of, song_number};

/// What kind of thing changed, for a screen to group and mark them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Renamed,
    /// A detail of the setlist: its date, times, venue, notes…
    Detail,
    Added,
    Removed,
    Moved,
    /// An entry's key, tempo, arrangement, notes, colour or transition, or
    /// what this date plans for its song (what's heard, rigs, lights…).
    Entry,
    /// A position: who holds it, its hand-overs, its songs.
    Lineup,
    Monitor,
}

/// One change, said the way a person would.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    pub kind: ChangeKind,
    /// The entry it's about, when it's about one.
    #[serde(default)]
    pub entry: Option<EntryId>,
    /// The person it's about, when it's about one.
    #[serde(default)]
    pub person: Option<PersonKey>,
    /// "Know Me: key E → D".
    pub text: String,
}

/// The changes to a setlist from one revision to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Changes {
    pub setlist: SetlistId,
    pub name: String,
    /// The revision compared from.
    pub from: u32,
    /// The revision compared to; none: the setlist as it is now.
    pub to: Option<u32>,
    /// The note sent with revision `to`.
    pub note: String,
    pub changes: Vec<Change>,
}

impl Changes {
    pub fn text(&self) -> String {
        let to = self.to.map_or_else(|| "now".to_string(), |to| format!("revision {to}"));
        let mut out = format!("{}: revision {} to {to}\n", self.name, self.from);
        if !self.note.is_empty() {
            out.push_str(&format!("  “{}”\n", self.note));
        }
        if self.changes.is_empty() {
            out.push_str("  No changes\n");
        }
        for change in &self.changes {
            out.push_str(&format!("  - {}\n", change.text));
        }
        out
    }
}

/// Setlist `id` from revision `from` (the last published when none) to
/// revision `to` (as it is now when none).
pub fn changes(setlists: &Setlists, id: &SetlistId, from: Option<u32>, to: Option<u32>) -> Result<Changes, SetlistError> {
    let before = setlists.revision(id, from)?;
    let after = match to {
        Some(_) => setlists.revision(id, to)?,
        None => setlists
            .get(id)
            .ok_or_else(|| SetlistError::NoSuchSetlist { setlist: id.clone() })?,
    };
    let revision = |set: &Setlist| set.details.published.as_ref().map(|p| p.revision);
    Ok(Changes {
        setlist: id.clone(),
        name: after.name.clone(),
        from: revision(before).unwrap_or(0),
        to,
        note: to.and(after.details.published.as_ref()).map(|p| p.note.clone()).unwrap_or_default(),
        changes: between(setlists, before, after),
    })
}

/// Every change from `before` to `after`, in the order a reader takes them
/// in: the name and details, the running order, then the lineup.
pub fn between(setlists: &Setlists, before: &Setlist, after: &Setlist) -> Vec<Change> {
    let mut out = Vec::new();
    let mut say = |kind, entry, person, text: String| out.push(Change { kind, entry, person, text });
    if before.name != after.name {
        say(
            ChangeKind::Renamed,
            None,
            None,
            format!("Renamed “{}” to “{}”", before.name, after.name),
        );
    }
    for (what, was, now) in details(&before.details, &after.details) {
        say(ChangeKind::Detail, None, None, format!("{what}: {was} → {now}"));
    }
    for entry in before.entries.iter().filter(|e| after.entry(e.id).is_none()) {
        say(
            ChangeKind::Removed,
            Some(entry.id),
            None,
            format!("Removed {}", label(before, entry)),
        );
    }
    for entry in after.entries.iter().filter(|e| before.entry(e.id).is_none()) {
        say(ChangeKind::Added, Some(entry.id), None, format!("Added {}", label(after, entry)));
    }
    for entry in moved(before, after) {
        say(ChangeKind::Moved, Some(entry.id), None, format!("Moved {}", label(after, entry)));
    }
    for entry in &after.entries {
        let Some(was) = before.entry(entry.id) else { continue };
        for (what, from, to) in entry_changes(was, entry) {
            say(
                ChangeKind::Entry,
                Some(entry.id),
                None,
                format!("{}: {what} {from} → {to}", entry.piece.title()),
            );
        }
    }
    for (kind, entry, person, text) in lineup_changes(setlists, before, after) {
        say(kind, entry, person, text);
    }
    out
}

fn shown<T: Display>(value: Option<T>) -> String {
    value.map_or_else(|| "not set".to_string(), |value| value.to_string())
}

fn text(value: &str) -> String {
    if value.trim().is_empty() {
        "not set".into()
    } else {
        format!("“{value}”")
    }
}

fn date(value: Option<Date>) -> String {
    shown(value.map(|d| format!("{}-{:02}-{:02}", d.year, d.month, d.day)))
}

/// What a person reads as the setlist's details: (what, was, now).
fn details(before: &Details, after: &Details) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    let mut compare = |what, was: String, now: String| {
        if was != now {
            out.push((what, was, now));
        }
    };
    compare("Kind", format!("{:?}", before.kind), format!("{:?}", after.kind));
    compare("Date", date(before.date), date(after.date));
    compare("Starts", shown(before.starts.map(clock)), shown(after.starts.map(clock)));
    compare("Call", shown(before.call.map(clock)), shown(after.call.map(clock)));
    compare("Venue", text(&before.venue), text(&after.venue));
    compare("Notes", text(&before.notes), text(&after.notes));
    compare("Event", shown(before.event.as_ref()), shown(after.event.as_ref()));
    out
}

/// "song 3, Know Me", or "Offering" for what isn't a song.
fn label(set: &Setlist, entry: &Entry) -> String {
    match entry.piece {
        Piece::Song { .. } => format!("song {}, {}", song_number(set, entry.id), entry.piece.title()),
        Piece::Section { .. } | Piece::Item { .. } => entry.piece.title(),
    }
}

/// The entries in both that changed place: those off the longest run kept
/// in the same order.
fn moved<'s>(before: &Setlist, after: &'s Setlist) -> Vec<&'s Entry> {
    let was: Vec<EntryId> = before
        .entries
        .iter()
        .map(|e| e.id)
        .filter(|id| after.entry(*id).is_some())
        .collect();
    let now: Vec<&Entry> = after.entries.iter().filter(|e| before.entry(e.id).is_some()).collect();
    // Longest common run, by table. On a tie the one now earlier is the
    // one that moved: what a person drags up is what they moved.
    let mut table = vec![vec![0usize; now.len() + 1]; was.len() + 1];
    for i in (0..was.len()).rev() {
        for j in (0..now.len()).rev() {
            table[i][j] = if was[i] == now[j].id {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while j < now.len() {
        if i < was.len() && was[i] == now[j].id {
            i += 1;
            j += 1;
        } else if i < was.len() && table[i + 1][j] > table[i][j + 1] {
            i += 1;
        } else {
            out.push(now[j]);
            j += 1;
        }
    }
    out
}

fn entry_changes(before: &Entry, after: &Entry) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    let mut compare = |what, was: String, now: String| {
        if was != now {
            out.push((what, was, now));
        }
    };
    if let (
        Piece::Song {
            key: k1,
            tempo: t1,
            arrangement: a1,
            part: p1,
            plan: plan1,
            ..
        },
        Piece::Song {
            key: k2,
            tempo: t2,
            arrangement: a2,
            part: p2,
            plan: plan2,
            ..
        },
    ) = (&before.piece, &after.piece)
    {
        let [k1, k2] = [k1, k2].map(|key| shown(key.map(|k| format!("{}{}", k.root_name(), if k.minor { "m" } else { "" }))));
        compare("key", k1, k2);
        compare("tempo", shown(*t1), shown(*t2));
        compare("arrangement", shown(a1.as_ref()), shown(a2.as_ref()));
        compare("part", format!("{p1:?}"), format!("{p2:?}"));
        for ((what, was), (_, now)) in planned(plan1).into_iter().zip(planned(plan2)) {
            compare(what, was, now);
        }
    } else {
        compare("title", before.piece.title(), after.piece.title());
    }
    compare("notes", text(&before.notes), text(&after.notes));
    compare(
        "colour",
        shown(before.colour.map(|c| format!("#{c:06x}"))),
        shown(after.colour.map(|c| format!("#{c:06x}"))),
    );
    compare(
        "goes on",
        format!("{:?}", before.transition).to_lowercase(),
        format!("{:?}", after.transition).to_lowercase(),
    );
    out
}

/// What a date plans for a song, each choice said the way a person would.
fn planned(plan: &SongPlan) -> [(&'static str, String); 9] {
    let on = |on: bool| if on { "on" } else { "off" }.to_string();
    let tracks = match &plan.hears.tracks {
        Tracks::All => "all".into(),
        Tracks::None => "none".into(),
        Tracks::Only { groups } => format!("only {}", groups.join(", ")),
    };
    let rig = |rig: &SeatRig| {
        let seat = people::seat(&rig.seat).map_or_else(|| rig.seat.to_string(), |seat| seat.name);
        format!("{seat} on {} ({})", rig.preset.path, rig.preset.library)
    };
    let rigs = match plan.rigs.as_slice() {
        [] => "the song's".into(),
        rigs => rigs.iter().map(rig).collect::<Vec<_>>().join(", "),
    };
    let show = match plan.show {
        ShowChoice::None => "none",
        ShowChoice::FromSong => "the song's",
        ShowChoice::Generated => "generated",
        ShowChoice::Busk => "by hand",
    };
    let words = match plan.words {
        Words::None => "none",
        Words::Lyrics => "lyrics",
        Words::LyricsAndTitles => "lyrics and titles",
    };
    let capo = match plan.capo {
        0 => "none".into(),
        fret => fret.to_string(),
    };
    let count_in = match plan.count_in {
        None => "the song's".into(),
        Some(1) => "1 bar".into(),
        Some(bars) => format!("{bars} bars"),
    };
    [
        ("click", on(plan.hears.click)),
        ("guide", on(plan.hears.guide)),
        ("tracks", tracks),
        ("rigs", rigs),
        ("lights", show.into()),
        ("words", words.into()),
        ("capo", capo),
        ("count-in", count_in),
        ("reference", text(&plan.reference)),
    ]
}

/// Who holds a position, in order: "Gus Fair, then Kim Ode at song 3".
fn holders(setlists: &Setlists, set: &Setlist, position: &Position) -> String {
    if position.holders.is_empty() {
        return "open".into();
    }
    let parts: Vec<String> = position
        .holders
        .iter()
        .map(|holder| {
            let name = name_of(setlists, &holder.person);
            match holder.from {
                Takes::Start => name,
                Takes::At { entry } => format!("{name} at song {}", song_number(set, entry)),
                Takes::Undecided => format!("{name} (song not set)"),
            }
        })
        .collect();
    parts.join(", then ")
}

fn songs(set: &Setlist, position: &Position) -> String {
    match position.songs.as_slice() {
        [] => "every song".into(),
        some => {
            let titles: Vec<String> = some
                .iter()
                .map(|id| set.entry(*id).map_or_else(|| id.to_string(), |e| e.piece.title()))
                .collect();
            format!("only {}", titles.join(", "))
        }
    }
}

type Said = (ChangeKind, Option<EntryId>, Option<PersonKey>, String);

fn lineup_changes(setlists: &Setlists, before: &Setlist, after: &Setlist) -> Vec<Said> {
    let (was, now): (&Lineup, &Lineup) = (&before.details.lineup, &after.details.lineup);
    let place = |p: &Position| (p.seat.clone(), p.number, p.label.clone());
    let mut out: Vec<Said> = Vec::new();
    for gone in was.positions.iter().filter(|p| !now.positions.iter().any(|n| place(n) == place(p))) {
        out.push((
            ChangeKind::Lineup,
            None,
            None,
            format!("{}: taken out (was {})", gone.name(), holders(setlists, before, gone)),
        ));
    }
    for position in &now.positions {
        let name = position.name();
        let first = position.holders.first().map(|h| h.person.clone());
        match was.positions.iter().find(|p| place(p) == place(position)) {
            None => out.push((
                ChangeKind::Lineup,
                None,
                first,
                format!("{name}: added, {}", holders(setlists, after, position)),
            )),
            Some(old) => {
                // Compared by entry, not by the song numbers shown (they
                // shift when songs move).
                if old.holders != position.holders {
                    let (from, to) = (holders(setlists, before, old), holders(setlists, after, position));
                    out.push((ChangeKind::Lineup, None, first.clone(), format!("{name}: {from} → {to}")));
                }
                let sorted = |p: &Position| {
                    let mut songs = p.songs.clone();
                    songs.sort();
                    songs
                };
                if sorted(old) != sorted(position) {
                    let (from, to) = (songs(before, old), songs(after, position));
                    out.push((ChangeKind::Lineup, None, first.clone(), format!("{name}: {from} → {to}")));
                }
                if old.notes != position.notes {
                    out.push((
                        ChangeKind::Lineup,
                        None,
                        first,
                        format!("{name}: notes {} → {}", text(&old.notes), text(&position.notes)),
                    ));
                }
            }
        }
    }
    for player in &now.players {
        let was_on = was
            .players
            .iter()
            .find(|p| p.person == player.person)
            .map_or("", |p| p.monitor.as_str());
        if was_on != player.monitor {
            let monitor = |m: &str| if m.is_empty() { "none".to_string() } else { m.to_string() };
            out.push((
                ChangeKind::Monitor,
                None,
                Some(player.person.clone()),
                format!(
                    "{}'s monitor: {} → {}",
                    name_of(setlists, &player.person),
                    monitor(was_on),
                    monitor(&player.monitor)
                ),
            ));
        }
    }
    out
}
