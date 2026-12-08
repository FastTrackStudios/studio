//! A MusicXML score (`.musicxml`, or `.mxl` zipped) read part by part
//! into what a MIDI item holds: each note sounding (a transposing
//! instrument's written pitch moved to concert pitch), its spelling, its
//! velocity from the dynamics in force, and its notation; and the
//! notation at places (dynamics, words, hairpins). Keyflow's own MusicXML
//! import makes a chord chart of a lead sheet; an orchestral score's parts
//! as MIDI is this.
//!
//! What a note carries, as `midi-item`'s notation:
//! - articulations (`staccato`, `accent`, `tenuto`, `marcato`, `fermata`…)
//!   and ornaments (`trill`, `turn`, `mordent`, `tremolo` with its strokes);
//! - `score.slur <start|continue|stop> <number>`;
//! - `score.tuplet <actual> <normal>` (a triplet eighth: `3 2`), and
//!   `score.tuplet-bracket <start|stop>` where the score draws one;
//! - `score.voice <n>` for a voice other than the first (divisi, two parts
//!   on a staff), `score.staff <n>` for a staff other than the first.
//!
//! At places: `dynamic <level>`, `text <words>` (`div.`, `unis.`, `a2`),
//! `score.wedge <crescendo|diminuendo|stop>`.
//!
//! Ties join into one sounding note. Grace and cue notes are left out, and
//! so are lyrics: a score's words to sing are never read.

use std::{collections::BTreeMap, io::Read, path::Path};

use midi_item::{Notation, NotationKind};
use spelling::{Letter, Spelling};

/// A note as it sounds, in quarter notes from the score's start.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreNote {
    pub start: f64,
    pub length: f64,
    pub pitch: u8,
    pub velocity: u8,
    pub spelling: Option<Spelling>,
    pub notation: Vec<Notation>,
}

/// One part of the score.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub notes: Vec<ScoreNote>,
    /// Notation at a place, quarters from the score's start.
    pub places: Vec<(f64, Notation)>,
}

/// A measure: where it starts and how long it is (quarters), its meter,
/// and the key and tempo from it on when it changes them.
#[derive(Debug, Clone, PartialEq)]
pub struct Measure {
    pub start: f64,
    pub length: f64,
    pub time: (u32, u32),
    /// Concert key, as fifths (−1 is F major or D minor), and whether minor.
    pub key: Option<(i32, bool)>,
    pub tempo: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub title: String,
    pub parts: Vec<Part>,
    pub measures: Vec<Measure>,
}

/// The score at `path`.
///
/// # Errors
/// It doesn't read, unzip or parse as MusicXML score-partwise.
pub fn read(path: &Path) -> Result<Score, String> {
    parse(&file_text(path)?)
}

/// The score's text at `path`, unzipped from an `.mxl`.
///
/// # Errors
/// It doesn't read or unzip.
pub fn file_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))?;
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mxl")) {
        unzip(&bytes)
    } else {
        String::from_utf8(bytes).map_err(|why| why.to_string())
    }
}

/// The score file inside an `.mxl`: the container's root file, else the
/// first `.xml` or `.musicxml` outside `META-INF`.
fn unzip(bytes: &[u8]) -> Result<String, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|why| why.to_string())?;
    let mut read = |name: &str| -> Option<String> {
        let mut file = zip.by_name(name).ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        Some(text)
    };
    let root = read("META-INF/container.xml").and_then(|container| {
        let at = container.find("full-path=\"")? + "full-path=\"".len();
        Some(container[at..at + container[at..].find('"')?].to_owned())
    });
    if let Some(text) = root.as_deref().and_then(&mut read) {
        return Ok(text);
    }
    let names: Vec<String> = (0..zip.len())
        .filter_map(|n| zip.by_index(n).ok().map(|file| file.name().to_owned()))
        .collect();
    let name = names
        .iter()
        .find(|name| !name.starts_with("META-INF") && (name.ends_with(".xml") || name.ends_with(".musicxml")))
        .ok_or("no score in the .mxl")?;
    let mut file = zip.by_name(name).map_err(|why| why.to_string())?;
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(|why| why.to_string())?;
    Ok(text)
}

fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name(name))
}

fn text_of(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    child(node, name).and_then(|n| n.text()).map(|t| t.trim().to_owned())
}

fn number(node: roxmltree::Node<'_, '_>, name: &str) -> Option<f64> {
    text_of(node, name)?.parse().ok()
}

