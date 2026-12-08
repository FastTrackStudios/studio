//! The file: it reads, it writes back the same, and it says what old Studio
//! said: its counts pinned to old Studio's, from its own code at 6985ad98f
//! (the extractor in `extract/` over `dynamic_template::default_config()`,
//! `buses::BUS_TREE`; the mix rules' tables in `mix_chains.rs`).

use std::collections::BTreeSet;

use crate::effects::{self, Unmapped};
use crate::file::{Fx, Golden};
use crate::text::{from_text, to_text};
use crate::{GOLDEN_STYX, golden};

fn counts(golden: &Golden) -> [(&'static str, usize); 12] {
    let groups = golden.all_groups();
    [
        ("groups", groups.len()),
        ("fields", groups.iter().map(|g| g.fields.len()).sum()),
        (
            "patterns",
            groups
                .iter()
                .map(|g| {
                    g.patterns.len()
                        + g.fields.iter().map(|f| f.patterns.len()).sum::<usize>()
                        + g.collection.as_ref().map_or(0, |c| c.patterns.len())
                })
                .sum(),
        ),
        (
            "excludes",
            groups
                .iter()
                .map(|g| {
                    g.exclude.len()
                        + g.fields.iter().map(|f| f.exclude.len()).sum::<usize>()
                        + g.collection.as_ref().map_or(0, |c| c.exclude.len())
                })
                .sum(),
        ),
        (
            "descriptors",
            groups.iter().flat_map(|g| g.descriptors.values()).map(Vec::len).sum(),
        ),
        ("collections", groups.iter().filter(|g| g.collection.is_some()).count()),
        ("colours", groups.iter().filter(|g| g.color.is_some()).count()),
        ("icons", groups.iter().filter(|g| g.icon.is_some()).count()),
        ("attachment points", groups.iter().filter(|g| g.bus.is_some()).count()),
        ("buses", golden.buses.len()),
        ("bus aliases", golden.buses.iter().map(|b| b.aliases.len()).sum()),
        ("effect slots", golden.all_fx().len()),
    ]
}

#[test]
fn the_file_reads() {
    let golden = golden();
    assert_eq!(golden.name, "FTS Golden Session");
}

#[test]
fn its_counts_are_old_studios() {
    let golden = golden();
    assert_eq!(
        counts(&golden),
        [
            // 116 structural groups (19 at the top), 30 field groups, 937
            // patterns on them (with the two tagged collections'), 164
            // exclusions, 70 field values; colour on all, an icon on 111, a bus
            // on 23 (`is_attachment_point`).
            ("groups", 116),
            ("fields", 30),
            ("patterns", 937),
            ("excludes", 164),
            ("descriptors", 70),
            ("collections", 2),
            ("colours", 116),
            ("icons", 111),
            ("attachment points", 23),
            // BUS_TREE: 18 buses, 27 other names.
            ("buses", 18),
            ("bus aliases", 27),
            // mix_chains.rs: Tone 3, Mic 1, Bus 2, COMPRESS 5, ROOMS 7,
            // drum_return 6, return_fx 15, gate_settings 2, the one-note's 4.
            ("effect slots", 45),
        ]
    );
    assert_eq!(golden.groups.len(), 19);
    assert_eq!(
        golden.metadata.len(),
        9,
        "Section, Arrangement, Layers, Channel, Playlist, MultiMic, Performer, RecTag, Effect"
    );
    assert_eq!(golden.metadata.iter().map(|f| f.patterns.len()).sum::<usize>(), 302);
}

#[test]
fn it_writes_back_what_it_read() {
    let golden = golden();
    let text = to_text(&golden);
    let again = from_text(&text).unwrap_or_else(|why| panic!("{why}\n{text}"));
    assert_eq!(again, golden);
    assert_eq!(to_text(&again), text, "and the same text again");
}

#[test]
fn a_field_it_doesnt_know_is_refused_with_its_line() {
    let broken = GOLDEN_STYX.replacen("name Talkback", "name Talkback\n        volume -3", 1);
    let why = from_text(&broken).expect_err("volume isn't a group's field");
    assert!(why.to_string().contains("volume isn't a field here"), "{why}");
    assert!(why.line > 1);
}

#[test]
fn its_template_has_every_group_and_bus_routed() {
    let golden = golden();
    let template = golden.template().expect("the buses are there");
    template.check().expect("a template that can be used");
    assert_eq!(template.tracks.len(), 116 + 18);
    let named = |name: &str| template.tracks.iter().position(|t| t.name == name).expect(name);
    let bass = &template.tracks[named("Bass")];
    assert_eq!(
        bass.routes_to.map(|k| template.tracks[k.0 as usize].name.as_str()),
        Some("BASS BUS")
    );
    let inst = &template.tracks[named("BASS BUS")];
    assert_eq!(inst.parent.map(|k| template.tracks[k.0 as usize].name.as_str()), Some("INST BUS"));
    // Each bus's sources are the groups that feed it.
    for bus in &golden.buses {
        let fed: BTreeSet<String> = golden
            .groups
            .iter()
            .flat_map(|top| paths(top, ""))
            .filter(|(_, group)| group.bus.as_deref() == Some(bus.name.as_str()))
            .map(|(path, _)| path)
            .collect();
        assert_eq!(fed, bus.sources.iter().cloned().collect(), "{}", bus.name);
    }
    // Where names land, as old Studio's tests have them.
    let land = |name: &str| {
        template.find(name).map(|path| {
            path.iter()
                .map(|k| template.tracks[k.0 as usize].name.clone())
                .collect::<Vec<_>>()
                .join("/")
        })
    };
    assert_eq!(land("Kick In").as_deref(), Some("Drums/Drum Kit/Kick"));
    assert_eq!(land("808 Kick").as_deref(), Some("Drums/Electronic Kit/Kick"));
    assert_eq!(land("Bass DI").as_deref(), Some("Bass"));
    assert_eq!(land("Piano").as_deref(), Some("Keys/Piano"));
    assert_eq!(land("Vox").as_deref(), Some("Vocals/Lead"));
    assert_eq!(land("Click").as_deref(), Some("Guide/Click"));
    assert_eq!(land("Shaker").as_deref(), Some("Percussion/Shaker"));
    assert_eq!(land("Toaster"), None);
}

fn paths<'g>(group: &'g crate::file::Group, above: &str) -> Vec<(String, &'g crate::file::Group)> {
    let path = if above.is_empty() {
        group.name.clone()
    } else {
        format!("{above}/{}", group.name)
    };
    let mut out = vec![(path.clone(), group)];
    for child in &group.groups {
        out.extend(paths(child, &path));
    }
    out
}

