//! A made-up rig and show for the tree (no real venue, show or fixture
//! file): eight four-channel pars in a row upstage and two moving heads
//! downstage, a cue list of five cues, and a "Lights" track whose lighting
//! item plays them over the golden multitrack's sixteen seconds (32 beats
//! at 120): a blue wash, red, amber and blue again on the pars; the heads
//! sweeping one way and back (the amber cue chases); the heads coloured
//! from the palette. The show carries a little of the
//! default profile (`lighting-data`): its `chase` and five named colours,
//! the venue binding the profile's Wash to the pars.

use fixture::{Attribute, ChanId, ChannelMap, ColorChannel, Fixture, FixtureAction, FixtureType, Movement};
use item::{ItemAction, ItemId};
use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem};
use palette::Target;
use patch::{DmxAddress, Group, PatchAction, Placement, Quat, Vec3};
use project::{ProjectAction, ProjectState};
use show::{Appearance, Cue, CueId, CueListId, CueValue, ShowAction};
use track::{Track, TrackAction, TrackId};

/// The pars' fixture numbers, left to right.
pub const PARS: std::ops::RangeInclusive<ChanId> = 1..=8;
/// The moving heads', left and right.
pub const HEADS: [ChanId; 2] = [9, 10];
/// The show's one cue list.
pub const LIST: CueListId = CueListId(1);

/// A four-channel par: level, red, green, blue.
pub fn par() -> FixtureType {
    let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
    FixtureType {
        manufacturer: "Studio".into(),
        model: "Par".into(),
        ..FixtureType::new(
            "Studio Par",
            "4ch",
            ChannelMap::new(
                4,
                vec![
                    (0, Attribute::Dimmer),
                    colour(1, ColorChannel::Red),
                    colour(2, ColorChannel::Green),
                    colour(3, ColorChannel::Blue),
                ],
            ),
        )
    }
}

/// A six-channel moving head: pan, tilt, level, red, green, blue (540° of
/// pan, 270° of tilt).
pub fn head() -> FixtureType {
    let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
    FixtureType {
        manufacturer: "Studio".into(),
        model: "Spot".into(),
        movement: Some(Movement {
            pan_deg: 540.0,
            tilt_deg: 270.0,
        }),
        ..FixtureType::new(
            "Studio Spot",
            "6ch",
            ChannelMap::new(
                6,
                vec![
                    (0, Attribute::Pan),
                    (1, Attribute::Tilt),
                    (2, Attribute::Dimmer),
                    colour(3, ColorChannel::Red),
                    colour(4, ColorChannel::Green),
                    colour(5, ColorChannel::Blue),
                ],
            ),
        )
    }
}

/// Where a fixture hangs: `x` metres across (stage left negative), `y`
/// metres downstage of the upstage truss.
fn at(x: f64, y: f64) -> Placement {
    Placement {
        position: Vec3 { x, y, z: 5.0 },
        orientation: Quat {
            w: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    }
}

/// The rig: its types, every fixture addressed and hung, and two groups.
fn rig() -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = vec![
        FixtureAction::AddType { fixture_type: par() }.into(),
        FixtureAction::AddType { fixture_type: head() }.into(),
    ];
    for (n, chan) in PARS.enumerate() {
        let fixture = Fixture {
            chan,
            fixture_type: "Studio Par".into(),
            mode: "4ch".into(),
            name: format!("Par {chan}"),
        };
        let address = DmxAddress {
            universe: 1,
            start_channel: 1 + 4 * n as u16,
        };
        actions.push(
            PatchAction::AddFixture {
                fixture,
                address: Some(address),
                force: false,
            }
            .into(),
        );
        actions.push(
            PatchAction::SetPlacement {
                chan,
                placement: Some(at(-3.5 + n as f64, 0.0)),
            }
            .into(),
        );
    }
    for (n, chan) in HEADS.into_iter().enumerate() {
        let fixture = Fixture {
            chan,
            fixture_type: "Studio Spot".into(),
            mode: "6ch".into(),
            name: format!("Spot {}", n + 1),
        };
        let address = DmxAddress {
            universe: 1,
            start_channel: 33 + 6 * n as u16,
        };
        actions.push(
            PatchAction::AddFixture {
                fixture,
                address: Some(address),
                force: false,
            }
            .into(),
        );
        actions.push(
            PatchAction::SetPlacement {
                chan,
                placement: Some(at(if n == 0 { -2.0 } else { 2.0 }, 3.0)),
            }
            .into(),
        );
    }
    actions.push(
        PatchAction::AddFixtureGroup {
            group: Group {
                name: "Pars".into(),
                chans: PARS.collect(),
            },
        }
        .into(),
    );
    actions.push(
        PatchAction::AddFixtureGroup {
            group: Group {
                name: "Heads".into(),
                chans: HEADS.to_vec(),
            },
        }
        .into(),
    );
    actions
}

