use super::*;

const CHART: &str = "VS 4\nC\nF\nG\nC\n";

#[test]
fn words_put_together_are_the_text() {
    for text in ["", CHART, "  a\t b\n\n\nc", "é ü\n"] {
        assert_eq!(words(text).concat(), text);
    }
    assert_eq!(words("a  b\n\nc"), ["a", "  ", "b", "\n", "\n", "c"]);
}

#[test]
fn changes_done_to_the_old_are_the_new() {
    for (old, new) in [
        (CHART, "VS 4\nAm\nF\nG Em\nC\n"),
        (CHART, ""),
        ("", CHART),
        (CHART, CHART),
        ("a b c d", "d c b a"),
        ("G\nG\nG\n", "G\nG\n"),
    ] {
        let mut made = words(old);
        for change in changes(&words(old), &words(new)).into_iter().rev() {
            made.splice(change.at, change.new);
        }
        assert_eq!(made.concat(), new, "from {old:?}");
    }
}

#[test]
fn a_word_for_a_word_is_one_change_in_its_place() {
    assert_eq!(changes(&words("C F G"), &words("C Dm G")), [Change { at: 2..3, new: vec!["Dm"] }]);
}

#[test]
fn changes_in_two_places_are_both_there() {
    assert_eq!(
        merge(CHART, "VS 4\nAm\nF\nG\nC\n", "VS 4\nC\nF\nG Em\nC\n").as_deref(),
        Some("VS 4\nAm\nF\nG Em\nC\n")
    );
    assert_eq!(merge(CHART, CHART, "VS 4\nC\n").as_deref(), Some("VS 4\nC\n"));
    assert_eq!(merge(CHART, "x", "x").as_deref(), Some("x"), "the same change is one");
}

#[test]
fn two_changes_of_one_place_are_nobodys_to_choose() {
    assert_eq!(merge(CHART, "VS 4\nAm\nF\nG\nC\n", "VS 4\nEm\nF\nG\nC\n"), None);
    assert_eq!(merge("a", "a b", "a c"), None);
}
