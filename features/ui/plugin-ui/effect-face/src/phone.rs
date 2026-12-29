//! How a package is played on a phone ([`Manifest::phone`]): its picture is
//! its drawing for [`Place::Phone`], and under it are these controls, in
//! pages of cells that all have one size.
//!
//! A cell names a control of the package by its address and nothing more:
//! what it is called, its range, its choices and what it writes are the
//! control's own. The phone draws a knob for a number, a key for a switch
//! and one that opens a list for a choice.
//!
//! [`Manifest::phone`]: crate::Manifest::phone
//! [`Place::Phone`]: crate::Place::Phone

use facet::Facet;

/// What stands for the picked band's number in an address.
pub const BAND: &str = "{n}";

/// The controls under a package's picture on a phone.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Phone {
    /// The light of its knobs, `#rrggbb`, and that light nearly white.
    pub light: String,
    pub pale: String,
    /// What it has several of, one of them looked at at a time.
    #[facet(default)]
    pub bands: Option<Bands>,
    /// The ones reached for first, first.
    pub pages: Vec<Page>,
}

/// An effect's bands. [`BAND`] in an address is the picked one's number,
/// from 1.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Bands {
    /// How many it can have.
    pub most: u32,
    /// The control that is on while a band is there (`eq/b{n}_used`).
    #[facet(default)]
    pub used: Option<String>,
    /// Or the choice that says how many there are, its first being one.
    #[facet(default)]
    pub count: Option<String>,
    /// The control of the face's own that says which is picked, its first
    /// being the first. Without one it is what is picked in the picture.
    #[facet(default)]
    pub picked: Option<String>,
    /// What two fingers on the picture spread: the band's Q.
    #[facet(default)]
    pub spread: Option<String>,
    /// A band's colour.
    pub tint: Tint,
}

/// A colour that follows a control.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Tint {
    pub of: String,
    /// The control's values at the first and at the last of the shades.
    pub range: Vec<f64>,
    /// Even steps are even multiplications (a frequency).
    #[facet(default)]
    pub log: bool,
    /// `#rrggbb`, as far apart as each other.
    pub shades: Vec<String>,
}

/// One page of controls.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Page {
    pub name: String,
    /// It has so many of the same, one of them looked at: a row of numbers
    /// picks which, and [`BAND`] on this page is that number.
    #[facet(default)]
    pub each: Option<u32>,
    /// It is there while all of these hold.
    #[facet(default)]
    pub when: Vec<When>,
    pub cells: Vec<Cell>,
}

/// One control on a page.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Cell {
    /// The control's address.
    pub at: String,
    /// What it is called here; empty: the control's label.
    #[facet(default)]
    pub name: String,
    /// It is there while all of these hold.
    #[facet(default)]
    pub when: Vec<When>,
}

/// A control at one of some places, in its own units.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct When {
    pub at: String,
    pub is: Vec<f64>,
    /// At none of them, instead.
    #[facet(default)]
    pub not: bool,
}

/// `address` of band `n`.
#[must_use]
pub fn of_band(address: &str, n: u32) -> String {
    address.replace(BAND, &n.to_string())
}

impl Page {
    pub fn new(name: &str, cells: impl IntoIterator<Item = Cell>) -> Page {
        Page {
            name: name.into(),
            each: None,
            when: Vec::new(),
            cells: cells.into_iter().collect(),
        }
    }

    #[must_use]
    pub fn each(self, most: u32) -> Page {
        Page { each: Some(most), ..self }
    }

    #[must_use]
    pub fn while_(self, when: When) -> Page {
        let when = self.when.into_iter().chain([when]).collect();
        Page { when, ..self }
    }

    /// Whether it is the picked band's.
    #[must_use]
    pub fn is_a_bands(&self) -> bool {
        self.each.is_none() && self.cells.iter().any(|cell| cell.at.contains(BAND))
    }
}

impl Cell {
    #[must_use]
    pub fn new(at: impl Into<String>, name: &str) -> Cell {
        Cell {
            at: at.into(),
            name: name.into(),
            when: Vec::new(),
        }
    }

