//! What changed on the mixer: strips and sends.

use automation::Target;
use history::ChangeKind;
use mixer::Strip;
use mixer_view_model::db_label;
use project::ProjectState;
use routing::{Destination, Send};

use crate::{Change, On, shown};

pub(crate) fn changes(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    if before.mixer != after.mixer {
        let mut was = before.mixer.master.clone();
        let now = &after.mixer.master;
        if handed_over(before, after, &Target::MasterVolume) {
            was.gain = now.gain;
        }
        if handed_over(before, after, &Target::MasterPan) {
            was.pan = now.pan;
        }
        for what in strip(&was, now) {
            changes.push(Change {
                on: On::Named("Master"),
                what,
                kind: ChangeKind::Mix,
            });
        }
        // A track just made or taken away has said so itself.
        for track in after.tracks.all().iter().filter(|track| before.tracks.get(track.id).is_some()) {
            let (mut was, now) = (before.mixer.strip(track.id), after.mixer.strip(track.id));
            if handed_over(before, after, &Target::Volume(track.id)) {
                was.gain = now.gain;
            }
            if handed_over(before, after, &Target::Pan(track.id)) {
                was.pan = now.pan;
            }
            let said = strip(&was, &now);
            changes.extend(said.into_iter().map(|what| Change::on(track.id, ChangeKind::Mix, what)));
            if before.mixer.look(track.id) != after.mixer.look(track.id) {
                changes.push(Change::on(track.id, ChangeKind::Track, "colour or icon changed"));
            }
        }
    }
    if before.routing != after.routing {
        sends(before, after, changes);
    }
}

/// Whether `target` went to an envelope made in this step, or came back from
/// one that went. The control's own value is then moved to where it adds
/// nothing, or back, and is no change anybody hears.
fn handed_over(before: &ProjectState, after: &ProjectState, target: &Target) -> bool {
    let ridden = |song: &ProjectState| {
        let mut envelopes = song.automation.envelopes().iter();
        envelopes.any(|envelope| Target::from_address(&envelope.target).as_ref() == Some(target))
    };
    ridden(before) != ridden(after)
}

/// A gain as the fader reads it, with its unit once.
fn db(gain: f64) -> String {
    db_label(gain)
}

fn strip(was: &Strip, now: &Strip) -> Vec<String> {
    let mut said = Vec::new();
    if was == now {
        return said;
    }
    if was.gain != now.gain {
        said.push(format!("volume {} \u{2192} {} dB", db(was.gain), db(now.gain)));
    }
    if was.pan != now.pan {
        said.push(format!("pan {} \u{2192} {}", pan(was.pan), pan(now.pan)));
    }
    if was.trim != now.trim {
        said.push(format!("input trim {:+.1} \u{2192} {:+.1} dB", was.trim, now.trim));
    }
    if was.width != now.width {
        said.push(format!("width {:.0} \u{2192} {:.0} %", was.width * 100.0, now.width * 100.0));
    }
    for (was, now, on, off) in [
        (was.muted, now.muted, "muted", "unmuted"),
        (was.soloed, now.soloed, "solo on", "solo off"),
        (was.inverted, now.inverted, "polarity flipped", "polarity back"),
        (was.armed, now.armed, "armed", "disarmed"),
        (was.volume_locked, now.volume_locked, "fader locked", "fader unlocked"),
    ] {
        if was != now {
            said.push(if now { on } else { off }.to_owned());
        }
    }
    if was.volume_locked && now.volume_locked && was.locked_level != now.locked_level {
        said.push(now.locked_level.map_or_else(
            || "locked at no level".to_owned(),
            |level| format!("locked at {:.1} LUFS", level.target_lufs),
        ));
    }
    if said.is_empty() {
        said.push("strip settings changed".to_owned());
    }
    said
}

/// "C", "30 L", "100 R".
fn pan(pan: f64) -> String {
    let percent = (pan * 100.0).round();
    if percent == 0.0 {
        "C".to_owned()
    } else {
        format!("{:.0} {}", percent.abs(), if percent < 0.0 { "L" } else { "R" })
    }
}

fn sends(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    let mut push = |send: &Send, song: &ProjectState, how: String| {
        let to = match &send.to {
            Destination::Track { track, .. } => song.tracks.get(*track).map_or_else(String::new, |track| shown(&track.name)),
            Destination::Hardware { .. } => "an output".to_owned(),
        };
        // An output bus is a send too; a person calls it where the track goes.
        let name = if send.output == Some(true) { "output" } else { "send" };
        changes.push(Change::on(send.from, ChangeKind::Send, format!("{name} to {to} {how}")));
    };
    for send in after.routing.sends() {
        let Some(was) = before.routing.send(send.id) else {
            push(send, after, "added".to_owned());
            continue;
        };
        if was == send {
            continue;
        }
        let how = if was.gain != send.gain {
            format!("{} \u{2192} {} dB", db(was.gain), db(send.gain))
        } else if was.muted != send.muted {
            if send.muted { "muted" } else { "unmuted" }.to_owned()
        } else if was.pan != send.pan {
            format!("pan {} \u{2192} {}", pan(was.pan), pan(send.pan))
        } else {
            "changed".to_owned()
        };
        push(send, after, how);
    }
    for send in before.routing.sends() {
        if after.routing.send(send.id).is_none() && after.tracks.get(send.from).is_some() {
            push(send, before, "removed".to_owned());
        }
    }
    for track in after.tracks.all() {
        let (was, now) = (before.routing.parent_send(track.id), after.routing.parent_send(track.id));
        if was != now && before.tracks.get(track.id).is_some() {
            let how = if now {
                "goes to its folder"
            } else {
                "no longer goes to its folder"
            };
            changes.push(Change::on(track.id, ChangeKind::Send, how));
        }
    }
}
