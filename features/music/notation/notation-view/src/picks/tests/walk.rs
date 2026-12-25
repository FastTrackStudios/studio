//! Every key there is for the notes selected, pressed at random: none
//! panics, what's written reads, what's selected is there, and a key that
//! does nothing says why.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use chart::ChartViewAction as A;
use keyflow_lang::edit::Event;

use super::*;

const CHARTS: [&str; 5] = [
    "Tune\n#G 100bpm 4/4 treble\n\nVS 4\n<< G ; m{ G:44 A:48 B:48 D:52 } >>\nC // D //\nm{ F#:42 G:42~ }\nm{ G:41 }\n\nCH 2\nEm\nD\n",
    "Layers\n#D 92bpm 4/4 treble\n\nVS 4\n<< D // G // ; m{ D:48 E:48 F#:48 G:48 A:42 } >> | A | << Bm ; m{ B:41 } ; m{ D:42 F#:42 } >> | G\n\nCH 4\n<< D ; m{ A:44 B:44 A:42 } >> | G x2\n",
    "Lines\n#G 104bpm 3/4 treble\n\nVS 4\nm{ G:44 A:44 B:44~ } | m{ B:42 r4 } | m{ C:48t D:48t E:48t D:42 } | m{ G:42. }\n\nCH 4\nG m{ B:42. } | C m{ C:44 E:44 G:44 } | D m{ F#:42. } | r1\n",
    "Signs\n#A 118bpm 4/4 treble\n\nIN 2\nA | %\n\nVS 6\n\"Segno\" |: << A ; m{ A:44 B:44 C#:52 } >> | E/G# | << m{ F#:52~ F#:52 } ; m{ A:41 } >> | [1] D :| [2] E | A\n\nCH 2\nD E | m{ D:44 E:44 F#:42 }\n\nVS\n",
    "Stacked\n#C 100bpm 4/4 treble\n\nVS 4\n<< C ; m{ <C:4 E:4 G:4>4 (D:48 E:48) <F:4 A:4>2~ } >> | << F ; m{ <F:4 A:4>4 [G:48 A:48 B:48 C:58] r4 } >> | m{ C:54. B:48 A:44. G:48 } | m{ G:416 A:416 B:48 C:52. }\n",
];

/// The same throws every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) % n.max(1) as u64).unwrap_or(0)
    }

    fn of<T: Copy>(&mut self, these: &[T]) -> T {
        these[self.below(these.len())]
    }
}

fn a_key(dice: &mut Dice) -> A {
    let up = dice.below(2) == 0;
    let by = if up { 1 } else { -1 };
    let letter = dice.of(&['A', 'C', 'E', 'G']);
    dice.of(&[
        A::StepPitch { up },
        A::StepOctave { up },
        A::StepDiatonic { up },
        A::RespellNote,
        A::ChartDigit { digit: 3 },
        A::ChartDigit { digit: 4 },
        A::ChartDigit { digit: 5 },
        A::ChartDigit { digit: 6 },
        A::SetVoice { voice: 1 },
        A::SetVoice { voice: 2 },
        A::ExchangeVoices,
        A::AddInterval { interval: 3 },
        A::AddInterval { interval: -3 },
        A::RepeatNote,
        A::ChartCopy,
        A::ChartCopy,
        A::ChartCut,
        A::ChartPaste,
        A::ChartPaste,
        A::ChartPasteHalf,
        A::ChartPasteDouble,
        A::ChartSwap,
        A::ToggleSlur,
        A::ToggleBeam,
        A::ToggleTenuto,
        A::ToggleNoteMark { mark: NoteMark::Ghost },
        A::ToggleNoteMark { mark: NoteMark::Tremolo },
        A::AddGraceNote,
        A::FlipStem,
        A::MakeTuplet { notes: 3 },
        A::ToggleDot,
        A::DoubleDuration,
        A::HalveDuration,
        A::LengthenNote,
        A::ShortenNote,
        A::SetAccidental { by },
        A::SetAccidental { by: 0 },
        A::EnterRest,
        A::ToggleTie,
        A::ChartDelete,
        A::ChartDelete,
        A::ChartRemoveBar,
        A::ChartRemoveBar,
        A::AddToChord { letter },
        A::ToggleSpelling,
        A::RegroupRhythms,
        A::ExtendToNextNote,
        A::InsertBar,
        A::InsertBarBefore,
        A::StepQuality { up },
    ])
}

