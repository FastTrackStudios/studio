//! A MusicXML score (`.musicxml`, `.xml`, `.mxl`), read by `keyflow_lang::musicxml`
//! and written as `.kf` text by the same crate's writer (`kf musicxml-kf`).
//!
//! What the reader has no place for is found by looking at the score's own
//! elements, so each loss is said once with its count. The reader lays a
//! score's parts one after another, which would double its bars: the chart is
//! made from the first part, and the others are said to be left out.

use std::collections::BTreeMap;

use keyflow_lang::text::chart::exporter::chart_to_keyflow;
use keyflow_lang::text::chart::parse_chart;
use roxmltree::{Document, Node};

use crate::chordpro::first_words;
use crate::title::song_name;
use crate::{Format, Imported, Refused};

pub(crate) fn import(stem: &str, bytes: &[u8]) -> Result<Imported, Refused> {
    let unreadable = |why: String| Refused::DoesNotRead {
        format: Format::MusicXml,
        why: first_words(&why),
    };
    let xml = keyflow_lang::musicxml::xml_of(bytes).map_err(|why| unreadable(why.to_string()))?;
    let (xml, other_parts) = first_part_only(&xml);
    let mut chart = keyflow_lang::musicxml::import_xml(&xml).map_err(|why| unreadable(why.to_string()))?;
    let mut losses = Vec::new();
    if !other_parts.is_empty() {
        losses.push(format!(
            "{} not read: the chart is made from the first part, as the reader lays parts one after another",
            if other_parts.len() == 1 {
                format!("The part “{}”", other_parts[0])
            } else {
                format!("The {} other parts ({})", other_parts.len(), other_parts.join(", "))
            }
        ));
    }
    let titles = Titles::of(&xml);
    match (&chart.metadata.title, titles.work) {
        (None, Some(work)) => chart.metadata.title = Some(work),
        (Some(chosen), Some(work)) if *chosen != work => losses.push(format!("The title “{work}” (the chart is titled “{chosen}”)")),
        _ => {}
    }
    let bars = chart.sections.iter().map(|section| section.measures().len()).sum::<usize>();
    if bars > crate::keyflow::MOST_BARS {
        return Err(unreadable(format!(
            "it has {bars} bars, over the {} a chart may have here",
            crate::keyflow::MOST_BARS
        )));
    }
    let text = chart_to_keyflow(&chart);
    if text.trim().is_empty() || chart.sections.iter().all(|section| section.measures().is_empty()) {
        return Err(unreadable("it has no chords or bars to bring over".to_owned()));
    }
    // What was written must read back, or the song would open empty.
    let again = parse_chart(&text).map_err(|why| unreadable(format!("its chart doesn't read back as Keyflow: {why}")))?;
    let count = |chart: &chord_chart::Chart| chart.sections.iter().map(|section| section.measures().len()).sum::<usize>();
    if count(&again) != count(&chart) {
        losses.push(format!("{} bars of the score became {} in the chart", count(&chart), count(&again)));
    }
    losses.extend(lost_from(&xml));
    Ok(Imported {
        format: Format::MusicXml,
        title: song_name(chart.metadata.title.as_deref(), stem),
        text,
        losses,
        notes: Vec::new(),
    })
}

/// A score's own names for itself.
struct Titles {
    work: Option<String>,
}

impl Titles {
    fn of(xml: &str) -> Titles {
        let Ok(document) = parse(xml) else { return Titles { work: None } };
        let work = document
            .descendants()
            .find(|node| node.has_tag_name("work-title"))
            .and_then(|node| node.text())
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        Titles { work }
    }
}

fn parse(xml: &str) -> Result<Document<'_>, roxmltree::Error> {
    Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: u32::MAX,
        },
    )
}

/// `xml` with every part after the first taken out, and those parts' names.
fn first_part_only(xml: &str) -> (String, Vec<String>) {
    let Ok(document) = parse(xml) else {
        return (xml.to_owned(), Vec::new());
    };
    let root = document.root_element();
    let names: BTreeMap<&str, String> = root
        .descendants()
        .filter(|node| node.has_tag_name("score-part"))
        .filter_map(|node| {
            let name = node
                .children()
                .find(|child| child.has_tag_name("part-name"))
                .and_then(|child| child.text())
                .unwrap_or_default();
            Some((node.attribute("id")?, name.trim().to_owned()))
        })
        .collect();
    let parts: Vec<Node> = root.children().filter(|node| node.has_tag_name("part")).collect();
    if parts.len() < 2 {
        return (xml.to_owned(), Vec::new());
    }
    let mut kept = String::with_capacity(xml.len());
    let mut at = 0;
    let mut dropped = Vec::new();
    for part in &parts[1..] {
        let range = part.range();
        kept.push_str(&xml[at..range.start]);
        at = range.end;
        let id = part.attribute("id").unwrap_or_default();
        let name = names
            .get(id)
            .filter(|name| !name.is_empty())
            .cloned()
            .unwrap_or_else(|| id.to_owned());
        dropped.push(name);
    }
    kept.push_str(&xml[at..]);
    (kept, dropped)
}

/// What a score holds that a chart has no place for, in words.
///
/// Each is an element the reader doesn't take up: found by writing a score
/// that holds it and reading what the chart says (the tests keep that true).
fn lost_from(xml: &str) -> Vec<String> {
    let Ok(document) = parse(xml) else { return Vec::new() };
    let mut seen: BTreeMap<&'static str, usize> = BTreeMap::new();
    for node in document.descendants().filter(Node::is_element) {
        let found = match node.tag_name().name() {
            "lyric" => "Lyrics",
            "grace" => "Grace notes",
            "time-modification" => "Tuplets",
            "slur" => "Slurs",
            "ornaments" => "Ornaments (trills and the like)",
            "technical" => "Fingerings and technique marks",
            "fermata" => "Fermatas",
            "transpose" => "Transposing-instrument settings",
            "print" => "Page and system breaks",
            "segno" => "Segno signs",
            "coda" => "Coda signs",
            "sound" if node.attribute("tempo").is_some() => "Tempo marks",
            "degree" => "Chord alterations (added, raised, lowered or left-out notes)",
            "wedge" => "Hairpins (kept only when they start and end in one bar)",
            "creator" | "rights" => "Composer, lyricist and copyright credits",
            _ => continue,
        };
        *seen.entry(found).or_default() += 1;
    }
    seen.into_iter()
        .map(|(what, count)| format!("{what} ({count} in the score): not brought over"))
        .collect()
}
