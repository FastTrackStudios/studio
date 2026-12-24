//! A patch made simple for a show: gate → the NAM captures (and the cab)
//! → reverb → delay → chorus, every compressor and limiter bypassed
//! (the master's too). Nothing else changes: the blocks keep their
//! settings and the gate keeps its place at the front.

use signal::{Block, BlockKind, Chain};

/// What [`simplify`] did to one patch, in words a person reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Simplified {
    /// Compressors and limiters bypassed (their ids).
    pub bypassed: Vec<String>,
    /// The NAM captures playing (block id and name).
    pub captures: Vec<(String, String)>,
    /// The blocks moved.
    pub moved: Vec<String>,
}

fn kind_of(block: &Block) -> &str {
    match &block.kind {
        BlockKind::Signal(kind) => kind.as_str(),
        _ => "",
    }
}

/// Where a block goes among the effects after the captures: reverbs, then
/// delays, then the chorus. None: it stays where it is.
fn turn(block: &Block) -> Option<u8> {
    match kind_of(block) {
        "reverb" if block.id != "spring" => Some(0),
        "delay" => Some(1),
        "modulation" if block.id == "chorus" => Some(2),
        _ => None,
    }
}

/// `chain` made simple (see the module): compressors and limiters
/// bypassed, the gate first, reverbs before delays before the chorus.
pub fn simplify(chain: &mut Chain) -> Simplified {
    let mut done = Simplified::default();
    for lane in &mut chain.lanes {
        for block in &mut lane.blocks {
            if matches!(kind_of(block), "comp" | "limiter" | "compressor" | "dynamics") && !block.bypass {
                block.bypass = true;
                done.bypassed.push(block.id.clone());
            }
            if kind_of(block) == "nam" && !block.bypass {
                done.captures.push((block.id.clone(), block.name.clone()));
            }
        }
        // Reverbs, delays and the chorus in their order, in the places
        // they had.
        let places: Vec<usize> = lane
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| turn(block).is_some())
            .map(|(at, _)| at)
            .collect();
        let mut taken: Vec<Block> = places.iter().map(|at| lane.blocks[*at].clone()).collect();
        let before: Vec<String> = taken.iter().map(|block| block.id.clone()).collect();
        taken.sort_by_key(|block| turn(block).unwrap_or(9));
        for (at, block) in places.iter().zip(taken) {
            lane.blocks[*at] = block;
        }
        let after: Vec<String> = places.iter().map(|at| lane.blocks[*at].id.clone()).collect();
        if before != after {
            done.moved
                .push(format!("{}: {} → {}", lane.name, before.join(", "), after.join(", ")));
        }
    }
    // The gate first: the first block of the first lane.
    let gate = chain
        .lanes
        .iter()
        .enumerate()
        .find_map(|(lane, each)| each.blocks.iter().position(|block| kind_of(block) == "gate").map(|at| (lane, at)));
    if let Some((lane, at)) = gate
        && (lane, at) != (0, 0)
    {
        let block = chain.lanes[lane].blocks.remove(at);
        done.moved.push(format!("{} to the front", block.id));
        chain.lanes[0].blocks.insert(0, block);
    }
    done
}

/// The longest delay still a slap, ms: a delay in ms up to it is one.
pub const SLAP_MS: f64 = 150.0;
/// Feedback at or past this runs away (or near enough to on a loud stage).
pub const RUNAWAY_FEEDBACK: f64 = 0.85;

