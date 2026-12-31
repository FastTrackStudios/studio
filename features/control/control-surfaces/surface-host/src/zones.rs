//! A zones file (`mackie_control::zones`) as a surface's mappings: a
//! person's own buttons, in the file format surfaces have elsewhere. What
//! nothing here does yet is told, not passed over.

use action_call::{Call, Value};
use control_surface::{Guard, HOME, Mapping, Shows, Surface, Target};
use mackie_control::action::{Action, AutoMode};
use mackie_control::zones::{ALT, CONTROL, GlobalWidget, Modifiers, OPTION, SHIFT, StripWidget, ZoneSet};

/// The modifier buttons held, if they're all ones the surface has.
fn held(modifiers: Modifiers) -> Option<Vec<String>> {
    const NAMED: [(Modifiers, &str); 4] = [(SHIFT, "shift"), (OPTION, "option"), (CONTROL, "control"), (ALT, "alt")];
    let known = NAMED.iter().fold(0, |all, (bit, _)| all | bit);
    let names = NAMED.iter().filter(|(bit, _)| modifiers & bit != 0);
    (modifiers & !known == 0).then(|| names.map(|(_, name)| (*name).to_owned()).collect())
}

fn strip_control(widget: StripWidget) -> &'static str {
    match widget {
        StripWidget::Fader => "fader",
        StripWidget::VPot => "vpot",
        StripWidget::Rec => "rec",
        StripWidget::Solo => "solo",
        StripWidget::Mute => "mute",
        StripWidget::Select => "select",
        StripWidget::LcdTop => "name",
        StripWidget::LcdBottom => "value",
        StripWidget::VPotPress => "press",
    }
}

fn moves(name: &str, argument: &str, shows: Shows) -> Target {
    Target::Move {
        call: Call::new(name),
        argument: argument.to_owned(),
        shows: Some(shows),
    }
}

fn swaps(name: &str, argument: &str, shows: Shows) -> Target {
    Target::Toggle {
        call: Call::new(name),
        argument: argument.to_owned(),
        shows,
    }
}

/// The strip's track picked, as a click on it does.
fn selects(how: &str) -> Call {
    Call::new("timeline.select_tracks").with("how", Value::Text(how.to_owned()))
}

/// What `action` is here, if anything does it.
fn target(action: &Action) -> Option<Target> {
    let run = |call| Target::Run { call };
    let show = |shows| Target::Show { shows };
    Some(match action {
        Action::TrackVolume => moves("mixer.set_volume", "gain", Shows::Volume),
        Action::MasterVolume => {
            let Target::Move { call, argument, shows } = moves("mixer.set_volume", "gain", Shows::Volume) else {
                unreachable!("made one")
            };
            Target::Move {
                call: call.with("id", Value::Text("master".into())),
                argument,
                shows,
            }
        }
        Action::TrackPan => moves("mixer.set_pan", "pan", Shows::Pan),
        Action::TrackPanReset => run(Call::new("mixer.set_pan").with("pan", Value::Float(0.0))),
        Action::TrackMute => swaps("mixer.set_mute", "muted", Shows::Muted),
        Action::TrackSolo => swaps("mixer.set_solo", "soloed", Shows::Soloed),
        Action::TrackRecordArm => swaps("mixer.set_record_arm", "armed", Shows::Armed),
        Action::TrackTogglePolarity => swaps("mixer.set_polarity", "inverted", Shows::Inverted),
        // The next of its three, by what it is now.
        Action::CycleInputMonitor => run(Call::new("mixer.set_monitoring")),
        Action::TrackSelect => run(selects("only")),
        Action::TrackSelectAdditive => run(selects("toggle")),
        Action::TrackName => show(Shows::TrackName),
        Action::PanDisplay => show(Shows::Pan),
        Action::VolumeDisplay => show(Shows::Volume),
        Action::Fixed { text } => show(Shows::Text { text: text.clone() }),
        Action::Blank => show(Shows::Text { text: String::new() }),
        Action::Play => run(Call::new("transport.play")),
        Action::Stop => run(Call::new("transport.stop")),
        Action::Record => run(Call::new("command.toggle_recording")),
        Action::ToggleLoop => run(Call::new("command.toggle_repeat")),
        Action::ToggleMetronome => run(Call::new("command.toggle_metronome")),
        Action::AddMarker => run(Call::new("command.insert_marker")),
        Action::NextMarker => run(Call::new("command.step_marker").with("by", Value::Uint(1))),
        Action::PrevMarker => run(Call::new("command.step_marker").with("by", Value::Int(-1))),
        Action::SaveProject => run(Call::new("project_file.save_session")),
        Action::NudgePosition { seconds } => run(Call::new("transport.seek").with("nudge", Value::Float(*seconds))),
        Action::JogPosition { seconds_per_tick } => Target::Move {
            call: Call::new("transport.seek").with("nudge", Value::Float(*seconds_per_tick)),
            argument: "seconds".to_owned(),
            shows: Some(Shows::Position),
        },
        Action::ClearAllSolo => run(Call::new("mixer.clear_solo")),
        Action::UnmuteAll => run(Call::new("mixer.mute_all").with("muted", Value::Bool(false))),
        Action::Undo => run(Call::new("history.undo")),
        Action::Redo => run(Call::new("history.redo")),
        Action::Bank { amount } => Target::Bank { by: *amount },
        Action::GoZone { zone } => Target::GoToZone { zone: zone.clone() },
        Action::Flip => Target::Flip,
        // Of every track, this person's: a surface has no selection.
        Action::TrackAutoMode { mode } => {
            let call = Call::new("automation_writing.set_mode_override");
            run(match mode {
                AutoMode::Trim => call,
                AutoMode::Read => call.with("mode", Value::Text("read".into())),
                AutoMode::Touch => call.with("mode", Value::Text("touch".into())),
                AutoMode::Write => call.with("mode", Value::Text("write".into())),
                AutoMode::Latch => call.with("mode", Value::Text("latch".into())),
            })
        }
        _ => return None,
    })
}

