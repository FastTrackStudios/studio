//! Clean facade API for common Keyflow text parsing use cases.

/// Parse helpers that accept raw strings and return domain objects.
pub mod parse {
    use chord_chart::chart::{Chart, Melody};
    use chord_chart::chord::Chord;
    use chord_chart::sections::SectionType;
    use chord_chart::syntax::parsing::{Lexer, TokenType};
    use chord_chart::{DynamicMarking, Key, TextCue};

    use crate::text::chart::parse_chart;

    /// Parse full chart text into a `Chart`.
    pub fn chart(text: &str) -> Result<Chart, String> {
        parse_chart(text)
    }

    /// Parse a single chord token into a `Chord`.
    pub fn chord(text: &str) -> Result<Chord, chord_chart::syntax::parsing::ParseError> {
        let mut lexer = Lexer::new(text.to_string());
        let mut tokens = lexer.tokenize();
        if matches!(tokens.last().map(|t| &t.token_type), Some(TokenType::Eof)) {
            tokens.pop();
        }
        Chord::parse(&tokens)
    }

    /// Parse a section type (e.g. "VS", "CH", "Bridge").
    pub fn section_type(text: &str) -> Result<SectionType, String> {
        SectionType::parse(text)
    }

    /// Parse a key signature (e.g. "C", "F#").
    pub fn key(text: &str) -> Result<Key, String> {
        Key::parse(text)
    }

    /// Parse a melody line into a `Melody`.
    pub fn melody(text: &str) -> Result<Melody, String> {
        Melody::parse(text)
    }

    /// Parse a text cue (e.g. `@keys "synth here"`).
    pub fn text_cue(text: &str) -> Result<TextCue, String> {
        TextCue::parse(text)
    }

    /// Parse a dynamic marking (e.g. `<Build>` or `<Hit>:3`).
    pub fn dynamic_marking(text: &str) -> Result<DynamicMarking, String> {
        DynamicMarking::parse(text)
    }
}