/// A dynamic's loudness.
pub fn velocity_of(level: &str) -> Option<u8> {
    Some(match level {
        "pppp" => 16,
        "ppp" => 24,
        "pp" => 36,
        "p" => 50,
        "mp" => 64,
        "mf" => 78,
        "f" => 92,
        "ff" => 106,
        "fff" => 118,
        "ffff" => 124,
        "sfz" | "sf" | "fz" | "sffz" | "rfz" | "rf" | "fp" | "sfp" => 100,
        _ => return None,
    })
}

/// A MusicXML articulation's name in the notation's words.
fn articulation(name: &str) -> &str {
    match name {
        "strong-accent" => "marcato",
        "detached-legato" => "portato",
        other => other,
    }
}

/// A MusicXML ornament's name in the notation's words.
fn ornament(name: &str) -> &str {
    match name {
        "trill-mark" => "trill",
        "inverted-mordent" => "inverted-mordent",
        "delayed-turn" => "turn",
        other => other,
    }
}

/// Where a transposing instrument's written notes sound: `chromatic`
/// semitones and `diatonic` letters (an octave change counts in both).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Transpose {
    chromatic: i32,
    diatonic: i32,
}

/// The score's text, read.
///
/// # Errors
/// It isn't XML, or not a score-partwise.
pub fn parse(text: &str) -> Result<Score, String> {
    let document = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|why| why.to_string())?;
    let root = document.root_element();
    if !root.has_tag_name("score-partwise") {
        return Err(format!("a <{}>, not a score-partwise", root.tag_name().name()));
    }
    let title = child(root, "work")
        .and_then(|work| text_of(work, "work-title"))
        .or_else(|| text_of(root, "movement-title"))
        .unwrap_or_default();
    // The parts' names, and each unpitched instrument's MIDI note.
    let mut names = BTreeMap::new();
    let mut unpitched: BTreeMap<String, u8> = BTreeMap::new();
    if let Some(list) = child(root, "part-list") {
        for part in list.children().filter(|n| n.has_tag_name("score-part")) {
            let id = part.attribute("id").unwrap_or_default().to_owned();
            names.insert(id, text_of(part, "part-name").unwrap_or_default());
            for midi in part.children().filter(|n| n.has_tag_name("midi-instrument")) {
                if let (Some(instrument), Some(note)) = (midi.attribute("id"), number(midi, "midi-unpitched")) {
                    unpitched.insert(instrument.to_owned(), (note as i32 - 1).clamp(0, 127) as u8);
                }
            }
        }
    }
    let mut parts = Vec::new();
    let mut measures: Vec<Measure> = Vec::new();
    for (index, part) in root.children().filter(|n| n.has_tag_name("part")).enumerate() {
        let id = part.attribute("id").unwrap_or_default().to_owned();
        let name = names.get(&id).cloned().unwrap_or_else(|| id.clone());
        let read = read_part(part, &unpitched);
        // The measures, from the first part: where each starts and how long.
        if index == 0 {
            measures = read.measures.clone();
        } else {
            for (measure, theirs) in measures.iter_mut().zip(&read.measures) {
                measure.tempo = measure.tempo.or(theirs.tempo);
                // A concert key from the first part that doesn't transpose.
                if read.transposes && measure.key.is_none() {
                    continue;
                }
                if !read.transposes {
                    measure.key = measure.key.or(theirs.key);
                }
            }
        }
        parts.push(Part {
            id,
            name,
            notes: read.notes,
            places: read.places,
        });
    }
    Ok(Score { title, parts, measures })
}

struct ReadPart {
    notes: Vec<ScoreNote>,
    places: Vec<(f64, Notation)>,
    measures: Vec<Measure>,
    transposes: bool,
}

