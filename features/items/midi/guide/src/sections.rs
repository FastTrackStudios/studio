//! A song's sections, as the guide reads them: each region's name parsed
//! into a section kind and number as old Studio's song builder parsed it
//! (`engine-domain/src/song/builder.rs:1407` `parse_section_name` at
//! `6985ad98f`), and the song read from the project's regions and markers.

use chord_chart::sections::SectionType;
use marker::{Marker, Region};
use midi_conventions::Cue;

/// One section of a song.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// Seconds.
    pub start: f64,
    pub end: f64,
    /// Its kind: `Verse`, `Pre-Chorus`, a custom name (`Groove`).
    pub kind: SectionType,
    /// Its number: `Verse 2` is 2, `IN B` is 2.
    pub number: Option<u32>,
    /// Whether its cue is spoken: every section's is but the ring-out's
    /// ([`Section::ring_out`]).
    pub announced: bool,
}

impl Section {
    /// A section from a region's name.
    pub fn named(start: f64, end: f64, name: &str) -> Section {
        let (kind, number) = parse_name(name);
        Section {
            start,
            end,
            kind,
            number,
            announced: true,
        }
    }

    /// The song's ring-out, from where its sections end to `=END`: old
    /// Studio's song builder added it as an `End` section
    /// (`engine-domain/src/song/builder.rs:900` `add_end_section` at
    /// `6985ad98f`). It's counted into like any section, and not announced:
    /// old Studio's cue for it never became a note (its section type was
    /// read back from the name "End", which `SectionType::parse` doesn't
    /// know, so `guide/engine/midi.rs:303` `cue_notes` dropped it); the
    /// count-out's "Ending" two bars before the end says it.
    pub fn ring_out(start: f64, end: f64) -> Section {
        Section {
            start,
            end,
            kind: SectionType::End,
            number: None,
            announced: false,
        }
    }

    /// What's said for it, `Verse 1`, and what tells two sections apart: a
    /// section whose spoken name is the one before's continues it
    /// (`schedule.rs:52` `spoken_name`).
    pub fn spoken_name(&self) -> String {
        let kind = self.kind.full_name();
        self.number.map_or(kind.clone(), |n| format!("{kind} {n}"))
    }

    /// The spoken cue that announces it, if there's one
    /// (`guide/engine/midi.rs:63` `midi_note_for_section`): a Pre- or
    /// Post- of anything but a chorus is announced as what it's before or
    /// after; a count-in, an opening, hits and a transition have none.
    pub fn cue(&self) -> Option<Cue> {
        if self.announced { cue_of(&self.kind) } else { None }
    }
}

fn cue_of(kind: &SectionType) -> Option<Cue> {
    Some(match kind {
        SectionType::Verse => Cue::Verse,
        SectionType::Chorus => Cue::Chorus,
        SectionType::Bridge => Cue::Bridge,
        SectionType::Intro => Cue::Intro,
        SectionType::Outro => Cue::Outro,
        SectionType::Instrumental => Cue::Instrumental,
        SectionType::Breakdown => Cue::Breakdown,
        SectionType::Interlude => Cue::Interlude,
        SectionType::End => Cue::Ending,
        SectionType::Solo => Cue::Solo,
        SectionType::Vamp => Cue::Vamp,
        SectionType::Turnaround => Cue::Turnaround,
        SectionType::Refrain => Cue::Refrain,
        SectionType::Tag => Cue::Tag,
        SectionType::Pre(inner) if **inner == SectionType::Chorus => Cue::PreChorus,
        SectionType::Post(inner) if **inner == SectionType::Chorus => Cue::PostChorus,
        SectionType::Pre(inner) | SectionType::Post(inner) => return cue_of(inner),
        SectionType::Custom(name) => return Cue::named(name),
        SectionType::CountIn | SectionType::Opening | SectionType::Hits | SectionType::Transition => return None,
    })
}

/// A name's comment taken off (`"…"`, `{…}`, `(…)` at its end, not a bare
/// number in parentheses), `builder.rs:1448` `extract_comment`.
fn without_comment(name: &str) -> &str {
    let name = name.trim();
    for (open, close) in [('"', '"'), ('{', '}'), ('(', ')')] {
        if let Some(end) = name.rfind(close)
            && let Some(start) = name[..end].rfind(open)
        {
            let comment = name[start + 1..end].trim();
            if !comment.is_empty() && !(open == '(' && comment.chars().all(|c| c.is_ascii_digit())) {
                return name[..start].trim();
            }
        }
    }
    name
}

