//! An event's views, as data and as printable text: the **show order**
//! (times, sets, who's in each, their songs), the **tech sheet** (per band:
//! name, what they play, their monitor, notes, and every hand-over), the
//! **teams** (the crew, and each set's band and vocals) and one person's
//! **schedule** across the night. Pure: everything comes from
//! [`setlist::Setlists`]; a screen draws the data, `studio do` prints the
//! text (`read.get_event_report`).

use std::fmt::Write as _;

mod changes;
pub use changes::{Change, ChangeKind, Changes, between, changes};

use people::{PeopleError, PersonKey, TeamKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use setlist::{Event, EventId, EventReport, Lineup, Piece, Position, Setlist, SetlistError, Setlists, SlotItem, Takes, TimeOfDay};

/// One person in a set: who, what they play (each position with when),
/// their monitor and notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    pub person: PersonKey,
    pub name: String,
    /// Each position they hold, with when: `Guitar 2`, `Acoustic (song 2)`,
    /// `Keys (songs 1, 2; to Lee at song 3)`.
    pub plays: Vec<String>,
    pub monitor: String,
    pub notes: String,
}

/// A song of a set, numbered among its songs, with what's particular to
/// it: song-only parts (BGV, a lead) and seats changing hands at it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SongLine {
    pub number: usize,
    pub title: String,
    pub extras: Vec<String>,
}

/// A set, as every view shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetSummary {
    pub setlist: setlist::SetlistId,
    pub name: String,
    /// The slot's times: `18:30–19:00`.
    pub times: String,
    pub members: Vec<Member>,
    pub songs: Vec<SongLine>,
    /// Seats changing hands mid-set, for tech: `Keys: Gus Fair (IEM 4) →
    /// Lee Cho (IEM 4) at song 3, Title`.
    pub hand_overs: Vec<String>,
}

/// What's in a slot of the show order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShowItem {
    Set(SetSummary),
    /// A set with no setlist yet.
    Open {
        name: String,
    },
    Item {
        title: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShowSlot {
    pub times: String,
    pub items: Vec<ShowItem>,
    pub notes: String,
}

/// An event's heading: name, date, times, venue, notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Heading {
    pub event: EventId,
    pub name: String,
    pub date: String,
    /// `doors 18:00 · call 17:00 · starts 18:30 · ends 20:30`.
    pub times: String,
    pub venue: String,
    pub notes: String,
    pub tech: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShowOrder {
    pub heading: Heading,
    pub slots: Vec<ShowSlot>,
}

/// One line of a tech sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TechRow {
    pub band: String,
    pub name: String,
    pub plays: String,
    pub assignment: String,
    pub notes: String,
}

/// A band's block of the tech sheet: `Band 1a · 18:30–19:00 · Amy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TechGroup {
    pub heading: String,
    pub rows: Vec<TechRow>,
    pub hand_overs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TechSheet {
    pub heading: Heading,
    pub crew: Vec<TeamLine>,
    pub groups: Vec<TechGroup>,
    /// Sets in the show order with no setlist yet.
    pub open: Vec<String>,
}

