//! `session tune`: a vocal's notes from the command line. On an audio item
//! of the song (the same actions as `session do tuning.*` and the MCP
//! tools), or on a WAV file with no app running.
//!
//! ```text
//! session tune analyse 12
//! session tune propose 12 --key "A major"
//! session tune apply 12 --key "A major" --strength 0.8
//! session tune render Lead.wav Tuned.wav --key "A major"
//! ```

use std::path::Path;

use serde_json::{Value, json};
use vocal_tuning::{Doubt, NoteId, Proposed, Scale, Snap, Tuning, best_scale, note_name, propose};
use vocal_tuning_dsp::{Heard, Plan, measure};

use crate::agent::act;

const USAGE: &str = "\
session tune <what> <item id | take.wav> [options]

  analyse <item>...      hear a take's notes (an audio item of the song that's open)
  notes <item | wav>     each note, how many cents off it is, how sure that is
  propose <item | wav>   what a tuning would do, and the notes to look at first
  apply <item>           snap its notes (the doubtful ones left alone unless --all)
  measure <item>         how far each note landed from where it was asked to be
  render <item> <out.wav>, or <take.wav> <out.wav>   write it tuned
  bypass <item> on|off   play it as recorded, or tuned
  undo                   take back the last step

  --key \"A major\"        the scale (else the one the take fits best)
  --strength 0..1        how far each note goes (0.8)
  --within <cents>       notes this near are left alone (8)
  --drift 0..2           how much of a note's drift is kept (0.7)
  --vibrato 0..2         how much of its vibrato is kept (1)
  --notes 3,4,9          only these
  --all                  doubtful notes too
  --json                 a file's notes as JSON (an item's always are)
  --socket, --session, --song   which app and song, as `session do`";

/// What was asked for.
#[derive(Debug, Clone, PartialEq, Default)]
struct Ask {
    words: Vec<String>,
    key: Option<Scale>,
    snap: Snap,
    notes: Vec<NoteId>,
    all: bool,
    json: bool,
    /// Which app and song: passed on.
    app: Vec<String>,
}

fn parse(args: &[String]) -> Result<Ask, String> {
    let mut ask = Ask::default();
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| format!("{word} needs a value"));
        let number = |text: &String| text.parse::<f64>().map_err(|_| format!("{word} is a number, not {text}"));
        match word.as_str() {
            "--key" => ask.key = Some(value()?.parse::<Scale>().map_err(|why| why.to_string())?),
            "--strength" => ask.snap.strength = number(value()?)?,
            "--within" => ask.snap.within = number(value()?)?,
            "--drift" => ask.snap.drift = number(value()?)?,
            "--vibrato" => ask.snap.vibrato = number(value()?)?,
            "--notes" => {
                let ids = value()?.split(',').map(|id| id.trim().parse().map(NoteId));
                ask.notes = ids
                    .collect::<Result<_, _>>()
                    .map_err(|_| "--notes are their numbers: 3,4,9".to_owned())?;
            }
            "--all" => ask.all = true,
            "--json" => ask.json = true,
            "--socket" | "--session" | "--song" => ask.app.extend([word.clone(), value()?.clone()]),
            flag if flag.starts_with("--") => return Err(format!("there's no {flag}")),
            _ => ask.words.push(word.clone()),
        }
    }
    Ok(ask)
}

/// `session tune …`; the exit code is `session do`'s.
pub fn tune(args: &[String]) -> i32 {
    match parse(args).and_then(|ask| run(&ask)) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("session tune: {why}\n\n{USAGE}");
            2
        }
    }
}

fn run(ask: &Ask) -> Result<i32, String> {
    let words: Vec<&str> = ask.words.iter().map(String::as_str).collect();
    let file = words.get(1).filter(|word| word.parse::<u64>().is_err());
    match (&words[..], file) {
        (["notes" | "propose", take], Some(_)) => print_file(ask, words[0], Path::new(take)).map(|()| 0),
        (["render", take, out], Some(_)) => render_file(ask, Path::new(take), Path::new(out)).map(|()| 0),
        (_, Some(word)) if words[0] != "undo" => Err(format!("{word} isn't an item's id")),
        _ => {
            let (action, arguments) = on_item(ask, &words)?;
            let mut call = vec![action.to_owned(), "--json".to_owned(), arguments.to_string()];
            call.extend(ask.app.iter().cloned());
            Ok(act(&call))
        }
    }
}

