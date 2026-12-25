//! Every edit the app offers, made at random on charts of every kind, one
//! after another: none panics, each chart it makes reads, each does what it
//! says, and nothing changes but what it names.

use std::collections::BTreeMap;

use chart::{BarMark, ChartAction, ChartPage, HeaderField, PageBar, SlotKind};
use keyflow_lang::edit::commit::music;
use keyflow_lang::edit::replays;
use keyflow_lang::text::chart::read_chart;

use super::throws::{CHARTS, Dice, action};
use crate::bars::Force;
use crate::page::drawn_bars;
use crate::{bar_marks, edit_text, header_of, page_of};

/// A bar as anyone sees or hears it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    section: usize,
    meter: String,
    key: String,
    tempo: String,
    chords: String,
    words: String,
    marks: String,
    music: String,
    /// The key, tempo, meter and swing it plays in, wherever they are written.
    force: String,
    /// The bar it plays again (from 0), a section being a name alone.
    again: Option<usize>,
}

impl Seen {
    /// What is played in it, wherever it is written.
    pub(super) fn played(&self) -> String {
        format!("{} {} {} {}", self.meter, self.chords, self.music, self.force)
    }

    pub(super) fn plays_as(&self, other: &Seen) -> bool {
        self.played() == other.played()
    }
}

fn page(text: &str) -> Result<ChartPage, String> {
    let tempo = chart_apply::layout(text).map_err(|why| why.to_string())?.tempo;
    page_of(text, &tempo, "Song")
}

fn chords(bar: &PageBar) -> String {
    format!("{:?}", bar.slots.iter().map(|s| (s.at, &s.kind)).collect::<Vec<_>>())
}

pub(super) fn seen(text: &str) -> Result<Vec<Seen>, String> {
    let page = page(text)?;
    let chart = read_chart(text)?;
    let measures = drawn_bars(&chart);
    let (force, again) = (Force::all(&chart), replays(&chart));
    let hidden = again.len() - measures.len();
    let bars: Vec<(usize, &PageBar)> = page
        .sections
        .iter()
        .enumerate()
        .flat_map(|(n, section)| section.bars.iter().map(move |bar| (n, bar)))
        .collect();
    if bars.len() != measures.len() {
        return Err(format!("{} bars on the page, {} in the chart", bars.len(), measures.len()));
    }
    Ok(bars
        .into_iter()
        .zip(measures)
        .enumerate()
        .map(|(n, ((section, bar), measure))| Seen {
            section,
            meter: format!("{:?} {}", bar.meter, bar.pickup),
            key: format!("{:?}", bar.key),
            tempo: format!("{:?}", bar.tempo),
            chords: chords(bar),
            words: format!("{:?} {:?} {:?}", bar.lyric, bar.verses, bar.sung),
            marks: format!(
                "{:?}",
                bar_marks(text, bar.number)
                    .into_iter()
                    .filter(|mark| !matches!(mark, BarMark::RepeatBar | BarMark::RepeatBars { .. }))
                    .collect::<Vec<_>>()
            ),
            // Repeated by a sign or written out, it's the same bar.
            // (A line's `x2` counts on its last bar; written out, it doesn't.)
            music: music(&chord_chart::Measure {
                repeat_count: if measure.end_repeat == chord_chart::chart::RepeatMark::Backward {
                    measure.repeat_count
                } else {
                    1
                },
                simile: false,
                simile_run: None,
                // The swing it plays in is in its `force`; it may be written on it now.
                staff_text: {
                    let mut words = measure.staff_text.clone();
                    words.retain(|words| chord_chart::chart::Feel::of(words).is_none());
                    words
                },
                ..measure.clone()
            }),
            force: format!("{:?}", force[n]),
            again: again[n + hidden].map(|home| home - hidden).filter(|_| measure.plays_back.is_none()),
        })
        .collect())
}

