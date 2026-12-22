//! Language specs, compiled languages and the registry.

use std::path::Path;
use std::sync::Arc;

use tree_sitter::Query;

use crate::SyntaxError;
use crate::folding::FoldKind;
use crate::highlight::{Paint, TokenKind};
use crate::symbols::SymbolKind;

/// What a language crate provides.
#[derive(Debug, Clone)]
pub struct LanguageSpec {
    /// Stable id, for example `java`.
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// File extensions without the dot, lower case.
    pub extensions: &'static [&'static str],
    /// The grammar.
    pub grammar: tree_sitter::Language,
    /// Highlights query.
    pub highlights: &'static str,
    /// Symbols query.
    pub symbols: &'static str,
    /// Folds query.
    pub folds: &'static str,
    /// Imports query: `@package` on the package name; per import `@import`
    /// on the declaration, `@import.path`, and optional `@import.wildcard`,
    /// `@import.alias` and `@import.static`.
    pub imports: &'static str,
    /// Node kinds that are plain names (identifiers).
    pub name_nodes: &'static [&'static str],
    /// Node kinds that join names with `.` (qualified names, member access).
    pub qualified_nodes: &'static [&'static str],
    /// Packages every file imports implicitly (`java.lang`, `kotlin`, ...).
    pub default_imports: &'static [&'static str],
    /// A rewrite of the text before parsing, for syntax the grammar does not
    /// know yet. It must keep every byte offset (same length, same line
    /// breaks) and returns `None` when the text needs nothing.
    pub prepare: Option<fn(&str) -> Option<String>>,
    /// The language's own check, in place of the grammar's errors.
    pub check: Option<fn(&str) -> Vec<Found>>,
    /// Tokens the grammar has no node for (byte range and kind); they win.
    pub extra_tokens: Option<ExtraTokens>,
}

/// Finds tokens in a text, as byte ranges.
pub type ExtraTokens = fn(&str) -> Vec<(usize, usize, TokenKind)>;

/// Something a language's own check found, as a byte range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// First byte.
    pub start: usize,
    /// End byte.
    pub end: usize,
    /// What is wrong, in words.
    pub message: String,
}

/// Role of a capture in the symbols query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SymbolCapture {
    Definition(SymbolKind),
    Name,
    Detail,
    Other,
}

/// A language with compiled queries. Cheap to share.
#[derive(Debug)]
pub struct Language {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) extensions: &'static [&'static str],
    pub(crate) grammar: tree_sitter::Language,
    pub(crate) highlights: Query,
    pub(crate) paints: Vec<Option<Paint>>,
    pub(crate) symbols: Query,
    pub(crate) symbol_captures: Vec<SymbolCapture>,
    pub(crate) folds: Query,
    pub(crate) fold_kinds: Vec<Option<FoldKind>>,
    pub(crate) imports: Query,
    pub(crate) import_captures: Vec<ImportCapture>,
    pub(crate) name_nodes: &'static [&'static str],
    pub(crate) qualified_nodes: &'static [&'static str],
    pub(crate) default_imports: &'static [&'static str],
    pub(crate) prepare: Option<fn(&str) -> Option<String>>,
    pub(crate) check: Option<fn(&str) -> Vec<Found>>,
    pub(crate) extra_tokens: Option<ExtraTokens>,
}

/// Role of a capture in the imports query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportCapture {
    Package,
    Import,
    Path,
    Wildcard,
    Alias,
    Static,
    Other,
}

fn query(spec: &LanguageSpec, part: &'static str, src: &str) -> Result<Query, SyntaxError> {
    Query::new(&spec.grammar, src).map_err(|e| SyntaxError::Query {
        language: spec.id.to_owned(),
        part,
        message: format!("line {}: {}", e.row + 1, e.message),
    })
}

fn unknown(spec: &LanguageSpec, part: &'static str, capture: &str) -> SyntaxError {
    SyntaxError::Query {
        language: spec.id.to_owned(),
        part,
        message: format!("unknown capture `@{capture}`"),
    }
}

impl Language {
    /// Compiles a spec. Fails when the grammar ABI is unsupported, a query
    /// does not compile, or a query uses a capture outside the vocabulary.
    ///
    /// # Errors
    /// [`SyntaxError::Language`] or [`SyntaxError::Query`].
    pub fn compile(spec: &LanguageSpec) -> Result<Arc<Self>, SyntaxError> {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&spec.grammar)
            .map_err(|e| SyntaxError::Language {
                language: spec.id.to_owned(),
                message: e.to_string(),
            })?;