/// The kind's part of a name and its number (`builder.rs:1520`
/// `extract_type_and_number`): a last word that's a number (`Verse 2`) or
/// one capital letter (`IN B` is 2), else trailing digits (`Verse2`).
fn type_and_number(name: &str) -> (&str, Option<u32>) {
    if let Some((kind, last)) = name.rsplit_once(' ') {
        if let Ok(n) = last.parse::<u32>() {
            return (kind, Some(n));
        }
        let mut chars = last.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && c.is_ascii_uppercase()
        {
            return (kind, Some(u32::from(c) - u32::from('A') + 1));
        }
    }
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0
        && let Ok(n) = name[name.len() - digits..].parse::<u32>()
    {
        return (&name[..name.len() - digits], Some(n));
    }
    (name, None)
}

/// A region's name as a kind and number (`builder.rs:1407`).
pub fn parse_name(name: &str) -> (SectionType, Option<u32>) {
    let clean = without_comment(name);
    let upper = clean.to_uppercase();
    let (kind, number) = type_and_number(upper.trim());
    let (original, _) = type_and_number(clean.trim());
    (kind_of(kind, original.trim()), number)
}

/// `builder.rs:1577` `parse_section_type_with_original`.
fn kind_of(kind: &str, original: &str) -> SectionType {
    let s = kind.trim().to_lowercase();
    for (prefixes, wrap) in [(["pre-", "pre "], true), (["post-", "post "], false)] {
        if let Some(rest) = prefixes.iter().find_map(|p| s.strip_prefix(p)) {
            let rest = rest.trim();
            let inner = SectionType::parse(rest)
                .ok()
                .or_else(|| matches!(rest, "chorus" | "ch" | "c" | "").then_some(SectionType::Chorus));
            if let Some(inner) = inner {
                return if wrap {
                    SectionType::Pre(Box::new(inner))
                } else {
                    SectionType::Post(Box::new(inner))
                };
            }
        }
    }
    if let Ok(kind) = SectionType::parse(&s) {
        return kind;
    }
    match s.as_str() {
        "prechorus" | "pre-chorus" | "pre chorus" | "pc" => SectionType::Pre(Box::new(SectionType::Chorus)),
        "v" => SectionType::Verse,
        "c" => SectionType::Chorus,
        "b" => SectionType::Bridge,
        "build" => SectionType::Breakdown,
        _ => SectionType::Custom(original.to_string()),
    }
}

/// A song as the guide is made for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    /// Its sections, in order.
    pub sections: Vec<Section>,
    /// Where it starts and ends, seconds.
    pub start: f64,
    pub end: f64,
    /// Where its count-in starts, if it has a count-in marker.
    pub count_in: Option<f64>,
}

fn marker_named<'a>(markers: &'a [Marker], names: &[&str]) -> Option<&'a Marker> {
    markers.iter().find(|m| names.iter().any(|n| m.name.trim().eq_ignore_ascii_case(n)))
}

