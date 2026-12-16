//! Declarations a test runner cares about, read from Java and Kotlin source
//! with tree-sitter: package, imports, classes with their annotations,
//! supertypes and methods. Nothing is resolved here; names stay as written.

use tree_sitter::{Node, Parser, Tree};

use crate::TestError;

/// Source language of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    /// Java.
    Java,
    /// Kotlin.
    Kotlin,
}

impl Lang {
    /// The language of a file name, by extension.
    #[must_use]
    pub fn of(path: &std::path::Path) -> Option<Self> {
        match path.extension().and_then(|e| e.to_str()) {
            Some("java") => Some(Self::Java),
            Some("kt") => Some(Self::Kotlin),
            _ => None,
        }
    }

    fn grammar(self) -> tree_sitter::Language {
        match self {
            Self::Java => mod_lang_java::spec().grammar,
            Self::Kotlin => mod_lang_kotlin::spec().grammar,
        }
    }
}

/// An annotation as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ann {
    /// Name as written, dotted (`Test`, `org.junit.Test`).
    pub name: String,
    /// Arguments as `(key, source text)`; a lone positional value has the
    /// key `value`.
    pub args: Vec<(String, String)>,
}

impl Ann {
    /// The last segment of the name.
    #[must_use]
    pub fn simple(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }

    /// The source text of argument `key`.
    #[must_use]
    pub fn arg(&self, key: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// A method or function declared in a class.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Method {
    /// Name, without Kotlin backticks.
    pub name: String,
    /// 0-based line of the declaration.
    pub line: u32,
    /// Annotations.
    pub anns: Vec<Ann>,
    /// Number of parameters.
    pub params: usize,
    /// Declared `public` (Kotlin: not `private`, `protected` or `internal`).
    pub public: bool,
    /// Declared `private`.
    pub private: bool,
    /// Declared `static`.
    pub is_static: bool,
    /// Has no body.
    pub is_abstract: bool,
    /// Returns nothing (Java `void`; Kotlin no return type or `Unit`).
    pub returns_void: bool,
    /// The first parameter as written, whitespace collapsed
    /// (`String[] args`, `args: Array<String>`).
    pub first_param: Option<String>,
}

/// What kind of type a declaration is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TypeKind {
    /// A class.
    #[default]
    Class,
    /// An interface.
    Interface,
    /// An enum, record, annotation type or Kotlin object.
    Other,
}

/// A type declaration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Class {
    /// Simple name.
    pub name: String,
    /// 0-based line of the declaration.
    pub line: u32,
    /// Class, interface or other.
    pub kind: TypeKind,
    /// Annotations.
    pub anns: Vec<Ann>,
    /// Declared `abstract`.
    pub is_abstract: bool,
    /// Java `static` nested class (Kotlin nested classes without `inner`
    /// count as static).
    pub is_static: bool,
    /// Supertypes as written, dotted, without type arguments.
    pub supers: Vec<String>,
    /// Methods.
    pub methods: Vec<Method>,
    /// Nested types.
    pub nested: Vec<Class>,
    /// Kotest-style tests declared as calls (`test("…") { }`, `"…" { }`)
    /// in the constructor lambda or `init` blocks.
    pub spec_tests: Vec<SpecTest>,
}

/// A test declared by a call inside a Kotest spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecTest {
    /// The test's own name.
    pub name: String,
    /// Names of the enclosing containers (`context`, `describe`, …).
    pub path: Vec<String>,
    /// 0-based line.
    pub line: u32,
    /// Declared with an `x` prefix (`xtest`, `xit`, …).
    pub disabled: bool,
}

/// Kotest functions that declare a test (leaf); `x`-prefixed forms are
/// disabled. Any other call with a string and a lambda is a container.
const SPEC_LEAVES: &[&str] = &["test", "should", "it", "then", "Then", "expect", "scenario"];

/// An import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// Dotted path without a trailing `.*`.
    pub path: String,
    /// `import a.b.*`.
    pub wildcard: bool,
}

/// What one file declares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unit {
    /// Package, if declared.
    pub package: Option<String>,
    /// Imports, static ones left out.
    pub imports: Vec<Import>,
    /// Top-level types.
    pub classes: Vec<Class>,
    /// Kotlin top-level functions.
    pub functions: Vec<Method>,
    /// Kotlin `@file:JvmName("...")`.
    pub jvm_name: Option<String>,
}

