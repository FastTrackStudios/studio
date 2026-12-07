//! The editor's edits: an element moved, sized, added, removed, restyled or
//! given another kind, each checked against the surface's rules
//! ([`Surface::check`]) and refused whole.

use crate::{
    SurfaceError,
    document::{Element, Kind, Place, Style, Surface},
};

/// One edit.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// `id` placed at `at` (moved, sized, or both).
    Place {
        id: String,
        at: Place,
    },
    /// `element` added, over the rest.
    Add {
        element: Element,
    },
    Remove {
        id: String,
    },
    /// `id` given another kind: its label, its press, its binding.
    Kind {
        id: String,
        kind: Kind,
    },
    Style {
        id: String,
        style: Style,
    },
    /// `id`'s visibility condition (none: always).
    Visible {
        id: String,
        visible: Option<String>,
    },
}

impl Surface {
    /// The surface after `edit`, or why it's refused.
    pub fn edit(&self, edit: &Edit) -> Result<Surface, SurfaceError> {
        let mut next = self.clone();
        let index = |id: &str| {
            self.elements
                .iter()
                .position(|element| element.id == id)
                .ok_or_else(|| SurfaceError::NoSuchElement { id: id.to_owned() })
        };
        match edit {
            Edit::Place { id, at } => {
                self.fits(id, *at)?;
                next.elements[index(id)?].at = *at;
            }
            Edit::Add { element } => {
                if self.element(&element.id).is_some() {
                    return Err(SurfaceError::ElementTwice { id: element.id.clone() });
                }
                self.fits(&element.id, element.at)?;
                next.elements.push(element.clone());
            }
            Edit::Remove { id } => {
                next.elements.remove(index(id)?);
            }
            Edit::Kind { id, kind } => next.elements[index(id)?].kind = kind.clone(),
            Edit::Style { id, style } => next.elements[index(id)?].style = style.clone(),
            Edit::Visible { id, visible } => next.elements[index(id)?].visible = visible.clone(),
        }
        Ok(next)
    }

    /// A name for a new element of `kind` no element has: `button`, `button-2`…
    pub fn free_id(&self, kind: &Kind) -> String {
        let word = kind.word();
        (1..)
            .map(|n| if n == 1 { word.to_owned() } else { format!("{word}-{n}") })
            .find(|id| self.element(id).is_none())
            .expect("some name is free")
    }
}
