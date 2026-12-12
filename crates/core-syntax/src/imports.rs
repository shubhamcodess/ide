//! Package, imports and the name reference under a position: the inputs
//! of Tier 0 name resolution (done by the index, which knows every file).

use serde::{Deserialize, Serialize};
use tree_sitter::{Node, QueryCursor, StreamingIterator, Tree};

use crate::language::{ImportCapture, Language};
use crate::lines::{LineIndex, Pos, Range};

/// One import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// Dotted path without the wildcard: `java.util.List`, `x.y` for `x.y.*`.
    pub path: String,
    /// `x.y.*`.
    #[serde(default)]
    pub wildcard: bool,
    /// Java `import static`.
    #[serde(default, rename = "static")]
    pub is_static: bool,
    /// Kotlin `import a.B as C`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

impl Import {
    /// The simple name this import brings into scope (alias or last
    /// segment), if it is not a wildcard.
    #[must_use]
    pub fn binds(&self) -> Option<&str> {
        if self.wildcard {
            return None;
        }
        self.alias
            .as_deref()
            .or_else(|| self.path.rsplit('.').next())
    }
}

/// Package and imports of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    /// Package (empty for the default package).
    pub package: String,
    /// Imports in source order.
    pub imports: Vec<Import>,
}

/// A name under a position, with what qualifies it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    /// The name.
    pub name: String,
    /// Dotted qualifier before the name (`java.util` in `java.util.List`).
    #[serde(default)]
    pub qualifier: Vec<String>,
    /// The name is a member of an expression (`foo().bar`), so its owner
    /// type is unknown without type information.
    #[serde(default)]
    pub on_expression: bool,
    /// Where the name is.
    pub range: Range,
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

pub(crate) fn file_info(lang: &Language, tree: &Tree, text: &str) -> FileInfo {
    let mut info = FileInfo::default();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&lang.imports, tree.root_node(), text.as_bytes());
    let mut seen = std::collections::HashSet::new();
    while let Some(m) = matches.next() {
        let mut import = None;
        let mut imp = Import {
            path: String::new(),
            wildcard: false,
            is_static: false,
            alias: None,
        };
        for cap in m.captures() {
            let t = cap.node.utf8_text(text.as_bytes()).unwrap_or_default();
            match lang.import_captures.get(cap.index as usize) {
                Some(ImportCapture::Package) => info.package = clean(t),
                Some(ImportCapture::Import) => import = Some(cap.node.start_byte()),
                Some(ImportCapture::Path) => imp.path = clean(t),
                Some(ImportCapture::Wildcard) => imp.wildcard = true,
                Some(ImportCapture::Alias) => imp.alias = Some(t.to_owned()),
                Some(ImportCapture::Static) => imp.is_static = true,
                _ => {}
            }
        }
        if let Some(at) = import
            && !imp.path.is_empty()
            && seen.insert(at)
        {
            info.imports.push(imp);
        }
    }
    info
}

fn is_dotted_prefix(s: &str) -> bool {
    // "a.b." or "" : identifier segments each followed by a dot.
    s.is_empty()
        || (s.ends_with('.')
            && s[..s.len() - 1].split('.').all(|seg| {
                let mut chars = seg.chars();
                chars
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
                    && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            }))
}

pub(crate) fn reference_at(
    lang: &Language,
    tree: &Tree,
    text: &str,
    lines: &LineIndex,
    pos: Pos,
) -> Option<Reference> {
    let byte = lines.byte(text, pos).ok()?;
    let root = tree.root_node();
    // The name under the cursor, or just before it (cursor after the name).
    let find = |b: usize| -> Option<Node<'_>> {
        let n = root.named_descendant_for_byte_range(b, b)?;
        lang.name_nodes.contains(&n.kind()).then_some(n)
    };
    let node = find(byte).or_else(|| byte.checked_sub(1).and_then(find))?;
    let name = node.utf8_text(text.as_bytes()).ok()?.to_owned();

    // Climb through qualified-name nodes where we are the right-hand side.
    let mut top = node;
    while let Some(parent) = top.parent() {
        if !lang.qualified_nodes.contains(&parent.kind()) {
            break;
        }
        // We qualify nothing to our right: no later name in the parent.
        let mut rightmost = true;
        let mut next = top.next_named_sibling();
        while let Some(sib) = next {
            if lang.name_nodes.contains(&sib.kind()) || lang.qualified_nodes.contains(&sib.kind()) {
                rightmost = false;
                break;
            }
            next = sib.next_named_sibling();
        }
        let is_name = parent
            .child_by_field_name("name")
            .is_some_and(|n| n.id() == top.id());
        if !(rightmost || is_name) {
            break;
        }
        top = parent;
    }
    let before = text
        .get(top.start_byte()..node.start_byte())
        .unwrap_or_default();
    let before = clean(before);
    let (qualifier, on_expression) = if is_dotted_prefix(&before) {
        let q = before
            .trim_end_matches('.')
            .split('.')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        (q, false)
    } else {
        (Vec::new(), true)
    };
    Some(Reference {
        name,
        qualifier,
        on_expression,
        range: Range {
            start: lines.pos(text, node.start_byte()),
            end: lines.pos(text, node.end_byte()),
        },
    })
}