/// The action a command on an item of the song is, and its arguments.
fn on_item(ask: &Ask, words: &[&str]) -> Result<(&'static str, Value), String> {
    let id = |word: &str| word.parse::<u64>().map_err(|_| format!("{word} isn't an item's id"));
    let snap = |scale| Snap { scale, ..ask.snap };
    Ok(match words {
        ["analyse", first, more @ ..] => {
            let items = std::iter::once(first)
                .chain(more)
                .map(|word| id(word))
                .collect::<Result<Vec<_>, _>>()?;
            ("tuner.analyse_takes", json!({ "items": items }))
        }
        ["notes", item] => ("tuning_read.list_tuned_notes", json!({ "id": id(item)? })),
        ["propose", item] => match ask.key {
            Some(key) => ("tuning_read.propose_tuning", json!({ "id": id(item)?, "snap": snap(key) })),
            None if ask.snap == Snap::NATURAL => ("tuning_read.propose_tuning", json!({ "id": id(item)? })),
            // The scale it fits best is the app's to say, and only with nothing else asked.
            None => return Err("say the song's key with those: --key \"A major\" (or --key chromatic)".into()),
        },
        ["apply", item] => {
            let Some(key) = ask.key else {
                return Err("say the song's key: --key \"A major\" (or --key chromatic)".into());
            };
            (
                "tuning.snap_tuned_notes",
                json!({ "id": id(item)?, "notes": ask.notes, "snap": snap(key), "doubtful": ask.all }),
            )
        }
        ["measure", item] => ("tuning_read.measure_tuning", json!({ "id": id(item)? })),
        ["render", item, out] => (
            "tuner.render_tuned_take",
            json!({ "id": id(item)?, "file": std::path::absolute(out).map_err(|why| why.to_string())? }),
        ),
        ["bypass", item, on @ ("on" | "off")] => ("tuning.bypass_tuning", json!({ "id": id(item)?, "bypass": *on == "on" })),
        ["undo"] => ("history.undo", json!({})),
        _ => return Err("what to do, and with which item or file?".into()),
    })
}

/// A WAV file's take.
struct Take {
    rate: u32,
    channels: Vec<Vec<f32>>,
    heard: Heard,
    tuning: Tuning,
}

fn read(path: &Path) -> Result<Take, String> {
    let words = |why: hound::Error| format!("{}: {why}", path.display());
    let mut wav = audio_files::wave::Reader::open(path).map_err(words)?;
    let spec = wav.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => wav.samples::<f32>().collect::<Result<_, _>>().map_err(words)?,
        hound::SampleFormat::Int => {
            let full = (1i64 << (spec.bits_per_sample - 1)) as f32;
            wav.samples::<i32>()
                .map(|sample| sample.map(|sample| sample as f32 / full))
                .collect::<Result<_, _>>()
                .map_err(words)?
        }
    };
    let count = usize::from(spec.channels);
    let channels: Vec<Vec<f32>> = (0..count)
        .map(|n| samples.iter().skip(n).step_by(count).copied().collect())
        .collect();
    let voice: Vec<f32> = samples
        .chunks_exact(count)
        .map(|frame| frame.iter().sum::<f32>() / count as f32)
        .collect();
    let heard = Heard::listen(&voice, f64::from(spec.sample_rate));
    let notes = heard.notes();
    if notes.is_empty() {
        return Err(format!("{}: nothing sung was heard in it", path.display()));
    }
    Ok(Take {
        rate: spec.sample_rate,
        channels,
        heard,
        tuning: Tuning { notes, bypass: false },
    })
}

impl Ask {
    /// The snap asked for, on the scale said or the one `tuning` fits best.
    fn snap_for(&self, tuning: &Tuning) -> Snap {
        Snap {
            scale: self.key.or_else(|| best_scale(&tuning.notes)).unwrap_or(Scale::CHROMATIC),
            ..self.snap
        }
    }

    /// Whether what's proposed is to be done.
    fn takes(&self, proposed: &Proposed) -> bool {
        (self.notes.is_empty() || self.notes.contains(&proposed.note))
            && (self.all || proposed.doubt.is_none() || self.notes.contains(&proposed.note))
    }
}

fn print_file(ask: &Ask, what: &str, path: &Path) -> Result<(), String> {
    let take = read(path)?;
    let snap = ask.snap_for(&take.tuning);
    let proposed = propose(&take.tuning.notes, &snap);
    if ask.json {
        let answer = if what == "notes" {
            json!({ "scale": best_scale(&take.tuning.notes), "notes": take.tuning.notes })
        } else {
            json!({ "snap": snap, "notes": proposed })
        };
        println!("{answer}");
        return Ok(());
    }
    print!("{}", table(&take.tuning, &snap, &proposed));
    Ok(())
}

/// A line a note: when, what, how far off, how sure, and what's proposed.
fn table(tuning: &Tuning, snap: &Snap, proposed: &[Proposed]) -> String {
    use std::fmt::Write as _;
    let mut text = format!(
        "{} notes, {}\n   #    start   length  note   cents  sure  moves\n",
        tuning.notes.len(),
        snap.scale
    );
    for (note, proposed) in tuning.notes.iter().zip(proposed) {
        let doubt = match proposed.doubt {
            None => "",
            Some(Doubt::Unsure) => "  ? not sure of its pitch",
            Some(Doubt::OutsideScale) => "  ? outside the scale",
            Some(Doubt::BetweenNotes) => "  ? between two notes",
            Some(Doubt::Short) => "  ? very short",
        };
        let _ = writeln!(
            text,
            "{:>4} {:>8.2} {:>8.2}  {:<4} {:>+6.0} {:>5.2} {:>+6.0}{doubt}",
            note.id.0,
            note.start,
            note.seconds(),
            note_name(proposed.place),
            proposed.off,
            note.confidence,
            proposed.edit.shift * 100.0,
        );
    }
    text
}

