//! Declarations: a nested outline and a flat list for the symbol index.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tree_sitter::{QueryCursor, StreamingIterator, Tree};

use crate::language::{Language, SymbolCapture};
use crate::lines::{LineIndex, Range};

/// Symbol kinds. Names match `@definition.<name>` captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    /// Package declaration.
    Package,
    /// Class.
    Class,
    /// Interface.
    Interface,
    /// Enum.
    Enum,
    /// Record.
    Record,
    /// Annotation type.
    Annotation,
    /// Object (Kotlin `object`, companion).
    Object,
    /// Method (a function inside a type).
    Method,
    /// Constructor.
    Constructor,
    /// Top-level function.
    Function,
    /// Field.
    Field,
    /// Property.
    Property,
    /// Constant.
    Constant,
    /// Enum member.
    EnumMember,
    /// Type alias.
    TypeAlias,
    /// Element of a markup file.
    Element,
}

impl SymbolKind {
    const ALL: [Self; 16] = [
        Self::Package,
        Self::Class,
        Self::Interface,
        Self::Enum,
        Self::Record,
        Self::Annotation,
        Self::Object,
        Self::Method,
        Self::Constructor,
        Self::Function,
        Self::Field,
        Self::Property,
        Self::Constant,
        Self::EnumMember,
        Self::TypeAlias,
        Self::Element,
    ];

    /// Capture / wire name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Enum => "enum",
            Self::Record => "record",
            Self::Annotation => "annotation",
            Self::Object => "object",
            Self::Method => "method",
            Self::Constructor => "constructor",
            Self::Function => "function",
            Self::Field => "field",
            Self::Property => "property",
            Self::Constant => "constant",
            Self::EnumMember => "enum_member",
            Self::TypeAlias => "type_alias",
            Self::Element => "element",
        }
    }

    /// Kind for a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// Whether the kind holds members.
    #[must_use]
    pub fn is_type(self) -> bool {
        matches!(
            self,
            Self::Class
                | Self::Interface
                | Self::Enum
                | Self::Record
                | Self::Annotation
                | Self::Object
                | Self::Element
        )
    }

    fn default_name(self) -> Option<&'static str> {
        match self {
            Self::Constructor => Some("constructor"),
            Self::Object => Some("Companion"),
            _ => None,
        }
    }
}

/// One node of the outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineItem {
    /// Name.
    pub name: String,
    /// Kind.
    pub kind: SymbolKind,
    /// Short detail such as a parameter list.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Whole declaration.
    pub range: Range,
    /// The name.
    pub selection: Range,
    /// Members.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<OutlineItem>,
    /// Not in the source: what Lombok generates.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
}

/// A declaration for the symbol index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolDef {
    /// Name.
    pub name: String,
    /// Kind.
    pub kind: SymbolKind,
    /// Enclosing types joined with `.` (empty at top level).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub container: String,
    /// Short detail.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The name.
    pub selection: Range,
}

struct Raw {
    kind: SymbolKind,
    pattern: usize,
    start: usize,
    end: usize,
    name: String,
    name_range: (usize, usize),
    detail: String,
    defaulted: bool,
}

const DETAIL_MAX: usize = 120;

fn squash(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(DETAIL_MAX + 4));
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(ch);
        if out.len() >= DETAIL_MAX {
            out.push('…');
            break;
        }
    }
    out
}

