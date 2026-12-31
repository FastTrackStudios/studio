//! One mixer channel strip, drawn by the look's pack (`mcp.strip`).
//!
//! The view says what the strip shows (its track, its height, its meter's
//! levels) and does what its hit areas are pressed for; the pack decides
//! how the strip looks and where every control sits. A hit area the page
//! places (`@mute`) is a box with that name (`data-control="mute"`) that
//! takes the press: what scripts point at. (Old Studio drew this strip
//! from a pack the same way: `skin::fields`, `6985ad98f`
//! `kit/daw-view-kit/src/skin/mod.rs`.)

use ::theme::current::use_look;
use ::theme::look::{Color, Look};
use ::theme::pages::Values;
use mixer::Levels;
use mixer_view_model::Strip as Track;
use mixer_view_model::gesture::{self, Feel};
use mixer_view_model::hit::{self, Control, Drag, Press};
use mixer_view_model::input::input_text;

use crate::controls::{Held, commit, run, use_execute, use_live_track, use_track_store};
use crate::core::sensitivity::DragSensitivity;
use crate::prelude::*;

/// A fader held, until it's let go: the strip it's on, where it was grabbed
/// and the gain it had. The mixer panel provides it and follows the
/// pointer; a strip with no panel above it follows the pointer itself.
#[derive(Clone, Copy)]
pub struct FaderHeld(pub Signal<Option<(String, Drag, f32, f64)>>);

/// The page a strip is drawn by.
const STRIP: &str = "mcp.strip";

/// The strip's fields no mixer value fills yet: handed missing, so a page
/// hides what binds them. Each goes when the child of #839 that serves it
/// lands (the loudness meters #854).
#[cfg(test)]
pub(crate) const ABSENT: &[&str] = &["meter.lufs_m", "meter.lufs_s", "meter.lufs_i", "meter.true_peak", "meter.gr"];

/// `track` as its held controls show it: each draft over its value.
pub(crate) fn held_drafts(track: &mut Track, drafts: mixer_store::Drafts) {
    for (held, value) in [
        (Held::Volume, &mut track.volume),
        (Held::Pan, &mut track.pan),
        (Held::Width, &mut track.width),
        (Held::Trim, &mut track.trim),
    ] {
        if let Some(draft) = drafts.get(&track.guid, held) {
            *value = draft;
        }
    }
    if let Some(send) = &mut track.send
        && let Some(draft) = drafts.get(&track.guid, Held::Send(send.id))
    {
        send.gain = draft;
    }
}

/// The control of strip `guid` in the hand, as its page's `ui.pressed` names
/// it: the page says its value beside it. A strip moved along with the one
/// under the pointer says its own.
pub(crate) fn pressed(guid: &str, drafts: mixer_store::Drafts) -> &'static str {
    [(Held::Volume, Control::Fader), (Held::Pan, Control::Pan)]
        .into_iter()
        .find(|(held, _)| drafts.in_hand(guid, *held))
        .map_or("", |(_, control)| control.name())
}

/// A strip's width: the pack's `mcp.strip` as it drew it.
#[must_use]
pub fn strip_width(look: &Look) -> f32 {
    look.pages
        .theme_of(STRIP)
        .and_then(|t| t.authored_size(STRIP))
        .map_or(86.0, |(w, _)| w as f32)
}

/// What a strip may be where there's room, px.
const WIDER: [f32; 3] = [120.0, 108.0, 96.0];

/// How wide each of `count` strips is in a mixer `room` wide: `own`, the
/// look's, and wider while they all still fit. In steps, so that a track
/// more or less seldom changes every strip.
pub(crate) fn width_in(own: f32, count: usize, room: f64) -> f32 {
    let fits = |width: &f32| *width > own && f64::from(*width) * count.max(1) as f64 <= room;
    WIDER.into_iter().find(fits).unwrap_or(own)
}

/// A gain as a strip's readout says it: dB, or `-inf`.
pub(crate) fn level_label(gain: f64) -> String {
    let db = if gain > 0.0 { 20.0 * gain.log10() } else { f64::NEG_INFINITY };
    if db.is_finite() { format!("{db:.1}") } else { "-inf".to_owned() }
}

/// What a strip's sends section says in `room` pixels: where the send it
/// shows goes, and how many more there are where there's room for both. A
/// name too long is cut after what fits: a few letters of its start say more
/// than one from each end.
fn send_label(send: &mixer_view_model::StripSend, room: f64) -> String {
    let fits = |text: &str| {
        matches!(
            ::theme::pages::fit_label(text, room, 9.0, 9.0, 0.0).0,
            std::borrow::Cow::Borrowed(_)
        )
    };
    if send.others > 0 {
        let all = format!("{} +{}", send.name, send.others);
        if fits(&all) {
            return all;
        }
    }
    let ends = send.name.char_indices().map(|(at, letter)| at + letter.len_utf8());
    let end = ends.take_while(|end| fits(&send.name[..*end])).last().unwrap_or(0);
    send.name[..end].trim_end().to_owned()
}

