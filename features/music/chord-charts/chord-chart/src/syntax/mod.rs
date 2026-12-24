//! Keyflow concrete syntax support.
//!
//! This crate owns source-oriented types: spans, tokens, syntax AST nodes, and
//! editor highlighting. `chord-chart` uses these types in domain contracts,
//! but service and domain models live in `chord-chart`.

#![deny(unsafe_code)]

pub mod ast;

mod comments;

#[cfg(feature = "highlighting")]
pub mod highlighting;

pub mod parsing;

pub use comments::comment_start;
pub use parsing::{Lexer, ParseError, TextSpan, Token, TokenType};
