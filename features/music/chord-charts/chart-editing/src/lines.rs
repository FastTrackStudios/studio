//! The chart edits that write lines of their own rather than a bar's
//! chords: a bar's cue (a text cue before its chords, an instrument's on
//! the line above), a new section (its header and its empty bars), and
//! the header's lines (the title and subtitle, who wrote the chart down,
//! the count-in).

use chart::{ChartRefusal, HeaderField};
use chord_chart::Chart;
use chord_chart::chart::cues::InstrumentGroup;
use keyflow_lang::edit::ChordBar;

use crate::text::{block, header, header_name, is_key_token, sections, splice};

/// A chart's header as its fields show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// The title line, its subtitle taken out (`Fire - Nights Out`).
    pub title: String,
    /// `\subtitle`'s, else the title line's `(…)`.
    pub subtitle: String,
    /// Who wrote the chart down.
    pub credit: String,
    /// The count-in's bars, as written.
    pub count: String,
    /// The clef named on the header line, as written.
    pub clef: String,
    /// `\part`'s: whose part it is.
    pub part: String,
}

/// The header of the chart `text`, as its fields show it.
#[must_use]
pub fn header_of(text: &str) -> Header {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .collect();
    let title = lines.first().copied().filter(|line| is_title(line));
    let titled = || lines.iter().find_map(|line| directive(line, "\\title")).unwrap_or_default();
    let (name, had, rest) = title.map_or_else(|| (titled(), None, ""), title_parts);
    let subtitle = lines
        .iter()
        .find_map(|line| directive(line, "\\subtitle"))
        .or(had)
        .unwrap_or_default();
    let part = lines
        .iter()
        .find_map(|line| directive(line, "\\part"))
        .unwrap_or_default()
        .to_owned();
    let credit = lines
        .iter()
        .find(|line| line.to_lowercase().starts_with("transcribed by"))
        .map(|line| line["transcribed by".len()..].trim().to_owned())
        .unwrap_or_default();
    let count = lines
        .iter()
        .find_map(|line| line.strip_prefix("Count "))
        .map(|n| n.trim().to_owned())
        .unwrap_or_default();
    // Above the first section only: a chart's `bass` further down is a cue.
    let clef = text
        .lines()
        .map(str::trim)
        .skip_while(|line| line.is_empty() || line.starts_with(';'))
        .skip(usize::from(title.is_some()))
        .take_while(|line| !line.is_empty())
        .find(|line| is_key_line(line))
        .and_then(|line| line.split_whitespace().find(|word| is_clef(word)))
        .map(|clef| if clef == "perc" { "percussion" } else { clef })
        .unwrap_or_default()
        .to_owned();
    Header {
        title: format!("{}{rest}", unquoted(name)),
        subtitle: subtitle.to_owned(),
        credit,
        count,
        clef,
        part,
    }
}

/// A clef as a header line names it.
pub(crate) fn is_clef(word: &str) -> bool {
    chart::CLEFS.contains(&word) || word == "perc"
}

/// A tempo as a header line writes it (`97bpm`, `4.=72bpm`, `4=100`).
pub(crate) fn is_tempo(word: &str) -> bool {
    (word.ends_with("bpm") || word.ends_with("BPM") || word.contains('=')) && chord_chart::time::Tempo::parse_text(word).is_some()
}

/// Whether a chart's first line, `line`, is its title: a chart nobody has
/// named begins with what its header says instead.
fn is_title(line: &str) -> bool {
    let line = line.trim();
    // A key alone (`A`) is a title, and so is a fraction no meter is (`24/7`).
    let is_meter = |word: &str| {
        word.split_once('/')
            .is_some_and(|(_, value)| value.parse::<u8>().is_ok_and(u8::is_power_of_two))
    };
    let says_more = |word: &str| word.starts_with('#') || word.eq_ignore_ascii_case("bpm") || is_tempo(word) || is_meter(word);
    !((is_key_line(line) && line.split_whitespace().any(says_more))
        || line.starts_with('\\')
        || line.to_lowercase().starts_with("transcribed by"))
}

