//! The workflows that come with the app, in the binary.

use std::sync::LazyLock;

use crate::Workflow;

macro_rules! folders {
    ($($name:literal),* $(,)?) => {
        [$((
            $name,
            include_str!(concat!("../../../../../workflows/", $name, "/workflow.json")),
            include_str!(concat!("../../../../../workflows/", $name, "/guide.md")),
        )),*]
    };
}

// layout:allow(static) read once from the binary and never changed: what the app comes with
static SHIPPED: LazyLock<Vec<Workflow>> = LazyLock::new(|| {
    folders!["mix-a-kit", "comp-takes", "chart-from-recording", "lighting-from-chart"]
        .into_iter()
        .map(|(name, file, guide)| Workflow {
            guide: guide.to_owned(),
            // The tests read every one of them.
            ..serde_json::from_str(file).unwrap_or_else(|why| panic!("workflows/{name}/workflow.json: {why}"))
        })
        .collect()
});

/// Every workflow that comes with the app.
#[must_use]
pub fn shipped() -> &'static [Workflow] {
    &SHIPPED
}