/// A position and who's on it: `Keys: Gus Fair (songs 1, 2), Lee Cho
/// (from song 3)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TeamLine {
    pub position: String,
    pub people: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetTeams {
    pub name: String,
    pub times: String,
    pub vocals: Vec<TeamLine>,
    pub band: Vec<TeamLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Teams {
    pub heading: Heading,
    pub crew: Vec<TeamLine>,
    pub sets: Vec<SetTeams>,
}

/// Where one person is during the night.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScheduleRow {
    pub times: String,
    /// The set's name, or `Crew`.
    pub set: String,
    pub plays: Vec<String>,
    pub monitor: String,
    /// The songs they're on, numbered in the set.
    pub songs: Vec<String>,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Schedule {
    pub heading: Heading,
    pub person: PersonKey,
    pub name: String,
    pub rows: Vec<ScheduleRow>,
}

/// A report, any of the four.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "report", rename_all = "snake_case")]
pub enum Report {
    ShowOrder(ShowOrder),
    TechSheet(TechSheet),
    Teams(Teams),
    Schedule(Schedule),
}

impl Report {
    /// It as printable text.
    pub fn text(&self) -> String {
        match self {
            Report::ShowOrder(report) => show_order_text(report),
            Report::TechSheet(report) => tech_sheet_text(report),
            Report::Teams(report) => teams_text(report),
            Report::Schedule(report) => schedule_text(report),
        }
    }
}

/// Report `which` of event `event`.
pub fn report(setlists: &Setlists, event: &EventId, which: &EventReport) -> Result<Report, SetlistError> {
    let event = setlists
        .event(event)
        .ok_or_else(|| SetlistError::NoSuchEvent { event: event.clone() })?;
    Ok(match which {
        EventReport::ShowOrder => Report::ShowOrder(show_order(setlists, event)),
        EventReport::TechSheet => Report::TechSheet(tech_sheet(setlists, event)),
        EventReport::Teams => Report::Teams(teams(setlists, event)),
        EventReport::Schedule { person } => {
            if setlists.person(person).is_none() && !mentioned(setlists, event, person) {
                return Err(PeopleError::NoSuchPerson { person: person.clone() }.into());
            }
            Report::Schedule(schedule(setlists, event, person))
        }
    })
}

// ── the four views ──────────────────────────────────────────────────────

pub fn show_order(setlists: &Setlists, event: &Event) -> ShowOrder {
    let slots = event
        .order
        .iter()
        .map(|slot| ShowSlot {
            times: span(slot.starts, slot.ends),
            notes: slot.notes.clone(),
            items: slot
                .items
                .iter()
                .map(|item| match item {
                    SlotItem::Set { setlist } => match setlists.get(setlist) {
                        Some(set) => ShowItem::Set(summary(setlists, set, &span(slot.starts, slot.ends))),
                        None => ShowItem::Open {
                            name: format!("{setlist} (its file isn't here)"),
                        },
                    },
                    SlotItem::Open { name } => ShowItem::Open { name: name.clone() },
                    SlotItem::Item { title, .. } => ShowItem::Item { title: title.clone() },
                })
                .collect(),
        })
        .collect();
    ShowOrder {
        heading: heading(event),
        slots,
    }
}

pub fn tech_sheet(setlists: &Setlists, event: &Event) -> TechSheet {
    let order = show_order(setlists, event);
    let mut groups = Vec::new();
    let mut open = Vec::new();
    for item in order.slots.iter().flat_map(|slot| slot.items.iter()) {
        match item {
            ShowItem::Set(set) => {
                let front = set
                    .members
                    .iter()
                    .find(|m| m.plays.iter().any(|p| p.starts_with("Vocals")) || m.plays.iter().any(|p| p.starts_with("Lead vocal")));
                let mut heading = format!("{} · {}", set.name, set.times);
                if let Some(front) = front {
                    let _ = write!(heading, " · {}", first_name(&front.name));
                }
                groups.push(TechGroup {
                    heading,
                    rows: set
                        .members
                        .iter()
                        .map(|member| TechRow {
                            band: set.name.clone(),
                            name: member.name.clone(),
                            plays: member.plays.join(", "),
                            assignment: member.monitor.clone(),
                            notes: member.notes.clone(),
                        })
                        .collect(),
                    hand_overs: set.hand_overs.clone(),
                });
            }
            ShowItem::Open { name } => open.push(name.clone()),
            ShowItem::Item { .. } => {}
        }
    }
    TechSheet {
        heading: order.heading,
        crew: team_lines(setlists, &event.crew, None, |_| true),
        groups,
        open,
    }
}

pub fn teams(setlists: &Setlists, event: &Event) -> Teams {
    let sets = placed(setlists, event)
        .map(|(set, times)| SetTeams {
            name: set.name.clone(),
            times,
            vocals: team_lines(setlists, &set.details.lineup, Some(set), |team| team == TeamKind::Vocals),
            band: team_lines(setlists, &set.details.lineup, Some(set), |team| team != TeamKind::Vocals),
        })
        .collect();
    Teams {
        heading: heading(event),
        crew: team_lines(setlists, &event.crew, None, |_| true),
        sets,
    }
}

pub fn schedule(setlists: &Setlists, event: &Event, person: &PersonKey) -> Schedule {
    let mut rows = Vec::new();
    let crew = event.crew.playing(person, &[]);
    if !crew.is_empty() {
        rows.push(ScheduleRow {
            times: span(event.call.or(event.starts), event.ends),
            set: "Crew".into(),
            plays: crew.iter().map(|p| event.crew.positions[p.position].name()).collect(),
            monitor: event.crew.player(person).map(|p| p.monitor.clone()).unwrap_or_default(),
            songs: Vec::new(),
            notes: event.crew.player(person).map(|p| p.notes.clone()).unwrap_or_default(),
        });
    }
    for (set, times) in placed(setlists, event) {
        let lineup = &set.details.lineup;
        let playing = lineup.playing(person, &set.entries);
        if playing.is_empty() {
            continue;
        }
        let mut songs: Vec<setlist::EntryId> = playing.iter().flat_map(|p| p.songs.iter().copied()).collect();
        songs.sort_by_key(|id| set.entries.iter().position(|e| e.id == *id));
        songs.dedup();
        let player = lineup.player(person);
        rows.push(ScheduleRow {
            times,
            set: set.name.clone(),
            plays: playing
                .iter()
                .map(|p| position_part(setlists, set, &lineup.positions[p.position], person))
                .collect(),
            monitor: player.map(|p| p.monitor.clone()).unwrap_or_default(),
            songs: songs.iter().map(|id| song_label(set, *id)).collect(),
            notes: player.map(|p| p.notes.clone()).unwrap_or_default(),
        });
    }
    Schedule {
        heading: heading(event),
        person: person.clone(),
        name: name_of(setlists, person),
        rows,
    }
}

// ── the parts ───────────────────────────────────────────────────────────

/// The event's sets in show order, each with its slot's times.
fn placed<'s>(setlists: &'s Setlists, event: &'s Event) -> impl Iterator<Item = (&'s Setlist, String)> {
    event.order.iter().flat_map(move |slot| {
        slot.items.iter().filter_map(move |item| match item {
            SlotItem::Set { setlist } => setlists.get(setlist).map(|set| (set, span(slot.starts, slot.ends))),
            SlotItem::Open { .. } | SlotItem::Item { .. } => None,
        })
    })
}

