//! A staff as MusicXML 4.0 (partwise): the part as it's written, for any
//! notation program to open. Each voice on its own rhythm, a transposing
//! part at its written pitch with its transposition said, and the marks the
//! engraver draws.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use finale_import::score::model::{
    AttrChange, BarStyle, Chord, ClefSign, Direction, DirectionKind, Event, Measure, NoteTypeValue, Step, WrittenDuration, WrittenPitch,
};

use crate::staff::Staff;
use crate::written::score;

/// The articulations MusicXML has as elements of `<articulations>`; what's
/// named otherwise is left out of the file.
const ARTICULATIONS: [&str; 6] = ["accent", "strong-accent", "staccato", "tenuto", "detached-legato", "staccatissimo"];
const ORNAMENTS: [&str; 5] = ["trill-mark", "turn", "inverted-turn", "mordent", "inverted-mordent"];

/// `staff` as a MusicXML document.
pub fn musicxml(staff: &Staff) -> String {
    let score = score(staff);
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">\n\
         <score-partwise version=\"4.0\">\n",
    );
    out.push_str("<part-list>\n");
    for part in &score.parts {
        line(
            &mut out,
            format_args!(
                "<score-part id=\"{}\"><part-name>{}</part-name></score-part>",
                escaped(&part.id),
                escaped(&part.name)
            ),
        );
    }
    out.push_str("</part-list>\n");
    for part in &score.parts {
        line(&mut out, format_args!("<part id=\"{}\">", escaped(&part.id)));
        let last = part.measures.len().saturating_sub(1);
        for (n, measure) in part.measures.iter().enumerate() {
            line(&mut out, format_args!("<measure number=\"{}\">", escaped(&measure.number)));
            for change in &measure.attributes {
                attributes(&mut out, change, (n == 0).then(|| transpose(staff)).flatten());
            }
            contents(&mut out, measure, part.staves);
            if n == last && matches!(measure.barline, BarStyle::Regular) {
                out.push_str("<barline location=\"right\"><bar-style>light-heavy</bar-style></barline>\n");
            }
            out.push_str("</measure>\n");
        }
        out.push_str("</part>\n");
    }
    out.push_str("</score-partwise>\n");
    out
}

