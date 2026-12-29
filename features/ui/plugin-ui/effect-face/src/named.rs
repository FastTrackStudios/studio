//! What an equaliser's face has of the names in it: the regions of the
//! instrument on its track (a kick's Weight, its Mud), and what each band is
//! called. A document binds these addresses as it does a control's; the panel
//! fills and answers them. They are no parameters: a band's name and the
//! instrument chosen are words the block keeps, a region is a file's.
//!
//! In a document `{n}` stands for the number, from 1: `named/r{n}_low`.

/// The most regions there is room for, and the most instruments in its menu.
pub const REGIONS: usize = 12;
pub const PROFILES: usize = 23;

/// What the instrument is called, or that no regions are shown: a text.
pub const INSTRUMENT: &str = "named/instrument";
/// The instrument chosen: 0 as the track's name says, 1 the menu's first.
pub const CHOSEN: &str = "named/chosen";
/// How many instruments the menu has.
pub const PROFILE_COUNT: &str = "named/profiles";
/// 1 while the regions are shown.
pub const SHOWN: &str = "named/shown";

/// What there is of a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of {
    /// 1 where there is one.
    There,
    /// Its name: a text.
    Name,
    /// From here to there, and its middle, Hz.
    Low,
    High,
    Middle,
    /// What its band adds or takes, dB. Moved, it moves the region's band,
    /// or makes one.
    Amount,
    /// 1 where a band is at it.
    Used,
    /// What is usually done to it: [`USUAL_BOOST`], [`USUAL_CUT`], or 0 for
    /// neither.
    Usual,
}

pub const USUAL_BOOST: f64 = 1.0;
pub const USUAL_CUT: f64 = 2.0;

impl Of {
    pub const ALL: [Of; 8] = [Of::There, Of::Name, Of::Low, Of::High, Of::Middle, Of::Amount, Of::Used, Of::Usual];

    const fn word(self) -> &'static str {
        match self {
            Of::There => "there",
            Of::Name => "name",
            Of::Low => "low",
            Of::High => "high",
            Of::Middle => "middle",
            Of::Amount => "amount",
            Of::Used => "used",
            Of::Usual => "usual",
        }
    }
}

/// Region `n`'s address: its number from 1, or `{n}`.
#[must_use]
pub fn region(n: &str, of: Of) -> String {
    format!("named/r{n}_{}", of.word())
}

/// What band `n` is called: a text, typed into.
#[must_use]
pub fn band(n: &str) -> String {
    format!("named/b{n}")
}

/// What instrument `n` of the menu is called: a text.
#[must_use]
pub fn profile(n: &str) -> String {
    format!("named/p{n}")
}

/// The region whose amount `address` is, from 1.
#[must_use]
pub fn amount_of(address: &str) -> Option<usize> {
    let n = address.strip_prefix("named/r")?.strip_suffix("_amount")?;
    n.parse().ok().filter(|n| (1..=REGIONS).contains(n))
}

/// The band whose name `address` is, from 1.
#[must_use]
pub fn band_of(address: &str) -> Option<usize> {
    address.strip_prefix("named/b")?.parse().ok().filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_moved_or_typed_into_is_found_by_its_address() {
        for n in 1..=REGIONS {
            assert_eq!(amount_of(&region(&n.to_string(), Of::Amount)), Some(n));
        }
        assert_eq!(amount_of(&region("13", Of::Amount)), None, "there are twelve");
        assert_eq!(amount_of(&region("3", Of::Used)), None);
        assert_eq!(band_of(&band("24")), Some(24));
        assert_eq!(band_of(INSTRUMENT), None);
    }
}