/// `values` on every fixture in `chans`.
fn on(chans: impl IntoIterator<Item = ChanId> + Clone, values: &[(Attribute, f32)]) -> Vec<CueValue> {
    chans
        .into_iter()
        .flat_map(|chan| {
            values.iter().map(move |(attr, value)| CueValue {
                chan,
                attr: attr.clone(),
                value: *value,
            })
        })
        .collect()
}

/// A cue: its name, its colour in the list, its values.
fn cue(id: u64, name: &str, colour: &str, values: Vec<CueValue>) -> Cue {
    Cue {
        appearance: Some(Appearance {
            color: colour.into(),
            label: None,
        }),
        values,
        ..Cue::new(CueId(id), name)
    }
}

/// The colour attributes for red, green and blue levels.
fn rgb(r: f32, g: f32, b: f32) -> [(Attribute, f32); 4] {
    let c = |channel| Attribute::ColorAdd { channel };
    [
        (Attribute::Dimmer, 1.0),
        (c(ColorChannel::Red), r),
        (c(ColorChannel::Green), g),
        (c(ColorChannel::Blue), b),
    ]
}

/// The show's cues: three colours on the pars, two positions for the heads.
pub fn cues() -> Vec<Cue> {
    let heads = |pan: f32, tilt: f32| {
        let mut values = rgb(1.0, 1.0, 0.9).to_vec();
        values.extend([(Attribute::Pan, pan), (Attribute::Tilt, tilt)]);
        on(HEADS, &values)
    };
    vec![
        cue(1, "Blue wash", "#2f6fff", on(PARS, &rgb(0.1, 0.3, 1.0))),
        cue(2, "Red", "#ff3030", on(PARS, &rgb(1.0, 0.05, 0.05))),
        Cue {
            parts: vec![show::effect_part("chase")],
            ..cue(3, "Amber", "#ffb030", on(PARS, &rgb(1.0, 0.55, 0.0)))
        },
        cue(4, "Sweep left", "#e0e0ff", heads(-90.0, 40.0)),
        cue(5, "Sweep right", "#c0d0ff", heads(90.0, 70.0)),
    ]
}

/// The show: one cue list, "Song", of [`cues`].
fn show() -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = vec![
        ShowAction::AddList {
            list: LIST,
            name: "Song".into(),
        }
        .into(),
    ];
    for (index, cue) in cues().into_iter().enumerate() {
        actions.push(ShowAction::AddCue { list: LIST, index, cue }.into());
    }
    actions
}

/// The lanes of the "Lights" item: the pars and the heads.
pub const PAR_LANE: LaneId = LaneId(1);
pub const HEAD_LANE: LaneId = LaneId(2);
/// An empty lane over the pars, for cues placed while the show plays.
pub const HIT_LANE: LaneId = LaneId(3);
/// A palette colour on the heads.
pub const COLOUR_LANE: LaneId = LaneId(4);

/// The palette colours the show carries, from the default profile.
pub const COLOURS: [&str; 5] = ["Red", "Amber", "Sky", "Blue", "Magenta"];

