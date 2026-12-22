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
        prepare: Some(blank_multi_dollar),
        check: None,
        extra_tokens: None,
    }
}

/// Kotlin 2.2 multi-dollar strings (`$$"${x}"`) are not in the grammar yet,
/// and one turns the whole declaration around it into an error. Blanking
/// the dollars in front of the quote keeps every offset and line and leaves
/// an ordinary string. `None` when the text has none.
#[must_use]
pub fn blank_multi_dollar(src: &str) -> Option<String> {
    if !src.contains("$$\"") {
        return None;
    }
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            let mut j = i;
            while j < b.len() && b[j] == b'$' {
                j += 1;
            }
            let blank = j - i >= 2 && b.get(j) == Some(&b'"');
            out.extend(std::iter::repeat_n(if blank { b' ' } else { b'$' }, j - i));
            i = j;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    // Only ASCII `$` bytes were replaced by ASCII spaces, so this is UTF-8.
    String::from_utf8(out).ok()
}
