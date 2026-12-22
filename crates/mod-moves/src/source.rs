//! What a move needs to know of a Java or Kotlin file: its package, its
//! imports, what it declares, and the names it uses without a qualifier.
//! Read from the syntax tree, so it works on unsaved text and before any
//! language server runs.

use std::collections::HashSet;
use std::ops::Range;

use tree_sitter::{Node, Parser};

/// The language of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    /// Java.
    Java,
    /// Kotlin.
    Kotlin,
}

impl Lang {
    /// By file name. Build scripts are no part of a package.
    #[must_use]
    pub fn of(name: &str) -> Option<Self> {
        match name.rsplit_once('.')?.1 {
            "java" => Some(Self::Java),
            "kt" => Some(Self::Kotlin),
            _ => None,
        }
    }
}

/// An import statement.
#[derive(Debug, Clone)]
pub struct Import {
    /// Dotted path without the star.
    pub path: String,
    /// `x.y.*`.
    pub star: bool,
    /// Java `import static`.
    pub fixed: bool,
    /// Kotlin `as C`.
    pub alias: Option<String>,
    /// The whole statement.
    pub at: Range<usize>,
    /// The path in it.
    pub path_at: Range<usize>,
}

impl Import {
    /// The name it brings into the file.
    #[must_use]
    pub fn binds(&self) -> Option<&str> {
        if self.star || self.fixed {
            return None;
        }
        self.alias
            .as_deref()
            .or_else(|| self.path.rsplit('.').next())
    }
}

/// Something declared at the top of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Top {
    /// Name.
    pub name: String,
    /// A Kotlin function or property with a receiver: used as `x.name`.
    pub extends: bool,
    /// A Java type only its own package sees.
    pub package_only: bool,
}

/// A name in the code.
#[derive(Debug, Clone)]
pub struct Name {
    /// Its text.
    pub text: String,
    /// Where it is.
    pub at: Range<usize>,
    /// Something stands before it: `x.name`.
    pub qualified: bool,
    /// It names a type or constructor here, it does not use one.
    pub declares: bool,
}

/// A file read for a move.
#[derive(Debug, Clone)]
pub struct Source {
    /// Language.
    pub lang: Lang,
    /// Package; empty for the default one.
    pub package: String,
    /// The package statement and the name in it.
    pub package_at: Option<(Range<usize>, Range<usize>)>,
    /// Imports in order.
    pub imports: Vec<Import>,
    /// What it declares at the top.
    pub tops: Vec<Top>,
    /// Names used.
    pub names: Vec<Name>,
    /// Names that mean something of the file's own: nested types, type parameters.
    pub own: HashSet<String>,
}

const TYPES: &[&str] = &[
    "class_declaration",
    "record_declaration",
    "interface_declaration",
    "enum_declaration",
    "annotation_type_declaration",
    "object_declaration",
    "type_alias",
];
/// Deeper nesting than any real source has.
const DEEPEST: usize = 400;

struct Reader<'s> {
    src: &'s str,
    out: Source,
}

fn kids<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

/// Reads a file; `None` when it cannot be parsed at all.
#[must_use]
pub fn read(src: &str, lang: Lang) -> Option<Source> {
    let mut p = Parser::new();
    let (spec, blanked) = match lang {
        Lang::Java => (mod_lang_java::spec(), None),
        Lang::Kotlin => (
            mod_lang_kotlin::spec(),
            mod_lang_kotlin::blank_multi_dollar(src),
        ),
    };
    p.set_language(&spec.grammar).ok()?;
    let tree = p.parse(blanked.as_deref().unwrap_or(src), None)?;
    let mut r = Reader {
        src,
        out: Source {
            lang,
            package: String::new(),
            package_at: None,
            imports: Vec::new(),
            tops: Vec::new(),
            names: Vec::new(),
            own: HashSet::new(),
        },
    };
    r.walk(tree.root_node(), 0, 0);
    Some(r.out)
}