fn filled(text: &str) -> String {
    text.replace("{hz}", "60.0")
        .replace("{q}", "2.00")
        .replace("{threshold}", "-30.0")
        .replace("{release}", "150.0 ms")
}

#[test]
fn every_effect_maps_or_says_why_not() {
    let golden = golden();
    let mut unavailable = Vec::new();
    let mut dropped = Vec::new();
    for (at, fx) in golden.all_fx() {
        match effects::map(fx, &filled) {
            Ok(mapped) => {
                assert_eq!(
                    mapped.slot.params.len() + mapped.dropped.len() >= fx.set.len(),
                    true,
                    "{at}: every setting set or reported"
                );
                dropped.extend(
                    mapped
                        .dropped
                        .into_iter()
                        .map(|d| format!("{at}: {} {}={}: {}", d.effect, d.setting, d.value, d.why)),
                );
            }
            Err(Unmapped::Unavailable { effect, why }) => unavailable.push(format!("{at}: {effect}: {why}")),
            Err(Unmapped::Unknown { effect }) => panic!("{at}: {effect} has no line in effects::TABLE"),
        }
    }
    std::println!("unavailable:\n{}\nnot carried:\n{}", unavailable.join("\n"), dropped.join("\n"));
    assert!(
        unavailable.is_empty(),
        "every effect the template sets up is the rewrite's: {unavailable:?}"
    );
    // Every setting has its parameter: nothing is dropped.
    assert!(dropped.is_empty(), "{dropped:#?}");
}