fn mentioned(setlists: &Setlists, event: &Event, person: &PersonKey) -> bool {
    event.crew.people().contains(&person) || placed(setlists, event).any(|(set, _)| set.details.lineup.people().contains(&person))
}

fn summary(setlists: &Setlists, set: &Setlist, times: &str) -> SetSummary {
    let lineup = &set.details.lineup;
    let members = lineup
        .people()
        .into_iter()
        .map(|person| {
            let player = lineup.player(person);
            let notes = player.map(|p| p.notes.clone()).unwrap_or_default();
            Member {
                person: person.clone(),
                name: name_of(setlists, person),
                plays: lineup
                    .positions
                    .iter()
                    .filter(|position| position.has(person))
                    .map(|position| position_part(setlists, set, position, person))
                    .collect(),
                monitor: player.map(|p| p.monitor.clone()).unwrap_or_default(),
                notes,
            }
        })
        .collect();
    let songs = set
        .songs()
        .enumerate()
        .map(|(at, entry)| SongLine {
            number: at + 1,
            title: title_of(&entry.piece),
            extras: lineup
                .positions
                .iter()
                .filter(|position| !position.songs.is_empty() && position.songs.contains(&entry.id))
                .map(|position| {
                    let who = position
                        .holder_on(&set.entries, entry.id)
                        .map_or_else(|| "open".into(), |p| name_of(setlists, p));
                    format!("{}: {who}", position.name())
                })
                .chain(lineup.positions.iter().flat_map(|position| {
                    position
                        .hand_overs()
                        .filter(|h| h.at == (Takes::At { entry: entry.id }))
                        .map(|h| {
                            format!(
                                "{}: {} takes over from {}",
                                position.name(),
                                name_of(setlists, h.to),
                                name_of(setlists, h.from)
                            )
                        })
                        .collect::<Vec<_>>()
                }))
                .collect(),
        })
        .collect();
    let hand_overs = lineup
        .positions
        .iter()
        .flat_map(|position| {
            position.hand_overs().map(move |h| {
                let monitor = |p: &PersonKey| lineup.player(p).map(|p| p.monitor.clone()).filter(|m| !m.is_empty());
                let with = |p: &PersonKey| match monitor(p) {
                    Some(m) => format!("{} ({m})", name_of(setlists, p)),
                    None => name_of(setlists, p),
                };
                let when = match h.at {
                    Takes::At { entry } => format!("at {}", song_label(set, entry)),
                    Takes::Undecided => "at a song not set yet".into(),
                    Takes::Start => "from the start".into(),
                };
                format!("{}: {} → {} {when}", position.name(), with(h.from), with(h.to))
            })
        })
        .collect();
    SetSummary {
        setlist: set.id.clone(),
        name: set.name.clone(),
        times: times.into(),
        members,
        songs,
        hand_overs,
    }
}