/// Whether `line` is the header's line of key, tempo, meter and clef
/// (`#G 97bpm 4/4 treble`, `#G 97 BPM 4/4 ; live`).
fn is_key_line(line: &str) -> bool {
    let line = said(line).0;
    let is_meter = |word: &str| {
        word.split_once('/')
            .is_some_and(|(a, b)| a.parse::<u8>().is_ok() && b.parse::<u8>().is_ok())
    };
    let is_key = |word: &str| chart::is_key(word) || is_key_token(word);
    // `97 BPM`, the number and its word apart.
    let apart = line.split_whitespace().any(|word| word.eq_ignore_ascii_case("bpm"));
    let of_tempo = |word: &str| apart && (word.eq_ignore_ascii_case("bpm") || word.parse::<f64>().is_ok());
    let mut words = line.split_whitespace().peekable();
    words.peek().is_some() && words.all(|word| is_meter(word) || is_tempo(word) || of_tempo(word) || is_key(word) || is_clef(word))
}

/// What a line says, and the comment after it (`; live`).
fn said(line: &str) -> (&str, &str) {
    line.split_at(line.find(';').unwrap_or(line.len()))
}

/// A title line's parts: its name, its `(Subtitle)` if it has one, and
/// what follows the name (` - Artist`).
fn title_parts(line: &str) -> (&str, Option<&str>, &str) {
    let line = line.trim();
    let (named, rest) = line.split_at(line.find(" - ").unwrap_or(line.len()));
    match (named.find('('), named.rfind(')')) {
        (Some(open), Some(close)) if open < close => (named[..open].trim_end(), Some(named[open + 1..close].trim()), rest),
        _ => (named.trim_end(), None, rest),
    }
}

/// A name without the quotes a title line has one in when it would read as
/// music without them (`"1901" - Phoenix`, `"Chorus"`).
fn unquoted(name: &str) -> &str {
    let inner = name.strip_prefix('"').and_then(|name| name.strip_suffix('"'));
    inner.filter(|name| !name.is_empty()).unwrap_or(name)
}

/// The chart `text` called `name`: its title's name only, its subtitle and
/// its artist kept.
///
/// # Errors
///
/// The text doesn't read, or `name` is blank.
pub fn retitled(text: &str, name: &str) -> Result<String, ChartRefusal> {
    let title = text
        .lines()
        .find(|line| !line.trim().is_empty() && !line.trim_start().starts_with(';'))
        .unwrap_or("");
    let artist = title_parts(title).2;
    crate::edit_text(
        text,
        &chart::ChartAction::SetHeader {
            field: HeaderField::Title,
            value: format!("{name}{artist}"),
        },
    )
}

/// The value of the header directive `name` (`\subtitle`) if `line` is
/// it: `\subtitle "Live"` is `Live`.
fn directive<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let value = line.trim().strip_prefix(name)?;
    value.starts_with([' ', '\t']).then(|| value.trim().trim_matches('"'))
}

/// What the setting `key` is set to, if `line` sets it: `\swing = 0.6` and
/// `\swing 0.6` are both `0.6`.
fn setting<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let line = line.trim().strip_prefix('\\')?;
    let end = line.find(|c: char| c == '=' || c.is_whitespace())?;
    let (name, value) = line.split_at(end);
    name.eq_ignore_ascii_case(key)
        .then(|| value.trim_start().trim_start_matches('=').trim().trim_matches('"'))
}

/// What the header of `text` sets `field` to, one that is a setting; blank
/// when it doesn't (and `-` for a footer of nothing).
#[must_use]
pub fn setting_of(text: &str, field: HeaderField) -> String {
    let Some(key) = field.directive() else { return String::new() };
    let set = text.lines().find_map(|line| setting(line, key));
    match (field, set) {
        (HeaderField::Footer, Some("")) => "-".to_owned(),
        (_, set) => set.unwrap_or_default().to_owned(),
    }
}

