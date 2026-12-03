//! Quality tiers, and the governor that moves between them.
//!
//! Every tier is free of grids, march steps and history; what a tier
//! changes is how finely the smooth terms are weighted along the ray and
//! how the gobo is put in the air. So no tier can produce blocks, and a
//! change of tier is a change of softness, not of artefacts.

/// How a gobo shows in the air.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GoboInAir {
    /// The beam is plain; the gobo only shows where it lands.
    None,
    /// One sample where the view ray passes closest to the beam's axis.
    Soft,
    /// The gobo averaged along the ray over this many prefiltered samples.
    /// It only scales the closed-form light, so it cannot make the beam
    /// itself noisy.
    Steps(u8),
}

/// A quality tier: how much each beam's pixel costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BeamTier {
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

impl BeamTier {
    /// Every tier, cheapest first.
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Ultra];

    /// The parts the ray's span in a beam is cut into. The inverse square
    /// is exact on each; the profile, phase and extinction are taken at
    /// each part's middle.
    #[must_use]
    pub const fn pieces(self) -> u8 {
        match self {
            Self::Low => 4,
            Self::Medium => 6,
            Self::High => 8,
            Self::Ultra => 16,
        }
    }

    #[must_use]
    pub const fn gobo(self) -> GoboInAir {
        match self {
            Self::Low => GoboInAir::None,
            Self::Medium => GoboInAir::Soft,
            Self::High => GoboInAir::Steps(8),
            Self::Ultra => GoboInAir::Steps(16),
        }
    }

    /// Whether something solid in a beam cuts the shaft behind it. It
    /// costs a shadow test per occluder for every pixel of a beam that has
    /// any, so the two lower tiers leave it out: there a beam is only
    /// hidden behind what stands in front of it.
    #[must_use]
    pub const fn occluders(self) -> bool {
        matches!(self, Self::High | Self::Ultra)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Ultra => "ultra",
        }
    }

    /// The tier called `name`, as [`BeamTier::name`] spells it.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tier| tier.name() == name)
    }
}

/// The size of the target the beams are summed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AirResolution {
    /// Half the view each way, brought up with a depth-aware filter. Beam
    /// edges and gobos soften; nothing else changes, because what is being
    /// filtered is smooth. Only the governor's last resort.
    Half,
    /// The view's own size.
    #[default]
    Full,
}

/// What the governor has settled on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Quality {
    // Resolution first: it is the more significant in the ordering, so
    // every half-resolution quality is below every full-resolution one.
    pub resolution: AirResolution,
    pub tier: BeamTier,
}

impl Quality {
    /// One step cheaper: down the tiers at full resolution, then to half
    /// resolution at the lowest tier. `None` at the bottom.
    #[must_use]
    pub const fn cheaper(self) -> Option<Self> {
        let tier = match (self.tier, self.resolution) {
            (BeamTier::Ultra, _) => BeamTier::High,
            (BeamTier::High, _) => BeamTier::Medium,
            (BeamTier::Medium, _) => BeamTier::Low,
            (BeamTier::Low, AirResolution::Full) => {
                return Some(Self {
                    resolution: AirResolution::Half,
                    tier: BeamTier::Low,
                });
            }
            (BeamTier::Low, AirResolution::Half) => return None,
        };
        Some(Self { tier, ..self })
    }

    /// One step better: back to full resolution first, then up the tiers.
    /// `None` at the top.
    #[must_use]
    pub const fn better(self) -> Option<Self> {
        if matches!(self.resolution, AirResolution::Half) {
            return Some(Self {
                resolution: AirResolution::Full,
                ..self
            });
        }
        let tier = match self.tier {
            BeamTier::Low => BeamTier::Medium,
            BeamTier::Medium => BeamTier::High,
            BeamTier::High => BeamTier::Ultra,
            BeamTier::Ultra => return None,
        };
        Some(Self { tier, ..self })
    }
}

/// Keeps the frame inside a budget by moving the beams' quality.
///
/// It is fed the measured time of each frame and answers with the quality
/// to render the next one at. It drops a step quickly when frames run
/// over, and climbs back slowly and only with headroom, so it does not
/// hunt between two steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Governor {
    /// The frame time to stay under, in milliseconds.
    pub budget_ms: f32,
    /// The best quality it may climb to.
    pub ceiling: Quality,
    quality: Quality,
    /// The smoothed frame time, in milliseconds.
    average_ms: f32,
    /// Frames since the quality last changed.
    settled: u16,
    /// Frames in a row the average has been over the budget.
    over: u16,
}

/// How much of each new frame time goes into the average.
const SMOOTHING: f32 = 0.1;
/// Over budget by this factor, for [`DROP_AFTER`] frames in a row: drop a
/// step. One slow frame lifts the average for fewer frames than that.
const OVER: f32 = 1.08;
const DROP_AFTER: u16 = 20;
/// Under budget by this factor, for [`CLIMB_AFTER`] frames: climb a step.
const UNDER: f32 = 0.7;
const CLIMB_AFTER: u16 = 240;

impl Governor {
    /// A governor that starts at `ceiling` and stays under `budget_ms`.
    #[must_use]
    pub const fn new(budget_ms: f32, ceiling: Quality) -> Self {
        Self {
            budget_ms,
            ceiling,
            quality: ceiling,
            average_ms: budget_ms,
            settled: 0,
            over: 0,
        }
    }

    /// The quality to render at now.
    #[must_use]
    pub const fn quality(&self) -> Quality {
        self.quality
    }

    /// The smoothed frame time it is steering by, in milliseconds.
    #[must_use]
    pub const fn average_ms(&self) -> f32 {
        self.average_ms
    }

    /// Takes one measured frame time and returns the quality for the next
    /// frame.
    pub fn observe(&mut self, frame_ms: f32) -> Quality {
        self.average_ms = (frame_ms - self.average_ms).mul_add(SMOOTHING, self.average_ms);
        self.settled = self.settled.saturating_add(1);
        self.over = if self.average_ms > self.budget_ms * OVER {
            self.over.saturating_add(1)
        } else {
            0
        };
        let next = if self.over >= DROP_AFTER {
            self.quality.cheaper()
        } else if self.average_ms < self.budget_ms * UNDER
            && self.settled >= CLIMB_AFTER
            && self.quality < self.ceiling
        {
            self.quality.better()
        } else {
            None
        };
        if let Some(next) = next {
            self.quality = next;
            self.settled = 0;
            self.over = 0;
        }
        self.quality
    }
}

