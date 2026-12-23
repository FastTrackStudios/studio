//! A list a strip opens (its sends): rows as data, each choice with the one
//! edit it is, so what a list offers is tested with no screen and the view
//! only draws it.

use crate::Edit;

/// A row of a list.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a list is built once as it opens; boxing the edit would change every match on it"
)]
pub enum Row {
    /// A choice, ticked when it's how things are, and what picking it asks for.
    Pick {
        label: String,
        checked: bool,
        edit: Edit,
    },
    /// Shown but not to pick: nothing there, or why it's refused.
    Dim(String),
    Heading(String),
    Separator,
    /// More rows beside it.
    Sub(String, Vec<Row>),
}

/// Each row's edit, in a menu's one count: every row numbered, those
/// inside another straight after it.
#[must_use]
pub fn edits(rows: &[Row]) -> Vec<Option<&Edit>> {
    let mut out = Vec::new();
    for row in rows {
        match row {
            Row::Pick { edit, .. } => out.push(Some(edit)),
            Row::Dim(_) | Row::Heading(_) | Row::Separator => out.push(None),
            Row::Sub(_, inside) => {
                out.push(None);
                out.extend(edits(inside));
            }
        }
    }
    out
}