/// A meter reading (amplitude) as a meter's travel, 0 to 1: the meters'
/// scale (`level-scale`).
pub(crate) fn travel(level: f32) -> f64 {
    let db = 20.0 * f64::from(level.max(1e-6)).log10();
    level_scale::meter_norm(db).clamp(0.0, 1.0)
}

/// `track`'s fields for `mcp.strip`: what the spec lists for it, in a strip
/// `width` by `height`.
pub(crate) fn strip_values(look: &Look, track: &Track, (width, height): (f32, f32), levels: Levels, hover: Option<&'static str>) -> Values {
    let own = track.color.map(|c| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    let colour = look.track(own);
    let tint = own.map_or(look.mixer.strip, |_| look.mixer.strip.mix(colour, look.tracks.tint));
    let label = level_label(track.volume);
    let peak = levels.hold_left.max(levels.hold_right);
    // Keep fitting off the meter paint path. Console has a one-pixel
    // inset and tighter tracking on the compact face. Keep the full name
    // in track.name for editing and themes that supply their own layout.
    let (name, size) = ::theme::pages::fit_label(&track.name, f64::from(width) - 2., 11., 9., -0.4);
    // A tall strip has a section for its sends, a short one the space
    // beside its routing.
    let send_room = if height >= 480.0 { f64::from(width) - 50.0 } else { 26.0 };
    let values = Values::new()
        .text("track.held_by", "")
        .color("track.held_color", colour)
        .text("track.pan_holder", "")
        .color("track.pan_color", colour)
        .text("track.trim_holder", "")
        .text("track.width_holder", "")
        .color("track.trim_color", colour)
        .color("track.width_color", colour)
        .text("track.send_holder", "")
        .color("track.send_color", colour)
        .text("track.name", &track.name)
        .text("track.label", &name)
        .num("track.label_size", size)
        // The master is in no row of the song: it has no number.
        .num("track.number", if track.is_track() { f64::from(track.index + 1) } else { 0.0 })
        .color("track.color", colour)
        .flag("track.has_color", own.is_some())
        .flag("track.selected", track.selected)
        .flag("track.folder", track.is_folder)
        .flag("track.collapsed", false)
        .num("track.depth", f64::from(track.depth))
        .text("track.input", &input_text(track))
        .color("track.ground", look.mixer.strip)
        .flag("track.has_edge", track.selected)
        .color("track.edge", look.tcp.selected)
        .color("track.tint", tint)
        .color("track.band", own.map_or(look.tcp.rail, |_| colour))
        .flag("track.parent_send", track.parent_send)
        .flag("ui.rack", false)
        .num("mixer.h", f64::from(height))
        // The rewrite's mixer has no modes (old Studio's Mix and Record): the
        // whole strip, its input included.
        .num("row.icon_kind", mixer_view_model::icon_kind(track).number())
        .flag("ui.mixing", false)
        .flag("ui.fingers", false)
        .flag("ui.compact", false)
        .flag("ui.recording", true)
        .flag("track.mute", track.muted)
        .flag("track.vca_control", track.vca_control)
        .flag("track.vca_muted", track.vca_muted)
        .flag("track.solo", track.soloed)
        .flag("track.armed", track.armed)
        .num(
            "track.monitor",
            match track.input_monitor {
                mixer::Monitoring::Off => 0.0,
                mixer::Monitoring::On => 1.0,
                _ => 2.0,
            },
        )
        .flag("track.phase", track.phase_inverted)
        .num("track.fader", mixer_view_model::fader::fader_position(track.volume))
        .num("track.volume", track.volume)
        .num("track.pan", track.pan.clamp(-1.0, 1.0))
        .num("track.fx", f64::from(track.fx_count))
        .num("track.sends", f64::from(track.send_count))
        .num("track.receives", f64::from(track.receive_count))
        .text("track.volume_label", &label)
        .num("track.volume_label_w", label.chars().count() as f64 * 5.5 + 6.0)
        .num("meter.left", travel(levels.peak_left))
        .num("meter.right", travel(levels.peak_right))
        .num("meter.hold_left", travel(levels.hold_left))
        .num("meter.hold_right", travel(levels.hold_right))
        .num("meter.peak", travel(peak))
        .num("meter.correlation", f64::from(levels.correlation))
        .flag("meter.clip", levels.clips > 0)
        .num("meter.rms_left", travel(levels.rms_left))
        .num("meter.rms_right", travel(levels.rms_right))
        .num("track.width", track.width)
        .num("track.pan_mode", f64::from(track.pan_mode.map_or(-1, mixer::PanMode::to_reaper)))
        .num("track.pan_left", track.dual.left)
        .num("track.pan_right", track.dual.right)
        .flag("track.solo_safe", track.solo_safe)
        .flag("track.recall_safe", track.recall_safe)
        .flag("track.volume_locked", track.volume_locked)
        .num("track.trim", track.trim)
        .text(
            "track.trim_label",
            &if track.is_track() {
                format!("{:+.1}", track.trim)
            } else {
                String::new()
            },
        )
        .text("track.output", &track.output)
        .text(
            "track.send_name",
            &track.send.as_ref().map(|send| send_label(send, send_room)).unwrap_or_default(),
        )
        .text(
            "track.send_level",
            &track.send.as_ref().map(|send| level_label(send.gain)).unwrap_or_default(),
        )
        .flag("track.send_quiet", track.send.as_ref().is_some_and(|send| send.muted))
        .text(
            "track.automation",
            mixer_view_model::modes::mode_label(track.automation_mode).unwrap_or("Trim"),
        )
        .flag("track.has_notes", track.notes.is_some())
        .text("ui.hover", hover.unwrap_or(""))
        .text("ui.pressed", "");
    let values = match &track.icon {
        Some(icon) => values.text("track.icon", icon),
        None => values,
    };
    let values = match &track.notes {
        Some(notes) => values.text("track.notes", notes),
        None => values,
    };
    // Its groups' slots, as REAPER numbers them: `1`, `1 3`.
    let slots = |slots: &[u32]| slots.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
    let values = values.text("track.group", &slots(&track.groups));
    if track.vcas.is_empty() {
        values
    } else {
        values.text("track.vca", &slots(&track.vcas))
    }
}

/// One channel strip, drawn by the pack's `mcp.strip`: painted by Frame into
/// the window's scene (`theme-widget`) at the height layout gives it (the
/// panel's), `height` only the guess before its first paint.
#[component]
pub fn PackStrip(track: Track, height: f32, #[props(default)] onfoldertoggle: Option<EventHandler<()>>) -> Element {
    // The store first (a dragged value shows as it moves), the prop as the seed.
    let live = use_live_track(&track);
    let live = live.read();
    let mut track = live.as_ref().unwrap_or(&track).clone();
    let store = use_track_store();
    let execute = use_execute();
    let mut drafts = store.drafts();
    held_drafts(&mut track, drafts);
    let look = use_look();
    let meters = mixer_store::use_meters();
    let guid = track.guid.clone();
    let lamps = meters.clone();
    let signal = use_memo(use_reactive!(|guid| meters.signal(&guid)));
    let levels = signal()();
    let mut hover = use_signal(|| None::<&'static str>);
    // The input menu, open under the input field.
    let mut choosing_input = use_signal(|| None::<(f64, f64)>);
    // The fader held: the panel's, or this strip's own when it has none.
    let own = use_signal(|| None::<(String, Drag, f32, f64)>);
    let mut held = try_use_context::<FaderHeld>().map_or(own, |panel| panel.0);
    let width = strip_width(&look);
    // The size the strip was painted at (layout's), once it has been.
    let mut painted = use_signal(|| (f64::from(width), f64::from(height)));
    let size = *painted.read();
    let values = strip_values(&look, &track, (width, size.1 as f32), levels, hover()).text("ui.pressed", pressed(&track.guid, drafts));
    // Where its hit areas are at that size: the boxes scripts point at.
    let places = look.pages.places(STRIP, size, &values);
    let ink = ::theme::pages::paint_of(look.chrome.text);
    let feel = DragSensitivity::DEFAULT;
    let feel = Feel {
        normal_pixels: feel.normal_pixels,
        fine_multiplier: feel.fine_multiplier,
    };
    let panel = try_use_context::<FaderHeld>().map(|_| ());
    let value_map = try_use_context::<value_drag::ValueMap>().unwrap_or_default();
    let release = move || {
        if let Some((guid, drag, ..)) = held.take() {
            commit(execute, drafts, &guid, Held::of(drag));
        }
    };
    let mut release_up = release;
    let mut release_leave = release;

    rsx! {
        div {
            "data-strip": "{track.guid}",
            "data-track-name": "{track.name}",
            style: "position:relative; flex:1 1 0; min-height:0; width:{width}px; user-select:none;",
            // A strip with no panel above it follows the pointer itself.
            onmousemove: move |evt: MouseEvent| {
                if let (Some((guid, drag, grab_y, grab)), true) = (held.peek().clone(), panel.is_none()) {
                    let y = evt.client_coordinates().y as f32;
                    let modifiers = evt.modifiers();
                    let keys = value_drag::Held { ctrl: modifiers.ctrl() || modifiers.meta(), shift: modifiers.shift(), alt: modifiers.alt() };
                    // Fine where the value controls' mouse map says (`mixer.fader`…).
                    let fine = value_map.drag(mixer_view_model::pointer::place_of(drag), keys) == Some(value_drag::Does::AdjustFine);
                    drafts.set(&guid, Held::of(drag), gesture::dragged(drag, grab, grab_y, y, fine, feel));
                }
            },
            onmouseup: move |_| {
                if panel.is_none() {
                    release_up();
                }
            },
            onmouseleave: move |_| {
                if panel.is_none() {
                    release_leave();
                }
            },
            theme_widget::Page {
                pages: look.pages.clone(),
                role: STRIP.to_owned(),
                values,
                ink,
                style: "position:absolute; left:0; top:0; width:100%; height:100%;",
                onsize: move |at: (f64, f64)| painted.set(at),
            }
            for control in Control::ALL.iter().copied().filter(|control| places.target(control.name()).is_some()) {
                {
                    let name = control.name();
                    let at = places.target(name).unwrap_or_default();
                    let (track, lamps) = (track.clone(), lamps.clone());
                    rsx! {
                        div {
                            key: "{name}",
                            "data-control": "{name}",
                            style: "position:absolute; left:{at.x0}px; top:{at.y0}px; width:{at.width()}px; height:{at.height()}px; cursor:{control.cursor().css()};",
                            onmouseenter: move |_| hover.set(Some(name)),
                            onmouseleave: move |_| hover.set(None),
                            onmousedown: move |evt: MouseEvent| match hit::press(control, &track) {
                                Press::Edit(edit) => run(execute, name, edit),
                                Press::Hold(drag) => held.set(Some((track.guid.clone(), drag, evt.client_coordinates().y as f32, gesture::grabbed(drag, &track)))),
                                Press::Fold => {
                                    if let Some(toggle) = onfoldertoggle {
                                        toggle.call(());
                                    }
                                }
                                Press::ClearClips => lamps.clear_clips(),
                                Press::Open(hit::Menu::Input) => choosing_input.set(Some((at.x0, at.y1))),
                                // The other lists and typed entry: their hosts
                                // land with #856 and #904.
                                Press::Open(_) | Press::Type(_) | Press::Nothing => {}
                            },
                        }
                    }
                }
            }
            if let Some((left, top)) = choosing_input() {
                super::input_menu::StripInputMenu { track: track.clone(), left, top, onchosen: move |()| choosing_input.set(None) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_take_the_room_there_is_and_no_more() {
        assert_eq!(width_in(86.0, 12, 0.0), 86.0, "not laid out yet");
        assert_eq!(width_in(86.0, 12, 1440.0), 120.0);
        assert_eq!(width_in(86.0, 30, 3440.0), 108.0);
        assert_eq!(width_in(86.0, 40, 3440.0), 86.0, "none is scrolled out for it");
        assert_eq!(width_in(140.0, 2, 3440.0), 140.0, "a look's own, when wider");
    }

    #[test]
    fn strip_labels_keep_the_bus_suffix_and_the_full_editable_name() {
        let look = ::theme::Look::fts();
        for (name, size) in [
            ("Bass", 11.),
            ("CLICK + GUIDE BUS", 9.),
            ("Vocal doubles and harmony returns BUS", 9.),
        ] {
            let track = Track::new(track::TrackId(1), 0, name);
            let values = strip_values(&look, &track, (86.0, 300.), Levels::default(), None);
            assert_eq!(values.text_of("track.name"), Some(name));
            assert_eq!(values.num_of("track.label_size"), Some(size));
            let label = values.text_of("track.label").unwrap();
            if name.starts_with("Vocal") {
                assert!(label.starts_with("Voc") && label.contains('…') && label.ends_with("BUS"), "{label}");
            } else {
                assert_eq!(label, name);
            }
            let drawn = look
                .pages
                .draw(STRIP, (86., 300.), &values, "k", look.chrome.text, &mut |_, _| {})
                .unwrap();
            assert_eq!(drawn.svg.matches(&format!(">{label}</text>")).count(), 1);
        }
    }

    #[test]
    fn every_control_and_field_is_one_the_spec_lists_for_the_strip() {
        let part = ::theme::spec::part(STRIP).expect("the spec's strip");
        for control in Control::ALL {
            assert!(
                part.targets.contains(&control.name()),
                "@{} is not in the spec's mcp.strip",
                control.name()
            );
        }
        for target in part.targets {
            assert!(
                Control::named(target).is_some(),
                "the spec's @{target} is no control of the mixer's"
            );
        }
        let look = ::theme::Look::fts();
        let track = Track::new(track::TrackId(1), 0, "Kick");
        for name in strip_values(&look, &track, (86.0, 371.0), Levels::default(), None).named() {
            assert!(
                part.fields.contains(&name),
                "the strip hands {name}, which the spec doesn't list for mcp.strip"
            );
        }
    }

    /// Every field the spec lists for the strip is handed, or is one the
    /// mixer doesn't serve yet (and the page hides).
    #[test]
    fn every_strip_field_is_bound() {
        let part = ::theme::spec::part(STRIP).expect("the spec's strip");
        let look = ::theme::Look::fts();
        let track = Track {
            icon: Some("kick".into()),
            notes: Some("47".into()),
            groups: vec![1, 3],
            vcas: vec![2],
            ..Track::new(track::TrackId(1), 0, "Kick")
        };
        let values = strip_values(&look, &track, (86.0, 371.0), Levels::default(), None);
        let bound = values.named();
        for field in part.fields {
            assert!(
                bound.contains(field) != ABSENT.contains(field),
                "{field}: bound and absent both, or neither"
            );
        }
    }

    #[test]
    fn uses_check_passes_and_names_every_field_the_strip_hands() {
        assert_eq!(crate::USES.check(), Vec::new(), "the mixer draws with names the spec has");
        let look = ::theme::Look::fts();
        let track = Track {
            icon: Some("kick".into()),
            notes: Some("47".into()),
            groups: vec![1, 3],
            vcas: vec![2],
            ..Track::new(track::TrackId(1), 0, "Kick")
        };
        for name in strip_values(&look, &track, (86.0, 371.0), Levels::default(), None).named() {
            assert!(
                crate::USES.fields.contains(&name),
                "the strip hands {name}, which USES doesn't declare"
            );
        }
    }

    /// A pack whose strip has no section for a control places no hit area
    /// for it, and the host adds none: no gap, no dead box.
    #[test]
    fn a_theme_without_a_section_draws_no_gap() {
        let pack = r##"<Document><Page name="mcp.strip"><Frame name="Strip" w=60 h=300 bind:h="h"><Rectangle name="Ground" w=60 h=300 bind:h="h" fill="#202020" /><Frame name="@mute" x=0 y=0 w=60 h=20 /><Frame name="@fader" x=0 y=20 w=60 h=200 /></Frame></Page></Document>"##;
        let pages = ::theme::pages::Pages::compile(&[("mine.frame", pack)], None).expect("compiles over FTS");
        let look = ::theme::Look::fts();
        let values = strip_values(
            &look,
            &Track::new(track::TrackId(1), 0, "Kick"),
            (86.0, 300.0),
            Levels::default(),
            None,
        );
        let places = pages.places(STRIP, (60.0, 300.0), &values);
        let placed: Vec<&str> = Control::ALL
            .iter()
            .map(|c| c.name())
            .filter(|name| places.target(name).is_some())
            .collect();
        assert_eq!(placed, ["fader", "mute"], "only what the page places");
        let fader = places.target("fader").expect("its fader");
        assert_eq!(
            (fader.y0, fader.height()),
            (20.0, 200.0),
            "straight under the mute: no room kept for the pan or the sends"
        );
    }

    /// FTS's tall strip opens its channel section: every control the
    /// mixer has a hit area for is placed.
    #[test]
    fn finger_strips_have_room_for_each_control() {
        let look = ::theme::Look::fts();
        let track = Track::new(track::TrackId(1), 0, "Kick");
        for height in [272., 420., 656.] {
            let width = super::super::fingers::width(height);
            let values = strip_values(&look, &track, (width, height), Levels::default(), None)
                .flag("ui.fingers", true)
                .flag("ui.mixing", true);
            let places = look.pages.places(STRIP, (width.into(), height.into()), &values);
            for name in ["solo", "mute", "fx", "pan", "fader", "name"] {
                let r = places
                    .target(name)
                    .unwrap_or_else(|| panic!("missing {name}: {:?}", places.targets));
                assert!(r.width() >= 44. && r.height() >= 44., "{name}: {r:?}");
                if name == "fader" {
                    assert!(r.height() >= 150.);
                }
                for (other, rect) in &places.targets {
                    if name != other {
                        assert!(r.intersect(*rect).is_zero_area(), "{name} over {other}");
                    }
                }
            }
        }
    }

    #[test]
    fn compact_finger_controls_fit_at_92_pixels() {
        let look = ::theme::Look::fts();
        for (height, folder) in [(92., false), (92., true), (120., false), (210., true)] {
            let mut track = Track::new(track::TrackId(1), 0, "Kick");
            track.is_folder = folder;
            let width = super::super::fingers::compact_width(height);
            let values = strip_values(&look, &track, (width, height), Levels::default(), None)
                .flag("ui.fingers", true)
                .flag("ui.mixing", true)
                .flag("ui.compact", true);
            let places = look.pages.places(STRIP, (width.into(), height.into()), &values);
            assert_eq!(places.target("folder").is_some(), folder);
            for name in ["mute", "solo", "fader"].into_iter().chain(folder.then_some("folder")) {
                let rect = places.target(name).expect(name);
                assert!(
                    rect.height() >= 44. && rect.width() >= 44. && rect.y0 >= 0. && rect.y1 <= f64::from(height),
                    "{name} {rect:?}"
                );
                for (other, area) in &places.targets {
                    assert!(other == name || rect.intersect(*area).is_zero_area(), "{name} and {other}");
                }
            }
            assert!(places.target("fx").is_none() && places.target("pan").is_none());
        }
    }

    #[test]
    fn a_tall_fts_strip_places_every_control() {
        let look = ::theme::Look::fts();
        let mut track = Track {
            is_folder: true,
            ..Track::new(track::TrackId(1), 0, "Kick")
        };
        track.armed = true;
        track.record_input = Some(mixer::Input::Audio { channel: 0 });
        track.send = Some(to_the_verb());
        let values = strip_values(&look, &track, (86.0, 900.0), Levels::default(), None);
        let places = look.pages.places(STRIP, (86.0, 900.0), &values);
        let missing: Vec<&str> = Control::ALL
            .iter()
            .map(|c| c.name())
            .filter(|name| places.target(name).is_none())
            .collect();
        assert_eq!(missing, Vec::<&str>::new());
    }

    #[test]
    fn the_readout_is_the_gain_in_decibels() {
        let look = ::theme::Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Kick");
        let readout = |track: &Track| strip_values(&look, track, (86.0, 371.0), Levels::default(), None).key();
        assert!(readout(&track).contains("\"0.0\""), "unity reads 0.0");
        track.volume = 0.5;
        assert!(readout(&track).contains("\"-6.0\""), "half the gain reads -6.0");
    }

    #[test]
    fn correlation_moves_across_the_strip() {
        let look = ::theme::Look::fts();
        let track = Track::new(track::TrackId(1), 0, "Stereo");
        let draw = |correlation| {
            let levels = Levels {
                correlation,
                peak_left: 0.6,
                peak_right: 0.6,
                ..Default::default()
            };
            let values = strip_values(&look, &track, (86., 371.), levels, None);
            look.pages
                .draw(STRIP, (86., 371.), &values, "k", look.chrome.text, &mut |_, _| {})
                .unwrap()
                .svg
        };
        let centre = draw(0.);
        assert!(centre != draw(-1.) && centre != draw(1.) && draw(-1.) != draw(1.));
    }

    /// `track`'s strip at `height`, its `pressed` control in the hand, as
    /// its page draws it.
    fn drawn(track: &Track, pressed: &str, height: f64) -> String {
        let look = ::theme::Look::fts();
        let values = strip_values(&look, track, (86.0, height as f32), Levels::default(), None).text("ui.pressed", pressed);
        look.pages
            .draw(STRIP, (86.0, height), &values, "k", look.chrome.text, &mut |_, _| {})
            .expect("drawn")
            .svg
    }

    /// The fader's level stands at its rail on a low strip and a tall one,
    /// held or not, and says it again beside the cap in the hand. The pan's
    /// value is there only while it's held.
    #[test]
    fn a_strip_says_its_faders_level_always_and_its_pan_while_held() {
        let mut track = Track::new(track::TrackId(1), 0, "Kick");
        (track.volume, track.pan) = (0.25, -0.3);
        for height in [340.0, 479.0, 480.0, 800.0] {
            let levels = |pressed| drawn(&track, pressed, height).matches(">-12.0</text>").count();
            assert_eq!((levels(""), levels("fader")), (1, 2), "the fader, {height} px");
            let pan = |pressed| drawn(&track, pressed, height).contains("L30");
            assert!(pan("pan") && !pan(""), "the pan, {height} px");
        }
    }

    /// The level is typed over where it stands: beside the fader's rail,
    /// not over it, inside its strip.
    #[test]
    fn the_level_at_the_fader_is_pressed_beside_its_rail() {
        let look = ::theme::Look::fts();
        let track = Track::new(track::TrackId(1), 0, "Kick");
        for height in [340.0, 479.0, 480.0, 800.0] {
            let values = strip_values(&look, &track, (86.0, height as f32), Levels::default(), None);
            let places = look.pages.places(STRIP, (86.0, height), &values);
            let at = |name: &str| places.target(name).unwrap_or_else(|| panic!("@{name}, {height} px"));
            let (readout, fader) = (at("readout"), at("fader"));
            assert!(fader.x1 <= readout.x0 && readout.x1 <= 86.0, "{readout:?} {fader:?}");
            assert_eq!(readout.y0, fader.y0, "at the top of its travel, {height} px");
        }
    }

    /// The fader's own 0 is where a cap at 0 dB stands, and the meter's
    /// scale has its 0 on the lowest strip that has a scale.
    #[test]
    fn a_strip_marks_0_for_its_fader_and_for_its_meter() {
        let at_unity = 1.0 - mixer_view_model::fader::fader_position(1.0);
        let page = include_str!("../../../../../ui/themes/fts/themes/console/strip.frame");
        let mark = page.lines().find(|line| line.contains("name=\"Tick\"")).expect("the fader's 0");
        let share = mark
            .split("ph * ")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .expect("its place");
        assert!(
            (share.parse::<f64>().expect("a number") - at_unity).abs() < 1e-6,
            "{share} is {at_unity}"
        );
        let track = Track {
            volume: 0.25,
            ..Track::new(track::TrackId(1), 0, "Kick")
        };
        for height in [340.0, 479.0, 480.0, 800.0] {
            let zeros = drawn(&track, "", height).matches(">0</text>").count();
            assert_eq!(zeros, 2, "the meter's and the fader's, {height} px");
        }
        assert_eq!(drawn(&track, "", 190.0 + 40.0).matches(">0</text>").count(), 1, "the meter's");
    }

    /// The automation's mode says what it is, beside the gain on a short
    /// strip: a sign and "Auto", so "Trim" isn't read as a gain.
    #[test]
    fn a_short_strip_says_its_mode_is_the_automations() {
        let track = Track::new(track::TrackId(1), 0, "Kick");
        let svg = drawn(&track, "", 340.0);
        for says in [">Auto</text>", ">Trim</text>", ">Gain</text>"] {
            assert!(svg.contains(says), "{says}");
        }
    }

    fn to_the_verb() -> mixer_view_model::StripSend {
        mixer_view_model::StripSend {
            id: routing::SendId(1),
            name: "Verb".into(),
            gain: 0.5,
            muted: false,
            others: 0,
        }
    }

    /// The sends section of a tall strip says where its send goes and how
    /// loud, in two areas side by side; with none it is one button.
    #[test]
    fn a_tall_strip_says_where_its_send_goes_and_how_loud() {
        let look = ::theme::Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Kick");
        let (at, size) = (900.0, (86.0, 900.0));
        let values = |track: &Track| strip_values(&look, track, (86.0, at), Levels::default(), None);
        let none = look.pages.places(STRIP, size, &values(&track));
        assert_eq!(none.target("send-level"), None);
        assert_eq!(none.target("sends").expect("its button").width(), 74.0);
        track.send = Some(mixer_view_model::StripSend {
            others: 2,
            ..to_the_verb()
        });
        let values = values(&track);
        let places = look.pages.places(STRIP, size, &values);
        let (to, level) = (
            places.target("sends").expect("where"),
            places.target("send-level").expect("how loud"),
        );
        assert!(to.x1 <= level.x0 && to.y0 == level.y0 && level.x1 <= 80.0, "{to:?} {level:?}");
        let drawn = look.pages.draw(STRIP, size, &values, "k", look.chrome.text, &mut |_, _| {});
        let svg = drawn.expect("drawn").svg;
        assert!(svg.contains("Verb +2</text>") && svg.contains("-6.0</text>"));
    }

    #[test]
    fn the_console_marks_returns_controls_and_the_master() {
        let mut strip = Track::new(track::TrackId(1), 0, "Return");
        strip.receive_count = 2;
        assert!(drawn(&strip, "", 371.).contains(">BUS</text>"));
        strip.vca_control = true;
        assert!(drawn(&strip, "", 371.).contains(">VCA</text>"));
        strip.id = mixer::StripId::MASTER;
        strip.vca_control = false;
        strip.receive_count = 0;
        assert!(drawn(&strip, "", 371.).contains(">MAIN</text>"));
    }

    /// A tall strip says its name once at the foot, with the output above,
    /// and offers to add missing sends and groups on hover.
    #[test]
    fn a_tall_strip_says_its_name_and_where_it_goes() {
        let look = ::theme::Look::fts();
        let mut track = Track::new(track::TrackId(1), 11, "Kick");
        track.output = "DRUM BUS".into();
        let drawn = |track: &Track, width: f32, hover| {
            let values = strip_values(&look, track, (width, 900.0), Levels::default(), hover);
            let size = (f64::from(width), 900.0);
            look.pages
                .draw(STRIP, size, &values, "k", look.chrome.text, &mut |_, _| {})
                .expect("drawn")
                .svg
        };
        let svg = drawn(&track, 86.0, None);
        assert_eq!(svg.matches("Kick</text>").count(), 1, "only at the foot");
        assert!(svg.contains("→ DRUM BUS</text>") && svg.contains(">12</text>"));
        assert!(!svg.contains("+ Send") && !svg.contains("+ Group"));
        assert!(drawn(&track, 86.0, Some("sends")).contains("+ Send</text>"));
        assert!(drawn(&track, 86.0, Some("group")).contains("+ Group</text>"));

        track.groups = vec![3];
        assert!(drawn(&track, 120.0, Some("group")).contains(">3</text>"));

        let master = Track {
            id: mixer::StripId::MASTER,
            index: 0,
            output: String::new(),
            ..track
        };
        let svg = drawn(&master, 86.0, None);
        assert!(!svg.contains(">1</text>"), "in no row of the song");
        assert!(!svg.contains('→'), "and goes to no other");
        for hover in ["sends", "group"] {
            let svg = drawn(&master, 86.0, Some(hover));
            assert!(!svg.contains("+ Send") && !svg.contains("+ Group"), "nor offers to");
        }
    }

    /// Every button on the master's strip does something: what only a track
    /// has isn't on it, at any height.
    #[test]
    fn the_masters_strip_has_no_button_that_does_nothing() {
        use mixer_view_model::hit::{Control, Press, press};
        let look = ::theme::Look::fts();
        let master = Track {
            id: mixer::StripId::MASTER,
            ..Track::new(track::TrackId(1), 0, "MASTER")
        };
        for height in [300.0, 371.0, 479.0, 480.0, 900.0] {
            let values = strip_values(&look, &master, (86.0, height as f32), Levels::default(), None);
            let places = look.pages.places(STRIP, (86.0, height), &values);
            assert!(places.target("mute").is_some() && places.target("fader").is_some());
            for name in ["trim", "sends", "output"] {
                assert_eq!(places.target(name), None, "@{name}, {height} px");
            }
            // (Its number and its picture aren't drawn, so nor is what a press there does.)
            let drawn = places
                .targets
                .iter()
                .filter(|(name, _)| !["name", "folder", "icon"].contains(&name.as_str()));
            for (name, _) in drawn {
                let control = Control::named(name).unwrap_or_else(|| panic!("@{name}"));
                assert_ne!(press(control, &master), Press::Nothing, "@{name}, {height} px");
            }
        }
    }

    /// A name too long for its strip keeps its start, and the count of the
    /// others only where the name leaves room.
    #[test]
    fn a_send_is_named_by_its_first_letters() {
        let said = |name: &str, others, room| {
            let send = mixer_view_model::StripSend {
                name: name.into(),
                others,
                ..to_the_verb()
            };
            send_label(&send, room)
        };
        assert_eq!(said("Verb", 2, 36.0), "Verb +2");
        assert_eq!(said("Verb", 2, 26.0), "Verb", "no room for the count");
        let cut = said("Clean delay", 1, 26.0);
        assert!(cut.starts_with("Clea") && "Clean delay".starts_with(&cut), "{cut}");
        assert_eq!(said("", 0, 26.0), "");
    }

    /// A short strip says it either side of its routing, over nothing else.
    #[test]
    fn a_short_strip_says_its_send_beside_its_routing() {
        let look = ::theme::Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Kick");
        track.send = Some(to_the_verb());
        for height in [300.0, 479.0] {
            let values = strip_values(&look, &track, (86.0, height as f32), Levels::default(), None);
            let places = look.pages.places(STRIP, (86.0, height), &values);
            let at = |name: &str| places.target(name).unwrap_or_else(|| panic!("@{name}, {height} px"));
            let (to, dots, level) = (at("sends"), at("routing"), at("send-level"));
            assert!(to.x1 <= dots.x0 && dots.x1 <= level.x0, "{to:?} {dots:?} {level:?}");
            for other in ["fx", "automation", "trim", "mute", "solo"].map(at) {
                assert!(
                    level.intersect(other).is_zero_area() && to.intersect(other).is_zero_area(),
                    "{other:?}"
                );
            }
        }
    }

    /// At every size a strip is given, a press in the middle of a control is
    /// that control's.
    #[test]
    fn no_control_of_a_strip_is_over_the_middle_of_another() {
        let look = ::theme::Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Kick");
        track.send = Some(to_the_verb());
        track.record_input = Some(mixer::Input::Audio { channel: 2 });
        for (width, armed) in [86.0, 96.0, 108.0, 120.0]
            .into_iter()
            .flat_map(|width| [(width, false), (width, true)])
        {
            track.armed = armed;
            for height in [240.0, 300.0, 340.0, 371.0, 479.0, 480.0, 600.0, 900.0] {
                let values = strip_values(&look, &track, (width, height), Levels::default(), None);
                let places = look.pages.places(STRIP, (f64::from(width), f64::from(height)), &values);
                assert!(places.target("mute").is_some() && places.target("fader").is_some());
                // (The fader's way is long: its light is at its head.)
                for (one, at) in places.targets.iter().filter(|(name, _)| name != "fader") {
                    let over = places
                        .targets
                        .iter()
                        .find(|(other, b)| other != one && other != "fader" && b.contains(at.center()));
                    assert_eq!(over, None, "{width} by {height}, armed {armed}: over the middle of @{one} {at:?}");
                }
            }
        }
    }

    /// The input is named on a tall strip and dropped on a short one (FTS's
    /// strip, REAPER's shape): the page laid out at the height it's given.
    #[test]
    fn a_tall_strip_names_its_input_and_a_short_one_drops_it() {
        let look = ::theme::Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Bass");
        track.record_input = Some(mixer::Input::Audio { channel: 2 });
        let drawn = |height: f64| {
            let values = strip_values(&look, &track, (86.0, height as f32), Levels::default(), None);
            look.pages
                .draw(STRIP, (86.0, height), &values, "k", look.chrome.text, &mut |_, _| {})
                .expect("drawn")
                .svg
        };
        assert!(drawn(800.0).contains("Input 3"), "tall: its input named");
        assert!(!drawn(300.0).contains("Input 3"), "short: no room for the input field");
    }

    #[test]
    fn a_strip_says_on_itself_that_its_keyboard_isn_t_there() {
        let look = ::theme::Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Keys");
        track.record_input = Some(mixer::Input::Midi {
            device: Some(0),
            channel: None,
        });
        track.input_port = Some(mixer::MidiPort::new("in:Keystation 61", "Keystation 61"));
        let says = |track: &Track| strip_values(&look, track, (86.0, 800.0), Levels::default(), None).key();
        assert!(says(&track).contains("\"Keystation 61\""), "by its name");
        track.input_missing = true;
        assert!(says(&track).contains("\"Missing: Keystation 61\""));
    }

    #[test]
    fn fts_places_the_controls_a_script_points_at() {
        let look = ::theme::Look::fts();
        let track = Track::new(track::TrackId(1), 0, "Kick");
        let values = strip_values(&look, &track, (86.0, 371.0), Levels::default(), None);
        let drawn = look
            .pages
            .draw(STRIP, (86.0, 371.0), &values, "k", look.chrome.text, &mut |_, _| {})
            .expect("FTS draws the strip");
        for name in ["fader", "mute", "solo"] {
            assert!(drawn.target(name).is_some(), "FTS's strip places @{name}");
        }
        assert!(drawn.svg.contains("Kick"), "its name");
    }
}
