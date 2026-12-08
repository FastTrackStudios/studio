//! The README's table of which processor has a face of its own in which
//! form factor, made from the registry: checked on every run, written
//! anew with `UPDATE_README=1`, so it can't go stale.

use face_form::FormFactor;

const BEGIN: &str = "<!-- faces table: made by tests/readme.rs -->";
const END: &str = "<!-- end of faces table -->";

fn table() -> String {
    let registry = signal_view::builtin::registry();
    let catalog = signal_view::builtin::catalog(vec![signal_view::builtin::example_hosted()]);
    let forms: Vec<FormFactor> = FormFactor::ALL.into_iter().chain([FormFactor::Panel]).collect();
    let mut out = format!(
        "| processor | {} |\n|---|{}\n",
        forms.iter().map(|form| form.id()).collect::<Vec<_>>().join(" | "),
        "---|".repeat(forms.len())
    );
    for processor in &catalog.processors {
        let declared = registry.declared_all().find(|set| set.processor == processor.id);
        let cells: Vec<String> = forms
            .iter()
            .map(|form| {
                let own = declared.is_some_and(|set| set.face(*form).is_some());
                let named: Vec<&str> = declared
                    .map(|set| set.named.iter().filter(|(_, at, _)| at == form).map(|(key, _, _)| *key).collect())
                    .unwrap_or_default();
                match (own, named.is_empty()) {
                    (true, _) => "own".to_owned(),
                    (false, false) => format!("by name: {}", named.join(", ")),
                    (false, true) => "·".to_owned(),
                }
            })
            .collect();
        out.push_str(&format!("| `{}` | {} |\n", processor.id, cells.join(" | ")));
    }
    out
}

#[test]
fn the_readmes_faces_table_is_the_registrys() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/README.md");
    let readme = std::fs::read_to_string(path).unwrap_or_default();
    let made = format!("{BEGIN}\n{}{END}", table());
    let now = match (readme.find(BEGIN), readme.find(END)) {
        (Some(begin), Some(end)) => readme[begin..end + END.len()].to_owned(),
        _ => String::new(),
    };
    if std::env::var_os("UPDATE_README").is_some() {
        let written = match (readme.find(BEGIN), readme.find(END)) {
            (Some(begin), Some(end)) => format!("{}{made}{}", &readme[..begin], &readme[end + END.len()..]),
            _ => format!("{readme}\n{made}\n"),
        };
        std::fs::write(path, written).unwrap();
        return;
    }
    assert_eq!(
        now, made,
        "README.md's faces table is stale: UPDATE_README=1 cargo test -p signal-view --test readme"
    );
}
