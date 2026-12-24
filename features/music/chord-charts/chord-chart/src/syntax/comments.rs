//! Where a line's words stop being music: a `;` starts a comment, unless
//! it's in a cue.

/// Where `line`'s comment, or the next layer of a `<< … ; … >>`, starts: its
/// first `;` outside a quoted cue. A quote never closed is no cue.
#[must_use]
pub fn comment_start(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b';' => return Some(at),
            b'"' => at += line[at + 1..].find('"').map_or(1, |close| close + 2),
            _ => at += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::comment_start;

    #[test]
    fn a_comment_starts_at_a_semicolon_no_cue_holds() {
        assert_eq!(comment_start("C F ; two bars"), Some(4));
        assert_eq!(comment_start("; all of it"), Some(0));
        assert_eq!(comment_start("\"Vox; drums in\" C"), None);
        assert_eq!(comment_start("\"Vox; drums\" C ; a \"note\""), Some(15));
        // Still being typed: no cue yet, so the rest of the line isn't one.
        assert_eq!(comment_start("C \"Vox ; drums"), Some(7));
        assert_eq!(comment_start("é ; ♭"), Some(3));
        assert_eq!(comment_start("C F"), None);
    }
}
