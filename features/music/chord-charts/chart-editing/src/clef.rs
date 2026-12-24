//! The clef one section is written in: a bass riff in a treble chart.

use chart::{CLEFS, ChartRefusal};
use keyflow_lang::text::chart::read_document;

/// `text` with section `section` (from 1, as drawn) in `clef`, one of
/// [`CLEFS`]; the chart's own clef takes the section's away.
///
/// # Errors
///
/// `text` doesn't read, or has no such section, or the section has no header
/// line to say it under.
pub fn section_clef(text: &str, section: u32, clef: &str) -> Result<String, ChartRefusal> {
    if !CLEFS.contains(&clef) {
        return Err(ChartRefusal::NotAMark {
            why: "a clef is bass, treble, alto, tenor or percussion".to_owned(),
        });
    }
    let chart = read_document(text).map_err(ChartRefusal::does_not_read)?;
    let at = *crate::text::sections(&chart)
        .get((section as usize).wrapping_sub(1))
        .ok_or(ChartRefusal::NoSuchSection { section })?;
    if chart.sections[at].implicit {
        return Err(ChartRefusal::NotAMark {
            why: "name the section first".to_owned(),
        });
    }
    let (_, end) = crate::text::block(text, &chart, at)?;
    let (_, header) = crate::text::header(text, &chart, at)?;
    let mut out = text[..header].to_owned();
    if chart.clef().word() != clef {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("\\clef {clef}\n"));
    }
    out.push_str(&without_clefs(&text[header..end]));
    out.push_str(&text[end..]);
    Ok(out)
}

/// `lines` with none that name a section's clef.
pub(crate) fn without_clefs(lines: &str) -> String {
    lines
        .split_inclusive('\n')
        .filter(|line| !line.trim_start().to_ascii_lowercase().starts_with("\\clef "))
        .collect()
}
