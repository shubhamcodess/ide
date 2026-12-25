//! Language-agnostic syntax engine on tree-sitter (northstar §10.1, Tier 0).
//!
//! A language is described by a [`LanguageSpec`]: a grammar plus three
//! queries written against this crate's capture vocabulary:
//!
//! - **highlights**: captures named after a [`TokenKind`] (`@keyword`,
//!   `@type`, ...), or `@none` to clear the colour of a nested range (for
//!   example the code inside a string interpolation). Smaller ranges win
//!   over larger ones; for identical ranges the earlier pattern wins.
//! - **symbols**: `@definition.<kind>` on the declaration node (see
//!   [`SymbolKind`]), with `@name` on its name and an optional `@detail`
//!   (for example the parameter list).
//! - **folds**: `@fold`, `@fold.comment` or `@fold.imports` on foldable
//!   nodes. Adjacent imports are merged into one range.
//! - **imports**: `@package` and, per import, `@import`, `@import.path`
//!   and the optional `@import.wildcard`, `@import.alias`, `@import.static`.
//!
//! Language support lives in separate crates (`mod-lang-*`) so this crate
//! stays free of any particular grammar.
//!
//! Positions are `line` (0-based) and `col` in UTF-16 code units, which is
//! what editors running in a web view use.

mod around;
mod document;
mod folding;
mod highlight;
mod imports;
mod language;
mod lines;
mod lombok;
mod plain;
mod receiver;
mod symbols;

pub use around::Ending;
pub use document::{Document, SyntaxIssue, TextEdit};
pub use folding::{FoldKind, FoldRange};
pub use highlight::{Token, TokenKind, encode as encode_tokens};
pub use imports::{FileInfo, Import, Reference};
pub use language::{ExtraTokens, Found, Language, LanguageSpec, Registry};
pub use lines::{LineIndex, Pos, Range};
pub use plain::{Note, Part, PlainDocument, PlainLanguage, Reading};
pub use symbols::{OutlineItem, SymbolDef, SymbolKind};
/// The tree-sitter version the engine is built on, for language crates.
pub use tree_sitter;

/// Largest source the engine parses. Bigger files open as plain text.
pub const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;

/// Errors from the syntax engine.
#[derive(Debug, thiserror::Error)]
pub enum SyntaxError {
    /// The grammar could not be loaded (ABI mismatch).
    #[error("language `{language}` could not be loaded: {message}")]
    Language {
        /// Language id.
        language: String,
        /// Reason.
        message: String,
    },
    /// A query of a language spec does not compile.
    #[error("{part} query of `{language}` is invalid: {message}")]
    Query {
        /// Language id.
        language: String,
        /// `highlights`, `symbols` or `folds`.
        part: &'static str,
        /// Reason.
        message: String,
    },
    /// The parser gave up (cancelled or out of memory).
    #[error("`{language}` parser produced no tree")]
    Parse {
        /// Language id.
        language: String,
    },
    /// The source is larger than [`MAX_SOURCE_BYTES`].
    #[error("source is {size} bytes, above the {max} byte limit for syntax analysis")]
    TooLarge {
        /// Source size.
        size: usize,
        /// Limit.
        max: usize,
    },
    /// An edit position lies outside the document.
    #[error("position {line}:{col} is outside the document")]
    OutOfRange {
        /// Line.
        line: u32,
        /// Column.
        col: u32,
    },
}