fn line(out: &mut String, text: std::fmt::Arguments<'_>) {
    writeln!(out, "{text}").expect("a string takes what's written");
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Where the part sounds from where it's written; none at concert pitch.
fn transpose(staff: &Staff) -> Option<String> {
    let written = staff.instrument.written;
    if (written.steps, written.semitones) == (0, 0) {
        return None;
    }
    // Whole octaves apart, the rest within one.
    let (steps, semitones) = (-written.steps, -written.semitones);
    let octaves = semitones / 12;
    let mut text = format!(
        "<transpose><diatonic>{}</diatonic><chromatic>{}</chromatic>",
        steps - 7 * octaves,
        semitones - 12 * octaves
    );
    if octaves != 0 {
        text += &format!("<octave-change>{octaves}</octave-change>");
    }
    Some(text + "</transpose>")
}

fn attributes(out: &mut String, change: &AttrChange, transpose: Option<String>) {
    let mut text = String::new();
    if let Some(divisions) = change.divisions {
        text += &format!("<divisions>{divisions}</divisions>");
    }
    if let Some(fifths) = change.key_fifths {
        text += &format!("<key><fifths>{fifths}</fifths></key>");
    }
    if let Some((beats, kind)) = change.time {
        text += &format!("<time><beats>{beats}</beats><beat-type>{kind}</beat-type></time>");
    }
    if let Some(staves) = change.staves.filter(|staves| *staves > 1) {
        text += &format!("<staves>{staves}</staves>");
    }
    for (staff, clef) in &change.clefs {
        let sign = match clef.sign {
            ClefSign::G => "G",
            ClefSign::F => "F",
            ClefSign::C => "C",
            ClefSign::Percussion => "percussion",
            ClefSign::Tab => "TAB",
            ClefSign::None => "none",
        };
        text += &format!("<clef number=\"{staff}\"><sign>{sign}</sign>");
        if let Some(line) = clef.line.filter(|_| !matches!(clef.sign, ClefSign::Percussion)) {
            text += &format!("<line>{line}</line>");
        }
        text += "</clef>";
    }
    text += transpose.as_deref().unwrap_or_default();
    line(out, format_args!("<attributes>{text}</attributes>"));
}

/// A measure's events, one voice after another from its start.
fn contents(out: &mut String, measure: &Measure, staves: u8) {
    let mut voices: BTreeMap<(u8, u32), Vec<&Event>> = BTreeMap::new();
    for event in &measure.events {
        let staff = match event {
            Event::Chord(chord) => chord.staff,
            Event::Rest(rest) => rest.staff,
        };
        voices.entry((staff, event.voice())).or_default().push(event);
    }
    let mut directions = measure.directions.iter().peekable();
    let mut at = 0;
    for (n, ((staff, voice), events)) in voices.iter().enumerate() {
        // A voice is one part's, not one staff's: the lower staff's follow
        // the upper's four.
        let place = Place {
            staff: (staves > 1).then_some(*staff),
            voice: u32::from(staff - 1) * 4 + voice,
        };
        for (e, event) in events.iter().enumerate() {
            move_to(out, &mut at, event.tick());
            if n == 0 {
                let next = events.get(e + 1).map_or(u32::MAX, |next| next.tick());
                while let Some(direction) = directions.next_if(|direction| direction.tick < next) {
                    directed(out, direction, event.tick());
                }
            }
            at += match event {
                Event::Chord(chord) => {
                    sounded(out, chord, &place);
                    chord.duration
                }
                Event::Rest(rest) => {
                    let whole = if rest.measure_rest { "<rest measure=\"yes\"/>" } else { "<rest/>" };
                    line(
                        out,
                        format_args!(
                            "<note>{whole}<duration>{}</duration>{}</note>",
                            rest.duration,
                            place.after(if rest.measure_rest {
                                WrittenDuration::default()
                            } else {
                                rest.written
                            })
                        ),
                    );
                    rest.duration
                }
            };
        }
    }
    move_to(out, &mut at, measure.len_ticks);
}

fn move_to(out: &mut String, at: &mut u32, to: u32) {
    if to > *at {
        line(out, format_args!("<forward><duration>{}</duration></forward>", to - *at));
    } else if to < *at {
        line(out, format_args!("<backup><duration>{}</duration></backup>", *at - to));
    }
    *at = to;
}

/// Which voice and staff an event is in.
struct Place {
    staff: Option<u8>,
    voice: u32,
}

impl Place {
    /// What follows a note's duration and ties, in the order the format
    /// has it: voice, type, dots, tuplet, staff.
    fn after(&self, written: WrittenDuration) -> String {
        let mut text = format!("<voice>{}</voice>", self.voice);
        if let Some(kind) = written.note_type {
            text += &format!("<type>{}</type>", type_name(kind));
        }
        text += &"<dot/>".repeat(usize::from(written.dots));
        if let Some((actual, normal)) = written.tuplet {
            text += &format!(
                "<time-modification><actual-notes>{actual}</actual-notes><normal-notes>{normal}</normal-notes></time-modification>"
            );
        }
        if let Some(staff) = self.staff {
            text += &format!("<staff>{staff}</staff>");
        }
        text
    }
}

fn type_name(kind: NoteTypeValue) -> &'static str {
    match kind {
        NoteTypeValue::Maxima => "maxima",
        NoteTypeValue::Long => "long",
        NoteTypeValue::Breve => "breve",
        NoteTypeValue::Whole => "whole",
        NoteTypeValue::Half => "half",
        NoteTypeValue::Quarter => "quarter",
        NoteTypeValue::Eighth => "eighth",
        NoteTypeValue::Sixteenth => "16th",
        NoteTypeValue::ThirtySecond => "32nd",
        NoteTypeValue::SixtyFourth => "64th",
        NoteTypeValue::OneHundredTwentyEighth => "128th",
        NoteTypeValue::TwoHundredFiftySixth => "256th",
        NoteTypeValue::FiveHundredTwelfth => "512th",
        NoteTypeValue::OneThousandTwentyFourth => "1024th",
    }
}