/// Parses `src` as `lang`.
///
/// # Errors
/// The grammar could not be loaded or the parser gave up.
pub fn parse(parser: &mut Parser, lang: Lang, src: &str) -> Result<Unit, TestError> {
    parser
        .set_language(&lang.grammar())
        .map_err(|e| TestError::Parse(e.to_string()))?;
    let blanked = match lang {
        Lang::Kotlin => mod_lang_kotlin::blank_multi_dollar(src),
        Lang::Java => None,
    };
    let src = blanked.as_deref().unwrap_or(src);
    let tree: Tree = parser
        .parse(src, None)
        .ok_or_else(|| TestError::Parse("the parser produced no tree".to_owned()))?;
    let root = tree.root_node();
    let r = Reader { src };
    Ok(match lang {
        Lang::Java => r.java_unit(root),
        Lang::Kotlin => r.kotlin_unit(root),
    })
}

struct Reader<'s> {
    src: &'s str,
}

fn named_children<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

fn all_children<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

fn line(n: Node<'_>) -> u32 {
    u32::try_from(n.start_position().row).unwrap_or(u32::MAX)
}

fn has_token(n: Node<'_>, token: &str) -> bool {
    all_children(n).iter().any(|c| c.kind() == token)
}

impl Reader<'_> {
    fn text(&self, n: Node<'_>) -> &str {
        self.src.get(n.byte_range()).unwrap_or_default()
    }

    /// Dotted text of a name node with whitespace and comments dropped.
    fn dotted(&self, n: Node<'_>) -> String {
        let t = self.text(n);
        let t = t.split('<').next().unwrap_or(t);
        t.chars().filter(|c| !c.is_whitespace()).collect()
    }

    // ---- Java -------------------------------------------------------------

    fn java_unit(&self, root: Node<'_>) -> Unit {
        let mut unit = Unit::default();
        for n in named_children(root) {
            match n.kind() {
                "package_declaration" => {
                    unit.package = named_children(n)
                        .into_iter()
                        .find(|c| matches!(c.kind(), "scoped_identifier" | "identifier"))
                        .map(|c| self.dotted(c));
                }
                "import_declaration" if !has_token(n, "static") => {
                    if let Some(p) = named_children(n)
                        .into_iter()
                        .find(|c| matches!(c.kind(), "scoped_identifier" | "identifier"))
                    {
                        unit.imports.push(Import {
                            path: self.dotted(p),
                            wildcard: has_token(n, "asterisk")
                                || named_children(n).iter().any(|c| c.kind() == "asterisk"),
                        });
                    }
                }
                k if is_java_type(k) => unit.classes.push(self.java_class(n)),
                _ => {}
            }
        }
        unit
    }

    fn java_modifiers(&self, n: Node<'_>) -> (Vec<Ann>, Vec<String>) {
        let mut anns = Vec::new();
        let mut words = Vec::new();
        let Some(m) = named_children(n)
            .into_iter()
            .find(|c| c.kind() == "modifiers")
        else {
            return (anns, words);
        };
        for c in all_children(m) {
            if matches!(c.kind(), "marker_annotation" | "annotation") {
                anns.push(self.java_ann(c));
            } else {
                words.push(self.text(c).to_owned());
            }
        }
        (anns, words)
    }

    fn java_ann(&self, n: Node<'_>) -> Ann {
        let name = n
            .child_by_field_name("name")
            .map(|c| self.dotted(c))
            .unwrap_or_default();
        let mut args = Vec::new();
        if let Some(list) = n.child_by_field_name("arguments") {
            for a in named_children(list) {
                if a.kind() == "element_value_pair" {
                    let k = a
                        .child_by_field_name("key")
                        .map(|c| self.text(c).to_owned())
                        .unwrap_or_default();
                    let v = a
                        .child_by_field_name("value")
                        .map(|c| self.text(c).to_owned())
                        .unwrap_or_default();
                    args.push((k, v));
                } else if a.kind() != "comment" {
                    args.push(("value".to_owned(), self.text(a).to_owned()));
                }
            }
        }
        Ann { name, args }
    }

    fn java_type_name(&self, n: Node<'_>) -> Option<String> {
        match n.kind() {
            "type_identifier" | "scoped_type_identifier" => Some(self.dotted(n)),
            "generic_type" => named_children(n)
                .into_iter()
                .next()
                .and_then(|c| self.java_type_name(c)),
            _ => None,
        }
    }

    fn java_class(&self, n: Node<'_>) -> Class {
        let (anns, words) = self.java_modifiers(n);
        let kind = match n.kind() {
            "class_declaration" => TypeKind::Class,
            "interface_declaration" => TypeKind::Interface,
            _ => TypeKind::Other,
        };
        let mut supers = Vec::new();
        if let Some(s) = n.child_by_field_name("superclass") {
            supers.extend(
                named_children(s)
                    .into_iter()
                    .filter_map(|c| self.java_type_name(c)),
            );
        }
        for field in ["interfaces", "extends"] {
            if let Some(s) = n.child_by_field_name(field) {
                for list in named_children(s) {
                    if list.kind() == "type_list" {
                        supers.extend(
                            named_children(list)
                                .into_iter()
                                .filter_map(|c| self.java_type_name(c)),
                        );
                    } else if let Some(t) = self.java_type_name(list) {
                        supers.push(t);
                    }
                }
            }
        }
        // `extends` lists of interfaces are a plain child in some grammars.
        for c in named_children(n) {
            if c.kind() == "extends_interfaces" {
                for list in named_children(c) {
                    supers.extend(
                        named_children(list)
                            .into_iter()
                            .filter_map(|t| self.java_type_name(t)),
                    );
                }
            }
        }
        supers.dedup();
        let mut class = Class {
            name: n
                .child_by_field_name("name")
                .map(|c| self.text(c).to_owned())
                .unwrap_or_default(),
            line: line(n),
            kind,
            anns,
            is_abstract: words.iter().any(|w| w == "abstract"),
            is_static: words.iter().any(|w| w == "static"),
            supers,
            ..Class::default()
        };
        if let Some(body) = n.child_by_field_name("body") {
            let mut members = named_children(body);
            // Enum bodies keep members one level down.
            let extra: Vec<Node<'_>> = members
                .iter()
                .filter(|m| m.kind() == "enum_body_declarations")
                .flat_map(|m| named_children(*m))
                .collect();
            members.extend(extra);
            for m in members {
                match m.kind() {
                    "method_declaration" => {
                        let (anns, words) = self.java_modifiers(m);
                        let params = m.child_by_field_name("parameters").map_or(0, |p| {
                            named_children(p)
                                .iter()
                                .filter(|c| {
                                    matches!(c.kind(), "formal_parameter" | "spread_parameter")
                                })
                                .count()
                        });
                        let in_interface = kind == TypeKind::Interface;
                        class.methods.push(Method {
                            name: m
                                .child_by_field_name("name")
                                .map(|c| self.text(c).to_owned())
                                .unwrap_or_default(),
                            line: line(m),
                            anns,
                            params,
                            public: in_interface || words.iter().any(|w| w == "public"),
                            private: words.iter().any(|w| w == "private"),
                            is_static: words.iter().any(|w| w == "static"),
                            is_abstract: m.child_by_field_name("body").is_none(),
                            returns_void: m
                                .child_by_field_name("type")
                                .is_some_and(|t| t.kind() == "void_type"),
                            first_param: m.child_by_field_name("parameters").and_then(|p| {
                                named_children(p)
                                    .into_iter()
                                    .find(|c| {
                                        matches!(c.kind(), "formal_parameter" | "spread_parameter")
                                    })
                                    .map(|c| self.collapsed(c))
                            }),
                        });
                    }
                    k if is_java_type(k) => {
                        let mut nested = self.java_class(m);
                        if kind == TypeKind::Interface || nested.kind != TypeKind::Class {
                            nested.is_static = true;
                        }
                        class.nested.push(nested);
                    }
                    _ => {}
                }
            }
        }
        class
    }

    // ---- Kotlin -----------------------------------------------------------

    fn kotlin_unit(&self, root: Node<'_>) -> Unit {
        let mut unit = Unit::default();
        for n in named_children(root) {
            match n.kind() {
                "package_header" => {
                    unit.package = named_children(n)
                        .into_iter()
                        .find(|c| c.kind() == "qualified_identifier")
                        .map(|c| self.dotted(c));
                }
                "import" => {
                    if let Some(p) = named_children(n)
                        .into_iter()
                        .find(|c| c.kind() == "qualified_identifier")
                    {
                        let rest = self
                            .text(n)
                            .get(p.end_byte().saturating_sub(n.start_byte())..);
                        unit.imports.push(Import {
                            path: self.dotted(p),
                            wildcard: rest.is_some_and(|r| r.trim_start().starts_with(".*")),
                        });
                    }
                }
                "class_declaration" | "object_declaration" => {
                    unit.classes.push(self.kotlin_class(n));
                }
                "function_declaration" => unit.functions.push(self.kotlin_fun(n)),
                "file_annotation" => {
                    let ann = named_children(n)
                        .into_iter()
                        .find(|c| c.kind() == "constructor_invocation")
                        .map(|c| self.kotlin_ann_of_call(c));
                    if let Some(a) = ann
                        && a.simple() == "JvmName"
                    {
                        unit.jvm_name = a.arg("value").map(|v| v.trim_matches('"').to_owned());
                    }
                }
                _ => {}
            }
        }
        unit
    }

    fn collapsed(&self, n: Node<'_>) -> String {
        self.text(n)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn kotlin_ann_of_call(&self, c: Node<'_>) -> Ann {
        let mut ann = Ann::default();
        for p in named_children(c) {
            match p.kind() {
                "user_type" => ann.name = self.kotlin_user_type(p),
                "value_arguments" => {
                    for a in named_children(p) {
                        ann.args.push(("value".to_owned(), self.text(a).to_owned()));
                    }
                }
                _ => {}
            }
        }
        ann
    }

    fn kotlin_fun(&self, m: Node<'_>) -> Method {
        let (anns, words) = self.kotlin_modifiers(m);
        let kids = named_children(m);
        let params = kids
            .iter()
            .find(|c| c.kind() == "function_value_parameters")
            .copied();
        let param_list: Vec<Node<'_>> = params.map_or_else(Vec::new, |p| {
            named_children(p)
                .into_iter()
                .filter(|c| c.kind() == "parameter")
                .collect()
        });
        // The return type is the type node right after the parameters.
        let ret = params.and_then(|p| {
            kids.iter()
                .skip_while(|c| c.id() != p.id())
                .skip(1)
                .find(|c| matches!(c.kind(), "user_type" | "nullable_type" | "function_type"))
                .map(|c| self.collapsed(*c))
        });
        let hidden = words
            .iter()
            .any(|w| w == "private" || w == "protected" || w == "internal");
        Method {
            name: m
                .child_by_field_name("name")
                .map(|c| unquote(self.text(c)))
                .unwrap_or_default(),
            line: line(m),
            anns,
            params: param_list.len(),
            public: !hidden,
            private: words.iter().any(|w| w == "private"),
            is_static: false,
            is_abstract: !kids.iter().any(|c| c.kind() == "function_body"),
            returns_void: ret.as_deref().is_none_or(|r| r == "Unit"),
            first_param: param_list.first().map(|c| self.collapsed(*c)),
        }
    }

    fn kotlin_modifiers(&self, n: Node<'_>) -> (Vec<Ann>, Vec<String>) {
        let mut anns = Vec::new();
        let mut words = Vec::new();
        let Some(m) = named_children(n)
            .into_iter()
            .find(|c| c.kind() == "modifiers")
        else {
            return (anns, words);
        };
        for c in named_children(m) {
            if c.kind() == "annotation" {
                anns.push(self.kotlin_ann(c));
            } else {
                words.push(self.text(c).trim().to_owned());
            }
        }
        (anns, words)
    }

    fn kotlin_user_type(&self, n: Node<'_>) -> String {
        named_children(n)
            .into_iter()
            .filter(|c| c.kind() == "identifier")
            .map(|c| self.text(c))
            .collect::<Vec<_>>()
            .join(".")
    }

    fn kotlin_ann(&self, n: Node<'_>) -> Ann {
        let mut ann = Ann::default();
        for c in named_children(n) {
            match c.kind() {
                "user_type" => ann.name = self.kotlin_user_type(c),
                "constructor_invocation" => {
                    for p in named_children(c) {
                        match p.kind() {
                            "user_type" => ann.name = self.kotlin_user_type(p),
                            "value_arguments" => {
                                for a in named_children(p) {
                                    let parts = named_children(a);
                                    match parts.as_slice() {
                                        [k, v] if k.kind() == "identifier" => ann.args.push((
                                            self.text(*k).to_owned(),
                                            self.text(*v).to_owned(),
                                        )),
                                        [v] => ann
                                            .args
                                            .push(("value".to_owned(), self.text(*v).to_owned())),
                                        _ => {}
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        ann
    }

    /// The plain text of a string literal with no templates.
    fn plain_string(&self, n: Node<'_>) -> Option<String> {
        if n.kind() != "string_literal" {
            return None;
        }
        let kids = named_children(n);
        if kids.iter().any(|k| k.kind() != "string_content") {
            return None;
        }
        Some(kids.iter().map(|k| self.text(*k)).collect())
    }

    /// Collects Kotest test calls under `n`, without entering nested
    /// declarations.
    fn spec_calls(&self, n: Node<'_>, path: &mut Vec<String>, out: &mut Vec<SpecTest>) {
        if path.len() > 16 {
            return;
        }
        for c in named_children(n) {
            match c.kind() {
                "class_declaration" | "object_declaration" | "function_declaration" => continue,
                "call_expression" => {
                    let kids = named_children(c);
                    let lambda = kids.iter().find(|k| k.kind() == "annotated_lambda");
                    let head = kids.first();
                    let found = match (head, lambda) {
                        (Some(h), Some(_)) if h.kind() == "string_literal" => {
                            self.plain_string(*h).map(|name| (name, true, false))
                        }
                        (Some(h), Some(_)) if h.kind() == "call_expression" => {
                            let hk = named_children(*h);
                            let callee = hk
                                .first()
                                .filter(|f| f.kind() == "identifier")
                                .map(|f| self.text(*f).to_owned());
                            let arg = hk
                                .iter()
                                .find(|a| a.kind() == "value_arguments")
                                .and_then(|a| named_children(*a).into_iter().next())
                                .and_then(|v| named_children(v).into_iter().next())
                                .and_then(|lit| self.plain_string(lit));
                            match (callee, arg) {
                                (Some(f), Some(name)) => {
                                    let base = f.strip_prefix('x').unwrap_or(&f);
                                    let leaf = SPEC_LEAVES.contains(&f.as_str())
                                        || (f.starts_with('x') && SPEC_LEAVES.contains(&base));
                                    Some((name, leaf, f.starts_with('x') && leaf))
                                }
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    match found {
                        Some((name, true, disabled)) => out.push(SpecTest {
                            name,
                            path: path.clone(),
                            line: line(c),
                            disabled,
                        }),
                        Some((name, false, _)) => {
                            path.push(name);
                            if let Some(l) = lambda {
                                self.spec_calls(*l, path, out);
                            }
                            path.pop();
                        }
                        None => self.spec_calls(c, path, out),
                    }
                }
                _ => self.spec_calls(c, path, out),
            }
        }
    }

    fn kotlin_class(&self, n: Node<'_>) -> Class {
        let (anns, words) = self.kotlin_modifiers(n);
        let kind = if n.kind() == "object_declaration" {
            TypeKind::Other
        } else if has_token(n, "interface") {
            TypeKind::Interface
        } else if words.iter().any(|w| w == "enum" || w == "annotation") {
            TypeKind::Other
        } else {
            TypeKind::Class
        };
        let mut supers = Vec::new();
        for c in named_children(n) {
            if c.kind() == "delegation_specifiers" {
                for spec in named_children(c) {
                    for t in named_children(spec) {
                        match t.kind() {
                            "user_type" => supers.push(self.kotlin_user_type(t)),
                            "constructor_invocation" => {
                                if let Some(u) = named_children(t)
                                    .into_iter()
                                    .find(|u| u.kind() == "user_type")
                                {
                                    supers.push(self.kotlin_user_type(u));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        let mut class = Class {
            name: n
                .child_by_field_name("name")
                .map(|c| unquote(self.text(c)))
                .unwrap_or_default(),
            line: line(n),
            kind,
            anns,
            is_abstract: words.iter().any(|w| w == "abstract"),
            is_static: !words.iter().any(|w| w == "inner"),
            supers,
            ..Class::default()
        };
        if !class.supers.is_empty() {
            for c in named_children(n) {
                if c.kind() == "delegation_specifiers" {
                    self.spec_calls(c, &mut Vec::new(), &mut class.spec_tests);
                }
            }
        }
        let Some(body) = named_children(n)
            .into_iter()
            .find(|c| c.kind() == "class_body")
        else {
            return class;
        };
        if !class.supers.is_empty() {
            for c in named_children(body) {
                if c.kind() == "anonymous_initializer" {
                    self.spec_calls(c, &mut Vec::new(), &mut class.spec_tests);
                }
            }
        }
        for m in named_children(body) {
            match m.kind() {
                "function_declaration" => class.methods.push(self.kotlin_fun(m)),
                "class_declaration" | "object_declaration" => {
                    let mut nested = self.kotlin_class(m);
                    if kind == TypeKind::Interface {
                        nested.is_static = true;
                    }
                    class.nested.push(nested);
                }
                _ => {}
            }
        }
        class
    }
}

fn is_java_type(kind: &str) -> bool {
    matches!(
        kind,
        "class_declaration"
            | "interface_declaration"
            | "enum_declaration"
            | "record_declaration"
            | "annotation_type_declaration"
    )
}

fn unquote(name: &str) -> String {
    name.trim_matches('`').to_owned()
}
