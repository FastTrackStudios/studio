//! A person's file (`<key>.person`) and a team's (`<id>.team`) as text:
//! Styx, one field a line in a fixed order, what's at its default left
//! out, a `version` line first; refused with the line and column of
//! what's wrong. One format for both stores that keep people in a folder
//! (`people-files` and, beside the setlists, `setlist-files`).
//!
//! ```text
//! // A person: Studio reads and writes it.
//! version 2
//! key lee-cho
//! name "Lee Cho"
//! seats (guitar sax)
//! account "usr_4821"
//! ```
//!
//! ```text
//! // A team: Studio reads and writes it. People are named by their key.
//! version 2
//! id tech
//! name "Tech crew"
//! org the-band
//! people ({person tess-vale, access owner} ollie-sand)
//! ```
//!
//! A plain member is only their key, as in every roster from before
//! [`Access`]: those files read, and are written, as they were.

use std::fmt::Write as _;

use people::{Access, Member, OrgId, Person, PersonKey, SeatId, Team, TeamId};
use styx_tree::{Payload, Span, Value};

/// The format's version (the setlists' files', which these sit beside):
/// the number on the `version` line. Version 1 is still read.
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
    #[error("{why}")]
    Refused { why: String },
}

// ── writing ─────────────────────────────────────────────────────────────

/// A key, bare unless it would read back as a number or a flag.
fn key(value: &str) -> String {
    let bare = people::is_key(value) && !matches!(value, "true" | "false") && value.parse::<f64>().is_err();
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

fn line(out: &mut String, name: &str, value: &str) {
    let _ = writeln!(out, "{name} {value}"); // writing to a String never fails
}

fn list(values: impl Iterator<Item = String>) -> String {
    format!("({})", values.collect::<Vec<_>>().join(" "))
}

/// A person's file.
pub fn person_to_text(person: &Person) -> String {
    let Person {
        key: person_key,
        name,
        seats,
        contact,
        colour,
        notes,
        account,
    } = person;
    let mut out = format!("// A person: Studio reads and writes it.\nversion {VERSION}\n");
    line(&mut out, "key", &key(&person_key.0));
    line(&mut out, "name", &quoted(name));
    if !seats.is_empty() {
        line(&mut out, "seats", &list(seats.iter().map(|seat| key(&seat.0))));
    }
    if !contact.is_empty() {
        line(&mut out, "contact", &quoted(contact));
    }
    if let Some(value) = colour {
        line(&mut out, "colour", &format!("#{value:06x}"));
    }
    if let Some(account) = account {
        line(&mut out, "account", &quoted(account));
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
    }
    out
}

/// A team's file.
pub fn team_to_text(team: &Team) -> String {
    let Team {
        id,
        name,
        people,
        notes,
        org,
    } = team;
    let mut out = format!("// A team: Studio reads and writes it. People are named by their key.\nversion {VERSION}\n");
    line(&mut out, "id", &key(&id.0));
    line(&mut out, "name", &quoted(name));
    if let Some(org) = org {
        line(&mut out, "org", &key(&org.0));
    }
    if !people.is_empty() {
        line(&mut out, "people", &list(people.iter().map(member)));
    }
    if !notes.is_empty() {
        line(&mut out, "notes", &quoted(notes));
    }
    out
}

fn member(Member { person, access }: &Member) -> String {
    let word = match access {
        Access::Member => return key(&person.0),
        Access::Guest => "guest",
        Access::Planner => "planner",
        Access::Owner => "owner",
    };
    format!("{{person {}, access {word}}}", key(&person.0))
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

impl Reader<'_> {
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

    fn scalar<'v>(&self, value: &'v Value, what: &'static str) -> Result<&'v str> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Scalar(scalar))) => Ok(&scalar.text),
            _ => Err(self.expected(value, what)),
        }
    }

    fn text(&self, value: &Value) -> Result<String> {
        self.scalar(value, "text").map(Into::into)
    }

    fn sequence<'v>(&self, value: &'v Value) -> Result<&'v [Value]> {
        match (&value.tag, &value.payload) {
            (None, Some(Payload::Sequence(sequence))) => Ok(&sequence.items),
            _ => Err(self.expected(value, "a list ( … )")),
        }
    }

    fn colour(&self, value: &Value) -> Result<u32> {
        const WHAT: &str = "a colour (#rrggbb)";
        let digits = self.scalar(value, WHAT)?.strip_prefix('#').filter(|hex| hex.len() == 6);
        digits
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .ok_or_else(|| self.expected(value, WHAT))
    }

    /// `amy-north`, or `{person amy-north, access owner}`.
    fn member(&self, value: &Value) -> Result<Member> {
        const WHAT: &str = "someone on the team (amy-north or {person amy-north, access owner})";
        if let Ok(person) = self.scalar(value, WHAT) {
            return Ok(PersonKey::new(person).into());
        }
        let mut fields = self.fields(value, WHAT)?;
        let person = PersonKey(self.text(self.required(&mut fields, "person")?)?);
        let access = fields.take("access").map(|v| self.access(v)).transpose()?.unwrap_or_default();
        self.finish(fields)?;
        Ok(Member { person, access })
    }

    fn access(&self, value: &Value) -> Result<Access> {
        const WHAT: &str = "what they may do (owner, planner, member, guest)";
        match self.scalar(value, WHAT)? {
            "owner" => Ok(Access::Owner),
            "planner" => Ok(Access::Planner),
            "member" => Ok(Access::Member),
            "guest" => Ok(Access::Guest),
            _ => Err(self.expected(value, WHAT)),
        }
    }

    fn fields<'v>(&self, value: &'v Value, what: &'static str) -> Result<Fields<'v>> {
        let Some(Payload::Object(object)) = value.payload.as_ref().filter(|_| value.tag.is_none()) else {
            return Err(self.expected(value, what));
        };
        let entries = object
            .entries
            .iter()
            .map(|entry| Ok((self.scalar(&entry.key, "a field name")?, entry.key.span, &entry.value, false)));
        Ok(Fields {
            entries: entries.collect::<Result<_>>()?,
            span: value.span,
        })
    }

    fn required<'v>(&self, fields: &mut Fields<'v>, name: &'static str) -> Result<&'v Value> {
        fields
            .take(name)
            .ok_or_else(|| self.error(fields.span, Problem::Missing { field: name }))
    }

    fn finish(&self, fields: Fields<'_>) -> Result<()> {
        match fields.entries.iter().find(|(.., used)| !used) {
            Some((name, at, ..)) => Err(self.error(*at, Problem::UnknownField { name: (*name).into() })),
            None => Ok(()),
        }
    }
}

