//! Every edit on a song's chart, thrown at random: the chart says what the
//! same edit makes of a chart alone, the song's document takes it back and
//! does it again in one step, and the song saved and opened has it.

use std::collections::BTreeMap;

use chart::{ChartAction, ChartPage};
use project::{HistoryAction, ProjectAction, ProjectState};

use crate::chart::OpenChart;

#[path = "../../chart-editing/src/tests/throws.rs"]
mod throws;

/// The song `text` is laid over, and the actions that lay it.
fn song(text: &str) -> (Vec<ProjectAction>, ProjectState) {
    let mut next = 100;
    let applied = chart_apply::apply(text, "Song", &ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("the chart lays out");
    let song = ProjectState::default().apply_all(&applied.actions).expect("the song");
    (applied.actions, song)
}

/// What a page says, not when it plays (the song's own tempo map does).
fn said(page: Result<ChartPage, String>) -> Result<String, String> {
    use std::fmt::Write as _;
    let page = page?;
    let mut out = format!("{} {:?} {:?}\n", page.title, page.key, page.meter);
    for section in &page.sections {
        let _ = writeln!(out, "[{}]", section.name);
        for bar in &section.bars {
            let slots: Vec<_> = bar.slots.iter().map(|slot| (slot.at, &slot.kind)).collect();
            let _ = writeln!(
                out,
                "{} {:?} {:?} {:?} {:?} {:?} {slots:?}",
                bar.number, bar.meter, bar.pickup, bar.key, bar.tempo, bar.sung
            );
        }
    }
    Ok(out)
}

/// The first line two texts don't share.
fn apart(a: &str, b: &str) -> String {
    let (mut one, mut other) = (a.lines(), b.lines());
    loop {
        match (one.next(), other.next()) {
            (None, None) => return "nothing".to_owned(),
            (a, b) if a != b => return format!("{a:?}\n   -> {b:?}"),
            _ => {}
        }
    }
}

/// Where two songs part.
fn states_apart(a: &ProjectState, b: &ProjectState) -> String {
    apart(&format!("{a:#?}"), &format!("{b:#?}"))
}

#[test]
fn any_edit_of_a_songs_chart_is_undone_redone_saved_and_opened() {
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (first, walks, steps) = (number("EDITS_FIRST", 1), number("EDITS_WALKS", 14), number("EDITS_STEPS", 6));
    let mut found: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut keep = |name: String, said: String| {
        let one = found.entry(name).or_insert_with(|| (0, said.clone()));
        one.0 += 1;
        if said.len() < one.1.len() {
            one.1 = said;
        }
    };
    for walk in first..first + walks {
        let mut dice = throws::Dice(walk);
        let (laying, laid) = song(throws::CHARTS[(walk % throws::CHARTS.len() as u64) as usize]);
        let mut chart = OpenChart::of_song("Song", laid);
        let mut stored = loro_project::LoroProject::new(1);
        stored.execute_all(&laying).expect("the song stored");
        let faults = std::cell::Cell::new(0);
        let mut keep = |name: String, said: String| {
            faults.set(faults.get() + 1);
            keep(name, said);
        };
        for _ in 0..steps {
            // What's wrong once is wrong from then on: one fault a walk.
            if faults.get() > 0 {
                break;
            }
            let Ok(page) = chart.page() else { break };
            let action = throws::action(&mut dice, &page);
            if page.check(&action).is_err() {
                continue;
            }
            let was = chart.clone();
            let name = format!("{action:?}").split([' ', '{']).next().unwrap_or_default().to_owned();
            let about = |how: String| format!("walk {walk} {action:?}\n   {how}\n--- was\n{}", was.text);
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| chart.apply(&action)));
            let alone = chart_editing::edit_text(&was.text, &action);
            match (done, &alone) {
                (Err(_), _) => {
                    keep(format!("{name}: panics"), about(String::new()));
                    chart = was;
                    continue;
                }
                (Ok(Err(why)), alone) => {
                    if chart != was {
                        keep(format!("{name}: refused and changed all the same"), about(why.to_string()));
                    }
                    if alone.is_ok() && !matches!(action, ChartAction::SetPickup { .. }) {
                        keep(format!("{name}: refused on a song only"), about(why.to_string()));
                    }
                    chart = was;
                    continue;
                }
                (Ok(Ok(())), Err(why)) => keep(format!("{name}: refused on a chart alone only"), about(why.to_string())),
                (Ok(Ok(())), Ok(alone)) => {
                    let (here, there) = (said(chart.page()), said(OpenChart::new("Song", alone.clone()).page()));
                    if here != there {
                        let (here, there) = (here.unwrap_or_else(|why| why), there.unwrap_or_else(|why| why));
                        keep(
                            format!("{name}: not the chart it makes alone"),
                            about(format!(
                                "{}\n--- alone\n{alone}\n--- the song's\n{}",
                                apart(&there, &here),
                                chart.text
                            )),
                        );
                        chart = was;
                        continue;
                    }
                }
            }
            let actions = chart.take_actions();
            let song = chart.song.as_deref().expect("a song's").clone();
            if !actions.is_empty() {
                let before = stored.state();
                if let Err(why) = stored.execute_all(&actions) {
                    keep(format!("{name}: the document refuses it"), about(why.to_string()));
                    chart = was;
                    continue;
                }
                let after = stored.state();
                if after != song {
                    keep(format!("{name}: the document has another song"), about(states_apart(&song, &after)));
                }
                let step = |stored: &mut loro_project::LoroProject, what| stored.execute_all(&[ProjectAction::History(what)]);
                match step(&mut stored, HistoryAction::Undo) {
                    Err(why) => keep(format!("{name}: can't be undone"), about(why.to_string())),
                    Ok(_) => {
                        let mut undone = was.clone();
                        undone.follow(&stored.state());
                        if stored.state() != before || undone.text != was.text {
                            keep(format!("{name}: undone, not as it was"), about(apart(&was.text, &undone.text)));
                        }
                        if step(&mut stored, HistoryAction::Redo).is_err() || stored.state() != after {
                            keep(
                                format!("{name}: redone, not as it was"),
                                about(states_apart(&after, &stored.state())),
                            );
                        }
                    }
                }
            }
            match session_text::from_text(&session_text::to_text(&song)) {
                Err(why) => keep(format!("{name}: saved, doesn't open"), about(why.to_string())),
                Ok(opened) => {
                    let opened = OpenChart::of_song("Song", opened);
                    if opened.text != chart.text || said(opened.page()) != said(chart.page()) {
                        keep(
                            format!("{name}: saved and opened, another chart"),
                            about(apart(&chart.text, &opened.text)),
                        );
                    }
                }
            }
        }
    }
    let said: Vec<String> = found
        .iter()
        .map(|(name, (times, how))| format!("### {name} ({times})\n{how}"))
        .collect();
    assert!(said.is_empty(), "{} kinds of fault\n{}", said.len(), said.join("\n"));
}

#[test]
fn edits_made_together_are_all_made_or_none() {
    let mut chart = OpenChart::new("Song", throws::CHARTS[0]);
    let chord = |bar| ChartAction::SetChord {
        bar,
        beat: 1,
        chord: "A".into(),
    };
    let before = chart.clone();
    chart.apply_all(&[chord(1), chord(99)]).expect_err("there is no bar 99");
    assert_eq!(chart, before, "bar 1 isn't changed alone");
    chart.apply_all(&[chord(1), chord(2)]).expect("both are there");
    assert!(chart.text.contains("\nA\nA\nEm\nC\n"), "{}", chart.text);
}
