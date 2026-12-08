//! What every [`parameters::Catalogue`] promises. Each implementation runs
//! these, fakes included, with
//! `parameters_conformance::suite!(<a way to make one>, <its holders>)` in a
//! test: the holders are the ones the made catalogue has parameters for.

use parameters::{Address, Catalogue, Holder, ParameterId, Unresolved};

/// Every parameter a holder lists describes as listed, at its own address.
pub fn every_listed_parameter_describes_as_listed<C: Catalogue>(new: impl Fn() -> C, holders: &[Holder]) {
    let catalogue = new();
    for holder in holders {
        let listed = catalogue.list(*holder);
        assert!(
            !listed.is_empty(),
            "{holder:?} was given as a holder with parameters, and lists none"
        );
        for parameter in listed {
            let address = Address::new(*holder, parameter.id.clone());
            assert_eq!(catalogue.describe(address.clone()), Ok(parameter), "{address:?}");
        }
    }
}

/// A holder lists each id once, and every description is a valid one.
pub fn every_listed_parameter_is_valid_and_listed_once<C: Catalogue>(new: impl Fn() -> C, holders: &[Holder]) {
    let catalogue = new();
    for holder in holders {
        let listed = catalogue.list(*holder);
        for (at, parameter) in listed.iter().enumerate() {
            assert_eq!(parameter.check(), Ok(()), "{holder:?} {:?}", parameter.id);
            assert!(
                listed[..at].iter().all(|earlier| earlier.id != parameter.id),
                "{holder:?} lists {:?} twice",
                parameter.id
            );
        }
    }
}

/// What a parameter prints for its least, default and most value reads
/// back as the same text (typed entry is the printed text's inverse).
pub fn text_and_parse_round_trip<C: Catalogue>(new: impl Fn() -> C, holders: &[Holder]) {
    let catalogue = new();
    for holder in holders {
        for parameter in catalogue.list(*holder).into_iter().filter(|parameter| !parameter.own_text) {
            for plain in [parameter.min, parameter.default, parameter.max] {
                let text = parameter.text(plain);
                let read = parameter
                    .parse(&text)
                    .unwrap_or_else(|why| panic!("{holder:?} {:?}: {why}", parameter.id));
                assert_eq!(parameter.text(read), text, "{holder:?} {:?}", parameter.id);
            }
        }
    }
}

/// An id nothing has is unresolved, not an error and not a guess.
pub fn an_unknown_parameter_is_unresolved<C: Catalogue>(new: impl Fn() -> C, holders: &[Holder]) {
    let catalogue = new();
    for holder in holders {
        for id in [ParameterId::name("no such parameter"), ParameterId::Number(u32::MAX)] {
            assert_eq!(
                catalogue.describe(Address::new(*holder, id.clone())),
                Err(Unresolved::NoParameter),
                "{holder:?} {id:?}"
            );
        }
    }
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Catalogue` and the holders it made
/// with parameters (`&[Holder]`). One call per test binary.
#[macro_export]
macro_rules! suite {
    ($new:expr, $holders:expr) => {
        /// The catalogue's promises (`parameters-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn every_listed_parameter_describes_as_listed() {
                $crate::every_listed_parameter_describes_as_listed($new, $holders);
            }

            #[test]
            fn every_listed_parameter_is_valid_and_listed_once() {
                $crate::every_listed_parameter_is_valid_and_listed_once($new, $holders);
            }

            #[test]
            fn text_and_parse_round_trip() {
                $crate::text_and_parse_round_trip($new, $holders);
            }

            #[test]
            fn an_unknown_parameter_is_unresolved() {
                $crate::an_unknown_parameter_is_unresolved($new, $holders);
            }
        }
    };
}
