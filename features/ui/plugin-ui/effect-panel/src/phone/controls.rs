//! What of an effect's controls is on the phone's page now: its pages, its
//! bands, and what each cell says. Pure, over the package and the values.

use std::collections::BTreeMap;

use effect_face::phone::{Bands, Cell, Page, Phone, Tint, When, of_band, of_two};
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
        if let Some(word) = self
            .face
            .manifest()
            .phone
            .as_ref()
            .and_then(|phone| phone.marked(address, self.value(address)))
        {
            return word.into();
        }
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
                let here = self.face.manifest().phone.as_ref().and_then(|phone| phone.says(address));
                Kind::Choice {
                    at,
                    names: here.unwrap_or(&control.labels).to_vec(),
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

    fn holds(&self, when: &[When], numbers: [u32; 2]) -> bool {
        when.iter().all(|when| when.holds(self.value(&of_two(&when.at, numbers))))
    }

    /// The pages there are now, each with its place among all of them.
    #[must_use]
    pub fn pages<'p>(&self, phone: &'p Phone) -> Vec<(usize, &'p Page)> {
        let pages = phone.pages.iter().enumerate();
        pages.filter(|(_, page)| self.holds(&page.when, [1, 1])).collect()
    }

    /// Whether the picture is turned to what `page` is about, where that has
    /// a say in it.
    #[must_use]
    pub fn is_turned_to(&self, page: &Page) -> bool {
        (page.sets.as_ref()).is_none_or(|set| (self.value(&set.at) - set.to).abs() < 0.5)
    }

    /// The cells of `page` there are now, for the ones picked by `numbers`:
    /// each one's address and name.
    #[must_use]
    pub fn cells(&self, page: &Page, numbers: [u32; 2]) -> Vec<(String, String)> {
        let cells = page.cells.iter().filter(|cell| self.holds(&cell.when, numbers));
        cells.map(|cell| (of_two(&cell.at, numbers), self.name(cell, numbers))).collect()
    }

    fn name(&self, cell: &Cell, numbers: [u32; 2]) -> String {
        if !cell.name.is_empty() {
            return cell.name.clone();
        }
        let control = self.face.control(&of_two(&cell.at, numbers));
        control.map(|control| control.label.clone()).unwrap_or_default()
    }

    /// What the pages call control `address`, and which band's it is: the
    /// bands and the number. One control may be on several pages, by another
    /// name: the one that is there now goes first.
    #[must_use]
    pub fn called<'p>(&self, phone: &'p Phone, address: &str) -> (String, Option<(&'p Bands, u32)>) {
        let everywhere = || phone.pages.iter().flat_map(|page| page.cells.iter().map(move |cell| (page, cell)));
        let its = |page: &Page, cell: &Cell| phone.numbers(page).find(|numbers| of_two(&cell.at, *numbers) == address);
        let there = everywhere().find_map(|(page, cell)| {
            let numbers = its(page, cell)?;
            (self.holds(&page.when, numbers) && self.holds(&cell.when, numbers)).then_some((page, cell, numbers))
        });
        let any = || everywhere().find_map(|(page, cell)| Some((page, cell, its(page, cell)?)));
        if let Some((page, cell, numbers)) = there.or_else(any) {
            let bands = phone.bands_of(page).filter(|_| cell.at != address);
            return (self.name(cell, numbers), bands.map(|bands| (bands, numbers[0])));
        }
        let control = self.face.control(address);
        (control.map(|control| control.label.clone()).unwrap_or_default(), None)
    }

    /// The bands the picture has in the hand.
    #[must_use]
    pub fn in_hand<'p>(&self, phone: &'p Phone) -> Option<&'p Bands> {
        phone.bands.iter().find(|bands| self.holds(&bands.when, [1, 1]))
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
    pub fn tint(&self, bands: &Bands, n: u32) -> String {
        let tint: &Tint = &bands.tint;
        // The one that says which is picked: then a band's colour is its
        // number's.
        if bands.picked.as_ref() == Some(&tint.of) {
            return tint.at(f64::from(n) - 1.0);
        }
        tint.at(self.value(&of_band(&tint.of, n)))
    }
}
