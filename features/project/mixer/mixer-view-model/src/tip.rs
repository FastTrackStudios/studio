//! What a pointer resting on a strip's control is told: what it is, and what
//! it is set to. A strip has room for a sign or a number, not for
//! what they mean.

use mixer::Monitoring;

use crate::Strip;
use crate::entry::{level_text, shown};
use crate::hit::{Control, Entry};
use crate::input::input_text;
use crate::modes::{mode_name, pan_mode_name};

/// The words for `control` of `strip`; none for the fader and its meter,
/// which are looked at and held (their readout says the level), for a name
/// (whoever cut it says it whole), and for what the strip doesn't have.
#[must_use]
pub fn tip(control: Control, strip: &Strip) -> Option<String> {
    let on = |on: bool| if on { "on" } else { "off" };
    let track = |says: String| strip.is_track().then_some(says);
    match control {
        Control::Fader | Control::Clip | Control::Name => None,
        Control::Pan => Some(format!("Pan: {}", shown(Entry::Pan, strip))),
        Control::PanMode => Some(match strip.pan_mode {
            Some(mode) => format!("Pan mode: {}", pan_mode_name(mode)),
            None => "Pan mode: the song's".to_owned(),
        }),
        Control::Width => Some(format!("Width: {:.0}%", strip.width * 100.0)),
        Control::Trim => track(format!("Gain before the effects: {:+.1} dB", strip.trim)),
        Control::Phase => Some(
            if strip.phase_inverted {
                "Polarity: flipped"
            } else {
                "Polarity: normal"
            }
            .to_owned(),
        ),
        Control::Mute => Some(if strip.muted { "Unmute" } else { "Mute" }.to_owned()),
        Control::Solo => track(if strip.soloed { "Unsolo" } else { "Solo" }.to_owned()),
        Control::SoloSafe => track(format!("Keeps playing when others are soloed: {}", on(strip.solo_safe))),
        Control::Arm => track(format!("Record: {}", on(strip.armed))),
        Control::Monitor => track(format!(
            "Hear the input: {}",
            match strip.input_monitor {
                Monitoring::Off => "off",
                Monitoring::On => "on",
                _ => "not while playing",
            }
        )),
        Control::Input => track(format!("Input: {}", input_text(strip))),
        Control::Fx => Some(match strip.fx_count {
            0 => "Effects: none".to_owned(),
            count => format!("Effects: {count}"),
        }),
        Control::Sends => Some(match &strip.send {
            None => "Sends: none".to_owned(),
            Some(send) => match send.others {
                0 => format!("Sends: {}", send.name),
                others => format!("Sends: {} and {others} more", send.name),
            },
        }),
        Control::SendLevel => strip.send.as_ref().map(|send| {
            let level = level_text(send.gain);
            let how = if send.muted { ", muted" } else { "" };
            format!("Send to {}: {level} dB{how}", send.name)
        }),
        Control::Output => Some(format!("Output: {}", strip.output)),
        Control::Routing => Some(routing(strip)),
        Control::Automation => Some(format!("Automation: {}", mode_name(strip.automation_mode))),
        Control::Group => track(groups(strip)),
        Control::Icon => track("Icon".to_owned()),
        Control::Notes => track(match &strip.notes {
            Some(notes) => format!("Notes: {}", first_line(notes)),
            None => "Notes: none".to_owned(),
        }),
        Control::Readout => Some(format!("Level: {} dB", shown(Entry::Volume, strip))),
        Control::Folder => strip.is_folder.then(|| "Fold or unfold what's inside".to_owned()),
    }
}

/// The words for `control` of a track's row in the arrangement, by the name
/// its page has for it.
#[must_use]
pub fn row_tip(control: &str, strip: &Strip) -> Option<String> {
    match control {
        "volume" => Some(format!("Volume: {} dB", shown(Entry::Volume, strip))),
        "envelopes" => tip(Control::Automation, strip),
        "folder-art" => tip(Control::Folder, strip),
        "hits" => Some("Find the hits of what's inside".to_owned()),
        "best-comp" => Some("Comp the takes as proposed".to_owned()),
        "lanes" => Some("Show or hide its take lanes".to_owned()),
        control => tip(Control::named(control)?, strip),
    }
}

/// Where the strip goes, and how many sends and receives it has.
fn routing(strip: &Strip) -> String {
    let some = |count: u32, one: &str, more: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        count => Some(format!("{count} {more}")),
    };
    let mut says = format!("Goes to {}", strip.output);
    for part in [
        some(strip.send_count, "send", "sends"),
        some(strip.receive_count, "receive", "receives"),
    ]
    .into_iter()
    .flatten()
    {
        says = format!("{says}, {part}");
    }
    says
}

