//! The engineer's listening pair. All gains are dB below or at unity.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ListenMode {
    #[default]
    Stereo,
    Mono,
    Difference,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Monitor {
    pub mode: ListenMode,
    pub dim: bool,
    pub cut: bool,
    pub dim_db: i16,
    pub level_db: i16,
    pub reference_db: i16,
}
impl Default for Monitor {
    fn default() -> Self {
        Self {
            mode: ListenMode::Stereo,
            dim: false,
            cut: false,
            dim_db: -20,
            level_db: 0,
            reference_db: -18,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonitorSwitch {
    Mono,
    Difference,
    Left,
    Right,
    Dim,
    Cut,
    Reference,
    Louder,
    Quieter,
}

impl Monitor {
    #[must_use]
    pub fn toggled(mut self, control: MonitorSwitch) -> Self {
        use MonitorSwitch as S;
        let select = |mode| if self.mode == mode { ListenMode::Stereo } else { mode };
        match control {
            S::Mono => self.mode = select(ListenMode::Mono),
            S::Difference => self.mode = select(ListenMode::Difference),
            S::Left => self.mode = select(ListenMode::Left),
            S::Right => self.mode = select(ListenMode::Right),
            S::Dim => self.dim ^= true,
            S::Cut => self.cut ^= true,
            S::Reference => self.level_db = self.reference_db,
            S::Louder => self.level_db = self.level_db.saturating_add(1).min(0),
            S::Quieter => self.level_db = self.level_db.saturating_sub(1).max(-90),
        }
        self
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OutputAction as A, OutputChoice};
    #[test]
    fn monitor_switches_keep_levels_bounded_and_round_trip() {
        use MonitorSwitch as S;
        let base = OutputChoice::default();
        for switch in [S::Mono, S::Left, S::Right, S::Difference, S::Cut, S::Dim] {
            let a = A::ToggleMonitor { control: switch };
            let on = base.apply(&a);
            assert_ne!(on, base);
            assert_eq!(on.apply(&a), base);
        }
        let m = base
            .apply(&A::SetMonitor {
                dim_db: Some(-150),
                level_db: Some(1),
                reference_db: Some(-12),
                mode: None,
                dim: None,
                cut: None,
            })
            .monitor;
        assert_eq!((m.dim_db, m.level_db), (-60, 0));
        assert_eq!(m.toggled(S::Reference).level_db, -12);
        assert_eq!(m.toggled(S::Quieter).toggled(S::Louder), m);
    }
}