/// Bar `bar`'s cue set to `cue`, in the place of the one like it there:
///
/// - `Tracks only`: words for the band, under the bar (`"Tracks only" C`);
///   `^Lift`: over it (`^"Lift" C`). After what the bar's text opens with, a
///   tempo or an ending.
/// - `@drums Fill`: the drums' (`@drums "Fill"`, on the line above the bar),
///   beside the other instruments'; `@drums:3 Fill` on beat 3; `@drums`
///   alone takes theirs off.
/// - `""`: the words under the bar gone, and nothing else.
/// - Blank: every cue of the bar gone.
pub fn set_cue(text: &str, chart: &Chart, bar: u32, cue: &str) -> Result<String, ChartRefusal> {
    use crate::marks::{line_above, on_a_line_of_its_own, span, words_cue_replaced};
    let cue = cue.trim();
    let (start, end) = span(text, chart, bar)?;
    let instrument = cue
        .strip_prefix('@')
        .map(|rest| rest.split_once(char::is_whitespace).unwrap_or((rest, "")));
    let text = match (instrument, cue.strip_prefix('^')) {
        _ if cue == "\"\"" => words_cue_replaced(text, start, end, Some(("", false))),
        (Some(_), _) => text.to_owned(),
        (None, Some(over)) => words_cue_replaced(text, start, end, Some((over.trim(), true))),
        (None, None) => words_cue_replaced(text, start, end, (!cue.is_empty()).then_some((cue, false))),
    };
    let edited = match instrument {
        Some((who, words)) => {
            let words = words.trim();
            line_above(
                &text,
                start,
                |line| cued(line).is_some_and(|had| had == cued_as(who)),
                (!words.is_empty()).then(|| format!("@{who} \"{words}\"")),
            )
        }
        None if cue.is_empty() => line_above(&text, start, |line| line.starts_with('@'), None),
        None => Some(text),
    };
    edited.ok_or_else(|| on_a_line_of_its_own(bar))
}

/// Whose a cue line (`@drums:3 "Fill"`) is, and the beat it is on.
fn cued(line: &str) -> Option<(InstrumentGroup, &str)> {
    let rest = line.strip_prefix('@')?;
    Some(cued_as(rest[..rest.find('"').unwrap_or(rest.len())].trim()))
}

/// `drums:3` as whose cue it is and its beat (`drums`: none said).
fn cued_as(who: &str) -> (InstrumentGroup, &str) {
    let (name, beat) = who.split_once(':').unwrap_or((who, ""));
    (InstrumentGroup::parse(name), beat)
}

/// A new section called `name` (a note in brackets after it) of `bars`
/// empty bars, after drawn section `after` (0: before the first).
pub fn add_section(text: &str, chart: &Chart, after: u32, name: &str, bars: u32) -> Result<String, ChartRefusal> {
    let drawn = sections(chart);
    let (name, note) = match name.trim().split_once('(') {
        Some((name, note)) => (name.trim(), format!(" ({}", note.trim())),
        None => (name.trim(), String::new()),
    };
    let meter_of = |s: usize| {
        chart.sections[s]
            .measures()
            .last()
            .map_or((4, 4), |m| if m.time_signature.0 == 0 { (4, 4) } else { m.time_signature })
    };
    // After it: not its last bar's, when that is that one bar's alone.
    let goes_on = |s: usize| {
        let bars = crate::bars::bars_of(chart, s);
        bars.last()
            .map_or_else(|| meter_of(s), |last| crate::bars::meter_at(text, chart, last, true))
    };
    let (at, meter) = match after {
        0 => {
            let first = *drawn.first().ok_or(ChartRefusal::NoChart)?;
            (header(text, chart, first)?.0, meter_of(first))
        }
        n => {
            let s = *drawn.get(n as usize - 1).ok_or(ChartRefusal::NoSuchSection { section: n })?;
            (block(text, chart, s)?.1, goes_on(s))
        }
    };
    let new = section_text(name, &note, bars, meter)?;
    // A blank line between sections, either side.
    let before = &text[..at];
    let lead = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let trail = if text[at..].trim().is_empty() || text[at..].starts_with('\n') {
        ""
    } else {
        "\n"
    };
    Ok(splice(text, vec![((at, at), format!("{lead}{new}{trail}"))]))
}

