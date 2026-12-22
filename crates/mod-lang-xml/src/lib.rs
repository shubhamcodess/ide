//! XML language support: `pom.xml`, Spring and Logback configuration, XSD,
//! WSDL and the like. The grammar colours, folds and outlines; `check` says
//! in words what is wrong, which a grammar's "syntax error" does not.

mod check;

use core_syntax::{LanguageSpec, TokenKind};

/// Highlights query.
pub const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// Symbols query.
pub const SYMBOLS: &str = include_str!("../queries/symbols.scm");
/// Folds query.
pub const FOLDS: &str = include_str!("../queries/folds.scm");

/// `${...}` in text and attribute values: a property of the build or the
/// configuration, coloured as one.
fn placeholders(text: &str) -> Vec<(usize, usize, TokenKind)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = text.get(at..).and_then(|t| t.find("${")) {
        let start = at + i;
        let rest = text.get(start + 2..).unwrap_or_default();
        match rest.find(['}', '<', '\n']) {
            Some(n) if rest.as_bytes().get(n) == Some(&b'}') => {
                at = start + 2 + n + 1;
                out.push((start, at, TokenKind::Constant));
            }
            _ => at = start + 2,
        }
    }
    out
}

/// The XML spec for the syntax engine.
#[must_use]
pub fn spec() -> LanguageSpec {
    LanguageSpec {
        prepare: None,
        check: Some(check::check),
        extra_tokens: Some(placeholders),
        id: "xml",
        name: "XML",
        extensions: &[
            "xml", "xsd", "xsl", "xslt", "wsdl", "pom", "fxml", "jrxml", "xhtml", "iml",
        ],
        grammar: tree_sitter_xml::LANGUAGE_XML.into(),
        highlights: HIGHLIGHTS,
        symbols: SYMBOLS,
        folds: FOLDS,
        imports: "",
        name_nodes: &["Name"],
        qualified_nodes: &[],
        default_imports: &[],
    }
}
