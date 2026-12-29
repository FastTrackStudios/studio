use super::*;

fn keystation() -> MidiPort {
    MidiPort::new("in:Keystation 61", "Keystation 61")
}

fn launchpad() -> MidiPort {
    MidiPort::new("in:Launchpad", "Launchpad")
}

fn offered() -> Offered {
    Offered {
        channels: vec!["Galaxy 1".into(), String::new(), "Galaxy 3".into()],
        midi: vec![keystation(), launchpad()],
        devices: vec![("Galaxy 32".into(), true), ("Built-in".into(), false)],
    }
}

fn current(input: Option<Input>) -> Current {
    Current {
        input,
        port: None,
        monitoring: Monitoring::Auto,
    }
}

/// The labels of `rows`, nested ones after `▸`.
fn labels(rows: &[MenuRow]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            MenuRow::Item { label, .. } | MenuRow::Dotted { label, .. } | MenuRow::Heading(label) => label.clone(),
            MenuRow::Submenu { label, .. } => format!("{label} ▸"),
            MenuRow::Separator => "—".into(),
            MenuRow::Info { label, .. } => label.clone(),
        })
        .collect()
}

/// The rows inside the submenu labelled `label` of `rows`.
fn inside<'a>(rows: &'a [MenuRow], label: &str) -> &'a [MenuRow] {
    rows.iter()
        .find_map(|row| match row {
            MenuRow::Submenu { label: named, rows } if named == label => Some(rows.as_slice()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no submenu {label} in {:?}", labels(rows)))
}

/// The index (the kit's one count) of the row at `path` of labels.
fn at(menu: &Menu, path: &[&str]) -> usize {
    let flat = components::flatten(&menu.rows);
    let mut parent = None;
    let mut found = 0;
    for label in path {
        found = flat
            .iter()
            .enumerate()
            .find(|(_, (row, up))| {
                *up == parent
                    && match row {
                        MenuRow::Item { label: named, .. }
                        | MenuRow::Dotted { label: named, .. }
                        | MenuRow::Submenu { label: named, .. } => named == label,
                        MenuRow::Heading(_) | MenuRow::Separator | MenuRow::Info { .. } => false,
                    }
            })
            .map(|(n, _)| n)
            .unwrap_or_else(|| panic!("no row {label}"));
        parent = Some(found);
    }
    found
}

#[test]
fn the_menu_is_reaper_s_no_input_mono_stereo_midi_then_monitoring() {
    let menu = menu(&offered(), &current(None));
    assert_eq!(
        labels(&menu.rows),
        [
            "No input",
            "Mono ▸",
            "Stereo ▸",
            "MIDI ▸",
            "—",
            "Monitoring",
            "On",
            "Off",
            "Auto (not while playing)",
            "—",
            "Audio device ▸"
        ]
    );
    assert_eq!(
        labels(inside(&menu.rows, "Mono")),
        ["Galaxy 1", "Input 2", "Galaxy 3"],
        "a channel the card doesn't name is numbered"
    );
    assert_eq!(labels(inside(&menu.rows, "Stereo")), ["1/2"], "only pairs with both open");
    let midi = inside(&menu.rows, "MIDI");
    assert_eq!(
        labels(midi),
        ["All MIDI inputs ▸", "Keystation 61 ▸", "Launchpad ▸", "Virtual keyboard ▸"]
    );
    let channels = labels(inside(midi, "Virtual keyboard"));
    assert_eq!(channels.len(), 17);
    assert_eq!((channels[0].as_str(), channels[16].as_str()), ("All channels", "Channel 16"));
    assert_eq!(labels(inside(&menu.rows, "Audio device")), ["Galaxy 32", "Built-in"]);
    assert_eq!(
        menu.choices.len(),
        components::flatten(&menu.rows).len(),
        "a choice (or none) for every row"
    );
}

#[test]
fn with_nothing_offered_there_is_still_midi_s_keyboard_and_monitoring() {
    let menu = menu(&Offered::default(), &current(None));
    assert_eq!(
        labels(&menu.rows),
        [
            "No input",
            "Mono: no inputs open",
            "Stereo: no pairs open",
            "MIDI ▸",
            "—",
            "Monitoring",
            "On",
            "Off",
            "Auto (not while playing)"
        ]
    );
    assert_eq!(labels(inside(&menu.rows, "MIDI")), ["All MIDI inputs ▸", "Virtual keyboard ▸"]);
    assert_eq!(menu.choice(1), None, "a dim row picks nothing");
}

#[test]
fn each_choice_is_the_input_its_row_names() {
    let menu = menu(&offered(), &current(None));
    let choice = |path: &[&str]| menu.choice(at(&menu, path)).cloned();
    assert_eq!(choice(&["No input"]), Some(Choice::Input(None, None)));
    assert_eq!(
        choice(&["Mono", "Galaxy 3"]),
        Some(Choice::Input(Some(Input::Audio { channel: 2 }), None))
    );
    assert_eq!(
        choice(&["Stereo", "1/2"]),
        Some(Choice::Input(Some(Input::Stereo { channel: 0 }), None))
    );
    let midi = |device, channel, port| Some(Choice::Input(Some(Input::Midi { device, channel }), port));
    assert_eq!(choice(&["MIDI", "All MIDI inputs", "All channels"]), midi(None, None, None));
    assert_eq!(
        choice(&["MIDI", "Launchpad", "Channel 10"]),
        midi(Some(1), Some(10), Some(launchpad())),
        "a device by its number in the list, its port kept with it"
    );
    assert_eq!(
        choice(&["MIDI", "Virtual keyboard", "Channel 1"]),
        midi(Some(mixer::VIRTUAL_KEYBOARD), Some(1), None)
    );
    assert_eq!(choice(&["Auto (not while playing)"]), Some(Choice::Monitoring(Monitoring::Auto)));
    assert_eq!(choice(&["Audio device", "Built-in"]), Some(Choice::Device("Built-in".into())));
    assert_eq!(choice(&["MIDI"]), None, "a submenu opens, it doesn't choose");
}

#[test]
fn what_the_track_has_is_ticked_and_the_way_to_it_marked() {
    let keys = Some(Input::Midi {
        device: Some(mixer::VIRTUAL_KEYBOARD),
        channel: Some(3),
    });
    let menu = menu(&offered(), &current(keys));
    let flat = components::flatten(&menu.rows);
    let ticked: Vec<usize> = flat
        .iter()
        .enumerate()
        .filter(|(_, (row, _))| matches!(row, MenuRow::Item { checked: true, .. }))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        ticked,
        [
            at(&menu, &["MIDI", "Virtual keyboard", "Channel 3"]),
            at(&menu, &["Auto (not while playing)"]),
            at(&menu, &["Audio device", "Galaxy 32"])
        ],
        "the keyboard's channel 3, monitoring on auto, the open device"
    );
    assert_eq!(
        components::path_to(&menu.rows, ticked[0]),
        [at(&menu, &["MIDI"]), at(&menu, &["MIDI", "Virtual keyboard"])]
    );
}

/// The track's own keyboard is ticked wherever it's listed now, not the
/// one at the number it was picked at; unplugged, the menu says so and
/// ticks no other.
#[test]
fn a_track_s_midi_device_is_ticked_by_its_port_not_its_number() {
    let listening = Current {
        port: Some(launchpad()),
        ..current(Some(Input::Midi {
            device: Some(0),
            channel: Some(10),
        }))
    };
    let ticked = |offered: &Offered| {
        let menu = menu(offered, &listening);
        let flat = components::flatten(&menu.rows);
        let on: Vec<usize> = flat
            .iter()
            .enumerate()
            .filter(|(n, (row, _))| {
                matches!(row, MenuRow::Item { checked: true, .. }) && matches!(menu.choice(*n), Some(Choice::Input(..)))
            })
            .map(|(n, _)| n)
            .collect();
        (on, menu)
    };
    let (on, both) = ticked(&offered());
    assert_eq!(on, [at(&both, &["MIDI", "Launchpad", "Channel 10"])], "at number 1 now, not 0");
    let (on, alone) = ticked(&Offered {
        midi: vec![keystation()],
        ..offered()
    });
    assert_eq!(on, Vec::<usize>::new(), "no other keyboard takes its place");
    assert_eq!(
        labels(inside(&alone.rows, "MIDI")),
        [
            "All MIDI inputs ▸",
            "Launchpad: not connected",
            "Keystation 61 ▸",
            "Virtual keyboard ▸"
        ]
    );
}

#[test]
fn each_choice_sends_one_action() {
    let track = TrackId(4);
    assert_eq!(
        action(track, &Choice::Input(None, None)),
        Sent::Mixer(MixerAction::SetInput {
            id: track,
            input: None,
            port: None
        })
    );
    assert_eq!(
        action(
            track,
            &Choice::Input(
                Some(Input::Midi {
                    device: Some(mixer::VIRTUAL_KEYBOARD),
                    channel: None
                }),
                None
            )
        ),
        Sent::Mixer(MixerAction::SetInput {
            id: track,
            input: Some(Input::Midi {
                device: Some(62),
                channel: None
            }),
            port: None,
        })
    );
    assert_eq!(
        action(track, &Choice::Monitoring(Monitoring::On)),
        Sent::Mixer(MixerAction::SetMonitoring {
            id: track,
            monitoring: Monitoring::On
        })
    );
    assert_eq!(
        action(track, &Choice::Device("Galaxy 32".into())),
        Sent::InputDevice("Galaxy 32".into())
    );
}

/// The menu drawn (no platform menus here): its rows by name, the tick
/// beside the track's monitoring, the submenus shut until they're pointed at.
#[test]
fn the_menu_draws_its_rows_with_the_submenus_shut() {
    fn app() -> Element {
        use_context_provider(|| Sources {
            offered: Callback::new(|()| offered()),
            monitor: Callback::new(|_: TrackId| Some("Direct · 0.00 ms + buffers".into())),
            run: Callback::new(|_: Sent| {}),
        });
        rsx! {
            InputMenu {
                track: TrackId(1),
                input: None,
                monitoring: Monitoring::On,
                left: 10.0,
                top: 20.0,
                onchosen: |()| {},
            }
        }
    }
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("Direct · 0.00 ms + buffers"));
    for row in ["No input", "Mono", "Stereo", "MIDI", "Monitoring", "Audio device"] {
        assert!(html.contains(row), "{row} is drawn: {html}");
    }
    assert!(html.contains(r#"data-menu-submenu="MIDI""#));
    assert!(!html.contains("Virtual keyboard"), "MIDI's rows wait until it's opened");
    assert!(!html.contains("data-menu-flyout"));
}
