//! The arrangement's keys, for an app with no keymap of its own (Signal):
//! the shipped FastTrackStudio profile's bindings in the arrangement's
//! context (`Context::Main`), the same file Ignition's arrangement runs
//! through Studio's window, looked up as keys are pressed ([`Keymap`]),
//! and what each command the arrangement can do asks of it ([`answer`]):
//! Space plays and stops, Enter goes to the start, `,` and `.` step the
//! markers, the zoom keys zoom.

use key_bindings::{Chord, Command, Context, KeyBindings, Keys, Lookup, Modifiers};
use timeline_lanes::Song;

use crate::{Ask, ZOOM_STEP, loop_press};

/// The shipped profile, looked up in the arrangement's context.
#[derive(Clone)]
pub struct Keymap {
    bindings: KeyBindings,
}

/// What keys pressed so far do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// A command of the arrangement's.
    Command(Command),
    /// The start of a longer binding (`z`): wait for the next key.
    Wait,
    /// Nothing the arrangement does.
    Nothing,
}

impl Keymap {
    /// The factory's keymap (`factory-settings`).
    #[must_use]
    pub fn shipped() -> Keymap {
        let (profile, _) = factory_settings::keymaps::keymap(None);
        let active = Some(profile.name.clone());
        Keymap {
            bindings: KeyBindings::from_profiles(vec![profile], active),
        }
    }

    /// What `keys` (one chord, or a sequence of them) do in the arrangement.
    #[must_use]
    pub fn pressed(&self, keys: &[Chord]) -> Pressed {
        match self.bindings.lookup(&Context::Main, &Keys(keys.to_vec())) {
            Lookup::Run(binding) => Command::of_call(&binding.run).map_or(Pressed::Nothing, Pressed::Command),
            Lookup::Prefix => Pressed::Wait,
            Lookup::Miss => Pressed::Nothing,
        }
    }
}

/// A key as a window reports it (`"a"`, `" "`, `"ArrowLeft"`, `"+"`) with
/// the modifiers held, as the profiles write it: Studio's window's rule
/// (`apps/studio` `keys::chord`): named keys in lower case (`space`,
/// `enter`, `left`), a letter with Shift alone its capital, with Ctrl, Alt
/// or the meta key the letter with Shift held; a symbol itself.
#[must_use]
pub fn chord(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Option<Chord> {
    let named = match key {
        " " => Some("space"),
        "+" => Some("plus"),
        "-" => Some("minus"),
        "Enter" => Some("enter"),
        "Escape" => Some("escape"),
        "Delete" => Some("delete"),
        "Backspace" => Some("backspace"),
        "Tab" => Some("tab"),
        "ArrowLeft" => Some("left"),
        "ArrowRight" => Some("right"),
        "ArrowUp" => Some("up"),
        "ArrowDown" => Some("down"),
        "Home" => Some("home"),
        "End" => Some("end"),
        _ => None,
    };
    let held = |shift| Modifiers { ctrl, alt, shift, meta };
    if key.len() > 1 && key.starts_with('F') && key[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) {
        return Some(Chord {
            key: key.into(),
            modifiers: held(shift),
        });
    }
    if let Some(name) = named {
        let symbol = matches!(key, "+" | "-");
        return Some(Chord {
            key: name.into(),
            modifiers: held(shift && !symbol),
        });
    }
    let mut chars = key.chars();
    let (Some(one), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if one.is_alphabetic() {
        let plain = !(ctrl || alt || meta);
        return Some(if plain {
            Chord {
                key: one.to_string(),
                modifiers: held(false),
            }
        } else {
            Chord {
                key: one.to_lowercase().to_string(),
                modifiers: held(shift),
            }
        });
    }
    Some(Chord {
        key: one.to_string(),
        modifiers: held(false),
    })
}

/// What a command asks of the arrangement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    /// Of the app's transport.
    Ask(Ask),
    /// The view zoomed by this factor about the playhead.
    Zoom(f64),
    /// The whole song in view.
    Fit,
}

/// What `command` asks with the playhead `at` in `song` (ending `end`),
/// `playing` and `looping` as the transport says; none for a command the
/// arrangement doesn't do (record, the tracks, the mixer).
#[must_use]
pub fn answer(command: Command, song: &Song, end: f64, at: f64, playing: bool, looping: bool) -> Option<Answer> {
    let seek = |to: f64| Some(Answer::Ask(Ask::Seek(to.max(0.0))));
    match command {
        Command::PlayStop | Command::PlayPause => Some(Answer::Ask(if playing { Ask::Pause } else { Ask::Play })),
        Command::Play => Some(Answer::Ask(Ask::Play)),
        Command::Stop => Some(Answer::Ask(Ask::Pause)),
        Command::GoToStart => seek(0.0),
        Command::GoToEnd => seek(end),
        Command::ToggleRepeat => loop_press(song, at, looping).map(Answer::Ask),
        Command::StepMarker { by } => step(&marks(song), at, by).and_then(seek),
        Command::MoveCursorBars { by } => step(&song.bars, at, by).and_then(seek),
        Command::MoveCursorBeats { by } => step(&beats(song), at, by).and_then(seek),
        Command::ZoomIn => Some(Answer::Zoom(ZOOM_STEP)),
        Command::ZoomOut => Some(Answer::Zoom(1.0 / ZOOM_STEP)),
        Command::ZoomAll | Command::ZoomSong | Command::ZoomToggleHorizontal => Some(Answer::Fit),
        _ => None,
    }
}

/// Every marker and section start, in order: what `,` and `.` step through.
fn marks(song: &Song) -> Vec<f64> {
    let mut marks: Vec<f64> = song
        .markers
        .iter()
        .map(|marker| marker.at)
        .chain(song.regions.iter().map(|region| region.start))
        .collect();
    marks.sort_by(f64::total_cmp);
    marks.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    marks
}

/// Every beat, from the bars (each bar's beats evenly across it).
fn beats(song: &Song) -> Vec<f64> {
    let per = f64::from(song.beats_per_bar.max(1));
    song.bars
        .windows(2)
        .flat_map(|bar| (0..song.beats_per_bar.max(1)).map(move |beat| bar[0] + (bar[1] - bar[0]) * f64::from(beat) / per))
        .collect()
}

/// The `by`th of `points` (sorted) after `at` (before it, below zero).
fn step(points: &[f64], at: f64, by: i32) -> Option<f64> {
    let count = usize::try_from(by.unsigned_abs()).ok()?.max(1);
    if by >= 0 {
        points.iter().copied().filter(|point| *point > at + 1e-6).nth(count - 1)
    } else {
        points.iter().rev().copied().filter(|point| *point < at - 1e-6).nth(count - 1)
    }
}
