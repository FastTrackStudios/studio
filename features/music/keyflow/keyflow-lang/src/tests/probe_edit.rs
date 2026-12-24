//! Temporary: prints what edits make of bars.
use crate::edit::commit::write_bars;
use crate::edit::notes::{Pick, change, copy, paste};
use crate::edit::{Change, InputState, Mode, Op, Pos, Score, TICKS_PER_WHOLE, Target, Value};
use crate::text::chart::parse_chart;

const Q: u32 = TICKS_PER_WHOLE / 4;

fn chart(key: &str, bars: &str) -> String {
    let count = bars.split('|').count();
    format!("Test\n120bpm 4/4 #{key}\n\nvs {count}\n{bars}\n")
}

fn op(name: &str, text: &str, target: Target, mode: Mode, at: (usize, u32), ops: &[Op]) {
    let parsed = parse_chart(text).unwrap();
    let mut score = Score::from_text(text, &parsed);
    let mut input = InputState {
        mode,
        target,
        ..InputState::default()
    };
    input.apply(&mut score, Op::MoveTo(Pos { bar: at.0, tick: at.1 }));
    let mut changed = Vec::new();
    for op in ops {
        let out = input.apply(&mut score, *op);
        if out.refused.is_some() {
            println!("@@ {name}: refused {:?}", out.refused);
        }
        changed.extend(out.changed);
    }
    changed.sort_unstable();
    changed.dedup();
    let out = write_bars(text, &parsed, &score, &changed);
    println!(
        "@@ {name}: {:?}",
        out.map(|text| text.lines().skip(4).collect::<Vec<_>>().join("\n"))
    );
}

fn edit(name: &str, text: &str, picks: &[(u32, u8)], what: Change) {
    let parsed = parse_chart(text).unwrap();
    let mut score = Score::from_text(text, &parsed);
    let mut picks: Vec<Pick> = picks
        .iter()
        .map(|&(tick, voice)| Pick {
            bar: 0,
            tick,
            voice,
            head: None,
        })
        .collect();
    let out = change(&mut score, &mut picks, what);
    let after = write_bars(text, &parsed, &score, &out.changed);
    println!(
        "@@ {name}: refused {:?} {:?}",
        out.refused,
        after.map(|text| text.lines().skip(4).collect::<Vec<_>>().join("\n"))
    );
}

#[test]
fn probe_edits() {
    let up = [Op::Semitone(true)];
    let n = Mode::Normal;
    let c = Target::Chords;
    op("1 fermata lost", &chart("C", "D_2 \\fermata G_2"), c, n, (0, 0), &up);
    op("2 cue lost", &chart("C", "A // \"Push\" B //"), c, n, (0, 2 * Q), &up);
    op("4 flat degree", &chart("C", "b7 | 1"), c, n, (0, 0), &up);
    op("5 slash bass", &chart("C", "C/E | F"), c, n, (0, 0), &up);
    op(
        "14 cue before layers",
        &chart("C", "\"Build\" << C ; m{ E:41 } >>"),
        c,
        n,
        (0, 0),
        &up,
    );
    let key = "Test\n120bpm 4/4 #C\n\nVS 1\nC\n\nBR 2 #G\n<< G ; m{ G:41 } >>\nG\n";
    op(
        "6 key of bar",
        key,
        Target::Notes,
        Mode::NoteName,
        (1, 0),
        &[Op::Duration(Value::Quarter), Op::Letter('F')],
    );
    op(
        "10 tie",
        &chart("C", "<< C ; m{ C:41~ } >> | << C ; m{ C:41 } >>"),
        Target::Notes,
        Mode::NoteName,
        (0, 0),
        &[Op::Repitch, Op::Letter('D')],
    );
    edit(
        "3 space+slash",
        &chart("C", "<< C ; m{ C:44 s4 /4~ /4 } >>"),
        &[(0, 0)],
        Change::Semitone(true),
    );
    edit(
        "3b degree",
        &chart("C", "<< C ; m{ 1:4_4 D:44 E:42 } >>"),
        &[(Q, 0)],
        Change::Semitone(true),
    );
    let slurred = chart("C", "<< C ; m{ C:44( D:44) E:44 F:44 } >>");
    edit("9 longer slur", &slurred, &[(0, 0), (Q, 0), (2 * Q, 0)], Change::Slur);
    let triplets = chart("C", "<< C ; m{ C:48t D:48t E:48t r4 r2 } >>");
    edit("12 halve", &triplets, &[(Q / 3, 0)], Change::Double(false));
    let halved = chart("C", "<< C ; m{ C:48t D:416t r16t E:48t r4 r2 } >>");
    edit("12b double", &halved, &[(Q / 3, 0)], Change::Double(true));
    let voices = chart("C", "<< C ; m{ C:44 D:44 E:42 } ; m{ A:32 B:32 } >> | << C ; m{ r1 } ; m{ r1 } >>");
    let parsed = parse_chart(&voices).unwrap();
    let mut score = Score::from_text(&voices, &parsed);
    let pick = |tick, voice| Pick {
        bar: 0,
        tick,
        voice,
        head: None,
    };
    let phrase = copy(&score, &[pick(Q, 0), pick(2 * Q, 1)]).unwrap();
    let mut picks = Vec::new();
    let out = paste(&mut score, &mut picks, 0, Pos { bar: 1, tick: 0 }, &phrase);
    println!(
        "@@ 8 copy: {:?} {:?}",
        out.refused,
        write_bars(&voices, &parsed, &score, &out.changed)
    );
}