/// The groups it moves with and the VCAs it is in, by number.
fn groups(strip: &Strip) -> String {
    let listed = |slots: &[u32]| slots.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    match (strip.groups.is_empty(), strip.vcas.is_empty()) {
        (true, true) => "Groups: none".to_owned(),
        (false, true) => format!("Groups: {}", listed(&strip.groups)),
        (true, false) => format!("VCA: {}", listed(&strip.vcas)),
        (false, false) => format!("Groups: {}; VCA: {}", listed(&strip.groups), listed(&strip.vcas)),
    }
}

/// A note's first line, cut where a tip gets long.
fn first_line(notes: &str) -> String {
    const MOST: usize = 80;
    let line = notes.trim().lines().next().unwrap_or_default();
    if line.chars().count() > MOST || notes.trim().lines().nth(1).is_some() {
        format!("{}…", line.chars().take(MOST).collect::<String>().trim_end())
    } else {
        line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StripSend;
    use mixer::StripId;
    use track::TrackId;

    #[test]
    fn every_sign_on_a_track_says_what_it_is() {
        let strip = Strip::new(TrackId(7), 0, "Kick");
        for control in Control::ALL {
            let quiet = matches!(
                control,
                Control::Fader | Control::Clip | Control::Name | Control::SendLevel | Control::Folder
            );
            assert_eq!(tip(*control, &strip).is_none(), quiet, "{control:?}");
        }
    }

    #[test]
    fn a_sign_says_what_it_is_set_to() {
        let mut strip = Strip::new(TrackId(7), 0, "Kick");
        let says = |control, strip: &Strip| tip(control, strip).expect("said");
        assert_eq!(says(Control::Output, &strip), "Output: Master");
        assert_eq!(says(Control::Routing, &strip), "Goes to Master");
        assert_eq!(says(Control::Automation, &strip), "Automation: Trim/Read");
        assert_eq!(says(Control::Group, &strip), "Groups: none");
        assert_eq!(says(Control::Sends, &strip), "Sends: none");
        assert_eq!(says(Control::Phase, &strip), "Polarity: normal");
        strip.output = "DRUM BUS".into();
        strip.send_count = 2;
        strip.receive_count = 1;
        strip.send = Some(StripSend {
            id: routing::SendId(1),
            name: "Plate".into(),
            gain: 0.5,
            muted: true,
            others: 1,
        });
        strip.groups = vec![1, 3];
        strip.vcas = vec![16];
        strip.trim = -3.0;
        strip.phase_inverted = true;
        strip.notes = Some("Second mic\nfurther back".into());
        assert_eq!(says(Control::Output, &strip), "Output: DRUM BUS");
        assert_eq!(says(Control::Routing, &strip), "Goes to DRUM BUS, 2 sends, 1 receive");
        assert_eq!(says(Control::Sends, &strip), "Sends: Plate and 1 more");
        assert_eq!(says(Control::SendLevel, &strip), "Send to Plate: -6.0 dB, muted");
        assert_eq!(says(Control::Group, &strip), "Groups: 1, 3; VCA: 16");
        assert_eq!(says(Control::Trim, &strip), "Gain before the effects: -3.0 dB");
        assert_eq!(says(Control::Phase, &strip), "Polarity: flipped");
        assert_eq!(says(Control::Notes, &strip), "Notes: Second mic…");
    }

    /// A row's page has names of its own for a few of them; its knobs say
    /// where they stand, as on the strip.
    #[test]
    fn a_rows_controls_say_what_they_are_as_the_strips_do() {
        let mut strip = Strip::new(TrackId(1), 0, "Kick");
        strip.volume = 0.5;
        strip.muted = true;
        let says = |control: &str| row_tip(control, &strip).unwrap_or_else(|| panic!("@{control} says nothing"));
        assert_eq!(says("volume"), "Volume: -6.0 dB");
        assert_eq!(says("mute"), "Unmute");
        assert_eq!(says("envelopes"), "Automation: Trim/Read");
        for control in ["pan", "routing", "fx", "solo", "arm", "phase", "hits", "best-comp", "lanes"] {
            assert!(!says(control).is_empty());
        }
        assert_eq!((row_tip("number", &strip), row_tip("name", &strip)), (None, None));
    }

    #[test]
    fn the_master_says_nothing_of_what_it_has_not() {
        let mut master = Strip::new(TrackId(0), 0, "Master");
        master.id = StripId::MASTER;
        for control in [
            Control::Solo,
            Control::SoloSafe,
            Control::Arm,
            Control::Input,
            Control::Group,
            Control::Notes,
            Control::Trim,
        ] {
            assert_eq!(tip(control, &master), None, "{control:?}");
        }
    }
}