/// What's wrong with `chain` for a show, in words: a delay, reverb or
/// chorus all wet (mix 100%: kill-dry, never by accident), feedback near
/// runaway, a compressor or limiter on, a delay in ms that isn't a slap,
/// more than one amp capture at once. Empty: fine.
#[must_use]
pub fn check(chain: &Chain) -> Vec<String> {
    let mut found = Vec::new();
    let on: Vec<&Block> = chain
        .lanes
        .iter()
        .flat_map(|lane| &lane.blocks)
        .filter(|block| !block.bypass)
        .collect();
    for block in &on {
        let param = |key: &str| block.params.get(key).copied();
        let kind = kind_of(block);
        if matches!(kind, "delay" | "reverb" | "modulation") && param("mix").is_some_and(|mix| mix >= 0.99) {
            found.push(format!("{}: mix {:.0}% (all wet)", block.id, param("mix").unwrap_or(0.0) * 100.0));
        }
        if kind == "delay" && param("feedback").is_some_and(|feedback| feedback >= RUNAWAY_FEEDBACK) {
            found.push(format!(
                "{}: feedback {:.0}% (near runaway)",
                block.id,
                param("feedback").unwrap_or(0.0) * 100.0
            ));
        }
        if kind == "delay" && param("time_sync").unwrap_or(1.0) < 0.5 && param("time_l").is_some_and(|ms| ms > SLAP_MS) {
            found.push(format!(
                "{}: {:.0} ms, not a note value (and not a slap)",
                block.id,
                param("time_l").unwrap_or(0.0)
            ));
        }
        if matches!(kind, "comp" | "limiter" | "compressor" | "dynamics") {
            found.push(format!("{}: a {kind} is on", block.id));
        }
    }
    let amps = on
        .iter()
        .filter(|block| kind_of(block) == "nam" && block.id.starts_with("amp"))
        .count();
    if amps > 1 {
        found.push(format!("{amps} amp captures at once"));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> Chain {
        serde_json::from_value(serde_json::json!({
            "name": "Crunch",
            "lanes": [
                { "name": "Main", "blocks": [
                    { "id": "precomp", "kind": { "signal": "comp" }, "name": "Pre Comp" },
                    { "id": "drive-1", "kind": { "signal": "nam" }, "name": "King of Tone" } ] },
                { "name": "Amp L", "blocks": [
                    { "id": "amp", "kind": { "signal": "nam" }, "name": "Deluxe" },
                    { "id": "cab", "kind": { "signal": "cab" }, "name": "Cab" } ] },
                { "name": "Post", "blocks": [
                    { "id": "gate", "kind": { "signal": "gate" }, "name": "Gate" },
                    { "id": "comp", "kind": { "signal": "comp" }, "name": "Post Comp" },
                    { "id": "chorus", "kind": { "signal": "modulation" }, "name": "Chorus" },
                    { "id": "delay", "kind": { "signal": "delay" }, "name": "DLY 1" },
                    { "id": "verb", "kind": { "signal": "reverb" }, "name": "VERB 1" },
                    { "id": "limit", "kind": { "signal": "limiter" }, "name": "Limit" } ] }
            ]
        }))
        .expect("a chain")
    }

    #[test]
    fn a_patch_is_gate_captures_reverb_delay_chorus_with_no_compression() {
        let mut chain = chain();
        let done = simplify(&mut chain);
        let order: Vec<Vec<(&str, bool)>> = chain
            .lanes
            .iter()
            .map(|lane| lane.blocks.iter().map(|block| (block.id.as_str(), block.bypass)).collect())
            .collect();
        assert_eq!(
            order,
            [
                vec![("gate", false), ("precomp", true), ("drive-1", false)],
                vec![("amp", false), ("cab", false)],
                vec![
                    ("comp", true),
                    ("verb", false),
                    ("delay", false),
                    ("chorus", false),
                    ("limit", true)
                ],
            ]
        );
        assert_eq!(done.bypassed, ["precomp", "comp", "limit"]);
        assert_eq!(
            done.captures.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            ["drive-1", "amp"]
        );
        assert_eq!(
            simplify(&mut chain),
            Simplified {
                captures: done.captures,
                ..Simplified::default()
            },
            "made simple twice: nothing more"
        );
        assert!(check(&chain).is_empty(), "{:?}", check(&chain));
    }

    fn block<'a>(chain: &'a mut Chain, id: &str) -> &'a mut Block {
        chain
            .lanes
            .iter_mut()
            .flat_map(|lane| lane.blocks.iter_mut())
            .find(|block| block.id == id)
            .expect("the block")
    }

    #[test]
    fn a_show_check_finds_all_wet_runaway_ms_and_compression() {
        let mut chain = chain();
        block(&mut chain, "delay")
            .params
            .extend([("mix".to_owned(), 1.0), ("feedback".to_owned(), 0.9), ("time_l".to_owned(), 400.0)]);
        let found = check(&chain);
        assert!(found.iter().any(|each| each.contains("all wet")), "{found:?}");
        assert!(found.iter().any(|each| each.contains("runaway")), "{found:?}");
        assert!(found.iter().any(|each| each.contains("not a note value")), "{found:?}");
        assert!(found.iter().any(|each| each.contains("comp is on")), "{found:?}");
        block(&mut chain, "delay").params.insert("time_l".to_owned(), 110.0);
        assert!(
            !check(&chain).iter().any(|each| each.contains("note value")),
            "a slap in ms is fine"
        );
    }
}
