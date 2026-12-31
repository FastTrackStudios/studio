//! One person's edits, each read back exactly as made however the parts are
//! kept, and how few of them an edit takes.

use comping::{Choice, Comp, CompId, Comping, CompingAction, Edge, Lane};
use item::StretchMarker;

use super::*;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn at(&mut self) -> f64 {
        self.below(64) as f64 / 4.0
    }
}

/// A record in a document, its values written as the document's are.
fn record(name: &str, value: &LoroValue) -> (LoroDoc, LoroMap) {
    let doc = LoroDoc::new();
    doc.set_peer_id(7).unwrap();
    let map = doc.get_map("records").insert_container("1", LoroMap::new()).unwrap();
    map.insert(name, value.clone()).unwrap();
    doc.commit();
    (doc, map)
}

/// How many parts of `name` the document holds, laid on what ground there is.
fn parts_of(map: &LoroMap, name: &str) -> usize {
    Stored::of(map, name).laid.keys().filter(|key| key.contains('/')).count()
}

fn comped() -> Comping {
    let lanes = (1..=4).map(|id| Lane::new(LaneId(id), id.to_string()));
    let mut comp = Comp::new(CompId(1), "Comp");
    comp.areas = vec![Area::new(0.0, 16.0, LaneId(1))];
    Comping::from_parts(lanes, None, [comp], Some(Choice::Comp(CompId(1))))
}

#[test]
fn every_edit_of_a_comp_reads_back_as_it_was_made() {
    for seed in 1..=20_u64 {
        let mut random = Random(seed * 0x9E37_79B9);
        let mut comping = comped();
        let stored = |comping: &Comping| fields_of(comping);
        let (doc, map) = record("comps", &stored(&comping)["comps"]);
        map.insert("lanes", stored(&comping)["lanes"].clone()).unwrap();
        for turn in 0..300 {
            let comp = CompId(1 + random.below(2) as u64);
            let index = random.below(6) as u32;
            let action = match random.below(14) {
                0..=4 => {
                    let from = random.at();
                    let fade = random.below(3) as f64 * 0.01;
                    let area = Area {
                        fade_in: fade,
                        fade_out: fade,
                        ..Area::new(from, from + 0.25 + random.at() / 4.0, LaneId(1 + random.below(4) as u64))
                    };
                    CompingAction::AddCompArea { comp, area }
                }
                5 | 6 => CompingAction::MoveCompAreaEdge {
                    comp,
                    index,
                    edge: if random.below(2) == 0 { Edge::Start } else { Edge::End },
                    to: random.at(),
                },
                7 => CompingAction::SplitCompArea {
                    comp,
                    index,
                    at: random.at(),
                },
                8 => CompingAction::JoinCompAreas { comp, index },
                9 => CompingAction::RemoveCompArea { comp, index },
                10 => CompingAction::SwapCompArea { comp, index, back: false },
                11 => CompingAction::SetCompAreaFades {
                    comp,
                    index,
                    fade_in: 0.02,
                    fade_out: 0.0,
                },
                12 => CompingAction::CreateComp {
                    id: comp,
                    name: "Other".into(),
                },
                _ => CompingAction::RenameLane {
                    id: LaneId(1 + random.below(4) as u64),
                    name: format!("Lane {turn}"),
                },
            };
            let Ok(next) = comping.apply(&action) else { continue };
            let (was, is) = (stored(&comping), stored(&next));
            for name in ["comps", "lanes"] {
                if was[name] != is[name] {
                    write(&map, name, &is[name]).unwrap();
                }
                assert_eq!(read(&map, name).as_ref(), Some(&is[name]), "seed {seed}, turn {turn}: {action:?}");
            }
            // What a Studio from before reads.
            assert_eq!(map.get("comps").unwrap().get_deep_value(), is["comps"]);
            let whole: Comping = read_record(&map.get_deep_value()).expect("a comping");
            assert_eq!((whole.comps(), whole.lanes()), (next.comps(), next.lanes()));
            doc.commit();
            comping = next;
        }
    }
}

#[test]
fn a_swipe_and_a_seam_dragged_are_a_part_each() {
    let mut comping = comped();
    let (_doc, map) = record("comps", &fields_of(&comping)["comps"]);
    let mut run = |action: CompingAction| {
        comping = comping.apply(&action).unwrap();
        write(&map, "comps", &fields_of(&comping)["comps"]).unwrap();
        parts_of(&map, "comps")
    };
    let comp = CompId(1);
    let swipe = |from, to, lane| CompingAction::AddCompArea {
        comp,
        area: Area {
            fade_in: 0.01,
            fade_out: 0.01,
            ..Area::new(from, to, LaneId(lane))
        },
    };
    assert_eq!(run(swipe(2.0, 4.0, 2)), 1);
    for to in [4.5, 5.0, 5.5] {
        let edge = Edge::End;
        assert_eq!(
            run(CompingAction::MoveCompAreaEdge { comp, index: 1, edge, to }),
            1,
            "its seam dragged to {to}"
        );
    }
    assert_eq!(run(swipe(8.0, 9.0, 3)), 2);
}

fn markers(at: &[(f64, f64)]) -> LoroValue {
    let markers: Vec<StretchMarker> = at.iter().map(|(position, source)| StretchMarker::new(*position, *source)).collect();
    json(&markers)
}

#[test]
fn a_marker_moved_is_the_same_one_and_very_many_are_one_value() {
    let few: Vec<(f64, f64)> = (0..6).map(|n| (f64::from(n), f64::from(n))).collect();
    let (_doc, map) = record("stretch_markers", &markers(&few));
    let mut moved = few.clone();
    moved[3].0 = 3.25;
    write(&map, "stretch_markers", &markers(&moved)).unwrap();
    let stored = Stored::of(&map, "stretch_markers");
    let laid: Vec<&String> = stored.laid.keys().filter(|key| key.contains('/')).collect();
    assert!(matches!(&laid[..], [one] if one.ends_with("/p00003")), "{laid:?}");
    assert_eq!(read(&map, "stretch_markers"), Some(markers(&moved)));

    let many: Vec<(f64, f64)> = (0..400).map(|n| (f64::from(n) * 0.1, f64::from(n) * 0.11)).collect();
    write(&map, "stretch_markers", &markers(&many)).unwrap();
    assert!(map.get("stretch_markers.of").is_none(), "one whole value");
    assert_eq!(read(&map, "stretch_markers"), Some(markers(&many)));
}

/// A Studio from before writes the value whole and knows nothing of the
/// parts: what it wrote is what's there, and the next change is laid on it.
#[test]
fn what_an_older_studio_writes_is_what_counts() {
    let (doc, map) = record("stretch_markers", &markers(&[(1.0, 1.0), (2.0, 2.0)]));
    write(&map, "stretch_markers", &markers(&[(1.0, 1.0), (2.5, 2.0)])).unwrap();
    for older in [&[(1.5, 1.0), (2.5, 2.0)][..], &[(1.0, 1.0), (2.0, 2.0)], &[]] {
        map.insert("stretch_markers", markers(older)).unwrap();
        doc.commit();
        assert_eq!(read(&map, "stretch_markers"), Some(markers(older)));
        let mut next = older.to_vec();
        next.push((9.0, 9.0));
        write(&map, "stretch_markers", &markers(&next)).unwrap();
        assert_eq!(read(&map, "stretch_markers"), Some(markers(&next)), "on {older:?}");
        assert!(map.get("stretch_markers.of").is_some());
    }
}
