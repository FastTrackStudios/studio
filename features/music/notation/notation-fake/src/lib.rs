//! The `notation` contract faked in memory: a score, every edit done by
//! the contract's rule. It runs the contract's conformance tests.

use notation::{NotationAction, NotationDocument, NotationRefusal, Score};

/// A score in memory.
#[derive(Debug, Clone, Default)]
pub struct Fake {
    score: Score,
}

impl Fake {
    pub fn new(score: Score) -> Fake {
        Fake { score }
    }
}

impl NotationDocument for Fake {
    fn score(&self) -> Score {
        self.score.clone()
    }

    fn execute(&mut self, action: NotationAction) -> Result<(), NotationRefusal> {
        self.score.apply(&action)
    }
}

#[cfg(test)]
mod tests {
    notation_conformance::suite!(super::Fake::new);
}