/// Notes or bars selected, as pressing them leaves it.
fn select(dice: &mut Dice, page: &Page) {
    let model = page.model();
    let count = model.score.bars.len();
    let from = dice.below(count);
    let to = (from + dice.below(6).saturating_sub(3)).min(count - 1);
    let mut context = page.context.borrow_mut();
    if dice.below(3) == 0 {
        let (from, to) = (from as u32 + 1, to as u32 + 1);
        context.editing = Editing {
            selected: if from == to {
                Selected::Bar(from)
            } else {
                Selected::Bars { from, to }
            },
            typing: None,
        };
        context.pick_bars();
        return;
    }
    // A press on one, and Shift on another.
    let on: Vec<Pick> = notes::in_bars(&model.score, from, to)
        .into_iter()
        .filter(|pick| pick.voice == 0 || model.score.voice_bars(pick.voice)[pick.bar].written)
        .collect();
    if on.is_empty() {
        return;
    }
    let first = dice.of(&on);
    context.press_note(&model, first, crate::keys::Held::default());
    let another = dice.of(&on);
    if dice.below(2) == 0 && another.voice == first.voice {
        let held = crate::keys::Held {
            shift: true,
            ..crate::keys::Held::default()
        };
        context.press_note(&model, another, held);
    }
}

fn events(score: &Score, picks: &[Pick]) -> Vec<Option<Event>> {
    picks.iter().map(|pick| notes::event_of(score, *pick)).collect()
}

/// What `action` did wrong to `was`, now `page`.
fn wrong(page: &Page, was: &Model, picked: &[Pick], had: Option<&notes::Phrase>, action: A, edits: &[ChartAction]) -> Option<String> {
    let now = page.model();
    let context = page.context.borrow();
    let picks = &context.input.state.picks;
    if let Some(gone) = events(&now.score, picks).iter().position(Option::is_none) {
        return Some(format!("selects what isn't there: {:?}", picks[gone]));
    }
    let bars = matches!(context.editing.selected, Selected::Bar(_) | Selected::Bars { .. });
    if bars && now.text != was.text {
        let mut fresh = Context {
            model: Some(now.clone()),
            page: context.page.clone(),
            editing: context.editing.clone(),
            ..Context::default()
        };
        fresh.pick_bars();
        if fresh.input.state.picks != *picks {
            return Some("has other notes picked than the bar's".to_owned());
        }
    }
    let sounds = picked
        .iter()
        .any(|pick| notes::event_of(&was.score, *pick).is_some_and(|event| event.pitch().is_some()));
    if edits.is_empty() {
        let moved = picks != picked || !sounds;
        let quiet = matches!(action, A::ChartCopy | A::StepQuality { .. });
        return (!moved && !quiet && context.said.is_none()).then(|| "does nothing and says nothing".to_owned());
    }
    // An edit that writes the same is no edit: the page makes no step of it.
    if now.text == was.text {
        return None;
    }
    let whole = matches!(action, A::ChartDelete | A::ChartRemoveBar | A::InsertBar | A::InsertBarBefore);
    // Pasted past the end, a chart grows.
    if !whole && now.score.bars.len() < was.score.bars.len() {
        return Some("loses a bar".to_owned());
    }
    for (n, bar) in now.score.bars.iter().enumerate() {
        let ticks: u32 = bar.events.iter().map(|event| event.duration.ticks()).sum();
        if ticks != bar.length && bar.locked.is_none() {
            return Some(format!("bar {} is {ticks} long, not {}", n + 1, bar.length));
        }
    }
    let one_voice = picks.iter().all(|pick| pick.voice == picks[0].voice);
    if let (A::ChartPaste, Some(had), true, None) = (action, had, one_voice, &context.said) {
        // One held over a barline is two, tied.
        let again = notes::copy(&now.score, picks);
        // (A chord symbol copied since is pasted instead.)
        let symbol = now.score.chords != was.score.chords;
        if !symbol && again.as_ref().is_ok_and(|again| again.notes() < had.notes()) {
            return Some(format!("pasted otherwise than copied\n{had:?}\n{again:?}"));
        }
    }
    // What lasts as long as it did leaves the rhythm be.
    let still = matches!(
        action,
        A::StepPitch { .. }
            | A::StepOctave { .. }
            | A::StepDiatonic { .. }
            | A::RespellNote
            | A::SetAccidental { .. }
            | A::ToggleTenuto
            | A::ToggleNoteMark { .. }
            | A::AddGraceNote
            | A::FlipStem
            | A::ToggleSlur
            | A::ToggleBeam
            | A::ToggleTie
            | A::AddInterval { .. }
            | A::AddToChord { .. }
    );
    let rhythm = |model: &Model| -> Vec<Vec<u32>> {
        let bars = model.score.bars.iter();
        bars.map(|bar| bar.events.iter().map(|event| event.duration.ticks()).collect())
            .collect()
    };
    (still && rhythm(was) != rhythm(&now)).then(|| "changes the rhythm".to_owned())
}

