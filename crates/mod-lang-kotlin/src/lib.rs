//! Kotlin language support.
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

/// The Kotlin spec for the syntax engine.
#[must_use]
pub fn spec() -> LanguageSpec {
    LanguageSpec {
        id: "kotlin",
        name: "Kotlin",
        extensions: &["kt", "kts"],
        grammar: tree_sitter_kotlin_ng::LANGUAGE.into(),
        highlights: HIGHLIGHTS,
        symbols: SYMBOLS,
        folds: FOLDS,
        imports: IMPORTS,
        name_nodes: &["identifier"],
        qualified_nodes: &["navigation_expression", "qualified_identifier", "user_type"],
        default_imports: &[
            "kotlin",
            "kotlin.annotation",
            "kotlin.collections",
            "kotlin.comparisons",
            "kotlin.io",
            "kotlin.ranges",
            "kotlin.sequences",
            "kotlin.text",
            "kotlin.jvm",
            "java.lang",
        ],
    }
}
