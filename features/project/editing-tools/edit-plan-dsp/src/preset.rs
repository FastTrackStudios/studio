//! What the planner knows about a material, as data. Old Studio's planner
//! (`rhythm-editing/src/plan.rs` at `6985ad98f`) had these as drum code:
//! [`PlanPreset::drums`] holds its values exactly, cited line by line.
//!
//! Classes are matched as the old code matched drum names: a word found
//! anywhere in the class label, any case (`Tom 1`, `Floor Tom` are both
//! `tom`).

/// One class riding another just after it: an event of the `rider` class
/// this soon before one of the `leader` class is under it and rides it.
#[derive(Clone, Debug, PartialEq)]
pub struct Under {
    /// A word of the rider's class label.
    pub rider: String,
    /// A word of the leader's class label.
    pub leader: String,
    /// How soon before, seconds.
    pub within: f64,
}

/// The planner's knowledge of one material.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanPreset {
    /// Which class leads a unison, first first: words of a class label.
    /// A class matching none ranks after them all.
    pub lead_order: Vec<String>,
    /// Of [`lead_order`](Self::lead_order), how many lead a pair struck
    /// together (within `TOGETHER`) when it is the first of the pair.
    pub together_leaders: usize,
    /// A class riding another just after it.
    pub under: Option<Under>,
    /// Words of the classes whose events mark the beat (the backbeat).
    pub backbeat: Vec<String>,
    /// The beats (1-based) the backbeat is on, in a 4/4 bar.
    pub backbeat_beats: Vec<f64>,
    /// The beats it is on in half time (a section where it is played more
    /// on these than on [`backbeat_beats`](Self::backbeat_beats)).
    pub half_time_beats: Vec<f64>,
    /// Words of classes whose events heard only on their signal track,
    /// unsure, beside a louder event of another such class this near, are
    /// one event read twice (bleed between neighbours).
    pub neighbour_doubles: Vec<String>,
    /// How near, seconds.
    pub neighbour_within: f64,
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

impl PlanPreset {
    /// A drum kit, as old Studio planned it:
    /// - unisons led by the snare, then the kick, then the toms (`plan.rs:123` `rank`);
    /// - a pair struck together led by its first when that is the snare or
    ///   the kick (`plan.rs:560`, `rank < 2`);
    /// - a kick within 40 ms before a snare rides it (`plan.rs:36`
    ///   `KICK_UNDER`, `:523`);
    /// - the backbeat is the snare on 2 and 4, on 3 in half time
    ///   (`plan.rs:722`, `:757`);
    /// - a tom heard only on its mic, unsure, within 15 ms of a louder tom
    ///   is that tom read twice (`plan.rs:464`).
    #[must_use]
    pub fn drums() -> PlanPreset {
        PlanPreset {
            lead_order: words(&["snare", "kick", "tom"]),
            together_leaders: 2,
            under: Some(Under {
                rider: "kick".to_owned(),
                leader: "snare".to_owned(),
                within: 0.040,
            }),
            backbeat: words(&["snare"]),
            backbeat_beats: vec![2.0, 4.0],
            half_time_beats: vec![3.0],
            neighbour_doubles: words(&["tom"]),
            neighbour_within: 0.015,
        }
    }

    /// A material the planner knows nothing about: no class leads another
    /// (the first leads), nothing rides, no backbeat unless the request's
    /// anchors say one.
    #[must_use]
    pub fn plain() -> PlanPreset {
        PlanPreset {
            lead_order: Vec::new(),
            together_leaders: 0,
            under: None,
            backbeat: Vec::new(),
            backbeat_beats: vec![2.0, 4.0],
            half_time_beats: vec![3.0],
            neighbour_doubles: Vec::new(),
            neighbour_within: 0.015,
        }
    }

    fn matches(word: &str, class: &str) -> bool {
        class.to_ascii_lowercase().contains(word)
    }

    /// Which leads a unison: the index of the first word the class has,
    /// else after them all (`rank`).
    #[must_use]
    pub fn rank(&self, class: &str) -> usize {
        self.lead_order
            .iter()
            .position(|w| Self::matches(w, class))
            .unwrap_or(self.lead_order.len())
    }

    /// Whether the class marks the beat.
    #[must_use]
    pub fn is_backbeat(&self, class: &str) -> bool {
        self.backbeat.iter().any(|w| Self::matches(w, class))
    }

    /// Whether the class's lone unsure events may be a neighbour read twice.
    #[must_use]
    pub fn is_neighbour(&self, class: &str) -> bool {
        self.neighbour_doubles.iter().any(|w| Self::matches(w, class))
    }

    /// Whether the class rides the `under` rule's leader: it ranks where
    /// the rider's word ranks.
    #[must_use]
    pub fn is_under_rider(&self, class: &str) -> bool {
        self.under.as_ref().is_some_and(|u| {
            let rider = self.lead_order.iter().position(|w| *w == u.rider);
            match rider {
                Some(r) => self.rank(class) == r,
                None => Self::matches(&u.rider, class),
            }
        })
    }

    /// Whether the class is the `under` rule's leader.
    #[must_use]
    pub fn is_under_leader(&self, class: &str) -> bool {
        self.under.as_ref().is_some_and(|u| Self::matches(&u.leader, class))
    }
}
