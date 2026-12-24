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

/// `budget` (the quality's `shadow_maps`), or `IGNITION_SHADOW_BUDGET`'s
/// say — the same dial for comparing on a given GPU.
#[must_use]
pub fn shadow_budget_setting(budget: usize) -> usize {
    std::env::var("IGNITION_SHADOW_BUDGET")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(budget)
}

/// Where a picture of the stage is shown, which decides what it may spend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// A desktop's window or Studio's pane: a discrete or desktop GPU, a
    /// display's rate.
    Desk,
    /// A phone's Lights tab: a phone's GPU, drawn in the app's own process
    /// beside its pages, on a battery.
    Phone,
    /// A browser tab (studio-web's Ignition tabs): the phone's dials, at
    /// three quarters of the canvas's pixels each way, thirty a second.
    Browser,
}

/// What a picture of the stage spends: the renderer's dials, how much of
/// its host's pixels it renders, and how often.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spend {
    pub quality: crate::app::RenderQuality,
    /// The picture's size as a share of the pixels it's shown on (1 every
    /// pixel; the host scales it up).
    pub scale: f32,
    /// The most pictures a second.
    pub fps: u32,
}

impl Spend {
    /// What a picture on `screen` spends.
    ///
    /// A phone's: the low tier (TAA on, so an edge doesn't crawl; twenty
    /// steps a shaft, a finer froxel grid) less its costliest passes (no
    /// shadow maps, no screen-space passes), three quarters of the pixels
    /// each way, sixty a second. It was the potato tier at half the pixels
    /// and thirty: soft (stretched twice each way, no AA) and choppy beside
    /// a 120 Hz page. The deferred prepasses stay: the deck is a deferred
    /// material. A browser keeps what the phone had (`Screen::Browser`).
    #[must_use]
    pub fn on(screen: Screen) -> Spend {
        let lean = |preset| crate::app::RenderQuality {
            shadow_maps: 0,
            ssr: false,
            ssao: false,
            dof: false,
            ..crate::app::RenderQuality::preset(preset)
        };
        match screen {
            Screen::Desk => Spend {
                quality: crate::app::RenderQuality::live(),
                scale: 1.0,
                fps: 60,
            },
            Screen::Phone => Spend {
                quality: lean(crate::app::Preset::Low),
                scale: 0.75,
                fps: 60,
            },
            Screen::Browser => Spend {
                quality: crate::app::RenderQuality {
                    taa: false,
                    ..lean(crate::app::Preset::Potato)
                },
                scale: 0.75,
                fps: 30,
            },
        }
    }

    /// The picture's size for a host `shown` pixels across and down: the
    /// share [`Spend::scale`] says, rounded down to even, never under 16.
    #[must_use]
    pub fn picture_size(&self, shown: (u32, u32)) -> (u32, u32) {
        let side = |pixels: u32| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "a screen's pixels, scaled by a share of one"
            )]
            let scaled = (pixels as f32 * self.scale.clamp(0.05, 1.0)) as u32;
            (scaled & !1).max(16)
        };
        (side(shown.0), side(shown.1))
    }

    /// The least time between two pictures.
    #[must_use]
    pub fn frame_time(&self) -> std::time::Duration {
        std::time::Duration::from_secs(1) / self.fps.max(1)
    }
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

fn ranked_budget(candidates: &[ShadowCandidate], budget: usize, eligible: impl Fn(&ShadowCandidate) -> bool) -> Vec<bool> {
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
