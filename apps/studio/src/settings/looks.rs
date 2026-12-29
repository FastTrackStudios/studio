//! Look for effects: which installed Pro each effect opens with, on this
//! device. Only effects with more than the factory's are listed.

use super::*;
use effect_panel::view::{Dressed, dressed};
use effect_panel::window::PanelLibrary;
use std::collections::BTreeMap;

/// The factory's own look.
const FACTORY: &str = "Eclipse";

/// The looks the window's panels draw from, and how the window is told that
/// a setting changed (it looks for itself only once a second).
#[derive(Clone, Default)]
pub struct Installed {
    /// Put there as the window opens; read from the disk when first used.
    pub library: Rc<std::cell::OnceCell<PanelLibrary>>,
    pub changed: Rc<Cell<bool>>,
}

impl PartialEq for Installed {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.library, &other.library)
    }
}

impl Installed {
    fn dressed(&self) -> Vec<Dressed> {
        self.library
            .get()
            .inspect(|library| library.want_all())
            .and_then(|library| library.read().ok().map(|library| dressed(&library)))
            .unwrap_or_default()
    }
}

/// What each effect's look is chosen by: an effect's id, an installed look's.
type Chosen = BTreeMap<String, String>;

/// The one of `effect`'s looks it opens with: the factory's (0) where
/// nothing is chosen, or what's chosen isn't installed.
fn opens_with(effect: &Dressed, chosen: &Chosen) -> u32 {
    let at = chosen
        .get(&effect.effect)
        .and_then(|id| effect.pros.iter().position(|p| p.id == *id));
    at.unwrap_or(0) as u32
}

/// Whose looks can be chosen for all effects at once.
fn authors(effects: &[Dressed]) -> Vec<String> {
    let mut authors: Vec<String> = effects.iter().flat_map(|e| &e.pros[1..]).map(|p| p.author.clone()).collect();
    authors.sort();
    authors.dedup();
    authors
}

/// The change that opens every effect `author` has a look for with it, or
/// (`None`) every effect with the factory's.
fn all_by(effects: &[Dressed], author: Option<&str>) -> serde_json::Value {
    let Some(author) = author else {
        return json!({"effect_looks": null});
    };
    let looks: Chosen = effects
        .iter()
        .filter_map(|e| Some((e.effect.clone(), e.pros[1..].iter().find(|p| p.author == author)?.id.clone())))
        .collect();
    json!({"effect_looks": looks})
}

/// The one of `authors` every effect it has a look for opens with, after
/// the factory's (0); `None` when they are mixed.
fn all_on(effects: &[Dressed], authors: &[String], chosen: &Chosen) -> Option<u32> {
    if effects.iter().all(|e| opens_with(e, chosen) == 0) {
        return Some(0);
    }
    let on = authors.iter().position(|author| {
        effects.iter().all(|e| {
            let has = e.pros[1..].iter().any(|p| p.author == *author);
            !has || e.pros[opens_with(e, chosen) as usize].author == *author
        })
    })?;
    Some(on as u32 + 1)
}

#[component]
pub(super) fn Looks(installed: Installed, chosen: Chosen) -> Element {
    let apply = use_context::<Apply>().0;
    let mut effects = use_signal(|| installed.dressed());
    use_future(move || {
        let installed = installed.clone();
        async move {
            loop {
                let next = installed.dressed();
                if *effects.peek() != next {
                    effects.set(next);
                }
                futures_timer::Delay::new(std::time::Duration::from_millis(400)).await;
            }
        }
    });
    let effects = effects();
    if effects.is_empty() {
        return rsx! {};
    }
    let authors = authors(&effects);
    let on = all_on(&effects, &authors, &chosen);
    rsx! {
        Group { title: "Look for effects",
            Field { label: "All effects",
                Segments {
                    mark: "look-all",
                    values: (0..=authors.len() as u32).collect::<Vec<_>>(),
                    on,
                    words: {
                        let authors = authors.clone();
                        move |n: u32| n.checked_sub(1).map_or_else(|| FACTORY.to_string(), |n| authors[n as usize].clone())
                    },
                    onpick: {
                        let effects = effects.clone();
                        move |n: u32| apply.call(all_by(&effects, n.checked_sub(1).map(|n| authors[n as usize].as_str())))
                    },
                }
            }
            for effect in effects {
                div { key: "{effect.effect}", "data-effect-look": "{effect.effect}",
                    Field { label: effect.name.clone(),
                        Segments {
                            mark: "look",
                            values: (0..effect.pros.len() as u32).collect::<Vec<_>>(),
                            on: Some(opens_with(&effect, &chosen)),
                            words: {
                                let pros = effect.pros.clone();
                                move |n: u32| if n == 0 { FACTORY.to_string() } else { pros[n as usize].name.clone() }
                            },
                            onpick: {
                                let effect = effect.clone();
                                move |n: u32| {
                                    let look = (n > 0).then(|| effect.pros[n as usize].id.clone());
                                    apply.call(json!({"effect_looks": {(effect.effect.clone()): look}}));
                                }
                            },
                        }
                    }
                }
            }
            Note { "Effects with a view of their own chosen in a song keep it." }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effect_panel::view::Pro;

    fn effect(id: &str, looks: &[(&str, &str)]) -> Dressed {
        Dressed {
            effect: id.into(),
            name: id.into(),
            pros: [("factory", "Factory")]
                .iter()
                .chain(looks)
                .map(|(look, author)| Pro {
                    id: format!("{id}.{look}"),
                    name: (*look).into(),
                    author: (*author).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn one_choice_sets_every_effect_that_has_it() {
        let effects = [
            effect("tone", &[("night", "Ann"), ("day", "Ben")]),
            effect("echo", &[("night", "Ann")]),
        ];
        let authors = authors(&effects);
        assert_eq!(authors, ["Ann", "Ben"]);
        assert_eq!(
            all_by(&effects, Some("Ann")),
            json!({"effect_looks": {"tone": "tone.night", "echo": "echo.night"}})
        );
        assert_eq!(all_by(&effects, Some("Ben")), json!({"effect_looks": {"tone": "tone.day"}}));
        assert_eq!(all_by(&effects, None), json!({"effect_looks": null}));

        let on = |chosen: &[(&str, &str)]| {
            let chosen = chosen.iter().map(|(e, l)| ((*e).to_string(), (*l).to_string())).collect();
            all_on(&effects, &authors, &chosen)
        };
        assert_eq!(on(&[]), Some(0));
        assert_eq!(on(&[("tone", "tone.night"), ("echo", "echo.night")]), Some(1));
        assert_eq!(on(&[("tone", "tone.day")]), Some(2));
        assert_eq!(on(&[("echo", "echo.night")]), None, "mixed");
        assert_eq!(on(&[("echo", "echo.gone")]), Some(0), "one that isn't installed is the factory's");
    }
}
