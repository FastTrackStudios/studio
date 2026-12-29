//! A list a strip opens (its sends): rows as data, each choice with the one
//! edit it is, so what a list offers is tested with no screen and the view
//! only draws it.

use crate::Edit;

/// A row of a list, its choices each an `E`: an edit, or what a list whose
/// choices aren't all edits has them be ([`crate::inserts::Ask`]).
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a list is built once as it opens; boxing the edit would change every match on it"
)]
pub enum Row<E = Edit> {
    /// A choice, ticked when it's how things are, and what picking it asks for.
    Pick {
        label: String,
        checked: bool,
        edit: E,
    },
    /// Shown but not to pick: nothing there, or why it's refused.
    Dim(String),
    Heading(String),
    Separator,
    /// More rows beside it.
    Sub(String, Vec<Row<E>>),
}

/// The most rows of one list that are drawn under each other: what fits a
/// mixer short enough to still show the button that opens it.
pub const MOST: usize = 10;

/// Between the first and the last name of a list folded away.
const TO: &str = " … ";

/// The track or effect a row is about: what it says up to the remark after
/// two spaces (`Room  in Verb`).
fn about(label: &str) -> &str {
    label.split("  ").next().unwrap_or(label)
}

/// `rows` no more than `most` to a list: more are put in lists of that many,
/// each named by its first and last (`Kick … Snare`), and those again.
#[must_use]
pub fn folded<E>(rows: Vec<Row<E>>, most: usize) -> Vec<Row<E>> {
    let most = most.max(2);
    if rows.len() <= most {
        return rows;
    }
    let mut lists = Vec::with_capacity(rows.len() / most + 1);
    let mut rows = rows.into_iter().peekable();
    while rows.peek().is_some() {
        let some: Vec<Row<E>> = rows.by_ref().take(most).collect();
        // A list of lists runs from its first list's first to its last's last.
        let first = some.first().map(Row::label).unwrap_or_default();
        let last = some.last().map(Row::label).unwrap_or_default();
        let first = about(first.split(TO).next().unwrap_or(first));
        let last = about(last.rsplit(TO).next().unwrap_or(last));
        lists.push(Row::Sub(
            if first == last {
                first.to_owned()
            } else {
                format!("{first}{TO}{last}")
            },
            some,
        ));
    }
    folded(lists, most)
}

impl<E> Row<E> {
    /// The same row, each choice made another kind by `to`.
    #[must_use]
    pub fn map<F>(self, to: &impl Fn(E) -> F) -> Row<F> {
        match self {
            Row::Pick { label, checked, edit } => Row::Pick {
                label,
                checked,
                edit: to(edit),
            },
            Row::Dim(label) => Row::Dim(label),
            Row::Heading(label) => Row::Heading(label),
            Row::Separator => Row::Separator,
            Row::Sub(label, inside) => Row::Sub(label, inside.into_iter().map(|row| row.map(to)).collect()),
        }
    }

    /// What it says.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Row::Pick { label, .. } | Row::Dim(label) | Row::Heading(label) | Row::Sub(label, _) => label,
            Row::Separator => "",
        }
    }
}

/// Each row's choice, in a menu's one count: every row numbered, those
/// inside another straight after it.
#[must_use]
pub fn edits<E>(rows: &[Row<E>]) -> Vec<Option<&E>> {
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