/// A position as one person holds it: its name, and when, when it isn't
/// every song.
fn position_part(setlists: &Setlists, set: &Setlist, position: &Position, person: &PersonKey) -> String {
    let mut when: Vec<String> = Vec::new();
    let all: Vec<setlist::EntryId> = set.songs().filter(|e| position.plays_on(e.id)).map(|e| e.id).collect();
    let mine: Vec<setlist::EntryId> = all
        .iter()
        .copied()
        .filter(|id| position.holder_on(&set.entries, *id) == Some(person))
        .collect();
    let undecided = position
        .hand_overs()
        .any(|h| h.at == Takes::Undecided && (h.from == person || h.to == person));
    if (!position.songs.is_empty() || mine.len() != all.len()) && !(mine.is_empty() && undecided) {
        let numbers: Vec<String> = mine.iter().map(|id| song_number(set, *id).to_string()).collect();
        when.push(format!("song{} {}", if numbers.len() == 1 { "" } else { "s" }, numbers.join(", ")));
    }
    for h in position.hand_overs() {
        let at = match h.at {
            Takes::At { entry } => format!(" at song {}", song_number(set, entry)),
            Takes::Undecided | Takes::Start => ", song not set".into(),
        };
        if h.from == person {
            when.push(format!("to {}{at}", first_name(&name_of(setlists, h.to))));
        }
        if h.to == person {
            when.push(format!("from {}{at}", first_name(&name_of(setlists, h.from))));
        }
    }
    match when.is_empty() {
        true => position.name(),
        false => format!("{} ({})", position.name(), when.join("; ")),
    }
}

/// A lineup's positions whose seat's team passes `keep`, each with who.
fn team_lines(setlists: &Setlists, lineup: &Lineup, set: Option<&Setlist>, keep: impl Fn(TeamKind) -> bool) -> Vec<TeamLine> {
    lineup
        .positions
        .iter()
        .filter(|position| people::seat(&position.seat).is_some_and(|seat| keep(seat.family.team())))
        .map(|position| TeamLine {
            position: position.name(),
            people: match position.holders.is_empty() {
                true => vec!["open".into()],
                false => {
                    let mut seen: Vec<&PersonKey> = Vec::new();
                    position
                        .holders
                        .iter()
                        .filter(|h| {
                            let first = !seen.contains(&&h.person);
                            seen.push(&h.person);
                            first
                        })
                        .map(|h| {
                            let name = name_of(setlists, &h.person);
                            match set {
                                Some(set) if position.holders.len() > 1 || !position.songs.is_empty() => {
                                    let part = position_part(setlists, set, position, &h.person);
                                    match part.split_once(" (") {
                                        Some((_, when)) => format!("{name} ({when}"),
                                        None => name,
                                    }
                                }
                                Some(_) | None => name,
                            }
                        })
                        .collect()
                }
            },
        })
        .collect()
}