/// The song in a project: its sections the named regions on the lane most
/// of them are on, in order; from `SONGSTART` (or the first section) to
/// `SONGEND` (or the last section's end); its count-in from a `COUNT-IN`
/// marker. `None` with no sections.
///
/// An `=END` marker past that end makes the song run on to it, its
/// ring-out ([`Section::ring_out`]) the last section, from where the
/// sections end: as old Studio's song builder read a song (its end
/// `=END`, `builder.rs:781`; the `End` section from the last section's
/// end, when `=END` is more than 10 ms past `SONGEND`, `:900`). So the
/// click runs on to `=END`, the ring-out is counted into, and the song is
/// counted out over its last two bars before `=END`.
pub fn song_of(regions: &[Region], markers: &[Marker]) -> Option<Song> {
    let mut lanes: std::collections::BTreeMap<Option<u32>, usize> = std::collections::BTreeMap::new();
    for region in regions.iter().filter(|r| !r.name.trim().is_empty()) {
        *lanes.entry(region.lane).or_default() += 1;
    }
    let lane = lanes.iter().max_by_key(|(lane, n)| (**n, lane.is_none())).map(|(lane, _)| *lane)?;
    let mut sections: Vec<Section> = regions
        .iter()
        .filter(|r| r.lane == lane && !r.name.trim().is_empty())
        .map(|r| Section::named(r.start, r.end, &r.name))
        .collect();
    sections.sort_by(|a, b| a.start.total_cmp(&b.start));
    let first = sections.first()?.start;
    let last = sections.iter().map(|s| s.end).fold(first, f64::max);
    let start = marker_named(markers, &["SONGSTART", "=SONGSTART"]).map_or(first, |m| m.at);
    let end = marker_named(markers, &["SONGEND", "=SONGEND"]).map_or(last, |m| m.at);
    let count_in = marker_named(markers, &["COUNT-IN", "COUNT IN", "COUNTIN", "=COUNT-IN"]).map(|m| m.at);
    let mut end = end;
    if let Some(ring_out) = marker_named(markers, &["=END"]).map(|m| m.at).filter(|at| *at > end + 0.01) {
        sections.push(Section::ring_out(last, ring_out));
        end = ring_out;
    }
    Some(Song {
        sections,
        start,
        end,
        count_in,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_as_old_studio_read_them() {
        let read = |name: &str| {
            let (kind, number) = parse_name(name);
            (kind.full_name(), number)
        };
        assert_eq!(read("Verse 1"), ("Verse".into(), Some(1)));
        assert_eq!(read("VS 2"), ("Verse".into(), Some(2)));
        assert_eq!(read("CH"), ("Chorus".into(), None));
        assert_eq!(read("IN B"), ("Intro".into(), Some(2)), "a letter is a number");
        assert_eq!(read("Pre-Chorus 2"), ("Pre-Chorus".into(), Some(2)));
        assert_eq!(read("Chorus 3 \"big\""), ("Chorus".into(), Some(3)), "a comment off");
        assert_eq!(
            read("Verse (2)"),
            ("Verse".into(), None),
            "a number in parentheses isn't a comment, nor a number"
        );
    }

    #[test]
    fn a_section_is_cued_by_its_kind() {
        let cue = |name: &str| Section::named(0.0, 1.0, name).cue();
        assert_eq!(cue("Verse 1"), Some(Cue::Verse));
        assert_eq!(cue("Pre-Chorus"), Some(Cue::PreChorus));
        assert_eq!(cue("Tag"), Some(Cue::Tag));
        assert_eq!(cue("Groove"), None, "a kind the voice has no word for");
    }

    #[test]
    fn the_song_is_its_section_lane_and_its_markers() {
        let region = |id, start, end, name: &str, lane| Region {
            lane,
            ..Region::new(marker::MarkId(id), start, end, name)
        };
        let regions = [
            region(1, 0.0, 4.0, "Intro", None),
            region(2, 4.0, 12.0, "Verse 1", None),
            region(3, 0.0, 12.0, "Song", Some(1)),
        ];
        let song = song_of(&regions, &[]).unwrap();
        assert_eq!((song.sections.len(), song.start, song.end, song.count_in), (2, 0.0, 12.0, None));
        let markers = [Marker::new(marker::MarkId(9), 11.0, "SONGEND")];
        assert_eq!(song_of(&regions, &markers).unwrap().end, 11.0);
        assert_eq!(song_of(&[], &markers), None);
    }

    #[test]
    fn an_end_marker_past_the_song_s_end_is_its_ring_out() {
        // chart-repeats as laid: VS 0-12, CH 12-16, SONGEND 16, =END 20.
        let regions = [
            Region::new(marker::MarkId(1), 0.0, 12.0, "VS"),
            Region::new(marker::MarkId(2), 12.0, 16.0, "CH"),
        ];
        let at = |id, t, name: &str| Marker::new(marker::MarkId(id), t, name);
        let song = song_of(&regions, &[at(8, 16.0, "SONGEND"), at(9, 20.0, "=END")]).unwrap();
        assert_eq!(song.end, 20.0, "the song runs on to =END");
        let last = song.sections.last().unwrap();
        assert_eq!(
            (last.start, last.end, &last.kind, last.cue()),
            (16.0, 20.0, &SectionType::End, None),
            "counted into, never announced"
        );
        assert_eq!(song.sections.len(), 3);
        // At SONGEND (or within 10 ms of it), or with none: no ring-out.
        assert_eq!(
            song_of(&regions, &[at(8, 16.0, "SONGEND"), at(9, 16.005, "=END")]).unwrap().end,
            16.0
        );
        assert_eq!(song_of(&regions, &[]).unwrap().sections.len(), 2);
        // A region someone named End is announced as ever.
        assert_eq!(Section::named(0.0, 1.0, "End").cue(), cue_of(&SectionType::End));
    }
}