/// A chart's first section, in a chart with nothing written yet: under
/// the header a new chart starts with (an untitled chart in C at 120 in
/// 4/4, as Keyflow's new chart), the title and the rest set after.
pub fn first_section(name: &str, bars: u32) -> Result<String, ChartRefusal> {
    let (name, note) = match name.trim().split_once('(') {
        Some((name, note)) => (name.trim(), format!(" ({}", note.trim())),
        None => (name.trim(), String::new()),
    };
    Ok(format!("Untitled\n#C 120bpm 4/4\n\n{}", section_text(name, &note, bars, (4, 4))?))
}

/// A section's header (`name bars (note)`) and its bars, each empty.
fn section_text(name: &str, note: &str, bars: u32, meter: (u8, u8)) -> Result<String, ChartRefusal> {
    let empty = ChordBar::empty(meter)
        .to_text()
        .map_err(|why| ChartRefusal::CannotEdit { bar: 0, why })?;
    let mut new = format!("{} {bars}{note}\n", header_name(name));
    for _ in 0..bars {
        new.push_str(&empty);
        new.push('\n');
    }
    Ok(new)
}

/// The header line `field` written as `value` (blank: taken off; the title
/// stays).
pub fn set_header(text: &str, chart: &Chart, field: HeaderField, value: &str) -> Result<String, ChartRefusal> {
    let value = value.trim();
    let lines: Vec<(usize, &str)> = text
        .split_inclusive('\n')
        .scan(0, |at, line| {
            let start = *at;
            *at += line.len();
            Some((start, line))
        })
        .collect();
    // The header: the lines before the first section (or the count-in).
    let first_section = sections(chart)
        .first()
        .map(|s| header(text, chart, *s))
        .transpose()?
        .map_or(text.len(), |(start, _)| start);
    let counts =
        |line: &str| line.trim_start().starts_with("Count ") && line.split_whitespace().nth(1).is_some_and(|n| n.parse::<u8>().is_ok());
    let first_section = lines
        .iter()
        .find(|(_, line)| counts(line))
        .map_or(first_section, |(start, _)| first_section.min(*start));
    let head: Vec<&(usize, &str)> = lines
        .iter()
        .filter(|(start, line)| *start < first_section && !line.trim().is_empty() && !line.trim_start().starts_with(';'))
        .collect();
    let range = |(start, line): &(usize, &str)| (*start, start + line.len());
    let named = head.first().is_some_and(|(_, line)| is_title(line));
    // What the header's lines go under: its title, or in a chart nobody has
    // named yet its first line.
    let title = head.first().copied();
    match field {
        HeaderField::Title => {
            let value = value.replace('"', "");
            if value.is_empty() {
                return Err(ChartRefusal::NoName);
            }
            // The chart with `line` in place of `at`, if it is called `name` then.
            // `Chorus` or `7/8` on the first line is music: in quotes it's a name.
            let called = |name: &str, more: &str, at: (usize, usize), others: Vec<((usize, usize), String)>| {
                // It opens with brackets (`(I Can't Get No) …`): as it was typed.
                if name.is_empty() {
                    return Ok(splice(text, others.into_iter().chain([(at, format!("{more}\n"))]).collect()));
                }
                [format!("{name}{more}\n"), format!("\"{name}\"{more}\n")]
                    .into_iter()
                    .map(|line| splice(text, others.iter().cloned().chain([(at, line)]).collect()))
                    .find(|text| {
                        crate::bars::read(text).is_ok_and(|now| {
                            let titled = now.metadata.title.as_deref().is_some_and(|title| title.starts_with(name));
                            titled && now.sections.len() <= chart.sections.len()
                        })
                    })
                    .ok_or_else(|| ChartRefusal::NotAMark {
                        why: format!("a chart can't be called {name}"),
                    })
            };
            if !named {
                // Named by its directive alone: that is what is changed.
                if let Some(titled) = head.iter().find(|(_, line)| directive(line, "\\title").is_some()) {
                    return Ok(splice(text, vec![(range(titled), format!("\\title \"{value}\"\n"))]));
                }
                let at = title.map_or(first_section, |(start, _)| *start);
                let (name, _, _) = title_parts(&value);
                return called(name, &value[name.len()..], (at, at), Vec::new());
            }
            let title = title.ok_or(ChartRefusal::NoChart)?;
            let (_, had, _) = title_parts(title.1);
            let (name, typed, rest) = title_parts(&value);
            let subtitled = head.iter().any(|(_, line)| directive(line, "\\subtitle").is_some());
            // A subtitle on the line stays there unless one was typed.
            let more = match (typed, had) {
                (None, Some(had)) if !subtitled => format!(" ({had}){rest}"),
                _ => value[name.len()..].to_owned(),
            };
            let mut edits = Vec::new();
            if let Some(titled) = head.iter().find(|(_, line)| directive(line, "\\title").is_some()) {
                edits.push((range(titled), format!("\\title \"{name}\"\n")));
            }
            called(name, &more, range(title), edits)
        }
        HeaderField::Subtitle => {
            let title = title.ok_or(ChartRefusal::NoChart)?;
            let value = value.replace('"', "");
            if !named {
                return match value.is_empty() {
                    true => Ok(text.to_owned()),
                    false => Err(ChartRefusal::NotAMark {
                        why: "a subtitle goes under a title: name the chart first".to_owned(),
                    }),
                };
            }
            let (name, _, rest) = title_parts(title.1);
            // Said once: in `\subtitle`, not also in the line's `(…)`.
            let mut edits = vec![(range(title), format!("{name}{rest}\n"))];
            let titled = head.iter().find(|(_, line)| directive(line, "\\title").is_some());
            let subtitled = head.iter().find(|(_, line)| directive(line, "\\subtitle").is_some());
            let new = format!("\\subtitle \"{value}\"\n");
            match (subtitled, value.is_empty()) {
                (Some(line), true) => edits.push((range(line), String::new())),
                (Some(line), false) => edits.push((range(line), new)),
                (None, true) => {}
                // With the title as a directive too, as charts write it:
                // under the title line and who wrote it down.
                (None, false) => match titled {
                    Some(line) => {
                        let at = range(line).1;
                        edits.push(((at, at), new));
                    }
                    None => {
                        let credit = head
                            .iter()
                            .find(|(_, line)| line.trim().to_lowercase().starts_with("transcribed by"));
                        let at = range(credit.copied().unwrap_or(title)).1;
                        edits.push(((at, at), format!("\\title \"{}\"\n{new}", unquoted(name))));
                    }
                },
            }
            Ok(splice(text, edits))
        }
        HeaderField::Credit => {
            let credit = head
                .iter()
                .find(|(_, line)| line.trim().to_lowercase().starts_with("transcribed by"));
            let named = value
                .strip_prefix("Transcribed By")
                .or_else(|| value.strip_prefix("Transcribed by"))
                .unwrap_or(value)
                .trim();
            let new = if named.is_empty() {
                String::new()
            } else {
                format!("Transcribed By {named}\n")
            };
            match (credit, title) {
                (Some(credit), _) => Ok(splice(text, vec![(range(credit), new)])),
                (None, Some(title)) => {
                    let at = range(title).1;
                    Ok(splice(text, vec![((at, at), new)]))
                }
                (None, None) => Err(ChartRefusal::NoChart),
            }
        }
        HeaderField::Clef => {
            if !value.is_empty() && !chart::CLEFS.contains(&value) {
                return Err(ChartRefusal::NotAMark {
                    why: "a chart's clef is bass, treble, alto, tenor or percussion".to_owned(),
                });
            }
            // On the line that says the key and the meter; a chart with none
            // gets one, its meter said with it.
            match head.iter().skip(usize::from(named)).find(|(_, line)| is_key_line(line)) {
                Some(line) => {
                    let (music, comment) = said(line.1.trim_end());
                    let mut words: Vec<&str> = music.split_whitespace().filter(|word| !is_clef(word)).collect();
                    if !value.is_empty() {
                        words.push(value);
                    }
                    words.extend(Some(comment).filter(|comment| !comment.is_empty()));
                    let new = if words.is_empty() {
                        String::new()
                    } else {
                        format!("{}\n", words.join(" "))
                    };
                    Ok(splice(text, vec![(range(line), new)]))
                }
                None if value.is_empty() => Ok(text.to_owned()),
                None => {
                    let credit = head
                        .iter()
                        .find(|(_, line)| line.trim().to_lowercase().starts_with("transcribed by"));
                    let at = credit.copied().or(title).map_or(first_section, |line| range(line).1);
                    let (top, bottom) = chart.initial_time_signature.map_or((4, 4), |ts| (ts.numerator, ts.denominator));
                    Ok(splice(text, vec![((at, at), format!("{top}/{bottom} {value}\n"))]))
                }
            }
        }
        HeaderField::Part => {
            let value = value.replace('"', "");
            let new = if value.is_empty() {
                String::new()
            } else {
                format!("\\part \"{value}\"\n")
            };
            if let Some(line) = head.iter().find(|(_, line)| directive(line, "\\part").is_some()) {
                return Ok(splice(text, vec![(range(line), new)]));
            }
            // Under the title, who wrote it down, and the title's directives.
            let above = |line: &str| {
                line.trim().to_lowercase().starts_with("transcribed by")
                    || ["\\title", "\\subtitle"].iter().any(|name| directive(line, name).is_some())
            };
            let under = head.iter().rev().find(|(_, line)| above(line)).copied().or(title);
            let at = under.map_or(first_section, |line| range(line).1);
            Ok(splice(text, vec![((at, at), new)]))
        }
        HeaderField::Swing
        | HeaderField::StaffSize
        | HeaderField::BarsPerLine
        | HeaderField::Paper
        | HeaderField::Footer
        | HeaderField::CourtesySigns
        | HeaderField::Fretboards
        | HeaderField::Frets => {
            let key = field.directive().unwrap_or_default();
            let usual = match field {
                HeaderField::Swing => value.eq_ignore_ascii_case("straight"),
                HeaderField::CourtesySigns => value.eq_ignore_ascii_case("true"),
                HeaderField::StaffSize => value.trim_end_matches('%').trim() == "100",
                _ => false,
            };
            let new = match field {
                _ if value.is_empty() || usual => String::new(),
                HeaderField::Frets => format!("\\{key} = \"{}\"\n", value.replace('"', "")),
                HeaderField::Footer => {
                    let words = if value == "-" { "" } else { value };
                    format!("\\{key} = \"{}\"\n", words.replace('"', ""))
                }
                _ => format!("\\{key} = {}\n", value.to_lowercase()),
            };
            if !new.is_empty() {
                // What it can be is the settings' own to say.
                chord_chart::chart::settings::ChartSettings::new()
                    .parse_setting_line(&new)
                    .map_err(|why| ChartRefusal::NotAMark { why })?;
            }
            match head.iter().find(|(_, line)| setting(line, key).is_some()) {
                Some(line) => Ok(splice(text, vec![(range(line), new)])),
                None => {
                    // Under the last line the header has.
                    let last = head.last().copied().ok_or(ChartRefusal::NoChart)?;
                    let at = range(last).1;
                    let new = if text[..at].ends_with('\n') || new.is_empty() {
                        new
                    } else {
                        format!("\n{new}")
                    };
                    Ok(splice(text, vec![((at, at), new)]))
                }
            }
        }
        HeaderField::CountIn => {
            let bars: u8 = if value.is_empty() {
                0
            } else {
                value.parse().map_err(|_| ChartRefusal::NotAMark {
                    why: "a count-in is 0 to 8 bars".to_owned(),
                })?
            };
            let count = lines.iter().find(|(_, line)| counts(line));
            let new = if bars == 0 { String::new() } else { format!("Count {bars}\n") };
            match count {
                Some(found) => {
                    // A count-in taken off takes the blank line after it too.
                    let (start, mut end) = range(found);
                    if new.is_empty() && text[end..].starts_with('\n') {
                        end += 1;
                    }
                    Ok(splice(text, vec![((start, end), new)]))
                }
                None if bars == 0 => Ok(text.to_owned()),
                None => Ok(splice(text, vec![((first_section, first_section), format!("{new}\n"))])),
            }
        }
    }
}