fn collect(lang: &Language, tree: &Tree, text: &str) -> Vec<Raw> {
    let mut cursor = QueryCursor::new();
    let mut best: HashMap<(usize, usize, usize, usize), Raw> = HashMap::new();
    let mut matches = cursor.matches(&lang.symbols, tree.root_node(), text.as_bytes());
    while let Some(m) = matches.next() {
        let mut def = None;
        let mut name = None;
        let mut detail = String::new();
        for cap in m.captures() {
            match lang.symbol_captures.get(cap.index as usize) {
                Some(SymbolCapture::Definition(k)) => def = Some((*k, cap.node)),
                Some(SymbolCapture::Name) => name = Some(cap.node),
                Some(SymbolCapture::Detail) => {
                    detail = squash(cap.node.utf8_text(text.as_bytes()).unwrap_or_default());
                }
                _ => {}
            }
        }
        let Some((kind, node)) = def else { continue };
        let (name, name_range, defaulted) = match name {
            Some(n) => (
                n.utf8_text(text.as_bytes()).unwrap_or_default().to_owned(),
                (n.start_byte(), n.end_byte()),
                false,
            ),
            None => match kind.default_name() {
                Some(d) => (d.to_owned(), (node.start_byte(), node.start_byte()), true),
                None => continue,
            },
        };
        if name.is_empty() {
            continue;
        }
        let key = (
            node.start_byte(),
            node.end_byte(),
            name_range.0,
            name_range.1,
        );
        let raw = Raw {
            kind,
            pattern: m.pattern_index,
            start: node.start_byte(),
            end: node.end_byte(),
            name,
            name_range,
            detail,
            defaulted,
        };
        match best.get(&key) {
            Some(prev) if prev.pattern <= raw.pattern => {}
            _ => {
                best.insert(key, raw);
            }
        }
    }
    // A default name only stands in when no pattern named the node.
    let named: std::collections::HashSet<(usize, usize)> = best
        .values()
        .filter(|r| !r.defaulted)
        .map(|r| (r.start, r.end))
        .collect();
    let mut raws: Vec<Raw> = best
        .into_values()
        .filter(|r| !r.defaulted || !named.contains(&(r.start, r.end)))
        .collect();
    raws.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then(b.end.cmp(&a.end))
            .then(a.name_range.0.cmp(&b.name_range.0))
    });
    raws
}

fn range(text: &str, lines: &LineIndex, s: usize, e: usize) -> Range {
    Range {
        start: lines.pos(text, s),
        end: lines.pos(text, e),
    }
}

/// Builds the nested outline.
pub(crate) fn outline(
    lang: &Language,
    tree: &Tree,
    text: &str,
    lines: &LineIndex,
) -> Vec<OutlineItem> {
    // Stack of open items with their byte end.
    let mut roots: Vec<OutlineItem> = Vec::new();
    let mut stack: Vec<(OutlineItem, usize, usize)> = Vec::new();
    let close = |stack: &mut Vec<(OutlineItem, usize, usize)>, roots: &mut Vec<OutlineItem>| {
        if let Some((item, _, _)) = stack.pop() {
            match stack.last_mut() {
                Some((parent, _, _)) => parent.children.push(item),
                None => roots.push(item),
            }
        }
    };
    for raw in collect(lang, tree, text) {
        while let Some((_, s, e)) = stack.last() {
            // A sibling sharing the same declaration node (`int a, b;`)
            // is not a child.
            if raw.end <= *e && !(raw.start == *s && raw.end == *e) {
                break;
            }
            close(&mut stack, &mut roots);
        }
        let parent_is_type = stack.last().is_some_and(|(p, _, _)| p.kind.is_type());
        let kind = if raw.kind == SymbolKind::Function && parent_is_type {
            SymbolKind::Method
        } else {
            raw.kind
        };
        let item = OutlineItem {
            name: raw.name,
            kind,
            detail: raw.detail,
            range: range(text, lines, raw.start, raw.end),
            selection: range(text, lines, raw.name_range.0, raw.name_range.1),
            children: Vec::new(),
            generated: false,
        };
        if kind.is_type() {
            stack.push((item, raw.start, raw.end));
        } else {
            match stack.last_mut() {
                Some((parent, _, _)) => parent.children.push(item),
                None => roots.push(item),
            }
        }
    }
    while !stack.is_empty() {
        close(&mut stack, &mut roots);
    }
    if lang.id() == "java" {
        crate::lombok::add(&mut roots, tree, text, lines);
    }
    roots
}

/// Flattens an outline into index entries.
pub(crate) fn flatten(items: &[OutlineItem]) -> Vec<SymbolDef> {
    fn walk(items: &[OutlineItem], container: &str, out: &mut Vec<SymbolDef>) {
        for item in items {
            out.push(SymbolDef {
                name: item.name.clone(),
                kind: item.kind,
                container: container.to_owned(),
                detail: item.detail.clone(),
                selection: item.selection,
            });
            if !item.children.is_empty() {
                let inner = if container.is_empty() {
                    item.name.clone()
                } else {
                    format!("{container}.{}", item.name)
                };
                walk(&item.children, &inner, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(items, "", &mut out);
    out
}
