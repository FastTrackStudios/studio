//! The rows with plain values from the golden session (and a small
//! project with every kind of owner), every gesture as the actions it
//! sends, and the bay drawn and pressed with no screen.

use std::{cell::RefCell, rc::Rc};

use actions::Action;
use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use headless_window::Headless;
use plugin_host::{Descriptor, PluginId};
use project::{ProjectAction, ProjectState};
use signal::{Block, BlockKind, ChainAction, MAIN};
use timeline::{Pick, TimelineAction};
use track::{Track, TrackAction, TrackId};

use super::*;

const VOX: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);

fn golden() -> ProjectState {
    (*golden_session::project()).clone()
}

fn block(id: &str, processor: &str, name: &str) -> Block {
    let processor = PluginId::parse(processor).expect("an id");
    Block::new(id, BlockKind::from_processor(&processor, name))
}

fn add(owner: Owner, block: Block) -> ProjectAction {
    EffectsAction {
        owner,
        action: ChainAction::AddBlock {
            layer: MAIN.into(),
            block,
            at: None,
        },
    }
    .into()
}

/// Two tracks: the vocal with a VST3 compressor and an EQ, its input with
/// a gate; the bass with the same compressor bypassed; the master with a
/// CLAP limiter.
fn small() -> ProjectState {
    let mut bypassed = block("4", "vst3:comp", "Pro-C 2");
    bypassed.bypass = true;
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(VOX, "Vox"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(BASS, "Bass"),
        }
        .into(),
        mixer::MixerAction::SetColor {
            id: VOX,
            color: Some(0x33_66_99),
        }
        .into(),
        add(Owner::Track(VOX), block("1", "vst3:comp", "Pro-C 2")),
        add(Owner::Track(VOX), block("2", "fts:eq", "")),
        add(Owner::Input(VOX), block("3", "fts:gate", "")),
        add(Owner::Track(BASS), bypassed),
        add(Owner::Master, block("5", "clap:limit", "Limiter No6")),
    ];
    ProjectState::default().apply_all(&actions).expect("the project builds")
}

fn installed() -> Vec<Descriptor> {
    let plugin = |id: &str, name: &str, vendor: &str| Descriptor {
        id: PluginId::parse(id).expect("an id"),
        name: name.into(),
        vendor: vendor.into(),
        version: String::new(),
        instrument: false,
        ports: plugin_host::Ports::default(),
        path: None,
        host_extensions: Vec::new(),
    };
    vec![
        plugin("clap:ott", "OTT", "Xfer"),
        plugin("vst3:comp2", "Compressor", "Acme"),
        plugin("vst3:comp", "Pro-C 2", "FabFilter"),
    ]
}

#[test]
fn every_effect_is_a_row_saying_where_it_is_and_what_it_is() {
    let rows = rows(&small());
    let said: Vec<(&str, usize, &str, Kind, bool)> = rows
        .iter()
        .map(|row| (row.place.as_str(), row.slot, row.name.as_str(), row.kind, row.bypassed))
        .collect();
    assert_eq!(
        said,
        [
            ("Vox", 1, "Pro-C 2", Kind::Vst3, false),
            ("Vox", 2, "EQ", Kind::BuiltIn, false),
            ("Bass", 1, "Pro-C 2", Kind::Vst3, true),
            ("Vox · input", 1, "Gate", Kind::BuiltIn, false),
            ("Master", 1, "Limiter No6", Kind::Clap, false),
        ]
    );
    assert_eq!(rows[0].colour, Some(0x33_66_99));
    assert_eq!(rows[3].track, Some(VOX), "an input's effect is on its track");
    assert_eq!(rows[4].track, None);
}

#[test]
fn the_golden_sessions_instruments_are_one_plug_in_with_an_instance_on_each_track() {
    let project = golden();
    let rows = rows(&project);
    let blocks: usize = project
        .effects
        .chains()
        .iter()
        .map(|owned| owned.chain.lanes.iter().map(|lane| lane.blocks.len()).sum::<usize>())
        .sum();
    assert_eq!(rows.len(), blocks, "a row for every block");
    assert!(!rows.is_empty());
    let groups = groups(&rows);
    let synth = groups.iter().find(|group| group.plugin == "synth").expect("the song's synths");
    assert_eq!(synth.kind, Kind::BuiltIn);
    assert!(synth.rows.len() > 1, "one heading, an instance on each track");
    assert!(
        synth
            .rows
            .iter()
            .all(|row| row.track.is_some() && project.tracks.get(row.track.unwrap()).is_some_and(|track| track.name == row.place))
    );
}