/// The show's library: the default profile's `chase` and [`COLOURS`].
pub fn library() -> show::Library {
    let profile: serde_json::Value = serde_json::from_str(lighting_data::IGNITION_PROFILE).expect("the default profile reads");
    let chase = profile["effects"]["chase"].to_string();
    let colours = profile["colors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|colour| COLOURS.contains(&colour["name"].as_str().unwrap_or_default()))
        .map(|colour| show::Json(colour.to_string()))
        .collect();
    show::Library {
        name: "Studio".into(),
        effects: [("chase".to_owned(), show::Json(chase))].into(),
        colours,
        ..show::Library::default()
    }
}

/// The "Lights" item's timeline: on the pars a blue wash (fading in),
/// red, amber and the blue again (fading out), eight beats each; on the
/// heads a sweep left for sixteen beats and back; Hits, over the pars,
/// empty (for cues placed as it plays).
pub fn lights() -> LightingItem {
    let mut item = LightingItem {
        lanes: vec![
            Lane {
                target: Some(Target::Group("Pars".into())),
                ..Lane::new(PAR_LANE, "Pars")
            },
            Lane {
                target: Some(Target::Group("Heads".into())),
                ..Lane::new(HEAD_LANE, "Heads")
            },
            Lane {
                target: Some(Target::Group("Pars".into())),
                ..Lane::new(HIT_LANE, "Hits")
            },
            Lane {
                target: Some(Target::Group("Heads".into())),
                ..Lane::new(COLOUR_LANE, "Colour")
            },
        ],
        clips: std::collections::BTreeMap::new(),
    };
    let cue = |id| ClipContent::Cue {
        list: LIST,
        cue: CueId(id),
    };
    let clips = [
        Clip {
            fade_in: 1.0,
            ..Clip::new(ClipId(1), PAR_LANE, 0.0, 8.0, cue(1))
        },
        Clip {
            fade_in: 0.5,
            ..Clip::new(ClipId(2), PAR_LANE, 8.0, 8.0, cue(2))
        },
        Clip {
            fade_in: 0.5,
            ..Clip::new(ClipId(3), PAR_LANE, 16.0, 8.0, cue(3))
        },
        Clip {
            fade_out: 2.0,
            ..Clip::new(ClipId(4), PAR_LANE, 24.0, 8.0, cue(1))
        },
        Clip {
            fade_in: 2.0,
            ..Clip::new(ClipId(5), HEAD_LANE, 0.0, 16.0, cue(4))
        },
        Clip {
            fade_in: 4.0,
            ..Clip::new(ClipId(6), HEAD_LANE, 16.0, 16.0, cue(5))
        },
        Clip::new(
            ClipId(7),
            COLOUR_LANE,
            0.0,
            32.0,
            ClipContent::Preset {
                kind: lighting_item::PresetKind::Colour,
                name: "Sky".into(),
                palettes: lighting_item::Palettes::default(),
            },
        ),
    ];
    for clip in clips {
        item = item.apply(&Edit::AddClip { clip }).expect("the made-up show's clips fit");
    }
    item
}

/// `project` with the rig, the show, and a "Lights" track at the bottom
/// holding [`lights`] from 0 for `seconds`.
pub fn lit(project: &ProjectState, seconds: f64) -> Vec<ProjectAction> {
    let next = |used: &mut u64| {
        *used += 1;
        *used
    };
    let mut used = project
        .tracks
        .all()
        .iter()
        .map(|track| track.id.0)
        .chain(project.items.all().iter().map(|item| item.id.0))
        .max()
        .unwrap_or(0);
    let track = TrackId(next(&mut used));
    let item = ItemId(next(&mut used));
    let mut actions = rig();
    actions.extend(show());
    actions.push(ShowAction::SetLibrary { library: library() }.into());
    actions.push(
        PatchAction::SetBindings {
            bindings: patch::Bindings {
                roles: [("Wash".to_owned(), patch::Selection::Group("Pars".into()))].into(),
                ..patch::Bindings::default()
            },
        }
        .into(),
    );
    actions.push(
        TrackAction::AddTrack {
            track: Track::new(track, "Lights"),
        }
        .into(),
    );
    actions.push(
        ItemAction::AddItem {
            item: lights().item(item, track, 0.0, seconds),
        }
        .into(),
    );
    actions
}

/// The lighting item in `project` (the first), its id.
pub fn lights_item(project: &ProjectState) -> Option<ItemId> {
    project
        .items
        .all()
        .iter()
        .find(|item| item.kind == lighting_item::KIND)
        .map(|item| item.id)
}
