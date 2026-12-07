//! The expression language: small on purpose. A template is text with
//! `${path}` or `${path | format}` read live; a condition is a path, its
//! negation, or a path compared with a value; a colour is a theme token,
//! `#rrggbb`, or `${path}`. A path names one reading of Studio's state
//! ([`crate::readings::PATHS`]); nothing runs but these lookups.

use crate::{
    SurfaceError,
    readings::{Reading, Readings},
};

/// How a number is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    /// As it reads: a number to two places, trimmed.
    Plain,
    /// Seconds as `m:ss`.
    Time,
    /// 0 to 1 as `42%`.
    Percent,
    /// A whole number.
    Whole,
    /// To this many places.
    Places(u8),
    /// A gain (1 = 0 dB) as `-6.0 dB`.
    Decibels,
    /// Text in capitals.
    Upper,
}

impl Format {
    fn parse(word: &str) -> Result<Format, SurfaceError> {
        let word = word.trim();
        Ok(match word {
            "" => Format::Plain,
            "time" => Format::Time,
            "percent" => Format::Percent,
            "whole" => Format::Whole,
            "db" => Format::Decibels,
            "upper" => Format::Upper,
            _ => match word.strip_prefix("places ").and_then(|n| n.trim().parse().ok()) {
                Some(n) => Format::Places(n),
                None => return Err(SurfaceError::UnknownFormat { format: word.to_owned() }),
            },
        })
    }

    /// `reading` written this way.
    pub fn write(self, reading: &Reading) -> String {
        match (self, reading) {
            (Format::Upper, reading) => reading.text().to_uppercase(),
            (format, Reading::Number(n)) => number(format, *n),
            (_, reading) => reading.text(),
        }
    }
}

fn number(format: Format, n: f64) -> String {
    match format {
        Format::Time => {
            let whole = n.max(0.0).floor() as u64;
            format!("{}:{:02}", whole / 60, whole % 60)
        }
        Format::Percent => format!("{}%", (n * 100.0).round() as i64),
        Format::Whole => format!("{}", n.round() as i64),
        Format::Places(places) => format!("{n:.*}", usize::from(places)),
        Format::Decibels if n <= 0.0 => "-inf dB".to_owned(),
        Format::Decibels => format!("{:.1} dB", 20.0 * n.log10()),
        Format::Plain | Format::Upper => {
            let text = format!("{n:.2}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
    }
}

/// One piece of a template.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Text(String),
    Read { path: String, format: Format },
}

/// Text with `${path | format}` pieces.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pieces: Vec<Piece>,
}

impl Template {
    pub fn parse(text: &str) -> Result<Template, SurfaceError> {
        let mut pieces = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find("${") {
            if open > 0 {
                pieces.push(Piece::Text(rest[..open].to_owned()));
            }
            let inside = &rest[open + 2..];
            let close = inside.find('}').ok_or_else(|| SurfaceError::Unclosed { text: text.to_owned() })?;
            let (path, format) = inside[..close].split_once('|').unwrap_or((&inside[..close], ""));
            let path = path.trim();
            if path.is_empty() {
                return Err(SurfaceError::Unclosed { text: text.to_owned() });
            }
            pieces.push(Piece::Read {
                path: path.to_owned(),
                format: Format::parse(format)?,
            });
            rest = &inside[close + 1..];
        }
        if !rest.is_empty() {
            pieces.push(Piece::Text(rest.to_owned()));
        }
        Ok(Template { pieces })
    }

    /// The paths it reads.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Read { path, .. } => Some(path.as_str()),
            Piece::Text(_) => None,
        })
    }

    /// It written with `readings`: a path not read now is written empty.
    pub fn render(&self, readings: &Readings) -> String {
        let mut out = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Read { path, format } => {
                    if let Some(reading) = readings.get(path) {
                        out.push_str(&format.write(reading));
                    }
                }
            }
        }
        out
    }

    /// The one reading it is, when it's only `${path}` (a colour, a fader's value).
    pub fn sole(&self) -> Option<&str> {
        match self.pieces.as_slice() {
            [Piece::Read { path, .. }] => Some(path),
            _ => None,
        }
    }
}