#[test]
fn effects_group_by_plug_in_named_in_order() {
    let groups = groups(&rows(&small()));
    let names: Vec<(&str, usize)> = groups.iter().map(|group| (group.plugin.as_str(), group.rows.len())).collect();
    assert_eq!(names, [("EQ", 1), ("Gate", 1), ("Limiter No6", 1), ("Pro-C 2", 2)]);
    assert!(!groups[3].all_bypassed() && groups[3].rows[1].bypassed);
}

/// A song from elsewhere holds a plug-in's id and the name its host listed:
/// the bay says the plug-in's name, never the id.
#[test]
fn a_plug_in_known_by_its_id_is_called_what_its_host_listed() {
    let listed = |id: &str, name: &str| {
        let mut listed = block(id, "clap:com.maker.comp.3", "");
        listed.name = name.into();
        listed
    };
    let song = small()
        .apply_all(&[
            add(Owner::Track(BASS), listed("6", "Squash")),
            add(Owner::Track(BASS), listed("7", "CLAP: Comp 3 (Maker)")),
        ])
        .expect("both added");
    let group = groups(&rows(&song))
        .into_iter()
        .find(|group| group.processor == "clap:com.maker.comp.3");
    let group = group.expect("theirs");
    assert_eq!(group.plugin, "Comp 3");
    let names: Vec<&str> = group.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["Squash", "Comp 3"], "a name somebody gave stays");
}

#[test]
fn a_filter_keeps_names_places_and_kinds() {
    let rows = rows(&small());
    assert_eq!(filtered(&rows, "bass", None).len(), 1);
    assert_eq!(filtered(&rows, "PRO-C", None).len(), 2);
    assert_eq!(filtered(&rows, "", Some(Kind::BuiltIn)).len(), 2);
    assert_eq!(filtered(&rows, "vox", Some(Kind::Vst3)).len(), 1);
}

#[test]
fn bypass_switches_each_instance_its_way_and_leaves_the_rest() {
    let rows = rows(&small());
    let comp: Vec<FxRow> = rows.iter().filter(|row| row.processor == "vst3:comp").cloned().collect();
    let off = bypass(&comp, true);
    assert_eq!(
        off,
        vec![Action::from(EffectsAction {
            owner: Owner::Track(VOX),
            action: ChainAction::BypassBlock {
                layer: MAIN.into(),
                block: "1".into(),
                bypass: true
            }
        })],
        "the bass's is off already"
    );
    assert_eq!(bypass(&comp, false).len(), 1, "only the bass's to turn on");
}

#[test]
fn remove_and_replace_send_the_chains_own_actions_and_apply() {
    let project = small();
    let rows = rows(&project);
    let comp: Vec<FxRow> = rows.iter().filter(|row| row.processor == "vst3:comp").cloned().collect();
    let with = installed().into_iter().find(|plugin| plugin.name == "OTT").expect("OTT");
    let replaced = replace(&comp, &with);
    assert_eq!(replaced.len(), 2);
    let after = project
        .apply_all(&replaced.iter().filter_map(Action::project).collect::<Vec<_>>())
        .expect("applies");
    let now = groups(&super::rows(&after));
    let ott = now.iter().find(|group| group.plugin == "OTT").expect("replaced");
    assert_eq!(ott.rows.len(), 2);
    assert!(ott.rows[1].bypassed, "a replaced effect keeps its bypass");
    assert!(replace(&comp, &installed()[2]).is_empty(), "already running it: nothing");

    let gone = remove(&comp);
    let after = project
        .apply_all(&gone.iter().filter_map(Action::project).collect::<Vec<_>>())
        .expect("applies");
    assert_eq!(super::rows(&after).len(), 3);
}

#[test]
fn a_press_picks_the_effects_track_and_the_masters_picks_nothing() {
    let rows = rows(&small());
    assert_eq!(
        focus(&rows[3]),
        Some(Action::from(TimelineAction::SelectTracks {
            tracks: vec![VOX],
            how: Pick::Only
        }))
    );
    assert_eq!(focus(&rows[4]), None);
}

