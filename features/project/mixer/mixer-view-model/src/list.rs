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

/// The most rows of one list that are drawn under each other: what fits a
/// mixer short enough to still show the button that opens it.
pub const MOST: usize = 10;

/// `rows` no more than `most` to a list: more are put in lists of that many,
/// each named by its first and last (`Kick … Snare`), and those again.
#[must_use]
pub fn folded(rows: Vec<Row>, most: usize) -> Vec<Row> {
    let most = most.max(2);
    if rows.len() <= most {
        return rows;
    }
    let mut lists = Vec::with_capacity(rows.len() / most + 1);
    let mut rows = rows.into_iter().peekable();
    while rows.peek().is_some() {
        let some: Vec<Row> = rows.by_ref().take(most).collect();
        let named = |row: Option<&Row>| row.map(Row::label).unwrap_or_default().to_owned();
        lists.push(Row::Sub(format!("{} … {}", named(some.first()), named(some.last())), some));
    }
    folded(lists, most)
}

impl Row {
    /// What it says.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Row::Pick { label, .. } | Row::Dim(label) | Row::Heading(label) | Row::Sub(label, _) => label,
            Row::Separator => "",
        }
    }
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