#[test]
fn any_key_on_any_selection_writes_what_reads_or_says_why_not() {
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (first, walks, steps) = (number("KEYS_FIRST", 1), number("KEYS_WALKS", 20), number("KEYS_STEPS", 20));
    let mut found: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for walk in first..first + walks {
        let mut dice = Dice(walk);
        let mut page = Page::new(&["C:44 D:44 E:42"]);
        let mut before = crate::before::Before::default();
        let mut edited = 0;
        let text = CHARTS[usize::try_from(walk).unwrap_or(0) % CHARTS.len()];
        page.read(text);
        before.shown(&mut page.context.borrow_mut(), "song", text, edited);
        for _ in 0..steps {
            select(&mut dice, &page);
            for _ in 0..1 + dice.below(3) {
                let was = page.model();
                let action = a_key(&mut dice);
                let picked = page.context.borrow().input.state.picks.clone();
                let on = page.context.borrow().editing.selected;
                let had = KEPT.with_borrow(Clone::clone);
                page.context.borrow_mut().said = None;
                let made = catch_unwind(AssertUnwindSafe(|| {
                    let edit = tools::run(&mut page.context.borrow_mut(), action);
                    let mut text = was.text.clone();
                    for edit in &edit {
                        text = match edit {
                            ChartAction::SetChartText { text } => text.clone(),
                            other => chart_editing::edit_text(&text, other).map_err(|why| format!("is refused: {why}"))?,
                        };
                    }
                    let model = Model::read(&text).map_err(|why| format!("doesn't read: {why}\n{text}"))?;
                    let mut context = page.context.borrow_mut();
                    context.page =
                        chart_editing::page_of(&text, &tempo_map::TempoMap::default(), "").map_err(|why| format!("has no page: {why}"))?;
                    context.model = Some(Rc::new(model));
                    edited += u64::from(edit.is_some());
                    before.shown(&mut context, "song", &text, edited);
                    Ok::<_, String>(edit.into_iter().collect::<Vec<_>>())
                }));
                let typing = page.context.borrow().editing.typing.is_some() || page.context.borrow().input.mode().is_input();
                let (panicked, fault) = match made {
                    Err(_) => (true, Some("panics".to_owned())),
                    // The page says it.
                    Ok(Err(why)) if why.starts_with("is refused") && !why.contains("doesn't read") => (false, None),
                    Ok(Err(why)) => (false, Some(why)),
                    // Into a mode, or a field to type in: another day's keys.
                    Ok(Ok(_)) if typing => (false, None),
                    Ok(Ok(edits)) => (false, wrong(&page, &was, &picked, had.as_ref(), action, &edits)),
                };
                if let Some(fault) = fault {
                    let kind = format!("{action:?}: {}", fault.lines().next().unwrap_or_default());
                    let how = format!(
                        "walk {walk} on {on:?} {picked:?}\n{fault}\n--- was\n{}--- now\n{}",
                        was.text,
                        page.model().text
                    );
                    let one = found.entry(kind).or_insert((0, how));
                    one.0 += 1;
                }
                if panicked || typing {
                    let text = was.text.clone();
                    page = Page::new(&["C:44 D:44 E:42"]);
                    page.read(&text);
                    before = crate::before::Before::default();
                    before.shown(&mut page.context.borrow_mut(), "song", &text, edited);
                    break;
                }
            }
        }
    }
    let said: Vec<String> = found
        .iter()
        .map(|(kind, (times, how))| format!("### {kind} ({times})\n{how}"))
        .collect();
    assert!(said.is_empty(), "{} kinds of fault\n{}", said.len(), said.join("\n"));
}