/// What of `was` and `now` isn't the same, by name.
fn unlike(was: &Seen, now: &Seen) -> Vec<(&'static str, String)> {
    [
        ("meter", &was.meter, &now.meter),
        ("key", &was.key, &now.key),
        ("tempo", &was.tempo, &now.tempo),
        ("chords", &was.chords, &now.chords),
        ("words", &was.words, &now.words),
        ("marks", &was.marks, &now.marks),
        ("music", &was.music, &now.music),
        ("force", &was.force, &now.force),
    ]
    .into_iter()
    .filter(|(_, was, now)| was != now)
    .map(|(name, was, now)| (name, format!("{was}\n   -> {now}")))
    .collect()
}

/// Where a key, a tempo and a meter are written may move, what plays in them not.
const WRITTEN: [&str; 3] = ["key", "tempo", "marks"];

/// What went wrong with `action`, each fault with its own short name.
fn faults(before: &str, action: &ChartAction, after: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let was = seen(before).expect("read before");
    let now = match seen(after) {
        Ok(now) => now,
        Err(why) => return vec![("doesn't read".into(), why)],
    };
    let page = page(after).expect("read just now");
    // Which bar after was which before (from 0), and which may be unlike.
    let (n, m) = (was.len(), now.len());
    let same: Vec<(usize, usize)> = (0..n.min(m)).map(|i| (i, i)).collect();
    let moved_on = |at: usize| -> Vec<(usize, usize)> {
        let more = m.saturating_sub(n);
        (0..n).map(|i| (i, if i < at { i } else { i + more })).collect()
    };
    let without = |from: usize, to: usize| -> Vec<(usize, usize)> {
        (0..n)
            .filter(|i| *i < from || *i > to)
            .map(|i| (i, if i < from { i } else { i - (to + 1 - from) }))
            .collect()
    };
    let i = |bar: &u32| (*bar as usize).saturating_sub(1);
    let mut free: Vec<usize> = Vec::new();
    let mut may: Vec<&str> = Vec::new();
    let mut counted = Some(n);
    let pairs = match action {
        ChartAction::SetChord { bar, .. }
        | ChartAction::SetRest { bar, .. }
        | ChartAction::CarryOver { bar, .. }
        | ChartAction::SetPush { bar, .. }
        | ChartAction::SetCue { bar, .. }
        | ChartAction::SetArticulation { bar, .. } => {
            free.push(i(bar));
            same
        }
        // Words begun on a bar run on over the ones after it.
        ChartAction::SetLyric { bar, .. } => {
            free.push(i(bar));
            may.push("words");
            same
        }
        ChartAction::SetSyllables { syllables, .. } => {
            free.extend(syllables.iter().map(|s| i(&s.bar)));
            may.push("words");
            same
        }
        ChartAction::SetKey { .. } => {
            may.extend(["key", "force"]);
            same
        }
        ChartAction::SetBarMark { bar, mark, .. } => {
            free.push(i(bar));
            may.push("force");
            match mark {
                BarMark::Meter { once, .. } => {
                    free.extend(if *once { i(bar) + 1..i(bar) + 2 } else { i(bar) + 1..n });
                }
                BarMark::RepeatBars { bars } => free.extend(i(bar)..i(bar) + usize::from(*bars)),
                _ => {}
            }
            same
        }
        ChartAction::AddBar { after } => {
            may.extend(WRITTEN);
            counted = Some(n + 1);
            moved_on(*after as usize)
        }
        ChartAction::InsertBars { before, bars } => {
            may.extend(WRITTEN);
            counted = Some(n + crate::bars_put(bars) as usize);
            moved_on(i(before))
        }
        ChartAction::RemoveBar { bar } => {
            counted = Some(n - 1);
            may.extend(WRITTEN);
            without(i(bar), i(bar))
        }
        ChartAction::RemoveBars { from, to } => {
            counted = Some(n - (to - from + 1) as usize);
            may.extend(WRITTEN);
            without(i(from), i(to))
        }
        ChartAction::SetPickup { .. } => {
            counted = None;
            may.extend(WRITTEN);
            may.push("meter");
            let (had, has) = (was[0].meter.ends_with("true"), now[0].meter.ends_with("true"));
            (usize::from(had)..n)
                .map(|i| (i, i - usize::from(had) + usize::from(has)))
                .collect()
        }
        ChartAction::SetHeader {
            field: HeaderField::Swing, ..
        } => {
            may.push("force");
            same
        }
        ChartAction::NameSection { .. } | ChartAction::SetHeader { .. } => same,
        ChartAction::MoveSection { section, to } => {
            may.extend(WRITTEN);
            let mut order: Vec<usize> = (0..=was.last().map_or(0, |bar| bar.section)).collect();
            let one = order.remove(*section as usize - 1);
            order.insert(*to as usize - 1, one);
            order
                .into_iter()
                .flat_map(|section| (0..n).filter(|i| was[*i].section == section).collect::<Vec<_>>())
                .enumerate()
                .map(|(now, was)| (was, now))
                .collect()
        }
        ChartAction::TransposeChart { bars, .. } | ChartAction::TransposeChartTo { bars, .. } => {
            let range = bars.map_or(0..n, |bars| i(&bars.from)..i(&bars.to) + 1);
            free.extend(range);
            may.extend(["key", "force"]);
            same
        }
        ChartAction::WriteBars { bar, bars } => {
            let put = crate::bars_put(bars) as usize;
            counted = Some(n.max(i(bar) + put));
            free.extend(i(bar)..i(bar) + put);
            same
        }
        ChartAction::AddSection { after, bars, .. } => {
            may.extend(WRITTEN);
            counted = Some(n + *bars as usize);
            moved_on(was.iter().take_while(|bar| bar.section < *after as usize).count())
        }
        ChartAction::SetChartText { .. } => return out,
    };
    if counted.is_some_and(|bars| bars != m) {
        out.push(("the bars' count".into(), format!("{n} bars, now {m}, should be {counted:?}")));
        return out;
    }
    // A section that is a name alone plays the bars that changed.
    let played: Vec<usize> = (0..n)
        .filter(|bar| was[*bar].again.is_some_and(|home| free.contains(&home)))
        .collect();
    let structure = matches!(
        action,
        ChartAction::AddBar { .. }
            | ChartAction::InsertBars { .. }
            | ChartAction::RemoveBar { .. }
            | ChartAction::RemoveBars { .. }
            | ChartAction::SetPickup { .. }
            | ChartAction::MoveSection { .. }
            | ChartAction::AddSection { .. }
    );
    let kept: Vec<(usize, usize)> = pairs.clone();
    for (a, b) in pairs {
        if free.contains(&a) || played.contains(&a) || b >= m {
            continue;
        }
        // Beside bars that came or went: a tie into them ends, a repeat sign of theirs is on it.
        let beside =
            structure && !(kept.contains(&(a + 1, b + 1)) && (a == 0 && b == 0 || a > 0 && b > 0 && kept.contains(&(a - 1, b - 1))));
        // A chord pushed over the barline takes its time from the bar before.
        let gives = free.contains(&(a + 1)) || played.contains(&(a + 1));
        let (mut had, mut has) = (was[a].clone(), now[b].clone());
        if beside {
            for bar in [&mut had, &mut has] {
                bar.marks.clear();
                bar.music = bar
                    .music
                    .split_once('\n')
                    .map_or("", |(_, music)| music)
                    .replace(['~', '(', ')'], "");
                // What a push leaves before it, first in its section.
                bar.music = bar
                    .music
                    .lines()
                    .filter(|line| !line.starts_with("chord s "))
                    .collect::<Vec<_>>()
                    .join("\n");
                // A pushed chord that came or went after it gave its time to it, or took it.
                if !kept.contains(&(a + 1, b + 1)) {
                    let lasts = |line: &str| line.split(" MusicalPosition").next().unwrap_or_default().to_owned();
                    bar.music = bar.music.lines().map(lasts).collect::<Vec<_>>().join("\n");
                }
            }
        }
        for (what, how) in unlike(&had, &has) {
            // Written out where it was a name alone: its marks are there to read.
            let written = what == "marks" && was[a].again.is_some() && now[b].again.is_none();
            if !(may.contains(&what) || written || gives && what == "music") {
                out.push((format!("elsewhere: {what}"), format!("bar {} (now {})\n      {how}", a + 1, b + 1)));
            }
        }
    }
    // What it says, done.
    let slot = |bar: u32, beat: u32| {
        let bar = page.bar(bar)?;
        let at = (beat - 1) * bar.beat_ticks();
        bar.slots.iter().find(|slot| slot.at == at).map(|slot| slot.kind.clone())
    };
    let done = match action {
        ChartAction::SetChord { bar, beat, chord } => {
            matches!(slot(*bar, *beat), Some(SlotKind::Chord { symbol, .. }) if symbol.replace(['(', ')'], "") == chord.replace(['(', ')'], ""))
        }
        ChartAction::SetRest { bar, beat } => {
            // A rest over a rest is one rest.
            !matches!(slot(*bar, *beat), Some(SlotKind::Chord { .. } | SlotKind::Hold))
        }
        ChartAction::CarryOver { bar, beat } => !matches!(slot(*bar, *beat), Some(SlotKind::Chord { .. } | SlotKind::Rest)),
        ChartAction::SetPush { bar, beat, pushed, by } => {
            matches!(slot(*bar, *beat), Some(SlotKind::Chord { pushed: has, .. }) if has == pushed.then_some(*by))
        }
        ChartAction::SetBarMark { bar, mark, on } => {
            let marks = bar_marks(after, *bar);
            match (mark, on) {
                (
                    BarMark::Meter {
                        numerator, denominator, ..
                    },
                    true,
                ) => page.bar(*bar).is_some_and(|bar| bar.meter == (*numerator, *denominator)),
                (_, true) => marks.contains(mark),
                (_, false) => !marks.contains(mark),
            }
        }
        ChartAction::SetArticulation {
            bar,
            beat,
            articulation,
            on,
        } => crate::articulations_at(after, *bar, *beat).contains(articulation) == *on,
        ChartAction::SetKey { bar, key } if !key.is_empty() => crate::key_at(after, *bar).as_deref() == Some(key.as_str()),
        ChartAction::SetSyllables { verse, syllables } => syllables.iter().all(|s| {
            let sung = page.bar(s.bar).map(|bar| bar.sung.clone()).unwrap_or_default();
            let there = sung.iter().find(|has| has.verse == *verse && has.at == s.at);
            there.map_or("", |has| has.word.as_str()) == s.word
        }),
        ChartAction::SetHeader { field, value } => {
            let header = header_of(after);
            let has = match field {
                HeaderField::Title => header.title,
                HeaderField::Subtitle => header.subtitle,
                HeaderField::Credit => header.credit,
                HeaderField::CountIn => header.count,
                HeaderField::Clef => header.clef,
                HeaderField::Part => header.part,
                _ => crate::setting_of(after, *field),
            };
            has == *value || (*field == HeaderField::CountIn && value == "0" && has.is_empty())
        }
        ChartAction::NameSection { section, name } => page
            .sections
            .get(*section as usize - 1)
            .is_some_and(|section| section.name.to_lowercase().contains(&name.to_lowercase())),
        ChartAction::SetLyric { bar, words } => {
            let sung = page
                .bar(*bar)
                .map(|bar| format!("{:?} {:?}", bar.lyric, bar.verses))
                .unwrap_or_default();
            words.split_whitespace().last().is_none_or(|last| sung.contains(last))
        }
        ChartAction::SetCue { cue, .. } => {
            let words = cue.trim_start_matches('^').split_once(' ').map_or("", |(who, rest)| {
                if who.starts_with('@') { rest } else { cue.trim_start_matches('^') }
            });
            after.contains(words)
        }
        ChartAction::TransposeChart { semitones, bars } => {
            let bars = bars.map_or(0..n, |bars| i(&bars.from)..bars.to as usize);
            let named = |bar: &Seen| bar.chords.contains("Chord") && !page.in_numbers();
            semitones % 12 == 0
                || !was[bars.clone()].iter().any(named)
                || was[bars.clone()].iter().zip(&now[bars]).any(|(was, now)| was.chords != now.chords)
        }
        _ => true,
    };
    if !done {
        out.push(("not done".into(), format!("{:?}", action)));
    }
    out
}

