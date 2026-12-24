//! Words typed along the notes, a syllable each: the field under a note
//! or a beat, what each key does in it, and a word on the page selected by
//! itself.
//!
//! Space writes the syllable and goes to the next note (in a bar with no
//! melody, the next beat), `;` half a beat further; `-` goes on with a
//! hyphen between, `_` holds the word over the next note; Shift+Space goes
//! back, Up and Down to the verse above and below; Enter writes it and
//! closes the field, Escape drops what's typed. Each is one
//! [`ChartAction::SetSyllables`], one step to undo, and touches no other
//! word.

use chart::{ChartAction, ChartPage, ChartViewAction, Syllable, VERSES};
use keyflow_lang::edit::Score;
use tool::{Geometry, Point, Rect};

use crate::engraving::Word;
use crate::gesture::{self, Editing, Entry, Selected, Typing};
use crate::keys::{BACK, PASTED, SELECT_ALL};
use crate::tools::Context;

/// The mark of the word selected.
pub const MARK: &str = "selected-word";

/// Two places closer than this are one: a lane writes a beat with three
/// decimals. Ticks, under a hundredth of a quarter.
const SAME: u32 = 400;

/// How far from a word a press still takes it, pixels.
const NEAR: f64 = 3.0;

/// Where a syllable is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spot {
    pub bar: u32,
    /// Where in the bar, ticks from the barline.
    pub at: u32,
    /// The verse, from 1.
    pub verse: u32,
    /// Which of the words sung at that place, from 0, when it is one of
    /// several (a phrase on one beat); none: all of them.
    pub nth: Option<usize>,
    /// How many characters of what's typed are before the caret.
    pub caret: usize,
}

impl Spot {
    fn new(bar: u32, at: u32, verse: u32) -> Spot {
        Spot {
            bar,
            at,
            verse,
            nth: None,
            caret: 0,
        }
    }

    fn is_place(self, other: Spot) -> bool {
        (self.bar, self.verse, self.nth) == (other.bar, other.verse, other.nth) && self.at.abs_diff(other.at) < SAME
    }
}

/// The syllables sung at `spot`'s place, in order.
fn there(page: &ChartPage, spot: Spot) -> Vec<String> {
    let sung = page.bar(spot.bar).map_or(&[][..], |bar| &bar.sung);
    sung.iter()
        .filter(|sung| sung.verse == spot.verse && sung.at.abs_diff(spot.at) < SAME)
        .map(|sung| sung.word.clone())
        .collect()
}

/// Which of `words` the `nth` word drawn is: a hold draws none.
fn drawn_nth(words: &[String], nth: usize) -> Option<usize> {
    words.iter().enumerate().filter(|(_, word)| !is_hold(word)).nth(nth).map(|(i, _)| i)
}

fn is_hold(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c == '_')
}