/// `text` written with `readings`, or `text` itself when it isn't a template.
pub fn render(text: &str, readings: &Readings) -> String {
    Template::parse(text).map_or_else(|_| text.to_owned(), |template| template.render(readings))
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compare {
    Equal,
    NotEqual,
    Above,
    Below,
}

/// When something holds: `path`, `!path`, or `path == value`, `!=`, `>`, `<`.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    path: String,
    not: bool,
    against: Option<(Compare, String)>,
}

impl Condition {
    pub fn parse(text: &str) -> Result<Condition, SurfaceError> {
        let text = text.trim();
        let text = text.strip_prefix("${").and_then(|t| t.strip_suffix('}')).unwrap_or(text).trim();
        for (word, compare) in [
            ("==", Compare::Equal),
            ("!=", Compare::NotEqual),
            (">", Compare::Above),
            ("<", Compare::Below),
        ] {
            if let Some((path, value)) = text.split_once(word) {
                let path = path.trim();
                if path.is_empty() {
                    return Err(SurfaceError::BadCondition { text: text.to_owned() });
                }
                return Ok(Condition {
                    path: path.to_owned(),
                    not: false,
                    against: Some((compare, value.trim().trim_matches('"').to_owned())),
                });
            }
        }
        let (not, path) = text.strip_prefix('!').map_or((false, text), |path| (true, path.trim()));
        if path.is_empty() || path.contains(char::is_whitespace) {
            return Err(SurfaceError::BadCondition { text: text.to_owned() });
        }
        Ok(Condition {
            path: path.to_owned(),
            not,
            against: None,
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether it holds now: a path not read now is false (its negation true).
    pub fn holds(&self, readings: &Readings) -> bool {
        let reading = readings.get(&self.path);
        let held = match (&self.against, reading) {
            (None, reading) => reading.is_some_and(Reading::truthy),
            (Some(_), None) => false,
            (Some((compare, value)), Some(reading)) => {
                let numbers = reading.number().zip(value.parse::<f64>().ok());
                match (compare, numbers) {
                    (Compare::Above, Some((a, b))) => a > b,
                    (Compare::Below, Some((a, b))) => a < b,
                    (Compare::Equal, Some((a, b))) => (a - b).abs() < 1e-9,
                    (Compare::NotEqual, Some((a, b))) => (a - b).abs() >= 1e-9,
                    (Compare::Equal, None) => reading.text() == *value,
                    (Compare::NotEqual, None) => reading.text() != *value,
                    (Compare::Above | Compare::Below, None) => false,
                }
            }
        };
        held != self.not
    }
}

/// Whether `condition` holds, an unreadable one never.
pub fn holds(condition: &str, readings: &Readings) -> bool {
    Condition::parse(condition).is_ok_and(|condition| condition.holds(readings))
}

/// A colour as written: a token for the theme to answer, or CSS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Colour {
    /// A theme token (`accent`, `surface.raised`).
    Token(String),
    /// CSS as is (`#ff8800`).
    Css(String),
}

impl Colour {
    /// `text` read with `readings`: `${path}` its reading (a colour or a
    /// token), `#…` CSS, else a token.
    pub fn read(text: &str, readings: &Readings) -> Colour {
        let text = text.trim();
        let text = match Template::parse(text).ok().as_ref().and_then(Template::sole) {
            Some(path) => match readings.get(path) {
                Some(Reading::Colour(css)) => return Colour::Css(css.clone()),
                Some(reading) => reading.text(),
                None => String::new(),
            },
            None => text.to_string(),
        };
        if text.starts_with('#') || text.starts_with("rgb") {
            Colour::Css(text)
        } else {
            Colour::Token(text)
        }
    }
}