fn render_file(ask: &Ask, path: &Path, out: &Path) -> Result<(), String> {
    if out.exists() {
        return Err(format!("{} is there already", out.display()));
    }
    let take = read(path)?;
    let snap = ask.snap_for(&take.tuning);
    let proposed = propose(&take.tuning.notes, &snap);
    let mut tuned = take.tuning.clone();
    for (note, proposed) in tuned.notes.iter_mut().zip(&proposed).filter(|(_, proposed)| ask.takes(proposed)) {
        note.edit = proposed.edit;
    }
    let plan = Plan::new(&take.heard, &tuned);
    let channels: Vec<Vec<f32>> = take.channels.iter().map(|channel| plan.render_whole(channel)).collect();
    let words = |why: hound::Error| format!("{}: {why}", out.display());
    let spec = hound::WavSpec {
        channels: channels.len() as u16,
        sample_rate: take.rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = audio_files::wave::Writer::create(out, spec).map_err(words)?;
    for n in 0..channels[0].len() {
        channels
            .iter()
            .try_for_each(|channel| wav.write_sample(channel[n]))
            .map_err(words)?;
    }
    wav.finalize().map_err(words)?;
    print!("{}", table(&take.tuning, &snap, &proposed));
    let heard = Heard::listen(&channels[0], f64::from(take.rate));
    let mut off: Vec<f64> = measure::landed(&tuned, &heard).iter().map(|landed| landed.off().abs()).collect();
    off.sort_by(f64::total_cmp);
    let moved = tuned.notes.iter().filter(|note| !note.edit.is_none()).count();
    println!(
        "{moved} notes tuned, {} doubtful; landed within {:.1} cents (middle), {:.1} (most). Listen before it's used.",
        proposed.iter().filter(|note| note.doubt.is_some()).count(),
        off.get(off.len() / 2).copied().unwrap_or(0.0),
        off.last().copied().unwrap_or(0.0),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split('|').map(str::to_owned).collect()
    }

    fn called(text: &str) -> Result<(&'static str, Value), String> {
        let ask = parse(&args(text))?;
        let words: Vec<&str> = ask.words.iter().map(String::as_str).collect();
        on_item(&ask, &words)
    }

    #[test]
    fn a_command_on_an_item_is_an_action_there_is() {
        for (text, name) in [
            ("analyse|3|4", "tuner.analyse_takes"),
            ("notes|3", "tuning_read.list_tuned_notes"),
            ("propose|3", "tuning_read.propose_tuning"),
            ("propose|3|--key|Bb minor|--strength|0.5", "tuning_read.propose_tuning"),
            ("apply|3|--key|A major|--notes|1,2", "tuning.snap_tuned_notes"),
            ("measure|3", "tuning_read.measure_tuning"),
            ("render|3|out.wav", "tuner.render_tuned_take"),
            ("bypass|3|on", "tuning.bypass_tuning"),
            ("undo", "history.undo"),
        ] {
            let (action, mut value) = called(text).unwrap();
            assert_eq!(action, name, "{text}");
            value["action"] = json!(action);
            let value: action_call::Value = serde_json::from_value(value).unwrap();
            actions::Action::from_value(value).unwrap_or_else(|why| panic!("{text}: {why}"));
        }
        assert!(called("apply|3").unwrap_err().contains("key"), "a guess at the key isn't applied");
        assert!(
            called("propose|3|--strength|0.5").unwrap_err().contains("key"),
            "nor chromatic for want of one"
        );
        assert!(called("render|lead|out.wav").is_err());
        assert!(called("notes|3|--sideways").is_err());
    }

    #[test]
    fn a_file_is_written_tuned_its_doubtful_notes_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let (take, out) = (folder.path().join("take.wav"), folder.path().join("tuned.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&take, spec).unwrap();
        // A3 30 cents sharp, then a B flat, which A major hasn't.
        for (pitch, count) in [(57.3, 40_000), (58.0, 40_000)] {
            for n in 0..count {
                let t = f64::from(n) / 44_100.0 * std::f64::consts::TAU * vocal_tuning_dsp::to_hz(pitch);
                let level = (f64::from(n.min(count - n)) / 1_500.0).min(1.0) * 1_500_000.0;
                wav.write_sample((level * (1..10).map(|h| (t * f64::from(h)).sin() / f64::from(h)).sum::<f64>()) as i32)
                    .unwrap();
            }
        }
        wav.finalize().unwrap();
        let text = format!("render|{}|{}|--key|A major|--strength|1", take.display(), out.display());
        assert_eq!(tune(&args(&text)), 0);
        let heard = read(&out).unwrap().tuning.notes;
        assert!(
            (heard[0].sung - 57.0).abs() < 0.03 && (heard[1].sung - 58.0).abs() < 0.03,
            "{heard:?}"
        );
        assert_eq!(tune(&args(&text)), 2, "never over a file");
    }
}
