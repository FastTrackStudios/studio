//! A chart's chords written the other way: letters as numbers of the key
//! (`G7` in C is `57`), numbers as letters. Everything else of the text, and
//! everything that is heard, stays.
//!
//! Each chord is tried in the ways it can be written and the first the
//! parser hears as the same chord, on the same note, at the same length, is
//! taken; one that can't be written the other way stays as it is. The whole
//! chart is read back at the end.

use std::collections::BTreeMap;

use chart::ChartRefusal;
use chord_chart::chart::Chart;
use chord_chart::chart::types::ChordInstance;
use chord_chart::key::Key;
use chord_chart::primitives::{MusicalNote, RootNotation};
use chord_chart::transpose::{NotationSystem, renotate_symbol};
use keyflow_lang::text::chart::read_document;

use crate::text::{key_token, reads, splice};
use crate::transpose::{Keys, chords, is_chord, letter_at, lyric_chords, plain_chord, root_at, same_quality};

/// How a chart's chords are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spelled {
    /// By their place in the key: `1`, `6m`, `4/6`.
    Numbers,
    /// By name: `C`, `Am`, `F/A`.
    Letters,
}

/// `text` with its chords written `so`.
///
/// # Errors
///
/// [`ChartRefusal::DoesNotRead`]: `text` isn't a chart.
/// [`ChartRefusal::CannotEdit`]: it names no key, or a bar would read as other
/// music.
pub fn spelled(text: &str, so: Spelled) -> Result<String, ChartRefusal> {
    reads(text)?;
    let chart = read_document(text).map_err(ChartRefusal::does_not_read)?;
    let refused = |why: &str| ChartRefusal::CannotEdit {
        bar: 1,
        why: why.to_owned(),
    };
    let keys = Keys::of(text, &chart, 0, None);
    if !keys.opens(text, &chart) {
        return Err(refused("give the chart a key first: a number is a chord's place in it"));
    }
    let is = |word: &str| match so {
        Spelled::Numbers => is_chord(word),
        Spelled::Letters => is_number(word),
    };
    let mut places = chords(text, &chart, is);
    // A `{key: G}` among the words is found with the chords over them.
    let over_words = lyric_chords(text, |word| is(word) && (so == Spelled::Letters || plain_chord(word)))?;
    places.extend(
        over_words
            .into_iter()
            .filter(|(from, _)| !text[..*from].trim_end().ends_with("key:")),
    );

    let mut known: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    let mut edits = Vec::new();
    for (from, to) in places {
        let (token, key) = (&text[from..to], keys.at(from).from);
        let made = known
            .entry((key.short_name(), token.to_owned()))
            .or_insert_with(|| written(token, &key, so));
        if let Some(made) = made {
            edits.push(((from, to), made.clone()));
        }
    }
    let made = splice(text, edits);
    let after = read_document(&made).map_err(ChartRefusal::does_not_read)?;
    same_music(&chart, &after)?;
    Ok(made)
}

/// `token` written `so`, if the parser hears that as the same chord.
fn written(token: &str, key: &Key, so: Spelled) -> Option<String> {
    let before = heard(token, key)?;
    let from = root_at(token);
    let to = from + symbol_len(&token[from..]);
    let symbol = &token[from..to];
    let ways = match so {
        Spelled::Numbers => numbers(symbol, key),
        Spelled::Letters => letters(symbol, key, &before),
    };
    ways.into_iter()
        .map(|symbol| format!("{}{symbol}{}", &token[..from], &token[to..]))
        .find(|made| heard(made, key).is_some_and(|after| same_chord(&before, &after, key)))
}

/// The ways to write a chord of letters as numbers. A quality that would run
/// into the number, or that the key would change, is set apart or named.
fn numbers(symbol: &str, key: &Key) -> Vec<String> {
    let Some((root_to, root)) = letter_at(symbol, 0) else {
        return Vec::new();
    };
    let slash = symbol.rfind('/').filter(|at| letter_at(symbol, at + 1).is_some());
    let bass = slash
        .and_then(|at| letter_at(symbol, at + 1))
        .map(|(_, bass)| format!("/{}", degree(&bass, key)))
        .unwrap_or_default();
    let quality = &symbol[root_to..slash.unwrap_or(symbol.len())];
    let root = degree(&root, key);
    ["", "M", ":", "maj"]
        .map(|between| format!("{root}{between}{quality}{bass}"))
        .to_vec()
}

/// The ways to write a chord of numbers as letters: its quality as it is,
/// else with the one the key gives it (`6` is `Am` in C).
fn letters(symbol: &str, key: &Key, heard: &ChordInstance) -> Vec<String> {
    let name = |root: &RootNotation| root.resolve(Some(key)).map(|note| note.name);
    let Some(root) = name(&heard.parsed.root) else { return Vec::new() };
    let bass = heard.parsed.bass.as_ref();
    let slash = symbol.rfind('/').filter(|_| bass.is_some());
    let bass = bass.and_then(name).map(|bass| format!("/{bass}")).unwrap_or_default();
    let quality = symbol[..slash.unwrap_or(symbol.len())].trim_start_matches(['b', '#']);
    let quality = quality.get(1..).unwrap_or_default().trim_start_matches(':');
    let mut ways = ["", "m", "dim"].map(|own| format!("{root}{own}{quality}{bass}")).to_vec();
    ways.extend(renotate_symbol(symbol, key, NotationSystem::Letters));
    ways
}