    #[must_use]
    pub fn while_(self, when: When) -> Cell {
        let when = self.when.into_iter().chain([when]).collect();
        Cell { when, ..self }
    }
}

impl When {
    pub fn is(at: impl Into<String>, is: &[f64]) -> When {
        When {
            at: at.into(),
            is: is.to_vec(),
            not: false,
        }
    }

    pub fn isnt(at: impl Into<String>, is: &[f64]) -> When {
        When {
            not: true,
            ..When::is(at, is)
        }
    }

    /// Whether it holds, the control being at `value`.
    #[must_use]
    pub fn holds(&self, value: f64) -> bool {
        self.is.iter().any(|place| (place - value).abs() < 0.5) != self.not
    }
}

impl Tint {
    /// The colour while the control is at `value`, `#rrggbb`.
    #[must_use]
    pub fn at(&self, value: f64) -> String {
        let [from, to] = self.range[..] else { return self.first() };
        let along = if self.log {
            (value.max(f64::MIN_POSITIVE) / from).ln() / (to / from).ln()
        } else {
            (value - from) / (to - from)
        };
        let last = self.shades.len().saturating_sub(1);
        let along = along.clamp(0.0, 1.0) * last as f64;
        let (below, part) = (along.floor() as usize, along.fract());
        let shade = |at: usize| self.shades.get(at.min(last)).and_then(|shade| rgb(shade));
        let (Some(a), Some(b)) = (shade(below), shade(below + 1)) else {
            return self.first();
        };
        let mixed = |i: usize| (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * part).round() as u8;
        format!("#{:02x}{:02x}{:02x}", mixed(0), mixed(1), mixed(2))
    }

    fn first(&self) -> String {
        self.shades.first().cloned().unwrap_or_default()
    }
}

/// A `#rrggbb` colour's red, green and blue.
#[must_use]
pub fn rgb(colour: &str) -> Option<[u8; 3]> {
    let hex = colour.strip_prefix('#').filter(|hex| hex.len() == 6 && hex.is_ascii())?;
    let part = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

impl Phone {
    /// Everything it names, and what is wrong with it: `has` says whether the
    /// package has a control at an address.
    pub(crate) fn faults(&self, has: &dyn Fn(&str) -> bool) -> Vec<String> {
        let mut faults = Vec::new();
        for colour in [&self.light, &self.pale] {
            if rgb(colour).is_none() {
                faults.push(format!("\"{colour}\" isn't a colour as #rrggbb"));
            }
        }
        let bands = self.bands.as_ref().map_or(0, |bands| bands.most);
        let mut named = |address: &str, most: u32| {
            let of_bands = address.contains(BAND);
            let numbers = if of_bands { 1..=most } else { 1..=1 };
            if of_bands && most == 0 {
                faults.push(format!("\"{address}\" is a band's, and it has none"));
            }
            if let Some(missing) = numbers.map(|n| of_band(address, n)).find(|address| !has(address)) {
                faults.push(format!("it has no control \"{missing}\""));
            }
        };
        for page in &self.pages {
            let most = page.each.unwrap_or(bands);
            page.when.iter().for_each(|when| named(&when.at, bands));
            for cell in &page.cells {
                named(&cell.at, most);
                cell.when.iter().for_each(|when| named(&when.at, most));
            }
        }
        if let Some(bands) = &self.bands {
            let own = [&bands.used, &bands.count, &bands.picked, &bands.spread];
            own.into_iter()
                .flatten()
                .chain([&bands.tint.of])
                .for_each(|at| named(at, bands.most));
            if bands.used.is_some() == bands.count.is_some() {
                faults.push("its bands have a control that says each is there, or one that says how many: one of the two".into());
            }
            let Tint { range, log, shades, .. } = &bands.tint;
            let spans = matches!(range[..], [a, b] if a.is_finite() && b.is_finite() && a != b && (!log || a.min(b) > 0.0));
            if !spans || shades.is_empty() || shades.iter().any(|shade| rgb(shade).is_none()) {
                faults.push("its bands' colour goes from one number to another, over one or more colours as #rrggbb".into());
            }
        }
        if self.pages.iter().all(|page| page.cells.is_empty()) {
            faults.push("it has no controls".into());
        }
        faults
    }
}