/// `surface` doing what `zones` says in place of what it did, and every
/// line of it that nothing does here (`home: mute @TrackSolo`).
#[must_use]
pub fn with_zones(surface: Surface, zones: &ZoneSet) -> (Surface, Vec<String>) {
    // Lights and meters are the surface's own, whatever its buttons do.
    let kept = |mapping: &Mapping| mapping.control.starts_with("meter");
    let mut out = Surface {
        mappings: surface.mappings.iter().filter(|mapping| kept(mapping)).cloned().collect(),
        zone: if zones.zone(HOME).is_some() {
            HOME.to_owned()
        } else {
            zones.home.clone()
        },
        ..surface
    };
    let mut without = Vec::new();
    for (zone, bound) in zones.zones() {
        let mut lines = Vec::new();
        for ((modifiers, widget), action) in &bound.strip {
            let kind = strip_control(*widget);
            let controls = (1..=out.bank_size).map(|n| format!("{kind}{n}")).collect();
            lines.push((format!("{widget:?}"), *modifiers, Some(controls), action));
        }
        for ((modifiers, widget), action) in &bound.global {
            let control = match widget {
                GlobalWidget::MasterFader => Some("master".to_owned()),
                GlobalWidget::Jog => Some("jog".to_owned()),
                GlobalWidget::Button(button) => crate::wire::button_name(*button),
            };
            lines.push((format!("{widget:?}"), *modifiers, control.map(|control| vec![control]), action));
        }
        lines.sort_by_key(|(widget, modifiers, ..)| (widget.clone(), *modifiers));
        for (widget, modifiers, controls, action) in lines {
            if *action == Action::NoAction {
                continue;
            }
            let has = |control: &String| out.control(control).is_some();
            let found = controls.filter(|controls: &Vec<String>| controls.iter().all(has));
            let (Some(controls), Some(modifiers), Some(target)) = (found, held(modifiers), target(action)) else {
                without.push(format!("{zone}: {widget} @{action:?}"));
                continue;
            };
            let made = controls.into_iter().map(|control| Mapping {
                control,
                zone: zone.to_owned(),
                modifiers: modifiers.clone(),
                target: target.clone(),
                fixed: false,
                guard: Guard::Once,
            });
            out.mappings.extend(made);
        }
    }
    (out, without)
}