impl Reader<'_> {
    fn text(&self, r: Range<usize>) -> &str {
        self.src.get(r).unwrap_or_default()
    }

    /// Without what a grammar counts in at the end: line breaks and blanks.
    fn trimmed(&self, n: Node<'_>) -> Range<usize> {
        let r = n.byte_range();
        let len = self.text(r.clone()).trim_end().len();
        r.start..r.start + len
    }

    fn dotted(&self, n: Node<'_>) -> (String, Range<usize>) {
        let at = self.trimmed(n);
        let t = self.text(at.clone());
        (t.chars().filter(|c| !c.is_whitespace()).collect(), at)
    }

    fn name_node<'t>(n: Node<'t>) -> Option<Node<'t>> {
        n.child_by_field_name("name").or_else(|| {
            kids(n)
                .into_iter()
                .find(|k| matches!(k.kind(), "identifier" | "type_identifier"))
        })
    }

    fn package(&mut self, n: Node<'_>) {
        let name = kids(n).into_iter().find(|k| {
            matches!(
                k.kind(),
                "identifier" | "scoped_identifier" | "qualified_identifier"
            )
        });
        if let Some(name) = name {
            let (text, at) = self.dotted(name);
            self.out.package = text;
            self.out.package_at = Some((self.trimmed(n), at));
        }
    }

    fn import(&mut self, n: Node<'_>) {
        let all = kids(n);
        let Some(path) = all.iter().find(|k| {
            matches!(
                k.kind(),
                "identifier" | "scoped_identifier" | "qualified_identifier"
            )
        }) else {
            return;
        };
        let (text, path_at) = self.dotted(*path);
        let after = all.iter().skip_while(|k| k.id() != path.id()).skip(1);
        let alias = after
            .clone()
            .find(|k| k.kind() == "identifier")
            .map(|k| self.text(k.byte_range()).to_owned());
        self.out.imports.push(Import {
            path: text,
            star: after.clone().any(|k| matches!(k.kind(), "*" | "asterisk")),
            fixed: all.iter().any(|k| k.kind() == "static"),
            alias,
            at: self.trimmed(n),
            path_at,
        });
    }

    fn top(&mut self, n: Node<'_>) {
        let (named, extends) = if n.kind() == "property_declaration" {
            let var = kids(n)
                .into_iter()
                .find(|k| k.kind() == "variable_declaration");
            (var.and_then(Self::name_node), Self::dot_before_name(n, var))
        } else {
            let name = Self::name_node(n);
            (
                name,
                n.kind() == "function_declaration" && Self::dot_before_name(n, name),
            )
        };
        let Some(named) = named else { return };
        let name = self.text(named.byte_range()).to_owned();
        let package_only = self.out.lang == Lang::Java
            && !kids(n)
                .iter()
                .any(|k| k.kind() == "modifiers" && kids(*k).iter().any(|m| m.kind() == "public"));
        if !name.is_empty() {
            self.out.tops.push(Top {
                name,
                extends,
                package_only,
            });
        }
    }

    fn dot_before_name(n: Node<'_>, name: Option<Node<'_>>) -> bool {
        name.is_some_and(|name| {
            kids(n)
                .iter()
                .any(|k| k.kind() == "." && k.end_byte() <= name.start_byte())
        })
    }

    fn leaf(&mut self, n: Node<'_>) {
        let at = n.byte_range();
        let before = self.src.get(..at.start).unwrap_or_default().trim_end();
        let qualified = before.ends_with('.') && !before.ends_with("..") || before.ends_with("::");
        let parent = n.parent();
        // Java marks names in its tree; what stands first may be a type.
        let named = parent
            .and_then(|p| {
                let first = self.out.lang == Lang::Kotlin || TYPES.contains(&p.kind());
                p.child_by_field_name("name")
                    .or_else(|| first.then(|| Self::name_node(p)).flatten())
            })
            .is_some_and(|x| x.id() == n.id());
        let kind = parent.map(|p| p.kind()).unwrap_or_default();
        let declares = named && (TYPES.contains(&kind) || kind.contains("constructor_declaration"));
        // The name of a variable, parameter or method is no use of a type.
        let other = named
            && !declares
            && (kind.ends_with("_declaration")
                || kind.ends_with("_declarator")
                || kind.ends_with("parameter")
                || kind == "method_invocation");
        if !other {
            let text = self.text(at.clone()).to_owned();
            self.out.names.push(Name {
                text,
                at,
                qualified,
                declares,
            });
        }
    }

    fn walk(&mut self, n: Node<'_>, depth: usize, types: usize) {
        if depth > DEEPEST {
            return;
        }
        match n.kind() {
            "package_declaration" | "package_header" => return self.package(n),
            "import_declaration" | "import" if n.is_named() => return self.import(n),
            "identifier" | "type_identifier" => return self.leaf(n),
            "type_parameter" => {
                if let Some(x) = Self::name_node(n) {
                    let t = self.text(x.byte_range()).to_owned();
                    self.out.own.insert(t);
                }
            }
            _ => {}
        }
        let mut below = types;
        let is_type = TYPES.contains(&n.kind());
        let kotlin_top = self.out.lang == Lang::Kotlin
            && depth == 1
            && matches!(n.kind(), "function_declaration" | "property_declaration");
        if is_type && types > 0 {
            if let Some(x) = Self::name_node(n) {
                let t = self.text(x.byte_range()).to_owned();
                self.out.own.insert(t);
            }
        } else if (is_type && depth <= 2) || kotlin_top {
            self.top(n);
        }
        if is_type || matches!(n.kind(), "function_declaration" | "method_declaration") {
            below += 1;
        }
        for k in kids(n) {
            self.walk(k, depth + 1, below);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn used(s: &Source) -> Vec<&str> {
        let mut v: Vec<&str> = s
            .names
            .iter()
            .filter(|n| !n.qualified && !n.declares)
            .map(|n| n.text.as_str())
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    #[test]
    fn a_java_file() {
        let s = read(
            "package com.a;\n\nimport static com.b.T.of;\nimport com.b.*;\nimport java.util.List;\n\n@Marked\npublic class Order<T> extends Base {\n  private List<Item> items = Items.all();\n  Order(Line line) { of(line.Size); }\n  static class Item {}\n}\nclass Helper {}\n",
            Lang::Java,
        )
        .unwrap();
        assert_eq!(s.package, "com.a");
        let i: Vec<_> = s
            .imports
            .iter()
            .map(|i| (i.path.as_str(), i.star, i.fixed))
            .collect();
        assert_eq!(
            i,
            [
                ("com.b.T.of", false, true),
                ("com.b", true, false),
                ("java.util.List", false, false)
            ]
        );
        let t: Vec<_> = s
            .tops
            .iter()
            .map(|t| (t.name.as_str(), t.package_only))
            .collect();
        assert_eq!(t, [("Order", false), ("Helper", true)]);
        assert!(s.own.contains("Item") && s.own.contains("T"));
        let u = used(&s);
        for want in ["Marked", "Base", "List", "Items", "Line"] {
            assert!(u.contains(&want), "{want}: {u:?}");
        }
        assert!(!u.contains(&"Size") && !u.contains(&"items"), "{u:?}");
    }

    #[test]
    fn a_kotlin_file() {
        let s = read(
            "package com.a\n\nimport com.b.Line as L\nimport com.b.util.*\n\ndata class Order(val line: L, val items: List<Item>)\n\nfun Order.total(): Money = Money(1)\nval empty = Order(L(), listOf())\nobject Orders\n",
            Lang::Kotlin,
        )
        .unwrap();
        assert_eq!(s.package, "com.a");
        assert_eq!(s.imports[0].binds(), Some("L"));
        assert_eq!(s.imports[0].path, "com.b.Line");
        assert!(s.imports[1].star);
        let t: Vec<_> = s
            .tops
            .iter()
            .map(|t| (t.name.as_str(), t.extends))
            .collect();
        assert_eq!(
            t,
            [
                ("Order", false),
                ("total", true),
                ("empty", false),
                ("Orders", false)
            ]
        );
        let u = used(&s);
        for want in ["Item", "Money", "L", "Order", "listOf"] {
            assert!(u.contains(&want), "{want}: {u:?}");
        }
    }
}