        let highlights = query(spec, "highlights", spec.highlights)?;
        let paints = highlights
            .capture_names()
            .iter()
            .map(|name| {
                if name.starts_with('_') {
                    Ok(None)
                } else if *name == "none" {
                    Ok(Some(Paint::Clear))
                } else {
                    TokenKind::from_name(name)
                        .map(|k| Some(Paint::Kind(k)))
                        .ok_or_else(|| unknown(spec, "highlights", name))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;

        let symbols = query(spec, "symbols", spec.symbols)?;
        let symbol_captures = symbols
            .capture_names()
            .iter()
            .map(|name| match *name {
                "name" => Ok(SymbolCapture::Name),
                "detail" => Ok(SymbolCapture::Detail),
                n if n.starts_with('_') => Ok(SymbolCapture::Other),
                n => n
                    .strip_prefix("definition.")
                    .and_then(SymbolKind::from_name)
                    .map(SymbolCapture::Definition)
                    .ok_or_else(|| unknown(spec, "symbols", n)),
            })
            .collect::<Result<Vec<_>, _>>()?;

        let folds = query(spec, "folds", spec.folds)?;
        let fold_kinds = folds
            .capture_names()
            .iter()
            .map(|name| match *name {
                "fold" => Ok(Some(FoldKind::Region)),
                "fold.comment" => Ok(Some(FoldKind::Comment)),
                "fold.imports" => Ok(Some(FoldKind::Imports)),
                n if n.starts_with('_') => Ok(None),
                n => Err(unknown(spec, "folds", n)),
            })
            .collect::<Result<Vec<_>, _>>()?;

        let imports = query(spec, "imports", spec.imports)?;
        let import_captures = imports
            .capture_names()
            .iter()
            .map(|name| match *name {
                "package" => Ok(ImportCapture::Package),
                "import" => Ok(ImportCapture::Import),
                "import.path" => Ok(ImportCapture::Path),
                "import.wildcard" => Ok(ImportCapture::Wildcard),
                "import.alias" => Ok(ImportCapture::Alias),
                "import.static" => Ok(ImportCapture::Static),
                n if n.starts_with('_') => Ok(ImportCapture::Other),
                n => Err(unknown(spec, "imports", n)),
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Arc::new(Self {
            id: spec.id,
            name: spec.name,
            extensions: spec.extensions,
            grammar: spec.grammar.clone(),
            highlights,
            paints,
            symbols,
            symbol_captures,
            folds,
            fold_kinds,
            imports,
            import_captures,
            name_nodes: spec.name_nodes,
            qualified_nodes: spec.qualified_nodes,
            default_imports: spec.default_imports,
            prepare: spec.prepare,
            check: spec.check,
            extra_tokens: spec.extra_tokens,
        }))
    }

    /// Stable id.
    #[must_use]
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// Display name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Packages imported implicitly by every file.
    #[must_use]
    pub fn default_imports(&self) -> &'static [&'static str] {
        self.default_imports
    }

    /// File extensions.
    #[must_use]
    pub fn extensions(&self) -> &'static [&'static str] {
        self.extensions
    }

    /// The text the parser should see, when it differs from `text`.
    pub(crate) fn prepared(&self, text: &str) -> Option<String> {
        self.prepare
            .and_then(|f| f(text))
            .filter(|t| t.len() == text.len())
    }

    pub(crate) fn parser(&self) -> Result<tree_sitter::Parser, SyntaxError> {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&self.grammar)
            .map_err(|e| SyntaxError::Language {
                language: self.id.to_owned(),
                message: e.to_string(),
            })?;
        Ok(parser)
    }
}

/// Languages known to the daemon.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    langs: Vec<Arc<Language>>,
    plain: Vec<crate::plain::PlainLanguage>,
}

impl Registry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a language; a later language with the same id replaces it.
    pub fn add(&mut self, lang: Arc<Language>) {
        self.langs.retain(|l| l.id != lang.id);
        self.langs.push(lang);
    }

    /// Compiles and adds a spec.
    ///
    /// # Errors
    /// See [`Language::compile`].
    pub fn with(mut self, spec: &LanguageSpec) -> Result<Self, SyntaxError> {
        self.add(Language::compile(spec)?);
        Ok(self)
    }

    /// Adds languages with readers of their own.
    #[must_use]
    pub fn with_plain(mut self, langs: &[crate::plain::PlainLanguage]) -> Self {
        self.plain.extend_from_slice(langs);
        self
    }

    /// The language with a reader of its own for a file, by its name.
    #[must_use]
    pub fn plain_for(&self, path: &Path) -> Option<crate::plain::PlainLanguage> {
        let name = path.file_name()?.to_str()?.to_lowercase();
        self.plain.iter().find(|l| (l.takes)(&name)).copied()
    }

    /// Language by id.
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<Arc<Language>> {
        self.langs.iter().find(|l| l.id == id).cloned()
    }

    /// Language for a file path, by extension.
    #[must_use]
    pub fn for_path(&self, path: &Path) -> Option<Arc<Language>> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        self.langs
            .iter()
            .find(|l| l.extensions.iter().any(|e| *e == ext))
            .cloned()
    }

    /// Ids of all languages.
    #[must_use]
    pub fn ids(&self) -> Vec<&'static str> {
        self.langs.iter().map(|l| l.id).collect()
    }
}