fn kind(action: &ChartAction) -> String {
    let debug = format!("{action:?}");
    let name = debug.split([' ', '{']).next().unwrap_or_default().to_owned();
    match action {
        ChartAction::SetBarMark { mark, on, .. } => {
            let mark = format!("{mark:?}");
            format!("{name} {} {on}", mark.split([' ', '{']).next().unwrap_or_default())
        }
        ChartAction::SetHeader { field, .. } => format!("{name} {field:?}"),
        ChartAction::TransposeChart { bars, .. } | ChartAction::TransposeChartTo { bars, .. } => format!("{name} some={}", bars.is_some()),
        _ => name,
    }
}

#[test]
fn any_edit_does_what_it_says_and_nothing_else() {
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (first, walks, steps) = (number("EDITS_FIRST", 1), number("EDITS_WALKS", 28), number("EDITS_STEPS", 12));
    let mut found: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut refused: BTreeMap<String, (usize, usize, String)> = BTreeMap::new();
    let mut keep = |name: String, said: String| {
        let one = found.entry(name).or_insert_with(|| (0, said.clone()));
        one.0 += 1;
        if said.len() < one.1.len() {
            one.1 = said;
        }
    };
    for walk in first..first + walks {
        let mut dice = Dice(walk);
        let mut text = CHARTS[(walk % CHARTS.len() as u64) as usize].to_owned();
        for _ in 0..steps {
            let page = page(&text).unwrap_or_else(|why| panic!("{why}\n{text}"));
            let action = action(&mut dice, &page);
            let tally = refused.entry(kind(&action)).or_default();
            tally.0 += 1;
            if page.check(&action).is_err() {
                continue;
            }
            let edited = std::panic::catch_unwind(|| edit_text(&text, &action));
            let Ok(edited) = edited else {
                keep(format!("{}: panics", kind(&action)), format!("{action:?}\n{text}"));
                continue;
            };
            match edited {
                Ok(edited) => {
                    let wrong = faults(&text, &action, &edited);
                    let fine = wrong.is_empty();
                    for (what, how) in wrong {
                        keep(
                            format!("{}: {what}", kind(&action)),
                            format!("walk {walk} {action:?}\n   {how}\n--- was\n{text}--- now\n{edited}"),
                        );
                    }
                    // A chart already wrong would only repeat the fault.
                    if fine {
                        text = edited;
                    }
                }
                Err(why) => {
                    tally.1 += 1;
                    // Bars of another length than the meter's don't read, whoever writes them.
                    let other_lengths = matches!(
                        action,
                        ChartAction::InsertBars { .. }
                            | ChartAction::WriteBars { .. }
                            | ChartAction::SetBarMark {
                                mark: BarMark::Meter { .. },
                                ..
                            }
                    );
                    let unreadable = !other_lengths && matches!(why, chart::ChartRefusal::DoesNotRead { .. });
                    let why = format!("{why}\n{action:?}\n{text}");
                    if tally.2.is_empty() || why.len() < tally.2.len() {
                        tally.2.clone_from(&why);
                    }
                    if unreadable {
                        keep(format!("{}: makes a chart that doesn't read", kind(&action)), why);
                    }
                }
            }
        }
    }
    // An edit that is always refused is none.
    for (kind, (tried, _, why)) in refused.iter().filter(|(_, (tried, times, _))| *tried > 4 && times == tried) {
        found.insert(format!("{kind}: never done"), (*tried, why.clone()));
    }
    if std::env::var("EDITS_REFUSED").is_ok() {
        for (kind, (tried, times, why)) in refused.iter().filter(|(_, (_, times, _))| *times > 0) {
            println!("REFUSED {kind}: {times} of {tried}: {why}\n");
        }
    }
    let said: Vec<String> = found
        .iter()
        .map(|(name, (times, how))| format!("### {name} ({times})\n{how}"))
        .collect();
    assert!(said.is_empty(), "{} kinds of fault\n{}", said.len(), said.join("\n"));
}
