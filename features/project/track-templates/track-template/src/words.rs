//! Whether a name contains a word: old Studio's `monarchy::utils::
//! contains_word` (`music/monarchy/src/utils.rs:54` at `6985ad98f`), the
//! test every template pattern is matched with. Ported on characters:
//! the old one mixed byte offsets with character positions, which went
//! wrong past the first non-ASCII letter.

use alloc::vec::Vec;

/// Whether `pattern` is in `text` as a whole word, ignoring case: at each
/// end, the neighbour isn't a letter or digit, or the case or kind
/// changes there (camelCase `EdCrunch` has `Ed` and `Crunch`; `Kick2`
/// has `Kick`). An empty pattern is in nothing.
pub fn contains_word(text: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let text: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text.iter().flat_map(|c| c.to_lowercase()).collect();
    let pattern: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    // Lowercasing can change the length (rare letters); then compare as is.
    let (haystack, original) = if lower.len() == text.len() {
        (&lower, &text)
    } else {
        (&text, &text)
    };
    if pattern.len() > haystack.len() {
        return false;
    }
    (0..=haystack.len() - pattern.len()).any(|at| {
        let end = at + pattern.len();
        if haystack[at..end] != pattern[..] {
            return false;
        }
        let before = at == 0 || {
            let (b, c) = (original[at - 1], original[at]);
            !b.is_alphanumeric() || (b.is_lowercase() && c.is_uppercase())
        };
        let after = end == original.len() || {
            let (l, a) = (original[end - 1], original[end]);
            !a.is_alphanumeric()
                || (l.is_lowercase() && a.is_uppercase())
                || (l.is_alphabetic() && a.is_ascii_digit())
                || (l.is_ascii_digit() && a.is_alphabetic())
        };
        before && after
    })
}

/// `monarchy/src/utils.rs`'s tests, word for word in what they check.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_contains_word_basic() {
        assert!(contains_word("kick", "kick"));
        assert!(contains_word("Kick", "kick"));
        assert!(contains_word("KICK", "kick"));
    }

    #[test]
    fn test_contains_word_with_separators() {
        assert!(contains_word("kick_in", "kick"));
        assert!(contains_word("kick-in", "kick"));
        assert!(contains_word("kick in", "kick"));
        assert!(contains_word("Kick In", "in"));
    }

    #[test]
    fn test_contains_word_at_boundaries() {
        assert!(contains_word("kick", "kick"));
        assert!(contains_word("the kick drum", "kick"));
        assert!(contains_word("kick drum", "kick"));
        assert!(contains_word("the kick", "kick"));
    }

    #[test]
    fn test_contains_word_not_substring() {
        assert!(!contains_word("kickstart", "kick"));
        assert!(!contains_word("sidekick", "kick"));
        assert!(!contains_word("kicking", "kick"));
    }

    #[test]
    fn test_contains_word_empty_pattern() {
        assert!(!contains_word("kick", ""));
    }

    #[test]
    fn test_contains_word_pattern_longer_than_text() {
        assert!(!contains_word("ki", "kick"));
    }

    #[test]
    fn test_contains_word_camelcase() {
        assert!(contains_word("EdCrunch", "Ed"));
        assert!(contains_word("EdCrunch", "Crunch"));
        assert!(contains_word("JohnyLead", "Johny"));
        assert!(contains_word("JohnyLead", "Lead"));
        assert!(contains_word("JohnyCrunch1", "Johny"));
        assert!(contains_word("JohnyCrunch1", "Crunch"));
        assert!(!contains_word("EdCrunch", "dCr"));
        assert!(!contains_word("EdCrunch", "run"));
    }

    /// New: digits end a word, and letters past ASCII are letters.
    #[test]
    fn digits_end_a_word_and_accents_are_letters() {
        assert!(contains_word("Kick2", "kick"));
        assert!(contains_word("808 Kick", "808"));
        assert!(contains_word("Gtr Élan", "élan"));
        assert!(!contains_word("Ébass", "bass"));
    }
}
