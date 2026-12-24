use crate::text::chart::parse_chart;

/// Each bar's first chord, and its place under a sign (`1/2`).
fn bars(text: &str) -> Vec<(String, String)> {
    let chart = parse_chart(text).unwrap();
    chart
        .sections
        .iter()
        .flat_map(|section| section.measures())
        .map(|bar| {
            let place = bar
                .simile_run
                .map_or(String::new(), |run| format!("{}/{}", run.index + 1, run.bars));
            assert_eq!(bar.simile, !place.is_empty());
            (bar.chords.first().map(|chord| chord.full_symbol.clone()).unwrap_or_default(), place)
        })
        .collect()
}

fn of(found: &[(&str, &str)]) -> Vec<(String, String)> {
    found
        .iter()
        .map(|(chord, place)| ((*chord).to_owned(), (*place).to_owned()))
        .collect()
}

const HEAD: &str = "Made Up - Nobody\n#C 100bpm 4/4\n\n";

#[test]
fn one_sign_repeats_the_two_bars_before_it() {
    let want = of(&[("C", ""), ("F", ""), ("C", "1/2"), ("F", "2/2")]);
    for line in ["C F %%", "| C | F | %% |", "C F\n%%"] {
        assert_eq!(bars(&format!("{HEAD}VS 4\n{line}\n")), want, "{line}");
    }
    // Again and again, each under a sign of its own.
    let twice = bars(&format!("{HEAD}VS 6\nC F %%2\n"));
    assert_eq!(twice[4..], of(&[("C", "1/2"), ("F", "2/2")]));
}

#[test]
fn one_sign_repeats_four_bars_and_none_before_it_is_none() {
    let four = bars(&format!("{HEAD}VS 8\nC F G Am\n%%%%\n"));
    assert_eq!(four[4..], of(&[("C", "1/4"), ("F", "2/4"), ("G", "3/4"), ("Am", "4/4")]));
    // A section doesn't reach into the one before for its bars.
    assert!(
        bars(&format!("{HEAD}VS 2\nC F\n\nCH\n%%\nG\n"))
            .iter()
            .all(|(_, place)| place.is_empty())
    );
}

#[test]
fn it_is_written_as_it_was() {
    let chart = parse_chart(&format!("{HEAD}VS 4\nC F %%\n")).unwrap();
    let text = crate::text::chart::exporter::keyflow_export::chart_to_keyflow(&chart);
    assert_eq!(text.matches("%%").count(), 1, "{text}");
    assert_eq!(bars(&text), of(&[("C", ""), ("F", ""), ("C", "1/2"), ("F", "2/2")]), "{text}");
}
