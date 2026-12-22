//! Whether a song made from a chart's text holds the chart as it was written:
//! what a chart brought in from a file is checked against (the file is the
//! source, the song the typed document the chart is kept as).

use project::ProjectState;

/// What making a song of a chart's text did to the chart.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Changes {
    /// What the song doesn't hold of the chart, in plain words: its music differs.
    pub lost: Vec<String>,
    /// How the song writes the chart that isn't how it was written, the music the same.
    pub notes: Vec<String>,
}

/// What the song made from `source` has changed in the chart: how it engraves
/// (a loss), then how its text reads (a note, when it engraves alike).
///
/// A chart typed into a song is read into the typed document and written
/// back as text, one bar to a line with its repeats written out; a part of it
/// the document has no place for is not in the text that comes back, so it
/// shows here.
#[must_use]
pub fn what_changed(source: &str, song: &ProjectState, title: &str) -> Changes {
    let mut said = Changes::default();
    let Some(chart) = session_chart::open(song) else {
        said.lost
            .push("The song has no chart: the typed document couldn't hold it".to_owned());
        return said;
    };
    let made = session_chart::text_of(song, &chart);
    let (wrote, read) = (
        chart_editing::page_of(source, &song.tempo, title),
        chart_editing::page_of(&made, &song.tempo, title),
    );
    match (wrote, read) {
        (Ok(wrote), Ok(read)) => {
            // Whether a bar can be edited where it is isn't what it engraves.
            let (wrote, read) = (unlocked(wrote), unlocked(read));
            if wrote != read {
                said.lost.push(format!(
                    "The song's chart engraves differently from the file's: {}",
                    first_page_difference(&wrote, &read)
                ));
            }
        }
        (Ok(_), Err(why)) => said.lost.push(format!("The song's chart doesn't read back: {why}")),
        // The source itself doesn't read as a page: nothing to compare it with.
        (Err(_), _) => {}
    }
    if first_text_difference(source, &made).is_some() {
        let comments = |text: &str| text.lines().filter(|line| line.contains(';')).count();
        let (had, kept) = (comments(source), comments(&made));
        if had > kept {
            said.lost
                .push(format!("{} of the file's comment lines (after `;`) are not kept", had - kept));
        }
        said.notes.push(
            "The song keeps the chart one bar to a line, with `x2` and `%` written out: its bars are the file's, its line breaks are not"
                .to_owned(),
        );
    }
    said
}

/// `page` with no bar marked uneditable.
fn unlocked(mut page: chart::ChartPage) -> chart::ChartPage {
    for bar in page.sections.iter_mut().flat_map(|section| section.bars.iter_mut()) {
        bar.locked = None;
    }
    page
}

/// Where two pages first differ, as a sentence's end.
fn first_page_difference(wrote: &chart::ChartPage, read: &chart::ChartPage) -> String {
    if wrote.sections.len() != read.sections.len() {
        return format!("{} sections in the file, {} in the song", wrote.sections.len(), read.sections.len());
    }
    for (a, b) in wrote.sections.iter().zip(&read.sections) {
        if a.bars.len() != b.bars.len() {
            return format!("{} has {} bars in the file, {} in the song", a.name, a.bars.len(), b.bars.len());
        }
        if let Some((x, _)) = a.bars.iter().zip(&b.bars).find(|(x, y)| x != y) {
            return format!("bar {} differs", x.number);
        }
        if a.name != b.name {
            return format!("a section is called “{}” in the file, “{}” in the song", a.name, b.name);
        }
    }
    if wrote.title != read.title {
        return format!("its title is “{}” in the file, “{}” in the song", wrote.title, read.title);
    }
    "its key, tempo or meter differs".to_owned()
}

/// The first line the two texts differ at, said briefly; none when they are the same.
fn first_text_difference(source: &str, made: &str) -> Option<String> {
    let (wrote, read): (Vec<&str>, Vec<&str>) = (
        source.trim_end().lines().map(str::trim_end).collect(),
        made.trim_end().lines().map(str::trim_end).collect(),
    );
    let short = |line: Option<&&str>| -> String {
        let line = line.copied().unwrap_or("nothing");
        let cut: String = line.chars().take(40).collect();
        if cut.len() < line.len() { format!("{cut}…") } else { cut }
    };
    (0..wrote.len().max(read.len()))
        .find(|&n| wrote.get(n) != read.get(n))
        .map(|n| format!("line {}: “{}” became “{}”", n + 1, short(wrote.get(n)), short(read.get(n))))
}
