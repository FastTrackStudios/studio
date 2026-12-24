//! A chart's text read once however many things ask for it.
//!
//! One edit in an editor asks what the same text says many times over: the
//! edit's own check, the page, the engraving, the note input, the problems,
//! the marks on the selected bar. Each is right to ask by the text (what it
//! says follows from nothing else), and reading 150 bars takes milliseconds.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use chord_chart::Chart;

use super::{Unread, parse_document, parse_telling};

/// Texts kept: the chart as it is, as an edit makes it, and one more (a
/// snippet, the engraved view's own copy between the two).
const KEPT: usize = 3;

/// A text read: its chart, and what of it isn't on the page.
type Read = Result<(Arc<Chart>, Arc<[Unread]>), String>;

/// What a text read as, newest first.
type Reads = VecDeque<(String, Read)>;

thread_local! {
    // layout:allow(static) the last texts read and what each says: a parse is a function of its text alone, so nothing can tell a kept one from a new one but the time
    static READS: RefCell<Reads> = const { RefCell::new(VecDeque::new()) };
}

/// [`parse_chart`], the same text asked again answered with the chart it
/// was read as (this thread's last few texts).
///
/// # Errors
///
/// The text doesn't read, as the parser says.
pub fn read_chart(text: &str) -> Result<Arc<Chart>, String> {
    read_telling(text).map(|(chart, _)| chart)
}

/// [`read_chart`], and the words of the text that don't read.
pub(crate) fn read_telling(text: &str) -> Read {
    let kept = READS.with_borrow_mut(|reads| {
        let at = reads.iter().position(|(kept, _)| kept == text)?;
        let found = reads.remove(at)?;
        let read = found.1.clone();
        reads.push_front(found);
        Some(read)
    });
    kept.unwrap_or_else(|| {
        let read = parse_telling(text).map(|(chart, unread)| (Arc::new(chart), unread.into()));
        READS.with_borrow_mut(|reads| {
            reads.push_front((text.to_owned(), read.clone()));
            reads.truncate(KEPT);
        });
        read
    })
}

/// The chart of [`parse_document`], kept as [`read_chart`] keeps it when the
/// document is a chart alone; one with lyric blocks is read each time.
///
/// # Errors
///
/// The document doesn't read, as the parser says.
pub fn read_document(text: &str) -> Result<Arc<Chart>, String> {
    let delimited = text.lines().any(|line| line.trim().starts_with("---"));
    if delimited {
        parse_document(text).map(|(chart, _)| Arc::new(chart))
    } else {
        read_chart(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::chart::parse_chart;

    const SONG: &str = "Song\n120bpm 4/4 #G\n\nVS 2\nG | D\n";

    #[test]
    fn the_same_text_is_the_same_chart_and_another_is_its_own() {
        let first = read_chart(SONG).expect("reads");
        assert!(Arc::ptr_eq(&first, &read_chart(SONG).expect("reads")), "read once");
        assert!(*first == parse_chart(SONG).expect("reads"));
        let other = SONG.replace("D", "C");
        assert!(*read_chart(&other).expect("reads") == parse_chart(&other).expect("reads"));
        for n in 0..KEPT {
            let _ = read_chart(&format!("{SONG}\nCH {}\nC\n", n + 1));
        }
        assert!(*read_chart(SONG).expect("reads") == *first, "let go, and read again the same");
    }

    #[test]
    fn a_text_that_doesnt_read_says_so_each_time() {
        let wrong = "Song\n\nVS 2\nG | D | C\n";
        let why = parse_chart(wrong).err();
        assert!(why.is_some(), "three bars under VS 2");
        assert_eq!(read_chart(wrong).err(), why);
        assert_eq!(read_chart(wrong).err(), why);
    }

    #[test]
    fn a_document_reads_as_the_parser_reads_it() {
        let lyrics = format!("--- keyflow ---\n{SONG}\n--- chordpro ---\n{{start_of_verse}}\nHello [G]there\n{{end_of_verse}}\n");
        for text in [SONG, lyrics.as_str()] {
            assert!(*read_document(text).expect("reads") == parse_document(text).expect("reads").0);
        }
    }
}
