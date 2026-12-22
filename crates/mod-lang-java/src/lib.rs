//! Java language support.
//!
//! Phase 2 provides Tier 0 only: the tree-sitter grammar and the
//! highlights, symbols, folds and imports queries (`queries/`). The language
//! server lifecycle (Tier 1) arrives in Phase 3.

use core_syntax::LanguageSpec;

/// Highlights query.
pub const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// Symbols query.
pub const SYMBOLS: &str = include_str!("../queries/symbols.scm");
/// Folds query.
pub const FOLDS: &str = include_str!("../queries/folds.scm");
/// Imports query.
pub const IMPORTS: &str = include_str!("../queries/imports.scm");

/// The Java spec for the syntax engine.
#[must_use]
pub fn spec() -> LanguageSpec {
    LanguageSpec {
        prepare: None,
        check: None,
        extra_tokens: None,
        id: "java",
        name: "Java",
        extensions: &["java"],
        grammar: tree_sitter_java::LANGUAGE.into(),
        highlights: HIGHLIGHTS,
        symbols: SYMBOLS,
        folds: FOLDS,
        imports: IMPORTS,
        name_nodes: &["identifier", "type_identifier"],
        qualified_nodes: &[
            "scoped_identifier",
            "scoped_type_identifier",
            "field_access",
            "method_invocation",
        ],
        default_imports: &["java.lang"],
    }
}
