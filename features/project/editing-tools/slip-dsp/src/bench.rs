//! The bench's pure parts (old `DRUMS_BENCH`, `engine-edit/src/drum_bench.rs:66`
//! and `:95` at `6985ad98f`): stage times summed up, and a plan's targets
//! read either way it says them.

/// One stage's times.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StageTimes {
    pub stage: String,
    pub runs: u32,
    pub min_ms: f64,
    pub median_ms: f64,
    pub max_ms: f64,
}

/// `times` (ms) summed up as min, median and max.
#[must_use]
pub fn summary(stage: &str, times: &[f64]) -> StageTimes {
    let mut t = times.to_vec();
    t.sort_by(f64::total_cmp);
    let r = |x: f64| (x * 10.0).round() / 10.0;
    StageTimes {
        stage: stage.to_owned(),
        runs: u32::try_from(t.len()).unwrap_or(u32::MAX),
        min_ms: r(t.first().copied().unwrap_or(0.0)),
        median_ms: r(t.get(t.len() / 2).copied().unwrap_or(0.0)),
        max_ms: r(t.last().copied().unwrap_or(0.0)),
    }
}

/// The stages as a table, one line each.
#[must_use]
pub fn table(stages: &[StageTimes]) -> String {
    let mut out = String::from("stage            runs     min ms  median ms     max ms\n");
    for s in stages {
        out.push_str(&format!(
            "{:<16} {:>4} {:>10.1} {:>10.1} {:>10.1}\n",
            s.stage, s.runs, s.min_ms, s.median_ms, s.max_ms
        ));
    }
    out
}

/// The targets a plan's answer gives: `targets` as {id: seconds}, or
/// columnar `ids` with `targets`/`to`.
#[must_use]
pub fn plan_targets(plan: &serde_json::Value) -> Option<serde_json::Map<String, serde_json::Value>> {
    if let Some(map) = plan.get("targets").and_then(serde_json::Value::as_object) {
        return Some(map.clone());
    }
    let ids = plan.get("ids")?.as_array()?;
    let to = plan.get("targets").or_else(|| plan.get("to"))?.as_array()?;
    Some(
        ids.iter()
            .zip(to)
            .filter_map(|(id, t)| Some((id.as_str()?.to_owned(), serde_json::json!(t.as_f64()?))))
            .collect(),
    )
}
