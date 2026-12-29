//! Which phase of the mix an effect belongs to.

use eq::id;
use signal::{Block, Chain, Phase};

use crate::Sets;
use crate::library::{When, effect_of};

/// An EQ band's shapes that only take away: the low and the high cut.
pub(crate) const LOW_CUT_SHAPE: usize = 3;
const CUTS: [usize; 2] = [LOW_CUT_SHAPE, 4];

/// The effects of one phase, by id, in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// `None`: nobody knows what they are for.
    pub phase: Option<Phase>,
    pub blocks: Vec<String>,
}

/// A chain's effects by phase. Looking changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Folders {
    /// In the order of the mix, those of no phase first (an instrument).
    pub all: Vec<Folder>,
    /// They are heard in that order too. If not, an effect of a later phase
    /// comes before one of an earlier.
    pub is_in_order: bool,
}

impl Sets {
    /// The effects of `chain` in the folders of their phases.
    #[must_use]
    pub fn folders(&self, chain: &Chain) -> Folders {
        let blocks = chain.lanes.iter().flat_map(|layer| &layer.blocks);
        let blocks: Vec<(Option<Phase>, &str)> = blocks.map(|block| (self.phase_of(block), block.id.as_str())).collect();
        let of = |phase: Option<Phase>| Folder {
            phase,
            blocks: blocks
                .iter()
                .filter(|(other, _)| *other == phase)
                .map(|(_, id)| (*id).to_owned())
                .collect(),
        };
        let all = [None].into_iter().chain(Phase::ALL.map(Some)).map(of);
        Folders {
            all: all.filter(|folder| !folder.blocks.is_empty()).collect(),
            is_in_order: blocks.iter().filter_map(|(phase, _)| *phase).is_sorted(),
        }
    }

    /// The phase of `block`: as somebody said, or as its effect, its name and
    /// its settings do. `None` for an effect nothing is known of (a plug-in
    /// from elsewhere).
    #[must_use]
    pub fn phase_of(&self, block: &Block) -> Option<Phase> {
        let by_rule = || {
            let effect = effect_of(block)?;
            let fits = self
                .phases
                .iter()
                .find(|rule| rule.effect == effect && self.is_any(&rule.when, block));
            fits.map(|rule| rule.phase.into())
        };
        block.phase.or_else(by_rule)
    }

    /// Whether one of `cases` holds of `block`; with none given, all is well.
    pub(crate) fn is_any(&self, cases: &[When], block: &Block) -> bool {
        cases.is_empty() || cases.iter().any(|case| self.holds(case, block))
    }

    fn holds(&self, case: &When, block: &Block) -> bool {
        (case.called.is_empty() || case.called.iter().any(|word| is_called(&block.name, word)))
            && (!case.keyed || block.key.is_some())
            && (!case.cuts || self.only_cuts(block))
            && case.fits.iter().all(|fit| {
                let now = self.value(block, &fit.param);
                now.is_some_and(|now| (fit.low..=fit.high).contains(&now))
            })
    }

    /// Whether the EQ `block` takes something away and adds nothing.
    fn only_cuts(&self, block: &Block) -> bool {
        let value = |id: &str, band: usize| self.value(block, &eq::band_id(id, band)).unwrap_or(0.0);
        let mut cuts = false;
        for band in (0..eq::BANDS).filter(|band| value(id::BAND_ON, *band) > 0.5) {
            let is_cut = CUTS.contains(&(value(id::BAND_SHAPE, band).round().max(0.0) as usize));
            let gain = value(id::BAND_GAIN, band);
            if !is_cut && gain > 0.0 {
                return false;
            }
            cuts |= is_cut || gain < 0.0;
        }
        cuts
    }
}

/// Whether every word of `phrase` is one of `name`'s, in capitals or not.
pub(crate) fn is_called(name: &str, phrase: &str) -> bool {
    let words = |text: &'_ str| -> Vec<String> {
        let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
        words.map(str::to_lowercase).collect()
    };
    let own = words(name);
    let asked = words(phrase);
    !asked.is_empty() && asked.iter().all(|word| own.contains(word))
}