#[test]
fn settings_land_on_the_rewrites_parameters() {
    let reverb = Fx {
        set: vec![
            ("Space".into(), "Plate".into()),
            ("Decay Mode".into(), "Sync".into()),
            ("Decay Div".into(), "1/2".into()),
            ("Post Shape 6".into(), "High Cut".into()),
            ("Post Freq 6".into(), "7.0 kHz".into()),
            ("Mix".into(), "100%".into()),
        ],
        ..Fx::new("FTS Reverb")
    };
    let mapped = effects::map(&reverb, &filled).expect("mapped");
    assert_eq!(mapped.dropped, []);
    assert_eq!(mapped.slot.effect.0, "fts:reverb");
    let all = reverb::parameters();
    let value = |name: &str| {
        let at = effects::index_of(&all, name).expect(name);
        let normalized = mapped.slot.param(at as u32).expect("set");
        all[at].plain(parameters::Normalized::new(normalized))
    };
    assert_eq!(all[effects::index_of(&all, "Space").expect("Space")].text(value("Space")), "Plate");
    assert_eq!(value("Decay Div"), 3.0, "1/2 is the fourth note value");
    assert_eq!(
        all[effects::index_of(&all, "Decay Mode").expect("mode")].text(value("Decay Mode")),
        "Sync"
    );
    assert!((value("Post Freq 6") - 7000.0).abs() < 1.0);
    assert_eq!(value("Mix"), 1.0);
    // A note value and a sync switch, on the delay.
    let delay = Fx {
        set: vec![("Time Sync".into(), "Sync".into()), ("Time L Div".into(), "1/4D".into())],
        ..Fx::new("FTS Delay")
    };
    let mapped = effects::map(&delay, &filled).expect("mapped");
    let all = delay::parameters();
    let sync = effects::index_of(&all, "Time Sync").expect("sync");
    assert_eq!(mapped.slot.param(sync as u32), Some(1.0));
    // The EQ's slope and band shape in their new words.
    let eq = Fx {
        set: vec![("B1 Type".into(), "Bandpass".into()), ("B1 Slope".into(), "12 dB/oct".into())],
        rest_off: Some("B{n} On".into()),
        ..Fx::new("FTS EQ")
    };
    let mapped = effects::map(&eq, &filled).expect("mapped");
    let all = eq::parameters();
    let shape = effects::index_of(&all, "B1 Type").expect("type");
    assert_eq!(
        all[shape].text(all[shape].plain(parameters::Normalized::new(mapped.slot.param(shape as u32).expect("set")))),
        "Band Pass"
    );
    let slope = effects::index_of(&all, "B1 Slope").expect("slope");
    assert!((all[slope].plain(parameters::Normalized::new(mapped.slot.param(slope as u32).expect("set"))) - 2.0).abs() < 1e-9);
    let b2 = effects::index_of(&all, "B2 On").expect("b2");
    assert_eq!(mapped.slot.param(b2 as u32), Some(0.0), "the rest off");
}

#[test]
fn the_unison_is_the_rewrites_and_its_settings_land() {
    let golden = golden();
    let wide = golden.mix.returns.iter().find(|r| r.name == "wide").expect("the vocal's Wide");
    assert_eq!(wide.fx[0].effect, "FTS Unison");
    assert_eq!(wide.fx[0].unavailable, None, "fts:unison plays it");
    let mapped = effects::map(&wide.fx[0], &|value| value.to_string()).expect("mapped");
    assert_eq!(mapped.slot.effect.0, "fts:unison");
    assert!(mapped.dropped.is_empty(), "{:?}", mapped.dropped);
    // Voices 2, Spread 100%, Dry 0%, Voices Mix 100%.
    let all = unison::parameters();
    let plain = |id: &str| {
        let at = unison::position(id).unwrap();
        all[at].plain(parameters::Normalized::new(mapped.slot.param(at as u32).expect("set")))
    };
    assert_eq!(
        (
            plain(unison::id::VOICES),
            plain(unison::id::SPREAD),
            plain(unison::id::DRY),
            plain(unison::id::WET)
        ),
        (2.0, 1.0, 0.0, 1.0)
    );
}

#[test]
fn a_keyed_gate_carries_its_key_range_and_envelope() {
    let gate = Fx {
        effect: "FTS Gate".into(),
        on: true,
        set: vec![
            ("Key".into(), "Sidechain".into()),
            ("Range".into(), "20.0 dB".into()),
            ("Attack".into(), "0.50 ms".into()),
            ("Hold".into(), "10.0 ms".into()),
            ("Release".into(), "150.0 ms".into()),
        ],
        rest_off: None,
        on_for: Vec::new(),
        unavailable: None,
    };
    let mapped = effects::map(&gate, &|value| value.to_string()).unwrap();
    assert!(mapped.dropped.is_empty(), "{:?}", mapped.dropped);
    let parameters = gate::parameters();
    let plain = |id: &str| {
        let at = gate::position(id).unwrap();
        let value = mapped.slot.params.iter().find(|p| p.index as usize == at).expect("set").value;
        parameters[at].plain(parameters::Normalized::new(value))
    };
    assert_eq!(plain(gate::id::KEY), 1.0, "the sidechain");
    assert!((plain(gate::id::RANGE) - 20.0).abs() < 1e-9);
    assert!((plain(gate::id::ATTACK) - 0.5).abs() < 1e-9);
    assert!((plain(gate::id::HOLD) - 10.0).abs() < 1e-9);
    assert!((plain(gate::id::RELEASE) - 150.0).abs() < 1e-9);
}
