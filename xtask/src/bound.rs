//! The plan's one hard number for the graph: an implementation is used by
//! assemblies only, so editing one recompiles itself, an assembly and the
//! apps on that assembly, and no more than [`IMPLEMENTATION_LIMIT`] crates.
//!
//! The shared `layout` check catches an implementation used by the wrong
//! kind of crate, and a count that grew since it was recorded. This catches
//! a count that's too high even when it was recorded on purpose: too many
//! apps on one assembly, or an assembly built on another.

use std::collections::{BTreeMap, BTreeSet};

use layout::{Crate, Kind};

/// From the plan's step 0: "CI fails on an implementation that recompiles
/// more than three crates".
pub const IMPLEMENTATION_LIMIT: usize = 3;

/// Every implementation that recompiles more than the limit, as a sentence
/// naming what it recompiles. Empty when none does.
pub fn over_limit(crates: &[Crate], rebuilds: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    crates
        .iter()
        .filter(|c| c.kind == Some(Kind::Impl))
        .filter_map(|c| {
            let recompiles = rebuilds.get(&c.name)?;
            (recompiles.len() > IMPLEMENTATION_LIMIT).then(|| {
                let names: Vec<&str> = recompiles.iter().map(String::as_str).collect();
                format!(
                    "{}: an implementation, and editing it recompiles {} crates, more than {IMPLEMENTATION_LIMIT}: {}. \
                     Only an assembly may depend on it, with few apps on that assembly",
                    c.name,
                    recompiles.len(),
                    names.join(", ")
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn krate(name: &str, kind: Kind, deps: &[&str]) -> Crate {
        Crate {
            name: name.into(),
            kind: Some(kind),
            workspace_deps: deps.iter().map(|d| (d.to_string(), false)).collect(),
            ..Crate::default()
        }
    }

    fn problems(crates: &[Crate]) -> Vec<String> {
        over_limit(crates, &layout::rebuilds(crates))
    }

    fn engine() -> Vec<Crate> {
        vec![
            krate("time", Kind::Contract, &[]),
            krate("system-clock", Kind::Impl, &["time"]),
            krate("studio-engine", Kind::Assembly, &["time", "system-clock"]),
            krate("engine", Kind::App, &["studio-engine", "time"]),
        ]
    }

    #[test]
    fn an_implementation_under_one_assembly_and_its_app_passes() {
        assert_eq!(problems(&engine()), Vec::<String>::new());
    }

    #[test]
    fn three_crates_is_the_most_an_implementation_may_recompile() {
        let mut crates = engine();
        crates.push(krate("studio-mcp", Kind::App, &["studio-engine"]));
        assert_eq!(problems(&crates), Vec::<String>::new(), "itself aside: the assembly and two apps");

        crates.push(krate("stage-viz", Kind::App, &["studio-engine"]));
        assert_eq!(
            problems(&crates),
            [
                "system-clock: an implementation, and editing it recompiles 4 crates, more than 3: engine, stage-viz, studio-engine, studio-mcp. \
              Only an assembly may depend on it, with few apps on that assembly"
            ]
        );
    }

    #[test]
    fn only_implementations_are_bounded() {
        // A contract is wide by nature; the recorded budget watches it instead.
        let mut crates = engine();
        crates.extend(["a", "b", "c", "d"].map(|app| krate(app, Kind::App, &["time"])));
        assert_eq!(problems(&crates).len(), 0);
    }
}
