//! A MusicXML score (`.musicxml`, `.xml`, `.mxl`) as Keyflow text.
//!
//! One part makes the chart: the one with the chord symbols, or the first.
//! It is read as bars ([`read`]), each mark at its place, and written out as
//! `.kf` ([`write`]). What a chart has no place for is counted as it is met,
//! so each loss is said once with its number. The text is read back before
//! it's handed over: a name or title that reads as something else is written
//! the plainer way, and a bar count that isn't the score's is said.

mod read;
mod symbol;
mod write;

use std::collections::BTreeMap;

use chord_chart::Chart;
use keyflow_lang::text::chart::parse_chart;
use roxmltree::{Document, Node};

use crate::chordpro::first_words;
use crate::title::song_name;
use crate::{Format, Imported, Refused};
use read::{child, text_in};
use write::{Care, Heading, Section};

pub(crate) fn import(stem: &str, bytes: &[u8]) -> Result<Imported, Refused> {
    let unreadable = |why: String| Refused::DoesNotRead {
        format: Format::MusicXml,
        why: first_words(&why),
    };
    let xml = keyflow_lang::musicxml::xml_of(bytes).map_err(|why| unreadable(why.to_string()))?;
    let document = parse(&xml).map_err(|why| unreadable(why.to_string()))?;
    let root = document.root_element();
    let Some((chosen, others)) = one_part(root) else {
        return Err(unreadable("it has no parts to bring over".to_owned()));
    };
    let bars = chosen.children().filter(|node| node.has_tag_name("measure")).count();
    if bars > crate::keyflow::MOST_BARS {
        return Err(unreadable(format!(
            "it has {bars} bars, over the {} a chart may have here",
            crate::keyflow::MOST_BARS
        )));
    }
    let mut part = read::part(chosen);
    // A score's tempos, sections and jumps are often over its top part alone.
    if let Some(top) = root.children().find(|node| node.has_tag_name("part")).filter(|top| *top != chosen) {
        part.take_marks(read::part(top));
    }
    let silent = |bar: &read::Bar| bar.harmonies.is_empty() && bar.voices.is_empty() && bar.sung.is_empty();
    if part.bars.iter().all(silent) {
        return Err(unreadable("it has no chords or notes to bring over".to_owned()));
    }
    let mut losses = Vec::new();
    match others.as_slice() {
        [] => {}
        [one] => losses.push(format!("The part “{one}” not read: a chart is made from one part")),
        more => losses.push(format!(
            "The {} other parts ({}) not read: a chart is made from one part",
            more.len(),
            more.join(", ")
        )),
    }
    let heading = heading(root, &mut part.lost, &mut losses);
    let sections = write::sections(&mut part);
    let (text, again) = written(&part, &sections, &heading).map_err(unreadable)?;
    let count = again.sections.iter().map(|section| section.measures().len()).sum::<usize>();
    if count != bars {
        losses.push(format!("{bars} bars of the score became {count} in the chart"));
    }
    losses.extend(written_losses(&part, &sections, &heading));
    Ok(Imported {
        format: Format::MusicXml,
        title: song_name(heading.title.as_deref(), stem),
        text,
        losses,
        notes: Vec::new(),
    })
}

/// The chart's text and the chart it reads as: what reads back as something
/// else the first time is written with more care the second.
fn written(part: &read::Part, sections: &[Section], heading: &Heading) -> Result<(String, Chart), String> {
    let mut care = Care::default();
    for _ in 0..4 {
        let text = write::chart(part, sections, heading, &care, &mut BTreeMap::new());
        let again = parse_chart(&text);
        let mut more = care.clone();
        match &again {
            Ok(again) => {
                more.title_apart |=
                    heading.title.is_some() && (&again.metadata.title, &again.metadata.subtitle) != (&heading.title, &heading.subtitle);
                let read_back: Vec<String> = again.sections.iter().map(|section| section.section.display_name()).collect();
                if read_back.len() == sections.len() {
                    let differs = |(at, section): (usize, &Section)| {
                        let wanted = section.name.as_ref()?;
                        (!wanted.eq_ignore_ascii_case(&read_back[at]) && !section.counts_in()).then_some(at)
                    };
                    more.bracketed.extend(sections.iter().enumerate().filter_map(differs));
                } else {
                    more.bracketed.extend(0..sections.len());
                }
            }
            // A name may be what doesn't read.
            Err(_) => {
                more = Care {
                    title_apart: true,
                    bracketed: (0..sections.len()).collect(),
                }
            }
        }
        // The title may be what made a section too many: the names are looked
        // at once it's out of the way.
        if more.title_apart != care.title_apart {
            more.bracketed.clone_from(&care.bracketed);
        }
        more.bracketed.sort_unstable();
        more.bracketed.dedup();
        if (more.title_apart, &more.bracketed) == (care.title_apart, &care.bracketed) {
            return again
                .map(|again| (text, again))
                .map_err(|why| format!("its chart doesn't read back as Keyflow: {why}"));
        }
        care = more;
    }
    let text = write::chart(part, sections, heading, &care, &mut BTreeMap::new());
    parse_chart(&text)
        .map(|again| (text, again))
        .map_err(|why| format!("its chart doesn't read back as Keyflow: {why}"))
}

