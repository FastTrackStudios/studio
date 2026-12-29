//! What of an effect's controls is on the phone's page now: its pages, its
//! bands, and what each cell says. Pure, over the package and the values.

use std::collections::BTreeMap;

use effect_face::phone::{Bands, Cell, Page, Phone, Tint, When, of_band};
use effect_face::{BYPASS, Face, Held};

/// The effect's values: the block's, and the face's own controls'.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub face: &'a Face,
    pub held: &'a Held,
    pub own: &'a BTreeMap<String, f64>,
}

/// A control as a cell shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A number: how far along its travel it is, and where its arc starts.
    Knob { at: f64, from: f64, signed: bool },
    /// On or off.
    Switch { on: bool },
    /// One of a few, by name.
    Choice { at: usize, names: Vec<String> },
}

impl Shown<'_> {
    /// Control `address`'s value, in its own units.
    #[must_use]
    pub fn value(&self, address: &str) -> f64 {
        let own = self.own.get(address).copied();
        own.or_else(|| self.face.value(address, self.held)).unwrap_or(0.0)
    }

    /// Its value in words.
    #[must_use]
    pub fn text(&self, address: &str) -> String {
        match self.kind(address) {
            Some(Kind::Choice { at, names }) => names.get(at).cloned().unwrap_or_default(),
            Some(Kind::Switch { on }) => if on { "On" } else { "Off" }.into(),
            _ => self.face.text(address, self.held).unwrap_or_default(),
        }
    }

    #[must_use]
    pub fn kind(&self, address: &str) -> Option<Kind> {
        let control = self.face.control(address)?;
        let value = self.value(address);
        if !control.labels.is_empty() {
            let at = value.round().max(0.0) as usize;
            let is_a_switch = matches!(&control.labels[..], [off, on] if off.eq_ignore_ascii_case("off") && on.eq_ignore_ascii_case("on"));
            return Some(if is_a_switch {
                Kind::Switch { on: at == 1 }
            } else {
                Kind::Choice {
                    at,
                    names: control.labels.clone(),
                }
            });
        }
        let (low, high) = control.bounds();
        let signed = control.bipolar || (low < 0.0 && high > 0.0);
        let along = |value: f64| self.face.along(address, value).unwrap_or(0.0).clamp(0.0, 1.0);
        let from = if !control.bipolar {
            0.0
        } else if low < 0.0 && high > 0.0 {
            along(0.0)
        } else {
            0.5
        };
        Some(Kind::Knob {
            at: along(value),
            from,
            signed,
        })
    }

    #[must_use]
    pub fn is_on(&self) -> bool {
        self.held.get(BYPASS).is_none_or(|on| *on >= 0.5)
    }

    fn holds(&self, when: &[When], n: u32) -> bool {
        when.iter().all(|when| when.holds(self.value(&of_band(&when.at, n))))
    }

    /// The pages there are now, each with its place among all of them.
    #[must_use]
    pub fn pages<'p>(&self, phone: &'p Phone) -> Vec<(usize, &'p Page)> {
        let pages = phone.pages.iter().enumerate();
        pages.filter(|(_, page)| self.holds(&page.when, 1)).collect()
    }

    /// The cells of `page` there are now, for its band or its item `n`: each
    /// one's address and name.
    #[must_use]
    pub fn cells(&self, page: &Page, n: u32) -> Vec<(String, String)> {
        let cells = page.cells.iter().filter(|cell| self.holds(&cell.when, n));
        cells.map(|cell| (of_band(&cell.at, n), self.name(cell, n))).collect()
    }

    fn name(&self, cell: &Cell, n: u32) -> String {
        if !cell.name.is_empty() {
            return cell.name.clone();
        }
        let control = self.face.control(&of_band(&cell.at, n));
        control.map(|control| control.label.clone()).unwrap_or_default()
    }

    /// What the page calls control `address`, and which band's it is.
    #[must_use]
    pub fn called(&self, phone: &Phone, address: &str) -> (String, Option<u32>) {
        let most = phone.bands.as_ref().map_or(0, |bands| bands.most);
        for cell in phone.pages.iter().flat_map(|page| &page.cells) {
            if cell.at == address {
                return (self.name(cell, 1), None);
            }
            let of = (1..=most).find(|n| cell.at.contains(effect_face::phone::BAND) && of_band(&cell.at, *n) == address);
            if let Some(n) = of {
                return (self.name(cell, n), Some(n));
            }
        }
        let control = self.face.control(address);
        (control.map(|control| control.label.clone()).unwrap_or_default(), None)
    }

    /// The bands there are now, by number.
    #[must_use]
    pub fn bands(&self, bands: &Bands) -> Vec<u32> {
        let all = 1..=bands.most;
        match (&bands.used, &bands.count) {
            (Some(used), _) => all.filter(|n| self.value(&of_band(used, *n)) >= 0.5).collect(),
            (None, Some(count)) => all.take(self.value(count).round().max(0.0) as usize + 1).collect(),
            (None, None) => Vec::new(),
        }
    }

    /// The band looked at: the picked one, `in_the_picture` where the face
    /// has no control for it, else the first there is.
    #[must_use]
    pub fn band(&self, bands: &Bands, in_the_picture: Option<u32>) -> Option<u32> {
        let there = self.bands(bands);
        let picked = match &bands.picked {
            Some(address) => Some(self.value(address).round().max(0.0) as u32 + 1),
            None => in_the_picture,
        };
        picked.filter(|n| there.contains(n)).or(there.first().copied())
    }

    /// Band `n`'s colour.
    #[must_use]
    pub fn tint(&self, tint: &Tint, bands: &Bands, n: u32) -> String {
        // The one that says which is picked: then a band's colour is its
        // number's.
        if bands.picked.as_ref() == Some(&tint.of) {
            return tint.at(f64::from(n) - 1.0);
        }
        tint.at(self.value(&of_band(&tint.of, n)))
    }
}
