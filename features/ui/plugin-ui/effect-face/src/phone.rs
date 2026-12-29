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

/// What stands for the picked band's number in an address, or for that of
/// the picked one of a page's own ([`Page::each`]).
pub const BAND: &str = "{n}";
/// What stands for the second number, on a page with two.
pub const SECOND: &str = "{k}";

/// The controls under a package's picture on a phone.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Phone {
    /// The effect's one colour: the light of its knobs, `#rrggbb`.
    pub light: String,
    /// What the picture has several of, one of them looked at at a time.
    #[facet(default)]
    pub bands: Vec<Bands>,
    /// The ones reached for first, first.
    pub pages: Vec<Page>,
}

/// Bands of an effect. [`BAND`] in an address is the picked one's number,
/// from 1.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Bands {
    /// What one is called; its pages name it ([`Page::of`]).
    pub name: String,
    /// The picture has them in the hand while all of these hold.
    #[facet(default)]
    pub when: Vec<When>,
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
    /// It is the picked one's of these bands, by their name.
    #[facet(default)]
    pub of: Option<String>,
    /// It has several of the same, one of them looked at: a row of numbers
    /// picks which, and [`BAND`] on this page is that number. A second row
    /// picks one within it ([`SECOND`]): a step of a source.
    #[facet(default)]
    pub each: Vec<Each>,
    /// Opening it puts a control of the face's own there: the picture turns
    /// to what the page is about.
    #[facet(default)]
    pub sets: Option<Set>,
    /// It is there while all of these hold.
    #[facet(default)]
    pub when: Vec<When>,
    pub cells: Vec<Cell>,
}

/// How many of the same a page has, and what one is called.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Each {
    pub name: String,
    pub most: u32,
}

/// Control `at` put to a value of its own units.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Set {
    pub at: String,
    pub to: f64,
}

/// One control on a page.
#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Cell {
    /// The control's address.
    pub at: String,
    /// What it is called here; empty: the control's label.
    #[facet(default)]
    pub name: String,
    /// What its choices are called here; none: as the control has them.
    #[facet(default)]
    pub says: Vec<String>,
    /// A value displayed as a word instead of a number.
    #[facet(default)]
    pub mark: Option<Mark>,
    /// It is there while all of these hold.
    #[facet(default)]
    pub when: Vec<When>,
}

#[derive(Facet, Debug, Clone, PartialEq)]
pub struct Mark {
    pub at: f64,
    pub says: String,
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

/// `address` of the picked one, and of the one within it.
#[must_use]
pub fn of_two(address: &str, [n, k]: [u32; 2]) -> String {
    of_band(address, n).replace(SECOND, &k.to_string())
}

impl Page {
    pub fn new(name: &str, cells: impl IntoIterator<Item = Cell>) -> Page {
        Page {
            name: name.into(),
            of: None,
            each: Vec::new(),
            sets: None,
            when: Vec::new(),
            cells: cells.into_iter().collect(),
        }
    }

    /// The picked one's of `bands`.
    #[must_use]
    pub fn of(self, bands: &str) -> Page {
        Page {
            of: Some(bands.into()),
            ..self
        }
    }

    /// `most` of the same, one called `name`; called again, so many within
    /// each.
    #[must_use]
    pub fn each(mut self, name: &str, most: usize) -> Page {
        self.each.push(Each {
            name: name.into(),
            most: most as u32,
        });
        self
    }

    #[must_use]
    pub fn sets(self, at: impl Into<String>, to: f64) -> Page {
        let sets = Some(Set { at: at.into(), to });
        Page { sets, ..self }
    }

    #[must_use]
    pub fn while_(self, when: When) -> Page {
        let when = self.when.into_iter().chain([when]).collect();
        Page { when, ..self }
    }
}

impl Cell {
    #[must_use]
    pub fn new(at: impl Into<String>, name: &str) -> Cell {
        Cell {
            at: at.into(),
            name: name.into(),
            says: Vec::new(),
            mark: None,
            when: Vec::new(),
        }
    }

    #[must_use]
    pub fn off(self, value: f64) -> Cell {
        self.marked(value, "Off")
    }

    #[must_use]
    pub fn marked(self, at: f64, says: &str) -> Cell {
        Cell {
            mark: Some(Mark { at, says: says.into() }),
            ..self
        }
    }