fn sounded(out: &mut String, chord: &Chord, place: &Place) {
    for (n, note) in chord.notes.iter().enumerate() {
        let tie = |tag: &str| {
            let on = |tied: bool, which: &str| {
                if tied {
                    format!("<{tag} type=\"{which}\"/>")
                } else {
                    String::new()
                }
            };
            on(note.tie_stop, "stop") + &on(note.tie_start, "start")
        };
        let mut notations = tie("tied");
        if n == 0 {
            notations += &marks(chord);
        }
        if !notations.is_empty() {
            notations = format!("<notations>{notations}</notations>");
        }
        line(
            out,
            format_args!(
                "<note>{}{}<duration>{}</duration>{}{}{notations}</note>",
                if n > 0 { "<chord/>" } else { "" },
                pitch(note.pitch),
                chord.duration,
                tie("tie"),
                place.after(chord.written)
            ),
        );
    }
}

fn pitch(pitch: WrittenPitch) -> String {
    let step = match pitch.step {
        Step::A => 'A',
        Step::B => 'B',
        Step::C => 'C',
        Step::D => 'D',
        Step::E => 'E',
        Step::F => 'F',
        Step::G => 'G',
    };
    let alter = if pitch.alter == 0 {
        String::new()
    } else {
        format!("<alter>{}</alter>", pitch.alter)
    };
    format!("<pitch><step>{step}</step>{alter}<octave>{}</octave></pitch>", pitch.octave)
}

/// A chord's slurs and marks, on its first note.
fn marks(chord: &Chord) -> String {
    let mut text = String::new();
    if chord.slur_stop {
        text += "<slur type=\"stop\" number=\"1\"/>";
    }
    if chord.slur_start {
        text += "<slur type=\"start\" number=\"1\"/>";
    }
    let known = |names: &[&str]| -> String {
        let own = chord.articulations.iter().filter(|name| names.contains(&name.as_str()));
        own.map(|name| format!("<{name}/>")).collect()
    };
    for (tag, names) in [("ornaments", &ORNAMENTS[..]), ("articulations", &ARTICULATIONS[..])] {
        let own = known(names);
        if !own.is_empty() {
            text += &format!("<{tag}>{own}</{tag}>");
        }
    }
    if chord.articulations.contains("fermata") {
        text += "<fermata/>";
    }
    text
}

/// The dynamics MusicXML names; another is written as `<other-dynamics>`.
const DYNAMICS: [&str; 14] = [
    "pppp", "ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "ffff", "sf", "sfz", "fp", "rfz",
];

/// `direction`, said before the event at `from`.
fn directed(out: &mut String, direction: &Direction, from: u32) {
    let (above, what) = match &direction.kind {
        DirectionKind::Dynamic(name) if DYNAMICS.contains(&name.as_str()) => (false, format!("<dynamics><{name}/></dynamics>")),
        DirectionKind::Dynamic(name) => (
            false,
            format!("<dynamics><other-dynamics>{}</other-dynamics></dynamics>", escaped(name)),
        ),
        DirectionKind::WedgeStart { crescendo } => {
            let which = if *crescendo { "crescendo" } else { "diminuendo" };
            (false, format!("<wedge type=\"{which}\"/>"))
        }
        DirectionKind::WedgeStop => (false, "<wedge type=\"stop\"/>".to_owned()),
        DirectionKind::Words(words) => (true, format!("<words>{}</words>", escaped(words))),
        // Not an item's: a part's staff has none.
        DirectionKind::Rehearsal(_) | DirectionKind::Tempo(_) | DirectionKind::Harmony(_) => return,
    };
    let offset = match direction.tick.saturating_sub(from) {
        0 => String::new(),
        ticks => format!("<offset>{ticks}</offset>"),
    };
    let side = if above { "above" } else { "below" };
    line(
        out,
        format_args!("<direction placement=\"{side}\"><direction-type>{what}</direction-type>{offset}</direction>"),
    );
}
