//! A `.kf` file: Keyflow's own text, brought in as written.

use keyflow_lang::text::chart::parse_chart;

use crate::title::song_name;
use crate::{Format, Imported, Refused};

/// The most bars a chart brought in may have (a long song is a few hundred).
pub(crate) const MOST_BARS: usize = 4000;

/// `text` as a chart, if the chart parser reads it. The text isn't touched:
/// a `.kf` comes in as it is.
pub(crate) fn import(stem: &str, text: &str) -> Result<Imported, Refused> {
    let unreadable = |why: String| Refused::DoesNotRead {
        format: Format::Keyflow,
        why,
    };
    // `x9999999` is a line repeated that often: the parser would make every bar.
    if repeats_too_often(text) {
        return Err(unreadable("a line is repeated more than 256 times (x…)".to_owned()));
    }
    let chart = parse_chart(text).map_err(|why| Refused::DoesNotRead {
        format: Format::Keyflow,
        why: crate::chordpro::first_words(&why),
    })?;
    let bars: usize = chart.sections.iter().map(|section| section.measures().len()).sum();
    if bars == 0 {
        return Err(unreadable(
            "it has no bars: a chart is sections, each headed like `VS 8`, with its chords under it".to_owned(),
        ));
    }
    if bars > MOST_BARS {
        return Err(unreadable(format!(
            "it has {bars} bars, over the {MOST_BARS} a chart may have here"
        )));
    }
    Ok(Imported {
        format: Format::Keyflow,
        title: song_name(chart.metadata.title.as_deref(), stem),
        text: text.to_owned(),
        losses: Vec::new(),
        notes: Vec::new(),
    })
}

/// Whether a word of `text` is `x` and a number over 256 (`x300`): a repeat.
pub(crate) fn repeats_too_often(text: &str) -> bool {
    text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '|'))
        .filter_map(|word| word.strip_prefix('x'))
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .any(|digits| digits.len() > 3 || digits.parse::<u32>().unwrap_or(u32::MAX) > 256)
}