/// A note's place in `key`, by its letter: F♯ in C is `#4`, G♭ `b5`.
fn degree(note: &MusicalNote, key: &Key) -> String {
    let at = |letter: char| "CDEFGAB".find(letter).unwrap_or(0);
    // A note of the key is that one, however it's spelt: F over C♯ in F♯ is its 7.
    let own = (1..=7).find(|place| {
        key.get_scale_degree(*place)
            .is_some_and(|own| own.semitone % 12 == note.semitone % 12)
    });
    if let Some(place) = own {
        return place.to_string();
    }
    let place = (at(note.letter()) + 7 - at(key.root.letter())) % 7 + 1;
    let own = u8::try_from(place).ok().and_then(|place| key.get_scale_degree(place));
    let off = own.map_or(0, |own| (note.semitone + 12 - own.semitone) % 12);
    match off {
        0 => place.to_string(),
        1 => format!("#{place}"),
        11 => format!("b{place}"),
        // Spelled far from the key: by its sound.
        _ => {
            let sharp = MusicalNote::from_semitone(note.semitone, true);
            let flat = MusicalNote::from_semitone(note.semitone, false);
            [flat, sharp]
                .iter()
                .find(|other| other.letter() != note.letter())
                .map_or_else(|| place.to_string(), |other| degree(other, key))
        }
    }
}

/// How long the chord's symbol is at the start of `token`: before its length
/// (`_4`, `//`), its tie, a pull.
fn symbol_len(token: &str) -> usize {
    token
        .char_indices()
        .find(|&(at, c)| {
            let rest = &token[at + c.len_utf8()..];
            matches!(c, '_' | '~' | '\'' | '\\' | '!') || (c == '/' && (rest.is_empty() || rest.starts_with(['/', '_', '.', '~'])))
        })
        .map_or(token.len(), |(at, _)| at)
}

/// Whether a word is a chord a number names, its marks and length aside.
fn is_number(word: &str) -> bool {
    let word = &word[root_at(word)..];
    let symbol = &word[..symbol_len(word)];
    symbol
        .trim_start_matches(['b', '#'])
        .starts_with(|c: char| ('1'..='7').contains(&c))
        && chart::is_chord(symbol)
}

/// The chord the parser hears in `token` alone, in `key`.
fn heard(token: &str, key: &Key) -> Option<ChordInstance> {
    let chart = read_document(&format!("X - Y\n{} 100bpm 4/4\n\nVS\n{token}\n", key_token(&key.short_name()))).ok()?;
    let chords = chart.sections.first()?.measures().iter().flat_map(|bar| &bar.chords);
    chords
        .filter(|chord| !matches!(chord.full_symbol.as_str(), "s" | "r"))
        .cloned()
        .next()
}

/// Whether two chords are the same music in `key`.
fn same_chord(a: &ChordInstance, b: &ChordInstance, key: &Key) -> bool {
    let pitch = |root: &RootNotation| root.resolve(Some(key)).map(|note| note.semitone % 12);
    pitch(&a.parsed.root) == pitch(&b.parsed.root)
        && a.parsed.bass.as_ref().map(pitch) == b.parsed.bass.as_ref().map(pitch)
        && same_sound(a, b)
}

fn same_sound(a: &ChordInstance, b: &ChordInstance) -> bool {
    same_quality(&a.parsed, &b.parsed) && a.push_pull == b.push_pull && a.rhythm == b.rhythm && a.duration == b.duration
}

/// The key of bar `bar` of section `section`.
pub(crate) fn key_of(chart: &Chart, section: usize, bar: usize) -> Option<&Key> {
    let at = |change: &chord_chart::chart::types::KeyChange| {
        let bar = usize::try_from(change.position.total_duration.measure).unwrap_or(0);
        (change.section_index, bar)
    };
    let changes = chart.key_changes.iter().filter(|change| at(change) <= (section, bar));
    let last = changes.max_by_key(|change| at(change));
    last.map(|change| &change.to_key).or(chart.initial_key.as_ref())
}

/// That `after` is `before` bar for bar and chord for chord.
fn same_music(before: &Chart, after: &Chart) -> Result<(), ChartRefusal> {
    let bars = |chart: &Chart| {
        chart
            .sections
            .iter()
            .enumerate()
            .flat_map(|(s, section)| {
                section
                    .measures()
                    .iter()
                    .enumerate()
                    .map(move |(n, bar)| (key_of(chart, s, n), bar))
            })
            .map(|(key, bar)| {
                let pitch = |chord: &ChordInstance| chord.root.resolve(key).map(|note| note.semitone % 12);
                bar.chords.iter().map(|chord| (pitch(chord), chord.clone())).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let (before, after) = (bars(before), bars(after));
    let wrong = |bar: usize| ChartRefusal::CannotEdit {
        bar: u32::try_from(bar + 1).unwrap_or(u32::MAX),
        why: "it would be other music: write its chords out first".to_owned(),
    };
    if before.len() != after.len() {
        return Err(wrong(0));
    }
    for (n, (a, b)) in before.iter().zip(&after).enumerate() {
        if a.len() != b.len() || !a.iter().zip(b).all(|((at, a), (on, b))| at == on && same_sound(a, b)) {
            return Err(wrong(n));
        }
    }
    Ok(())
}
