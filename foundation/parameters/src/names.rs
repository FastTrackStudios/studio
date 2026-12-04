//! The named forms of a [`ParameterId`](crate::ParameterId), so every crate
//! writes them the same way (the table in `README.md` says which holder
//! takes which):
//!
//! - a strip's own parameter: its name in [`strip`](crate::strip)
//!   (`volume`, `pan_pre_fx`);
//! - a signal chain's macro knob: `macro/<n>`, `n` from 1 to [`MACROS`]
//!   ([`macro_knob`]);
//! - a block's parameter inside a signal chain:
//!   `<layer>|<block>|<parameter>` (`Main|amp.1|gain`): `signal`'s
//!   `BlockParameter` makes and reads it, with this [`BLOCK_SEPARATOR`];
//! - a track envelope REAPER has that nothing here names: `other/<its
//!   chunk's name>` ([`OTHER`]), kept so a file loses nothing.
//!
//! A strip's names never hold `/` or `|`, so none of these can be taken
//! for another.

use alloc::format;

use crate::ParameterId;

/// How many macro knobs a signal chain has.
pub const MACROS: u8 = 8;

/// What a macro knob's name starts with.
pub const MACRO: &str = "macro/";

/// What separates the parts of a block parameter's name inside a chain.
pub const BLOCK_SEPARATOR: char = '|';

/// What a REAPER envelope's name starts with when nothing here names it.
pub const OTHER: &str = "other/";

/// Macro knob `n` (from 1) of the chain at the address's holder.
#[must_use]
pub fn macro_knob(n: u8) -> ParameterId {
    ParameterId::Name(format!("{MACRO}{n}"))
}

/// Which macro knob `id` is (from 1), if it is one.
#[must_use]
pub fn macro_number(id: &ParameterId) -> Option<u8> {
    let ParameterId::Name(name) = id else { return None };
    let n: u8 = name.strip_prefix(MACRO)?.parse().ok()?;
    (1..=MACROS).contains(&n).then_some(n)
}

/// Whether `id` names a block's parameter inside a chain.
#[must_use]
pub fn is_block_parameter(id: &ParameterId) -> bool {
    matches!(id, ParameterId::Name(name) if name.split(BLOCK_SEPARATOR).count() == 3)
}
