//! A text changed by two people, joined word by word: a word changed to
//! another stays one word, whichever wins, where joining character by
//! character would make one of both (`C` to `Am` and to `Em` is never `AmEm`).
//!
//! [`changes`] is how a text became another, for a store that keeps its
//! [`words`] one by one; [`merge`] joins two changed texts outright.

use std::ops::Range;

/// `text` in words, the blanks between them words of their own (each line's
/// end apart): put together again they are `text`.
#[must_use]
pub fn words(text: &str) -> Vec<&str> {
    let kind = |c: char| match c {
        '\n' => 2,
        _ if c.is_whitespace() => 1,
        _ => 0,
    };
    let mut words = Vec::new();
    let mut start = 0;
    let mut last = None;
    for (at, c) in text.char_indices() {
        let now = kind(c);
        if last.is_some_and(|last| last != now || now == 2) {
            words.push(&text[start..at]);
            start = at;
        }
        last = Some(now);
    }
    if start < text.len() {
        words.push(&text[start..]);
    }
    words
}

/// The words at `at` (none: a place between two) replaced by `new`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change<'a> {
    pub at: Range<usize>,
    pub new: Vec<&'a str>,
}

/// Beyond this many comparisons, what differs is one change.
const MOST: usize = 4_000_000;

/// How `old` became `new`: changes in order, each in `old`'s own places.
#[must_use]
pub fn changes<'a, S: AsRef<str>>(old: &[S], new: &[&'a str]) -> Vec<Change<'a>> {
    let same = |a: usize, b: usize| old[a].as_ref() == new[b];
    let short = old.len().min(new.len());
    let head = (0..short).take_while(|n| same(*n, *n)).count();
    let tail = (0..short - head).take_while(|n| same(old.len() - 1 - n, new.len() - 1 - n)).count();
    let (rows, columns) = (old.len() - tail - head, new.len() - tail - head);
    if rows == 0 && columns == 0 {
        return Vec::new();
    }
    if rows.saturating_mul(columns) > MOST {
        return vec![Change {
            at: head..head + rows,
            new: new[head..head + columns].to_vec(),
        }];
    }
    // The longest common run of words from each pair of places on.
    let width = columns + 1;
    let mut common = vec![0_u32; (rows + 1) * width];
    for a in (0..rows).rev() {
        for b in (0..columns).rev() {
            common[a * width + b] = if same(head + a, head + b) {
                common[(a + 1) * width + b + 1] + 1
            } else {
                common[(a + 1) * width + b].max(common[a * width + b + 1])
            };
        }
    }
    let mut found: Vec<Change<'a>> = Vec::new();
    let (mut a, mut b) = (0, 0);
    while a < rows || b < columns {
        if a < rows && b < columns && same(head + a, head + b) {
            (a, b) = (a + 1, b + 1);
            continue;
        }
        let drops = b == columns || a < rows && common[(a + 1) * width + b] >= common[a * width + b + 1];
        let at = head + a;
        match found.last_mut().filter(|change| change.at.end == at) {
            Some(change) if drops => change.at.end += 1,
            Some(change) => change.new.push(new[head + b]),
            None if drops => found.push(Change {
                at: at..at + 1,
                new: Vec::new(),
            }),
            None => found.push(Change {
                at: at..at,
                new: vec![new[head + b]],
            }),
        }
        if drops {
            a += 1;
        } else {
            b += 1;
        }
    }
    found
}

/// `base` with what `mine` and `theirs` each changed in it. None when both
/// changed one place, each its own way.
#[must_use]
pub fn merge(base: &str, mine: &str, theirs: &str) -> Option<String> {
    let (old, mine, theirs) = (words(base), words(mine), words(theirs));
    let (mut mine, mut theirs) = (
        changes(&old, &mine).into_iter().peekable(),
        changes(&old, &theirs).into_iter().peekable(),
    );
    let mut merged = String::new();
    let mut at = 0;
    loop {
        let change = match (mine.peek(), theirs.peek()) {
            (None, None) => break,
            (Some(a), Some(b)) if a == b => {
                theirs.next();
                mine.next()
            }
            (Some(a), Some(b)) if a.at.start <= b.at.end && b.at.start <= a.at.end => return None,
            (Some(a), Some(b)) if a.at.start < b.at.start => mine.next(),
            (Some(_), None) => mine.next(),
            _ => theirs.next(),
        }?;
        merged.extend(old[at..change.at.start].iter().copied());
        merged.extend(change.new);
        at = change.at.end;
    }
    merged.extend(old[at..].iter().copied());
    Some(merged)
}

#[cfg(test)]
mod tests;