#[test]
fn replacements_are_the_installed_plug_ins_by_name_matching_the_search() {
    let names = |text: &str| {
        replacements(&installed(), text)
            .into_iter()
            .map(|plugin| plugin.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["Compressor", "OTT", "Pro-C 2"]);
    assert_eq!(names("fab"), ["Pro-C 2"], "by vendor too");
}

#[derive(Clone, Default)]
struct Sent(Rc<RefCell<Vec<Vec<Action>>>>, Rc<RefCell<Vec<TrackId>>>);

impl PartialEq for Sent {
    fn eq(&self, other: &Sent) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Props, Clone, PartialEq)]
struct BenchProps {
    project: ProjectState,
    sent: Sent,
}

#[allow(non_snake_case)]
fn Bench(props: BenchProps) -> Element {
    let (sent, opened) = (props.sent.0.clone(), props.sent.1.clone());
    rsx! {
        div { style: "width:1000px; height:700px; display:flex;",
            FxBay {
                project: props.project.clone(),
                installed: installed(),
                execute: move |actions: Vec<Action>| sent.borrow_mut().push(actions),
                on_open: move |track: TrackId| opened.borrow_mut().push(track),
            }
        }
    }
}

fn mounted(project: ProjectState) -> (Headless, Sent) {
    let sent = Sent::default();
    let vdom = VirtualDom::new_with_props(
        Bench,
        BenchProps {
            project,
            sent: sent.clone(),
        },
    );
    let mut window = Headless::new(vdom, (1000, 700), 0.0);
    window.settle(0.0);
    (window, sent)
}

#[test]
fn the_bay_draws_the_golden_sessions_effects_and_a_row_opens_its_track() {
    let project = golden();
    let first = rows(&project).into_iter().next().expect("an effect");
    let (mut window, sent) = mounted(project);
    let tree = window.tree().snapshot();
    assert!(
        tree.contains("effects ·") && tree.contains("synth") && tree.contains("Built-in"),
        "{tree}"
    );
    let row = window
        .middle(&format!("[data-fx-row={}]", first.block))
        .expect("the first effect's row");
    window.down(row, 10.0);
    window.up(row, 20.0);
    let track = first.track.expect("on a track");
    assert_eq!(
        *sent.0.borrow(),
        vec![vec![Action::from(TimelineAction::SelectTracks {
            tracks: vec![track],
            how: Pick::Only
        })]]
    );
    assert_eq!(*sent.1.borrow(), vec![track], "and the window is asked to show its chain");
}

#[test]
fn a_rows_switch_bypasses_it_and_a_groups_replace_puts_the_picked_plug_in_in() {
    let (mut window, sent) = mounted(small());
    let power = window.middle("[data-fx-bypass=\"2\"]").expect("the eq's switch");
    window.down(power, 10.0);
    window.up(power, 20.0);
    assert_eq!(
        sent.0.borrow().last().cloned(),
        Some(vec![Action::from(EffectsAction {
            owner: Owner::Track(VOX),
            action: ChainAction::BypassBlock {
                layer: MAIN.into(),
                block: "2".into(),
                bypass: true
            }
        })])
    );
    assert!(sent.1.borrow().is_empty(), "the switch isn't a press on the row");

    let replace_button = window
        .middle("[data-fx-group=\"vst3:comp\"] [data-fx-group-replace]")
        .expect("Pro-C's Replace");
    window.down(replace_button, 600.0);
    window.up(replace_button, 610.0);
    let ott = window.middle("[data-fx-replacement=\"clap:ott\"]").expect("OTT offered");
    window.down(ott, 1200.0);
    window.up(ott, 1210.0);
    let last = sent.0.borrow().last().cloned().expect("sent");
    assert_eq!(last.len(), 2, "both instances, one call");
    assert!(last.iter().all(|action| matches!(
        action,
        Action::Effects(EffectsAction {
            action: ChainAction::ReplaceBlock { .. },
            ..
        })
    )));
}

#[test]
fn removing_a_group_asks_once_more_first() {
    let (mut window, sent) = mounted(small());
    let remove_button = window
        .middle("[data-fx-group=\"vst3:comp\"] [data-fx-group-remove]")
        .expect("Pro-C's Remove all");
    window.down(remove_button, 10.0);
    window.up(remove_button, 20.0);
    assert!(sent.0.borrow().is_empty(), "the first press only asks");
    assert!(window.tree().snapshot().contains("Remove 2?"));
    window.down(remove_button, 600.0);
    window.up(remove_button, 610.0);
    assert_eq!(sent.0.borrow().len(), 1);
    assert_eq!(sent.0.borrow()[0].len(), 2);
}