fn heading(event: &Event) -> Heading {
    let times: Vec<String> = [
        ("doors", event.doors),
        ("call", event.call),
        ("starts", event.starts),
        ("ends", event.ends),
    ]
    .into_iter()
    .filter_map(|(name, time)| time.map(|t| format!("{name} {}", clock(t))))
    .collect();
    Heading {
        event: event.id.clone(),
        name: event.name.clone(),
        date: event
            .date
            .map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day))
            .unwrap_or_default(),
        times: times.join(" · "),
        venue: event.venue.shown(),
        notes: event.notes.clone(),
        tech: event.tech.clone(),
    }
}

fn name_of(setlists: &Setlists, person: &PersonKey) -> String {
    setlists.person(person).map_or_else(|| person.0.clone(), |p| p.name.clone())
}

fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

fn title_of(piece: &Piece) -> String {
    match piece {
        Piece::Song { title, song, .. } if title.is_empty() => song.0.clone(),
        Piece::Song { title, .. } | Piece::Item { title, .. } => title.clone(),
        Piece::Section { name } => name.clone(),
    }
}

/// Entry `id`'s number among the set's songs, from 1 (0 when it isn't one).
fn song_number(set: &Setlist, id: setlist::EntryId) -> usize {
    set.songs().position(|e| e.id == id).map_or(0, |at| at + 1)
}

fn song_label(set: &Setlist, id: setlist::EntryId) -> String {
    match set.entry(id) {
        Some(entry) => format!("song {}, {}", song_number(set, id), title_of(&entry.piece)),
        None => format!("entry {id}"),
    }
}

fn clock(time: TimeOfDay) -> String {
    format!("{:02}:{:02}", time.hour, time.minute)
}

fn span(starts: Option<TimeOfDay>, ends: Option<TimeOfDay>) -> String {
    match (starts, ends) {
        (Some(a), Some(b)) => format!("{}–{}", clock(a), clock(b)),
        (Some(a), None) => clock(a),
        (None, Some(b)) => format!("until {}", clock(b)),
        (None, None) => String::new(),
    }
}

// ── as text ─────────────────────────────────────────────────────────────