/// Parse `text` and hand its top-level fields, version checked, to `read`.
fn parse<T>(text: &str, read: impl FnOnce(&Reader<'_>, &mut Fields<'_>) -> Result<T>) -> Result<T> {
    let reader = Reader { text };
    let root = styx_tree::parse(text).map_err(|why| {
        let end = Span {
            start: text.len() as u32,
            end: text.len() as u32,
        };
        let span = match &why {
            styx_tree::BuildError::Parse(_, span) => *span,
            styx_tree::BuildError::UnexpectedEvent(_) | styx_tree::BuildError::UnclosedStructure | styx_tree::BuildError::EmptyDocument => {
                end
            }
        };
        reader.error(Some(span), Problem::Syntax { why: why.to_string() })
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

/// A person from their file's text.
///
/// # Errors
///
/// It isn't a person's file, or holds what a person can't: where, and why.
pub fn person_from_text(text: &str) -> Result<Person> {
    parse(text, |reader, fields| {
        let key_value = reader.required(fields, "key")?;
        let mut person = Person::named(&reader.text(key_value)?, &reader.text(reader.required(fields, "name")?)?);
        if let Some(v) = fields.take("seats") {
            person.seats = reader
                .sequence(v)?
                .iter()
                .map(|seat| reader.text(seat).map(SeatId))
                .collect::<Result<_>>()?;
        }
        person.contact = fields.take("contact").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
        person.colour = fields.take("colour").map(|v| reader.colour(v)).transpose()?;
        person.account = fields.take("account").map(|v| reader.text(v)).transpose()?;
        person.notes = fields.take("notes").map(|v| reader.text(v)).transpose()?.unwrap_or_default();
        person.check().map_err(|why| reader.refused(key_value, why))?;
        Ok(person)
    })
}

/// A team from its file's text.
///
/// # Errors
///
/// It isn't a team's file, or holds what a team can't: where, and why.
/// Someone on it whose own file isn't here (not synced yet) is no error.
pub fn team_from_text(text: &str) -> Result<Team> {
    parse(text, |reader, fields| {
        let id_value = reader.required(fields, "id")?;
        let team = Team {
            id: TeamId(reader.text(id_value)?),
            name: reader.text(reader.required(fields, "name")?)?,
            org: fields.take("org").map(|v| reader.text(v).map(OrgId)).transpose()?,
            people: match fields.take("people") {
                Some(v) => reader.sequence(v)?.iter().map(|one| reader.member(one)).collect::<Result<_>>()?,
                None => Vec::new(),
            },
            notes: fields.take("notes").map(|v| reader.text(v)).transpose()?.unwrap_or_default(),
        };
        team.check(|_| true).map_err(|why| reader.refused(id_value, why))?;
        Ok(team)
    })
}

#[cfg(test)]
mod tests;
