//! What the live renderer spends its frame on, and what it declines to.
//!
//! Every spill light *could* cast a shadow map and carve a volumetric
//! shaft, and on a rig of seventy fixtures that is seventy shadow passes
//! and a fog raymarch that samples seventy shadow maps at every step of
//! every pixel — the frame the studio measured at two and a half per
//! second. The picture does not need it: a par's cone in the haze reads
//! the same with or without a person's shadow cut out of it, and it is
//! the nine moving heads whose hard shafts are what shadows are *for*.
//!
//! So the shadow budget is a count, spent on the brightest per-direction
//! fixtures first — see `r[viz.performance-budget]`. The fog itself has
//! no budget any more: every emitter is a volumetric light, and at the
//! haze camera's size the whole rig fits the frame — see
//! `r[viz.haze-is-volumetric]`.

/// How many spill lights may carry a shadow map.
///
/// Bevy renders one shadow view per shadowed spot per frame, and the fog
/// pass samples that map at every raymarch step: both costs scale with this
/// number and nothing else in the rig. Twelve covers every moving head at
/// Norco (nine) and Riverside with room for a couple of profile spots.
pub const SHADOW_BUDGET: usize = 12;

/// `SHADOW_BUDGET`, or `IGNITION_SHADOW_BUDGET`'s say — the same dial
/// for comparing on a given GPU.
#[must_use]
pub fn shadow_budget_setting() -> usize {
    std::env::var("IGNITION_SHADOW_BUDGET")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(SHADOW_BUDGET)
}

/// Which of `candidates` get a shadow map: the `budget` brightest by
/// peak candela among those that cut a shaft *and move*. Returns one
/// flag per candidate, in order.
///
/// A shadow map is for the silhouette a shaft cuts out of a person on
/// its way past, and that silhouette is only ever seen moving: a
/// mover's beam sweeping across the band. A fixed wash — a par, a
/// SlimPAR on a truss — lands where it always lands, and the pool it
/// makes reads the same with or without a shadow cut out of it. Four
/// SlimPAR shadow views were a fifth of the frame at Norco for that
/// nothing. So a fixture that cannot pan never has a shadow map,
/// whatever its budget.
// r[impl viz.performance-budget] - shadows go to the brightest moving shaft-cutters
#[must_use]
pub fn shadow_budget(candidates: &[ShadowCandidate], budget: usize) -> Vec<bool> {
    ranked_budget(candidates, budget, |c| c.cuts_a_shaft && c.moves)
}

fn ranked_budget(
    candidates: &[ShadowCandidate],
    budget: usize,
    eligible: impl Fn(&ShadowCandidate) -> bool,
) -> Vec<bool> {
    let mut ranked: Vec<(usize, f32)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| eligible(c))
        .map(|(i, c)| (i, c.candela))
        .collect();
    // Brightest first; a tie keeps patch order, so the answer is stable
    // between runs and between venues that share a fixture type.
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    // A fixture type is in or out as a whole. Forty-eight identical
    // pars with three of them cutting a shaft and forty-five not would
    // read as three broken pars, not as a budget — so if the cut would
    // fall inside a run of equal brightness, the whole run stays out.
    // A "tie" within a thousandth of a candela — negligible next to any
    // real fixture's spec, so this only ever catches values that really
    // are the same brightness (typically the same fixture type computed
    // through the same formula), never two genuinely different ones.
    let error_margin = 1e-3;
    let mut take = budget.min(ranked.len());
    while take > 0
        && take < ranked.len()
        && ranked
            .get(take.saturating_sub(1))
            .zip(ranked.get(take))
            .is_some_and(|(a, b)| (a.1 - b.1).abs() < error_margin)
    {
        // `take > 0` holds in the loop condition, so this never actually
        // saturates — `saturating_sub` over a bare `-= 1` just says so to
        // the lint without a redundant assert.
        take = take.saturating_sub(1);
    }
    let mut out = vec![false; candidates.len()];
    for (i, _) in ranked.into_iter().take(take) {
        if let Some(slot) = out.get_mut(i) {
            *slot = true;
        }
    }
    out
}

/// One spill light asking for a shadow map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowCandidate {
    /// Peak candela on axis — `fixture_profile::peak_candela`.
    pub candela: f32,
    /// Whether it is bright enough per-direction to be a volumetric
    /// light at all (`SHAFT_CANDELA_THRESHOLD`). A light that lights
    /// no air has no shaft for a shadow to cut.
    pub cuts_a_shaft: bool,
    /// Whether the fixture pans or tilts. A fixed light's shadow never
    /// moves, and is never missed.
    pub moves: bool,
}

