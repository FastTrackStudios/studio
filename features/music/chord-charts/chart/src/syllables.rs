//! The words sung, a syllable at a time: what each bar has and where
//! ([`Sung`]), and syllables written at their places ([`Syllable`]).

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ChartPage, ChartRefusal};

/// The most verses a section's words have.
pub const VERSES: u32 = 9;

/// One syllable a bar has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Sung {
    /// The verse it is of, from 1.
    pub verse: u32,
    /// Where it's sung, ticks from the barline (a quarter is 40,320).
    pub at: u32,
    /// As the chart writes it: `Ho-` goes on in the next syllable, `_`
    /// holds the word before it.
    pub word: String,
}

/// What is sung at one place, written there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Syllable {
    pub bar: u32,
    /// Where in the bar, ticks from the barline (a quarter is 40,320).
    pub at: u32,
    /// `night`, `Ho-` (it goes on in the next syllable), `_` (the word
    /// before held here), or blank: nothing sung there. It takes the place
    /// of everything the verse has there, and of nothing else.
    pub word: String,
    /// It begins a line of the words.
    #[serde(default)]
    pub starts_line: bool,
}

impl ChartPage {
    /// Whether `syllables` can be written into `verse`.
    pub(crate) fn check_syllables(&self, verse: u32, syllables: &[Syllable]) -> Result<(), ChartRefusal> {
        if !(1..=VERSES).contains(&verse) {
            return Err(ChartRefusal::NotAMark {
                why: String::from("a verse is 1 to 9"),
            });
        }
        if syllables.is_empty() {
            return Err(ChartRefusal::NothingToWrite);
        }
        for Syllable { bar: number, at, word, .. } in syllables {
            let bar = self.bar(*number).ok_or(ChartRefusal::NoSuchBar { bar: *number })?;
            if *at >= bar.beats() * bar.beat_ticks() {
                return Err(ChartRefusal::NoSuchBeat {
                    bar: *number,
                    beat: at / bar.beat_ticks().max(1) + 1,
                });
            }
            if word.contains(['@', ';', '\n', '\r']) {
                return Err(ChartRefusal::NotAMark {
                    why: String::from("a syllable has no @, no ; and no line break"),
                });
            }
        }
        Ok(())
    }
}