/// What the score has that the chart doesn't, each kind once.
fn written_losses(part: &read::Part, sections: &[Section], heading: &Heading) -> Vec<String> {
    let mut lost = part.lost.clone();
    write::chart(part, sections, heading, &Care::default(), &mut lost);
    lost.into_iter()
        .map(|(what, count)| format!("{what} ({count} in the score): not brought over"))
        .collect()
}

/// The score's names for itself and the people it credits.
fn heading(root: Node, lost: &mut read::Lost, losses: &mut Vec<String>) -> Heading {
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let credit = |kind: &str| {
        root.children()
            .filter(|node| node.has_tag_name("credit"))
            .find(|node| text_in(*node, "credit-type") == Some(kind))
            .and_then(|node| text_in(node, "credit-words"))
            .map(one_line)
    };
    let work = child(root, "work").and_then(|work| text_in(work, "work-title")).map(one_line);
    let movement = text_in(root, "movement-title").map(one_line);
    let title = work.clone().or_else(|| movement.clone()).or_else(|| credit("title"));
    let subtitle = credit("subtitle").or_else(|| movement.filter(|movement| work.is_some() && Some(movement) != work.as_ref()));
    let mut people: BTreeMap<&str, String> = BTreeMap::new();
    if let Some(identification) = child(root, "identification") {
        for node in identification.children() {
            if let (true, Some(name)) = (
                node.has_tag_name("creator") || node.has_tag_name("rights"),
                node.text().map(one_line).filter(|name| !name.is_empty()),
            ) {
                let kind = if node.has_tag_name("rights") {
                    "copyright"
                } else {
                    node.attribute("type").unwrap_or("composer")
                };
                people.entry(kind).or_insert(name);
            }
        }
    }
    let artist = people.remove("artist").or_else(|| people.remove("composer"));
    let transcriber = people.remove("transcriber");
    if let Some(notes) = child(root, "identification").and_then(|node| child(node, "miscellaneous")) {
        *lost.entry("The score's own notes about itself").or_default() += notes.children().filter(Node::is_element).count();
    }
    losses.extend(
        people
            .into_iter()
            .filter(|(_, name)| Some(name) != artist.as_ref())
            .map(|(kind, name)| format!("The {kind}, “{name}”: a chart names its artist and who wrote it down")),
    );
    Heading {
        title,
        subtitle,
        artist,
        transcriber,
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

/// The part a chart is made from, the one with the most chord symbols or the
/// first, and the names of the others.
fn one_part<'a, 'i>(root: Node<'a, 'i>) -> Option<(Node<'a, 'i>, Vec<String>)> {
    let name_of = |part: &Node| {
        let id = part.attribute("id").unwrap_or_default();
        root.descendants()
            .find(|node| node.has_tag_name("score-part") && node.attribute("id") == Some(id))
            .and_then(|node| text_in(node, "part-name"))
            .unwrap_or(id)
            .to_owned()
    };
    let parts: Vec<Node> = root.children().filter(|node| node.has_tag_name("part")).collect();
    let chords = |part: &Node| part.descendants().filter(|node| node.has_tag_name("harmony")).count();
    let mut chosen = 0;
    let mut most = 0;
    for (at, part) in parts.iter().enumerate() {
        let here = chords(part);
        if here > most {
            (chosen, most) = (at, here);
        }
    }
    let part = *parts.get(chosen)?;
    Some((
        part,
        parts
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != chosen)
            .map(|(_, part)| name_of(part))
            .collect(),
    ))
}