/// Syllables as a lane writes them: `Ho-` and `ly` are `Ho-ly`.
fn joined(words: &[String]) -> String {
    let mut out = String::new();
    for word in words.iter().filter(|word| !word.is_empty()) {
        if !out.is_empty() && !out.ends_with('-') {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// What is written at `spot`, as its field starts.
fn written(page: &ChartPage, spot: Spot) -> String {
    let words = there(page, spot);
    match spot.nth {
        Some(nth) => drawn_nth(&words, nth).map(|i| words[i].clone()).unwrap_or_default(),
        None => joined(&words),
    }
}

/// All that `spot`'s place holds with `text` written at `spot`.
fn with(page: &ChartPage, spot: Spot, text: &str) -> String {
    let mut words = there(page, spot);
    match spot.nth.and_then(|nth| drawn_nth(&words, nth)) {
        Some(i) => {
            words[i] = text.trim().to_owned();
            joined(&words)
        }
        None => text.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

/// How many verses the section of `bar` has words of.
fn verses(page: &ChartPage, bar: u32) -> u32 {
    let section = page.section_of(bar).and_then(|n| page.sections.get(n as usize - 1));
    section
        .and_then(|section| section.bars.iter().flat_map(|bar| &bar.sung).map(|sung| sung.verse).max())
        .unwrap_or(0)
}

/// Where `bar` is sung in `verse`: its notes, else its beats, and wherever
/// it has a syllable already.
fn places(page: &ChartPage, score: Option<&Score>, bar: u32, verse: u32) -> Vec<u32> {
    let Some(written) = page.bar(bar) else { return Vec::new() };
    let notes = score.and_then(|score| (0..4).find_map(|voice| notes(score, voice, bar as usize - 1)));
    let mut places = notes.unwrap_or_else(|| {
        (0..written.beats() * written.beat_ticks())
            .step_by(felt_beat(written) as usize)
            .collect()
    });
    for sung in written.sung.iter().filter(|sung| sung.verse == verse) {
        if places.iter().all(|at| at.abs_diff(sung.at) >= SAME) {
            places.push(sung.at);
        }
    }
    places.sort_unstable();
    places
}

/// The beat `bar` is counted in, ticks: in 6/8, 9/8 and 12/8 a dotted
/// quarter, where the page's slashes and its caret stand.
fn felt_beat(bar: &chart::PageBar) -> u32 {
    let compound = bar.meter.1 >= 8 && bar.meter.0 > 3 && bar.meter.0 % 3 == 0;
    (bar.beat_ticks() * if compound { 3 } else { 1 }).max(1)
}

/// Where the notes of `voice` in bar `bar` (from 0) start, one tied from
/// the note before not among them. None when it has none.
fn notes(score: &Score, voice: u8, bar: usize) -> Option<Vec<u32>> {
    let bars = score.voice_bars(voice);
    let line = bars.get(bar).filter(|line| line.written && !line.cue)?;
    line.events.iter().find(|event| event.pitch().is_some())?;
    let before = bar.checked_sub(1).and_then(|before| bars[before].events.last());
    let mut tied = before.is_some_and(|event| event.tie && event.pitch().is_some());
    let mut out = Vec::new();
    for (event, start) in line.events.iter().zip(line.starts()) {
        if event.pitch().is_some() && !tied {
            out.push(start);
        }
        tied = event.tie && event.pitch().is_some();
    }
    Some(out)
}

/// The place after (or before) `spot`, in the bars beside it too.
fn beside(context: &Context, spot: Spot, forward: bool) -> Option<Spot> {
    let (page, score) = (&context.page, context.model.as_deref().map(|model| &model.score));
    let of = |bar: u32| places(page, score, bar, spot.verse);
    let here = of(spot.bar);
    let found = if forward {
        here.into_iter().find(|at| *at >= spot.at + SAME)
    } else {
        here.into_iter().rfind(|at| at + SAME <= spot.at)
    };
    if let Some(at) = found {
        return Some(Spot::new(spot.bar, at, spot.verse));
    }
    // A bar whose notes are all held into it has no place of its own.
    let mut bar = spot.bar;
    loop {
        let next = gesture::bar_from(page, bar, if forward { 1 } else { -1 });
        if next == bar {
            return None;
        }
        bar = next;
        let there = of(bar);
        if let Some(at) = if forward { there.first() } else { there.last() } {
            return Some(Spot::new(bar, *at, spot.verse));
        }
    }
}

/// Half a beat after `spot` (an eighth in 6/8), in the next bar when this one ends there.
fn half_beat(page: &ChartPage, spot: Spot) -> Option<Spot> {
    let bar = page.bar(spot.bar)?;
    let at = spot.at
        + if felt_beat(bar) == bar.beat_ticks() {
            bar.beat_ticks() / 2
        } else {
            bar.beat_ticks()
        };
    if at + SAME < bar.beats() * bar.beat_ticks() {
        return Some(Spot::new(spot.bar, at, spot.verse));
    }
    let next = gesture::bar_from(page, spot.bar, 1);
    (next != spot.bar).then(|| Spot::new(next, 0, spot.verse))
}

/// The field opened at `spot` with what is written there; `picked`: all of
/// it selected, so that typing replaces it.
fn open(context: &mut Context, spot: Spot, picked: bool) {
    let text = written(&context.page, spot);
    let selected = picked && !text.is_empty();
    set(
        context,
        Spot {
            caret: text.chars().count(),
            ..spot
        },
        text,
        selected,
    );
}

fn set(context: &mut Context, spot: Spot, text: String, selected: bool) {
    let beat = context.page.bar(spot.bar).map_or(1, |bar| spot.at / bar.beat_ticks().max(1) + 1);
    context.editing = Editing {
        selected: Selected::Beat { bar: spot.bar, beat },
        typing: Some(Typing {
            entry: Entry::Syllable(spot),
            text,
            selected,
        }),
    };
    // The note under it isn't what the keys are for now.
    context.input.state.picks.clear();
    context.input.state.pivot = None;
    context.word = None;
}

/// The syllable being typed: where, what, and whether all of it is selected.
fn field(editing: &Editing) -> Option<(Spot, &Typing)> {
    let typing = editing.typing.as_ref()?;
    match typing.entry {
        Entry::Syllable(spot) => Some((spot, typing)),
        _ => None,
    }
}

/// `text` at `spot` as an edit, if it says anything new; the page holds it
/// at once, so that the next key reads it.
///
/// # Errors
///
/// The verse before it has no words in this section yet.
fn write(context: &mut Context, spot: Spot, text: &str) -> Result<Option<Syllable>, String> {
    if text.trim() == written(&context.page, spot) {
        return Ok(None);
    }
    let word = with(&context.page, spot, text);
    if !word.is_empty() && spot.verse > verses(&context.page, spot.bar) + 1 {
        return Err(format!("Verse {} has no words here yet: type them first", spot.verse - 1));
    }
    let syllable = Syllable {
        bar: spot.bar,
        at: spot.at,
        word,
        starts_line: false,
    };
    keep(&mut context.page, spot.verse, &syllable);
    Ok(Some(syllable))
}

/// `syllable` on the page as it's read, until the chart is read again.
fn keep(page: &mut ChartPage, verse: u32, syllable: &Syllable) {
    let Some(bar) = page
        .sections
        .iter_mut()
        .flat_map(|section| &mut section.bars)
        .find(|bar| bar.number == syllable.bar)
    else {
        return;
    };
    bar.sung.retain(|sung| sung.verse != verse || sung.at.abs_diff(syllable.at) >= SAME);
    for word in syllable.word.split_whitespace() {
        for word in word.split_inclusive('-') {
            bar.sung.push(chart::Sung {
                verse,
                at: syllable.at,
                word: word.to_owned(),
            });
        }
    }
}

fn action(verse: u32, syllables: Vec<Syllable>) -> Option<ChartAction> {
    (!syllables.is_empty()).then_some(ChartAction::SetSyllables { verse, syllables })
}

/// `key` in a syllable's field: the edit it makes, if any. None when no
/// syllable is being typed.
pub fn typed(context: &mut Context, key: &str) -> Option<Option<ChartAction>> {
    let (spot, typing) = field(&context.editing)?;
    let (mut text, picked) = (typing.text.clone(), typing.selected);
    context.said = None;
    let length = text.chars().count();
    let byte = |text: &str, n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    // Written, then on to `to`; with nowhere to go, the field closes.
    let on = |context: &mut Context, text: &str, to: Option<Spot>| match write(context, spot, text) {
        Ok(syllable) => {
            match to {
                Some(to) => open(context, to, true),
                None => context.editing.typing = None,
            }
            action(spot.verse, syllable.into_iter().collect())
        }
        Err(why) => {
            context.said = Some(why);
            None
        }
    };
    let (next, before) = (beside(context, spot, true), beside(context, spot, false));
    // Nothing before the first place: the field stays there.
    let back = before.unwrap_or(Spot { caret: 0, ..spot });
    if let Some(pasted) = key.strip_prefix(PASTED) {
        let (from, to) = if picked {
            (0, text.len())
        } else {
            (byte(&text, spot.caret), byte(&text, spot.caret))
        };
        text.replace_range(from..to, pasted);
        let caret = text[..from + pasted.len()].chars().count();
        return Some(paste(context, spot, &text, caret));
    }
    Some(match key {
        "Escape" => {
            context.editing.typing = None;
            None
        }
        "Enter" => on(context, &text, None),
        " " | "Tab" => on(context, &text, next),
        BACK => on(context, &text, Some(back)),
        ";" => {
            let to = half_beat(&context.page, spot);
            on(context, &text, to)
        }
        "-" => {
            if !text.trim().is_empty() && !text.trim_end().ends_with(['-', '_']) {
                text = format!("{}-", text.trim_end());
            }
            on(context, &text, next)
        }
        "_" => hold(context, spot, &text, next),
        "ArrowUp" if spot.verse > 1 => on(
            context,
            &text,
            Some(Spot {
                verse: spot.verse - 1,
                nth: None,
                ..spot
            }),
        ),
        "ArrowDown" if spot.verse < VERSES => {
            let to = Spot {
                verse: spot.verse + 1,
                nth: None,
                ..spot
            };
            on(context, &text, Some(to))
        }
        SELECT_ALL => {
            set(context, spot, text, length > 0);
            None
        }
        "ArrowLeft" if picked => {
            set(context, Spot { caret: 0, ..spot }, text, false);
            None
        }
        "ArrowLeft" if spot.caret == 0 => on(context, &text, Some(back)),
        "ArrowLeft" => {
            set(
                context,
                Spot {
                    caret: spot.caret - 1,
                    ..spot
                },
                text,
                false,
            );
            None
        }
        "ArrowRight" if !picked && spot.caret >= length => on(context, &text, next),
        "ArrowRight" => {
            let caret = if picked { length } else { spot.caret + 1 };
            set(context, Spot { caret, ..spot }, text, false);
            None
        }
        "Home" | "End" => {
            set(
                context,
                Spot {
                    caret: if key == "Home" { 0 } else { length },
                    ..spot
                },
                text,
                false,
            );
            None
        }
        "Backspace" if text.is_empty() => on(context, "", Some(back)),
        "Backspace" | "Delete" => {
            let erased = if key == "Delete" {
                Some(spot.caret).filter(|at| *at < length)
            } else {
                spot.caret.checked_sub(1)
            };
            if picked {
                set(context, Spot { caret: 0, ..spot }, String::new(), false);
            } else if let Some(at) = erased {
                text.remove(byte(&text, at));
                set(context, Spot { caret: at, ..spot }, text, false);
            }
            None
        }
        // What a lane keeps for itself.
        "@" => None,
        one if one.chars().count() == 1 => {
            let (kept, caret) = if picked { (String::new(), 0) } else { (text, spot.caret) };
            let mut text = kept;
            text.insert_str(byte(&text, caret), one);
            set(context, Spot { caret: caret + 1, ..spot }, text, false);
            None
        }
        _ => None,
    })
}

/// `_`: the word typed at `spot` held over the `next` note, whose own word
/// (if it has one) stays; with none typed, the word before held here.
fn hold(context: &mut Context, spot: Spot, text: &str, next: Option<Spot>) -> Option<ChartAction> {
    let here = text.trim().is_empty() || is_hold(text.trim());
    let made = if here {
        write(context, spot, "_")
    } else {
        write(context, spot, text)
    };
    let mut made: Vec<Syllable> = match made {
        Ok(syllable) => syllable.into_iter().collect(),
        Err(why) => {
            context.said = Some(why);
            return None;
        }
    };
    let Some(next) = next else {
        context.editing.typing = None;
        return action(spot.verse, made);
    };
    if !here
        && written(&context.page, next).is_empty()
        && let Ok(held) = write(context, next, "_")
    {
        made.extend(held);
    }
    open(context, next, true);
    action(spot.verse, made)
}

/// `text` (a field's, with something pasted in it) laid from `spot` on, a
/// syllable a note; one word is only typed, the caret after `caret` characters.
fn paste(context: &mut Context, spot: Spot, text: &str, caret: usize) -> Option<ChartAction> {
    let laid = syllables_of(text);
    if laid.len() < 2 {
        let text: String = laid.into_iter().map(|(word, _)| word).collect();
        set(
            context,
            Spot {
                caret: caret.min(text.chars().count()),
                ..spot
            },
            text,
            false,
        );
        return None;
    }
    let (all, mut made) = (laid.len(), Vec::new());
    let mut at = Some(spot);
    for (n, (word, starts_line)) in laid.into_iter().enumerate() {
        let Some(spot) = at.filter(|at| at.verse <= verses(&context.page, at.bar) + 1) else {
            context.said = Some(match all - n {
                1 => "The last word didn't fit".to_owned(),
                left => format!("The last {left} syllables didn't fit"),
            });
            at = None;
            break;
        };
        // Written even where it is there already: a line may begin on it.
        let syllable = Syllable {
            bar: spot.bar,
            at: spot.at,
            word: with(&context.page, spot, &word),
            starts_line: starts_line && n > 0,
        };
        keep(&mut context.page, spot.verse, &syllable);
        made.push(syllable);
        at = beside(context, spot, true);
    }
    match at {
        Some(at) => open(context, at, true),
        None => context.editing.typing = None,
    }
    action(spot.verse, made)
}

/// Words as they come from anywhere, a syllable each, and whether it is a
/// line's first: `A-ma-zing` and `A - ma - zing` are three; `_` after a
/// word holds it over a note; a line in brackets (`[Verse 1]`) is a heading.
fn syllables_of(text: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| !(line.starts_with('[') && line.ends_with(']')))
    {
        let mut starts = true;
        for word in line.split_whitespace() {
            let word: String = word
                .chars()
                .filter(|c| !matches!(c, '@' | ';'))
                .map(|c| if matches!(c, '\u{2010}' | '\u{2011}') { '-' } else { c })
                .collect();
            if word.is_empty() {
                continue;
            }
            // A mark standing alone goes with the word before it.
            if !word.contains(|c: char| c.is_alphanumeric() || c == '_') {
                if let Some((before, _)) = out.last_mut().filter(|_| !starts) {
                    match word.as_str() {
                        "-" if before.ends_with('-') => {}
                        "-" => before.push('-'),
                        mark => before.push_str(&format!(" {}", mark.trim_matches('-'))),
                    }
                    continue;
                }
            }
            let sung = word.trim_end_matches('_');
            let parts: Vec<&str> = sung.split_inclusive('-').filter(|part| *part != "-").collect();
            for part in parts {
                out.push((part.to_owned(), std::mem::take(&mut starts)));
            }
            for _ in sung.len()..word.len() {
                out.push(("_".to_owned(), std::mem::take(&mut starts)));
            }
        }
    }
    out
}

/// The syllable being typed written and its field closed, as a press
/// elsewhere leaves it: the edit it makes. Nothing new typed: the field is
/// as it was.
pub fn leave(context: &mut Context) -> Option<ChartAction> {
    let (spot, typing) = field(&context.editing)?;
    let text = typing.text.clone();
    let syllable = write(context, spot, &text).ok()??;
    context.editing.typing = None;
    action(spot.verse, vec![syllable])
}

/// `action` when it is the words': the field opened (Ctrl+L on a note, a
/// beat or a bar, Enter on a word), the word selected taken away or another selected.
/// None when it isn't.
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    use ChartViewAction as A;
    if field(&context.editing).is_some() {
        // Something else asked for while a syllable is typed: it is written first.
        return match action {
            A::LeaveChartInput => None,
            A::TypeWords | A::ChartPaste => Some(None),
            _ => leave(context).map(Some),
        };
    }
    let word = word(context);
    context.word = None;
    match (action, word) {
        (A::TypeWords | A::RenameSection, Some(spot)) => {
            open(context, spot, false);
            context.said = None;
            Some(None)
        }
        // Never its bar.
        (A::ChartDelete | A::ChartRemoveBar | A::ChartCut, Some(spot)) => {
            let syllable = write(context, spot, "").ok()?;
            context.said = None;
            Some(syllable.and_then(|syllable| self::action(spot.verse, vec![syllable])))
        }
        (A::StepChart { by } | A::StepChartBar { by }, Some(spot)) => {
            context.word = Some(word_beside(&context.page, spot, by >= 0).unwrap_or(spot));
            Some(None)
        }
        (A::TypeWords, None) => {
            let (bar, at) = selected_place(context)?;
            context.input.state.mode = keyflow_lang::edit::Mode::Normal;
            open(context, Spot::new(bar, at, 1), false);
            context.said = None;
            Some(None)
        }
        _ => None,
    }
}

/// The bar and tick of the note, the beat or the input's cursor selected.
fn selected_place(context: &Context) -> Option<(u32, u32)> {
    let state = &context.input.state;
    if context.input.mode().is_input() {
        let at = state.selected.unwrap_or(state.cursor);
        return Some((at.bar as u32 + 1, at.tick));
    }
    if context.has_notes() {
        return state.picks.first().map(|pick| (pick.bar as u32 + 1, pick.tick));
    }
    match context.editing.selected {
        Selected::Beat { bar, beat } => {
            let written = context.page.bar(bar)?;
            let at = (beat.max(1) - 1) * written.beat_ticks();
            if felt_beat(written) == written.beat_ticks() {
                return Some((bar, at));
            }
            // An eighth inside a dotted beat: where the caret stands, the next.
            let places = places(&context.page, context.model.as_deref().map(|model| &model.score), bar, 1);
            Some((
                bar,
                places
                    .iter()
                    .find(|place| **place + SAME > at)
                    .or(places.last())
                    .copied()
                    .unwrap_or(at),
            ))
        }
        // A bar: its first word, else its first note or beat. Nothing there
        // is typed over.
        Selected::Bar(bar) | Selected::Bars { from: bar, .. } => {
            let sung = context
                .page
                .bar(bar)?
                .sung
                .iter()
                .find(|sung| sung.verse == 1 && !is_hold(&sung.word))
                .map(|sung| sung.at);
            Some((
                bar,
                sung.or_else(|| {
                    places(&context.page, context.model.as_deref().map(|model| &model.score), bar, 1)
                        .first()
                        .copied()
                })
                .unwrap_or(0),
            ))
        }
        _ => None,
    }
}

/// The word selected: none once anything else is.
fn word(context: &Context) -> Option<Spot> {
    context
        .word
        .filter(|_| context.editing == Editing::default() && !context.input.mode().is_input())
}

/// The word after (or before) `spot` in its verse.
fn word_beside(page: &ChartPage, spot: Spot, forward: bool) -> Option<Spot> {
    let mut all: Vec<Spot> = Vec::new();
    for bar in page.bars() {
        for sung in bar.sung.iter().filter(|sung| sung.verse == spot.verse && !is_hold(&sung.word)) {
            let place = Spot::new(bar.number, sung.at, spot.verse);
            let nth = all
                .iter()
                .rev()
                .take_while(|before| before.bar == bar.number && before.at.abs_diff(sung.at) < SAME)
                .count();
            all.push(Spot { nth: Some(nth), ..place });
        }
    }
    let here = all.iter().position(|word| word.is_place(spot))?;
    all.get(if forward { here + 1 } else { here.checked_sub(1)? }).copied()
}

/// The spot of word `n` of those drawn.
fn spot_of(page: &ChartPage, words: &[Word], n: usize) -> Option<Spot> {
    let word = &words[n];
    let beat = f64::from(page.bar(word.bar)?.beat_ticks());
    let one = |other: &&Word| (other.bar, other.line) == (word.bar, word.line) && (other.beat - word.beat).abs() < 0.01;
    let nth = words[..n].iter().filter(one).count();
    Some(Spot {
        nth: Some(nth),
        ..Spot::new(word.bar, (word.beat * beat).round() as u32, word.line as u32 + 1)
    })
}

/// The word drawn at `at`.
fn under(context: &Context, at: Point) -> Option<Spot> {
    let away = |rect: &Rect| {
        (rect.x - at.x)
            .max(at.x - rect.x - rect.w)
            .max(0.0)
            .hypot((rect.y - at.y).max(at.y - rect.y - rect.h).max(0.0))
    };
    let near = context
        .words
        .iter()
        .enumerate()
        .map(|(n, word)| (away(&word.rect), n))
        .filter(|(far, _)| *far <= NEAR);
    let (_, n) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
    spot_of(&context.page, &context.words, n)
}

/// A press at `at`: the word there selected, or, pressed again, typed.
/// False when no word is there.
pub fn press(context: &mut Context, at: Point, clicks: u8) -> bool {
    let had = word(context);
    context.word = None;
    let Some(spot) = under(context, at) else { return false };
    context.said = None;
    if clicks >= 2 || had.is_some_and(|had| had.is_place(spot)) {
        open(context, spot, false);
        return true;
    }
    context.editing = Editing::default();
    context.pick_bars();
    context.word = Some(spot);
    true
}

/// Where the word selected is drawn.
pub fn selected_rect(context: &Context) -> Option<Rect> {
    let spot = word(context)?;
    drawn_at(context, spot).map(|n| context.words[n].rect)
}

/// Which of the words drawn is at `spot`.
fn drawn_at(context: &Context, spot: Spot) -> Option<usize> {
    let spot = Spot {
        nth: spot.nth.or(Some(0)),
        ..spot
    };
    (0..context.words.len()).find(|n| spot_of(&context.page, &context.words, *n).is_some_and(|word| word.is_place(spot)))
}

/// The bar and the tick (as the page publishes them) of the syllable typed.
pub fn place(editing: &Editing) -> Option<(u32, f64)> {
    field(editing).map(|(spot, _)| (spot.bar, f64::from(spot.at) * 1920.0 / f64::from(chart::TICKS_PER_WHOLE)))
}

/// Where the field is, for a caret at `caret`: over the word it types, else
/// on its verse's row, else under the staff. (The plate is drawn 30 pixels
/// over what this gives.)
pub fn field_at(geometry: &Geometry, context: &Context, caret: Rect) -> Option<Rect> {
    const OVER: f64 = 30.0;
    let (spot, _) = field(&context.editing)?;
    if let Some(n) = drawn_at(context, spot) {
        let rect = context.words[n].rect;
        return Some(Rect {
            x: rect.x - 8.0,
            y: rect.y + OVER - (26.0 - rect.h) / 2.0,
            ..rect
        });
    }
    // The row of the bars on the same line of music.
    let staff = |bar: u32| geometry.get(&format!("bar:{bar}")).map(|bar| bar.rect.y);
    let row = context
        .words
        .iter()
        .find(|word| word.line as u32 + 1 == spot.verse && staff(word.bar).zip(staff(spot.bar)).is_some_and(|(a, b)| (a - b).abs() < 1.0));
    let y = row.map_or(caret.y + caret.h + 14.0 + 22.0 * f64::from(spot.verse - 1), |word| {
        word.rect.y - 5.0
    });
    Some(Rect { y: y + OVER, ..caret })
}

/// What the field shows: what's typed, its caret in its place.
pub fn shown(editing: &Editing) -> Option<String> {
    let (spot, typing) = field(editing)?;
    if typing.selected {
        return Some(format!("[{}]", typing.text));
    }
    let mut chars: Vec<char> = typing.text.chars().collect();
    chars.insert(spot.caret.min(chars.len()), '▏');
    Some(chars.into_iter().collect())
}

/// The status line of a word selected or typed.
pub fn status(context: &Context) -> Option<String> {
    let place = |spot: Spot| {
        let beat = context
            .page
            .bar(spot.bar)
            .map_or(1.0, |bar| f64::from(spot.at) / f64::from(bar.beat_ticks().max(1)) + 1.0);
        let beat = format!("{beat:.2}");
        let verse = if spot.verse > 1 {
            format!(", verse {}", spot.verse)
        } else {
            String::new()
        };
        format!(
            "{}, beat {}{verse}",
            context.page.called(spot.bar),
            beat.trim_end_matches('0').trim_end_matches('.')
        )
    };
    if let Some((spot, _)) = field(&context.editing) {
        let typed = shown(&context.editing).unwrap_or_default();
        return Some(format!(
            "{} · word: {typed} · Space next, - joins, _ holds, ; half a beat, ↓ next verse",
            place(spot)
        ));
    }
    let spot = word(context)?;
    Some(format!("{} · “{}”", place(spot), written(&context.page, spot)))
}

#[cfg(test)]
mod tests;