fn read_part(part: roxmltree::Node<'_, '_>, unpitched: &BTreeMap<String, u8>) -> ReadPart {
    let mut notes: Vec<ScoreNote> = Vec::new();
    let mut places: Vec<(f64, Notation)> = Vec::new();
    let mut measures = Vec::new();
    let mut divisions = 1.0;
    let mut transpose = Transpose::default();
    let mut transposes = false;
    let mut time = (4, 4);
    let mut level: u8 = 78;
    let mut measure_start = 0.0;
    // Ties still open: (pitch, voice) → the note they extend.
    let mut open_ties: BTreeMap<(u8, String), usize> = BTreeMap::new();
    for measure in part.children().filter(|n| n.has_tag_name("measure")) {
        let mut cursor = 0.0_f64;
        let mut longest = 0.0_f64;
        let mut last_start = 0.0_f64;
        let mut key = None;
        let mut tempo = None;
        for element in measure.children().filter(roxmltree::Node::is_element) {
            let at = measure_start + cursor / divisions;
            match element.tag_name().name() {
                "attributes" => {
                    if let Some(d) = number(element, "divisions") {
                        divisions = d.max(1.0);
                    }
                    if let Some(t) = child(element, "transpose") {
                        let octave = number(t, "octave-change").unwrap_or(0.0) as i32;
                        transpose = Transpose {
                            chromatic: number(t, "chromatic").unwrap_or(0.0) as i32 + 12 * octave,
                            diatonic: number(t, "diatonic").unwrap_or(0.0) as i32 + 7 * octave,
                        };
                        transposes = transpose != Transpose::default();
                    }
                    if let Some(k) = child(element, "key") {
                        if let Some(fifths) = number(k, "fifths") {
                            // The written key moved to concert pitch: a
                            // semitone is seven fifths.
                            let concert = (fifths as i32 + 7 * transpose.chromatic).rem_euclid(12);
                            let concert = if concert > 6 { concert - 12 } else { concert };
                            key = Some((concert, text_of(k, "mode").as_deref() == Some("minor")));
                        }
                    }
                    if let Some(t) = child(element, "time") {
                        if let (Some(beats), Some(beat_type)) = (number(t, "beats"), number(t, "beat-type")) {
                            time = (beats as u32, beat_type as u32);
                        }
                    }
                }
                "backup" => cursor -= number(element, "duration").unwrap_or(0.0),
                "forward" => {
                    cursor += number(element, "duration").unwrap_or(0.0);
                    longest = longest.max(cursor);
                }
                "sound" => tempo = element.attribute("tempo").and_then(|t| t.parse().ok()).or(tempo),
                "direction" => {
                    if let Some(sound) = child(element, "sound") {
                        tempo = sound.attribute("tempo").and_then(|t| t.parse().ok()).or(tempo);
                    }
                    for kind in element.children().filter(|n| n.has_tag_name("direction-type")) {
                        for item in kind.children().filter(roxmltree::Node::is_element) {
                            match item.tag_name().name() {
                                "dynamics" => {
                                    for mark in item.children().filter(roxmltree::Node::is_element) {
                                        let name = mark.tag_name().name();
                                        if let Some(v) = velocity_of(name) {
                                            level = v;
                                        }
                                        places.push((at, Notation::new(NotationKind::Dynamic, name)));
                                    }
                                }
                                "words" => {
                                    if let Some(words) = item.text().map(str::trim).filter(|w| !w.is_empty()) {
                                        places.push((at, Notation::new(NotationKind::Text, words)));
                                    }
                                }
                                "rehearsal" => {
                                    if let Some(mark) = item.text().map(str::trim).filter(|w| !w.is_empty()) {
                                        places.push((at, Notation::new(NotationKind::Text, mark)));
                                    }
                                }
                                "wedge" => {
                                    let kind = item.attribute("type").unwrap_or("stop");
                                    places.push((at, Notation::custom("score.wedge", [kind])));
                                }
                                _ => {}
                            }
                        }
                    }
                }
                "note" => {
                    let chord = child(element, "chord").is_some();
                    if child(element, "grace").is_some() || child(element, "cue").is_some() {
                        continue;
                    }
                    let duration = number(element, "duration").unwrap_or(0.0);
                    let start = if chord { last_start } else { cursor };
                    if !chord {
                        last_start = cursor;
                        cursor += duration;
                        longest = longest.max(cursor);
                    }
                    if child(element, "rest").is_some() {
                        continue;
                    }
                    let voice = text_of(element, "voice").unwrap_or_else(|| "1".into());
                    let Some((pitch, spelling)) = sounding(element, transpose, unpitched) else {
                        continue;
                    };
                    let ties: Vec<&str> = element
                        .children()
                        .filter(|n| n.has_tag_name("tie"))
                        .filter_map(|t| t.attribute("type"))
                        .collect();
                    let start_q = measure_start + start / divisions;
                    let length_q = duration / divisions;
                    // A tie's second note is the first one, longer.
                    if ties.contains(&"stop") {
                        if let Some(&index) = open_ties.get(&(pitch, voice.clone())) {
                            notes[index].length = start_q + length_q - notes[index].start;
                            if !ties.contains(&"start") {
                                open_ties.remove(&(pitch, voice));
                            }
                            continue;
                        }
                    }
                    let mut notation = Vec::new();
                    let mut velocity = level;
                    if voice != "1" {
                        notation.push(Notation::custom("score.voice", [voice.as_str()]));
                    }
                    if let Some(staff) = text_of(element, "staff").filter(|s| s != "1") {
                        notation.push(Notation::custom("score.staff", [staff]));
                    }
                    if let Some(modification) = child(element, "time-modification") {
                        let actual = text_of(modification, "actual-notes").unwrap_or_default();
                        let normal = text_of(modification, "normal-notes").unwrap_or_default();
                        notation.push(Notation::custom("score.tuplet", [actual, normal]));
                    }
                    for notations in element.children().filter(|n| n.has_tag_name("notations")) {
                        for mark in notations.children().filter(roxmltree::Node::is_element) {
                            match mark.tag_name().name() {
                                "slur" => {
                                    let kind = mark.attribute("type").unwrap_or("start");
                                    let number = mark.attribute("number").unwrap_or("1");
                                    notation.push(Notation::custom("score.slur", [kind, number]));
                                }
                                "tuplet" => notation.push(Notation::custom(
                                    "score.tuplet-bracket",
                                    [mark.attribute("type").unwrap_or("start")],
                                )),
                                "articulations" => {
                                    for a in mark.children().filter(roxmltree::Node::is_element) {
                                        let name = articulation(a.tag_name().name());
                                        velocity = match name {
                                            "accent" => velocity.saturating_add(12),
                                            "marcato" => velocity.saturating_add(18),
                                            _ => velocity,
                                        };
                                        notation.push(Notation::new(NotationKind::Articulation, name));
                                    }
                                }
                                "ornaments" => {
                                    for o in mark.children().filter(roxmltree::Node::is_element) {
                                        let mut event = Notation::new(NotationKind::Ornament, ornament(o.tag_name().name()));
                                        if o.has_tag_name("tremolo") {
                                            event = event.with_values([o.text().unwrap_or("3").trim()]);
                                        }
                                        notation.push(event);
                                    }
                                }
                                "fermata" => notation.push(Notation::new(NotationKind::Articulation, "fermata")),
                                "arpeggiate" => notation.push(Notation::new(NotationKind::Ornament, "arpeggio")),
                                "dynamics" => {
                                    for d in mark.children().filter(roxmltree::Node::is_element) {
                                        if let Some(v) = velocity_of(d.tag_name().name()) {
                                            velocity = v;
                                        }
                                        notation.push(Notation::new(NotationKind::Dynamic, d.tag_name().name()));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    notes.push(ScoreNote {
                        start: start_q,
                        length: length_q,
                        pitch,
                        velocity: velocity.clamp(1, 127),
                        spelling,
                        notation,
                    });
                    if ties.contains(&"start") {
                        open_ties.insert((pitch, voice), notes.len() - 1);
                    }
                }
                _ => {}
            }
        }
        let by_time = f64::from(time.0) * 4.0 / f64::from(time.1.max(1));
        let length = if measure.attribute("implicit") == Some("yes") {
            longest / divisions
        } else {
            by_time.max(longest / divisions)
        };
        measures.push(Measure {
            start: measure_start,
            length,
            time,
            key,
            tempo,
        });
        measure_start += length;
    }
    ReadPart {
        notes,
        places,
        measures,
        transposes,
    }
}

/// A note's sounding pitch and spelling: written pitch moved by the
/// instrument's transposition (letters by `diatonic`, semitones by
/// `chromatic`); an unpitched note's MIDI note from its instrument.
fn sounding(note: roxmltree::Node<'_, '_>, transpose: Transpose, unpitched: &BTreeMap<String, u8>) -> Option<(u8, Option<Spelling>)> {
    if let Some(p) = child(note, "pitch") {
        let letter = Letter::from_char(text_of(p, "step")?.chars().next()?)?;
        let alter = number(p, "alter").unwrap_or(0.0).round() as i32;
        let octave = number(p, "octave")? as i32;
        let written = 12 * (octave + 1) + letter.natural() + alter;
        let pitch = written + transpose.chromatic;
        let index = letter.index() + transpose.diatonic;
        let letter = Letter::ALL[index.rem_euclid(7) as usize];
        let pitch = u8::try_from(pitch).ok().filter(|p| *p <= 127)?;
        return Some((pitch, Some(Spelling::on_letter(letter, pitch))));
    }
    let instrument = child(note, "instrument").and_then(|i| i.attribute("id"));
    if let Some(midi) = instrument.and_then(|id| unpitched.get(id)) {
        return Some((*midi, None));
    }
    let shown = child(note, "unpitched")?;
    let letter = Letter::from_char(text_of(shown, "display-step")?.chars().next()?)?;
    let octave = number(shown, "display-octave")? as i32;
    u8::try_from(12 * (octave + 1) + letter.natural()).ok().map(|p| (p, None))
}
