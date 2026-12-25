//! A chart as one player's part: moved to the key they read, its melody in
//! the octave that sits on their staff, their name in the page's corner.

use chart::{ChartAction, ChartRefusal, HeaderField};
use chord_chart::chart::{Chart, ChartSection};
use keyflow_lang::text::chart::read_document;

/// B4, the middle line of a treble staff, in semitones.
const MIDDLE_LINE: f64 = 59.0;

/// The part of a player, made of a chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The chart as they read it.
    pub text: String,
    /// From what it sounds to what they read, up: in letters and semitones
    /// (B♭: 1 and 2).
    pub steps: i32,
    pub semitones: i8,
}

/// `text` as the part `name` reads it, `ways` semitones higher (lower when
/// negative): of several an octave apart, the one that puts its melody
/// nearest the middle of a treble staff, the first when it has none. The
/// part of an instrument that reads `treble` is in that clef.
///
/// # Errors
///
/// As [`transpose`](crate::transpose): what in it can't be moved.
pub fn part_of(text: &str, ways: &[i8], name: &str, treble: bool) -> Result<Part, ChartRefusal> {
    let chart = read_document(text).map_err(ChartRefusal::does_not_read)?;
    let by_number = chart
        .sections
        .iter()
        .flat_map(ChartSection::measures)
        .flat_map(|bar| &bar.melodies)
        .flat_map(|melody| &melody.notes)
        .any(|note| note.scale_degree.is_some());
    // Moved by letter: a number goes to the tonic nearest C, which in the new
    // key may be an octave from where the note went.
    if ways.iter().any(|by| by % 12 != 0)
        && let Some(lettered) = crate::transpose::lettered(text, &chart)
        && let Ok(part) = made(&lettered, ways, name, treble, by_number)
    {
        return Ok(part);
    }
    made(text, ways, name, treble, by_number)
}

fn made(text: &str, ways: &[i8], name: &str, treble: bool, by_number: bool) -> Result<Part, ChartRefusal> {
    let chart = read_document(text).map_err(ChartRefusal::does_not_read)?;
    let off = |by: i8| melody_middle(&chart).map_or(0.0, |middle| (middle + f64::from(by) - MIDDLE_LINE).abs());
    let semitones = ways
        .iter()
        .copied()
        .reduce(|best, by| if off(by) < off(best) { by } else { best })
        .unwrap_or(0);
    let mut moved = if semitones % 12 == 0 {
        crate::transpose(text, semitones)?
    } else {
        // Numbers alone are read the same in any key.
        crate::transpose::moved_or_same(text, semitones)?.unwrap_or_else(|| text.to_owned())
    };
    // Notes by their numbers in a chart that names no key are read as in C:
    // the part says which key they're in.
    if by_number && semitones % 12 != 0 && crate::transpose::key_at(text, 1).is_none() {
        let key = crate::transpose::MAJORS[usize::from(semitones.rem_euclid(12).unsigned_abs())];
        let now = read_document(&moved).map_err(ChartRefusal::does_not_read)?;
        moved = crate::text::set_key(&moved, &now, 1, key)?;
    }
    let to = read_document(&moved).map_err(ChartRefusal::does_not_read)?;
    let mut lines = vec![(HeaderField::Part, name)];
    if treble {
        // A section in a clef of its own is in that player's too.
        moved = crate::clef::without_clefs(&moved);
        lines.push((HeaderField::Clef, "treble"));
    }
    for (field, value) in lines {
        moved = crate::edit_text(
            &moved,
            &ChartAction::SetHeader {
                field,
                value: value.to_owned(),
            },
        )?;
    }
    Ok(Part {
        text: moved,
        steps: steps(&chart, &to, semitones),
        semitones,
    })
}

/// How high the chart's written notes lie, in semitones, on the whole.
fn melody_middle(chart: &Chart) -> Option<f64> {
    let (sum, count) = chart
        .sections
        .iter()
        .flat_map(ChartSection::measures)
        .flat_map(|bar| &bar.melodies)
        .flat_map(|melody| &melody.notes)
        .filter_map(|note| Some(f64::from(note.octave?) * 12.0 + f64::from(semitone(note.pitch.chars().next()?)?)))
        .fold((0.0, 0.0), |(sum, count), pitch| (sum + pitch, count + 1.0));
    (count > 0.0).then(|| sum / count)
}

/// The letters between the two charts' keys, the way that is nearest
/// `semitones`: B♭ to C is one, and A♯ to C two.
fn steps(from: &Chart, to: &Chart, semitones: i8) -> i32 {
    let near = f64::from(semitones) * 7.0 / 12.0;
    let letter = |chart: &Chart| {
        chart
            .initial_key
            .as_ref()
            .and_then(|key| "CDEFGAB".find(key.short_name().chars().next()?))
            .and_then(|at| i32::try_from(at).ok())
    };
    // Neither names one: both are read as in C.
    let same = from.initial_key.as_ref().map(|key| key.short_name()) == to.initial_key.as_ref().map(|key| key.short_name());
    match (letter(from), letter(to)) {
        (Some(from), Some(to)) if !same => {
            let apart = (to - from).rem_euclid(7);
            (-3..=2)
                .map(|octave| apart + 7 * octave)
                .min_by(|a, b| (f64::from(*a) - near).abs().total_cmp(&(f64::from(*b) - near).abs()))
                .unwrap_or(apart)
        }
        _ => near.round() as i32,
    }
}

fn semitone(letter: char) -> Option<u8> {
    [('C', 0), ('D', 2), ('E', 4), ('F', 5), ('G', 7), ('A', 9), ('B', 11)]
        .iter()
        .find(|(name, _)| *name == letter.to_ascii_uppercase())
        .map(|(_, at)| *at)
}