fn heading_text(out: &mut String, title: &str, heading: &Heading) {
    let _ = writeln!(out, "{} — {title}", heading.name);
    let facts: Vec<&str> = [heading.date.as_str(), heading.venue.as_str(), heading.times.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if !facts.is_empty() {
        let _ = writeln!(out, "{}", facts.join(" · "));
    }
    if !heading.notes.is_empty() {
        let _ = writeln!(out, "Notes: {}", heading.notes);
    }
    out.push('\n');
}

/// Rows as columns padded to their widest cell.
fn table(out: &mut String, indent: &str, rows: &[Vec<String>]) {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    for row in rows {
        let mut line = String::from(indent);
        for (c, cell) in row.iter().enumerate() {
            line.push_str(cell);
            if c + 1 < row.len() {
                line.push_str(&" ".repeat(widths[c] - cell.chars().count() + 2));
            }
        }
        let _ = writeln!(out, "{}", line.trim_end());
    }
}

fn team_text(out: &mut String, indent: &str, lines: &[TeamLine]) {
    let rows: Vec<Vec<String>> = lines.iter().map(|l| vec![l.position.clone(), l.people.join(", ")]).collect();
    table(out, indent, &rows);
}

fn show_order_text(report: &ShowOrder) -> String {
    let mut out = String::new();
    heading_text(&mut out, "Show order", &report.heading);
    for slot in &report.slots {
        let _ = writeln!(
            out,
            "{}{}",
            slot.times,
            if slot.notes.is_empty() {
                String::new()
            } else {
                format!("  ({})", slot.notes)
            }
        );
        for item in &slot.items {
            match item {
                ShowItem::Set(set) => {
                    let _ = writeln!(out, "  {}", set.name);
                    let rows: Vec<Vec<String>> = set.members.iter().map(|m| vec![m.name.clone(), m.plays.join(", ")]).collect();
                    table(&mut out, "    ", &rows);
                    if !set.songs.is_empty() {
                        let _ = writeln!(out, "    Songs:");
                        for song in &set.songs {
                            let extras = if song.extras.is_empty() {
                                String::new()
                            } else {
                                format!("  [{}]", song.extras.join("; "))
                            };
                            let _ = writeln!(out, "      {}. {}{extras}", song.number, song.title);
                        }
                    }
                }
                ShowItem::Open { name } => {
                    let _ = writeln!(out, "  {name}: to be announced");
                }
                ShowItem::Item { title } => {
                    let _ = writeln!(out, "  — {title} —");
                }
            }
        }
        out.push('\n');
    }
    out
}

fn tech_sheet_text(report: &TechSheet) -> String {
    let mut out = String::new();
    heading_text(&mut out, "Tech sheet", &report.heading);
    if !report.heading.tech.is_empty() {
        let _ = writeln!(out, "Tech notes: {}\n", report.heading.tech);
    }
    if !report.crew.is_empty() {
        let _ = writeln!(out, "Crew");
        team_text(&mut out, "  ", &report.crew);
        out.push('\n');
    }
    for group in &report.groups {
        let _ = writeln!(out, "{}", group.heading);
        let mut rows = vec![vec!["Name".to_string(), "Plays".into(), "Assignment".into(), "Notes".into()]];
        rows.extend(
            group
                .rows
                .iter()
                .map(|r| vec![r.name.clone(), r.plays.clone(), r.assignment.clone(), r.notes.clone()]),
        );
        table(&mut out, "  ", &rows);
        for hand_over in &group.hand_overs {
            let _ = writeln!(out, "  Hand-over: {hand_over}");
        }
        out.push('\n');
    }
    for open in &report.open {
        let _ = writeln!(out, "{open}: no lineup yet\n");
    }
    out
}

fn teams_text(report: &Teams) -> String {
    let mut out = String::new();
    heading_text(&mut out, "Teams", &report.heading);
    let _ = writeln!(out, "Tech");
    if report.crew.is_empty() {
        let _ = writeln!(out, "  (no crew yet)");
    }
    team_text(&mut out, "  ", &report.crew);
    for set in &report.sets {
        let _ = writeln!(out, "\n{} · {}", set.name, set.times);
        if !set.vocals.is_empty() {
            let _ = writeln!(out, "  Vocals");
            team_text(&mut out, "    ", &set.vocals);
        }
        if !set.band.is_empty() {
            let _ = writeln!(out, "  Band");
            team_text(&mut out, "    ", &set.band);
        }
    }
    out
}

fn schedule_text(report: &Schedule) -> String {
    let mut out = String::new();
    heading_text(&mut out, &format!("{}'s schedule", report.name), &report.heading);
    if report.rows.is_empty() {
        let _ = writeln!(out, "Not on anything this night.");
    }
    for row in &report.rows {
        let monitor = if row.monitor.is_empty() {
            String::new()
        } else {
            format!(" · {}", row.monitor)
        };
        let _ = writeln!(out, "{} · {} · {}{monitor}", row.times, row.set, row.plays.join(", "));
        for song in &row.songs {
            let _ = writeln!(out, "    {song}");
        }
        if !row.notes.is_empty() {
            let _ = writeln!(out, "    Notes: {}", row.notes);
        }
    }
    out
}

#[cfg(test)]
mod tests;