    /// Its choices by other names than the parameter's.
    #[must_use]
    pub fn says(self, says: &[&str]) -> Cell {
        let says = says.iter().map(|name| (*name).to_owned()).collect();
        Cell { says, ..self }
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
    /// The bands `page` is about.
    #[must_use]
    pub fn bands_of(&self, page: &Page) -> Option<&Bands> {
        let name = page.of.as_ref()?;
        self.bands.iter().find(|bands| bands.name == *name)
    }

    /// Every pair of numbers `page` has its cells for.
    pub fn numbers(&self, page: &Page) -> impl Iterator<Item = [u32; 2]> + use<> {
        let most = |at: usize| page.each.get(at).map_or(1, |each| each.most);
        let first = self.bands_of(page).map_or(most(0), |bands| bands.most);
        let second = most(1);
        (1..=first).flat_map(move |n| (1..=second).map(move |k| [n, k]))
    }

    /// What the choices of control `address` are called here, where a page
    /// has other names for them.
    #[must_use]
    pub fn says(&self, address: &str) -> Option<&[String]> {
        let named = |page: &Page, cell: &Cell| self.numbers(page).any(|numbers| of_two(&cell.at, numbers) == address);
        self.pages.iter().find_map(|page| {
            let cell = page.cells.iter().find(|cell| !cell.says.is_empty() && named(page, cell))?;
            Some(&cell.says[..])
        })
    }

    #[must_use]
    pub fn marked(&self, address: &str, value: f64) -> Option<&str> {
        self.pages.iter().find_map(|page| {
            page.cells.iter().find_map(|cell| {
                let mark = cell.mark.as_ref().filter(|mark| (mark.at - value).abs() < 1e-6)?;
                self.numbers(page)
                    .any(|numbers| of_two(&cell.at, numbers) == address)
                    .then_some(mark.says.as_str())
            })
        })
    }

    /// Everything it names, and what is wrong with it: `choices` says how
    /// many choices the package's control at an address has, if it has one.
    pub(crate) fn faults(&self, choices: &dyn Fn(&str) -> Option<usize>) -> Vec<String> {
        let mut faults = Vec::new();
        let has = |address: &str| choices(address).is_some();
        for page in &self.pages {
            for cell in page.cells.iter().filter(|cell| !cell.says.is_empty()) {
                let first = of_two(&cell.at, [1, 1]);
                if choices(&first).is_some_and(|choices| choices != cell.says.len()) {
                    faults.push(format!("it has {} names for the choices of \"{first}\"", cell.says.len()));
                }
            }
        }
        if rgb(&self.light).is_none() {
            faults.push(format!("\"{}\" isn't a colour as #rrggbb", self.light));
        }
        let mut named = |address: &str, numbers: &mut dyn Iterator<Item = [u32; 2]>| {
            if let Some(missing) = numbers.map(|two| of_two(address, two)).find(|address| !has(address)) {
                faults.push(format!("it has no control \"{missing}\""));
            }
        };
        let once = || std::iter::once([0, 0]);
        for page in &self.pages {
            page.when.iter().for_each(|when| named(&when.at, &mut once()));
            page.sets.iter().for_each(|set| named(&set.at, &mut once()));
            for cell in &page.cells {
                named(&cell.at, &mut self.numbers(page));
                cell.when.iter().for_each(|when| named(&when.at, &mut self.numbers(page)));
            }
        }
        for bands in &self.bands {
            let own = [&bands.used, &bands.count, &bands.picked, &bands.spread];
            let each = || (1..=bands.most).map(|n| [n, 0]);
            (own.into_iter().flatten().chain([&bands.tint.of])).for_each(|at| named(at, &mut each()));
            bands.when.iter().for_each(|when| named(&when.at, &mut once()));
        }
        for page in &self.pages {
            if page.of.is_some() && self.bands_of(page).is_none() {
                faults.push(format!("its page \"{}\" is of bands it hasn't got", page.name));
            }
            if page.each.len() > 2 || (page.of.is_some() && !page.each.is_empty()) {
                faults.push(format!("its page \"{}\" has more numbers to pick than two", page.name));
            }
        }
        for Bands {
            name, used, count, tint, ..
        } in &self.bands
        {
            if used.is_some() == count.is_some() {
                faults.push(format!(
                    "\"{name}\" has a control that says each is there, or one that says how many: one of the two"
                ));
            }
            let Tint { range, log, shades, .. } = tint;
            let spans = matches!(range[..], [a, b] if a.is_finite() && b.is_finite() && a != b && (!log || a.min(b) > 0.0));
            if !spans || shades.is_empty() || shades.iter().any(|shade| rgb(shade).is_none()) {
                faults.push(format!(
                    "\"{name}\"'s colour goes from one number to another, over one or more colours as #rrggbb"
                ));
            }
        }
        if self.pages.iter().all(|page| page.cells.is_empty()) {
            faults.push("it has no controls".into());
        }
        faults
    }
}
