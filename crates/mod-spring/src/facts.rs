//! What a Java or Kotlin file says that Spring cares about: classes, their
//! annotations, members and calls. Read from the syntax tree alone, so it needs
//! no server and no build, and the same for both languages.

use tree_sitter::{Node, Parser};

/// A place in a file: bytes, and the line and UTF-16 column it starts at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Span {
    /// First byte.
    pub from: usize,
    /// Byte after the last.
    pub to: usize,
    /// 0-based.
    pub line: u32,
    /// 0-based, UTF-16.
    pub col: u32,
}

impl Span {
    /// Whether an offset is in it, its end included.
    #[must_use]
    pub fn holds(&self, at: usize) -> bool {
        self.from <= at && at <= self.to
    }
}

/// A piece of a value that is written as text or as the name of a constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// The text between the quotes.
    Text(String, Span),
    /// `Paths.ORDERS`, to be looked up.
    Name(String, Span),
}

/// One argument of an annotation; `value` when it has no name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arg {
    /// Its name.
    pub name: String,
    /// As written.
    pub raw: String,
    /// Each element of it; the parts of an element joined by `+` stay together.
    pub items: Vec<Vec<Piece>>,
}

/// An annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ann {
    /// Simple name.
    pub name: String,
    /// Arguments.
    pub args: Vec<Arg>,
    /// All of it.
    pub at: Span,
}

impl Ann {
    /// The first of the named arguments there is.
    #[must_use]
    pub fn arg(&self, names: &[&str]) -> Option<&Arg> {
        names
            .iter()
            .find_map(|n| self.args.iter().find(|a| a.name == *n))
    }

    /// The first plain text of the named arguments.
    #[must_use]
    pub fn text(&self, names: &[&str]) -> Option<(&str, Span)> {
        self.arg(names)?
            .items
            .iter()
            .flatten()
            .find_map(|p| match p {
                Piece::Text(t, at) => Some((t.as_str(), *at)),
                Piece::Name(..) => None,
            })
    }

    /// Whether an argument is written as this value.
    #[must_use]
    pub fn says(&self, name: &str, value: &str) -> bool {
        self.args.iter().any(|a| a.name == name && a.raw == value)
    }
}

/// A type as written: `List<Order>` is `List` of `Order`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ty {
    /// Simple name.
    pub name: String,
    /// As written, without what it is of.
    pub full: String,
    /// What it is of.
    pub args: Vec<Ty>,
    /// Kotlin's `?`.
    pub nullable: bool,
}

/// A parameter of a method or constructor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Param {
    /// Name.
    pub name: String,
    /// Type.
    pub ty: Ty,
    /// Annotations.
    pub anns: Vec<Ann>,
    /// Where its name is.
    pub at: Span,
    /// Kotlin: has a default.
    pub optional: bool,
}

/// What a member is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Field or property.
    Field,
    /// Method or function.
    Method,
    /// Constructor.
    Constructor,
}

/// A call in a body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// What is called.
    pub name: String,
    /// On what, as written; `this` when nothing is.
    pub on: String,
    /// Its arguments that are text or constants.
    pub pieces: Vec<Vec<Piece>>,
    /// The type of the first argument when it is made on the spot.
    pub makes: Option<String>,
    /// Where the name is.
    pub at: Span,
}

/// Words before a declaration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Mods {
    /// `private`.
    pub private: bool,
    /// `static` (or in a companion object).
    pub fixed: bool,
    /// `final`, or for Kotlin not `open` (told apart by the language).
    pub is_final: bool,
    /// `abstract`.
    pub is_abstract: bool,
    /// Kotlin's `lateinit`.
    pub late: bool,
    /// Holds nothing itself: Java's `transient`, a Kotlin property that is only
    /// a getter or leaves its value to something else.
    pub unkept: bool,
}

/// A field, method or constructor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Name.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// Type or what it returns.
    pub ty: Ty,
    /// Annotations.
    pub anns: Vec<Ann>,
    /// Parameters.
    pub params: Vec<Param>,
    /// Where its name is.
    pub at: Span,
    /// All of it.
    pub whole: Span,
    /// Modifiers.
    pub mods: Mods,
    /// Calls in it.
    pub calls: Vec<Call>,
    /// The value of a constant.
    pub value: Vec<Piece>,
    /// First sentence of its comment.
    pub doc: String,
    /// It does something itself: a method with a body, a field with a value.
    pub body: bool,
}

/// A class, interface, record, enum or object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class {
    /// `Outer.Inner`.
    pub name: String,
    /// `class`, `interface`, `enum`, `annotation`.
    pub kind: &'static str,
    /// Annotations.
    pub anns: Vec<Ann>,
    /// What it extends and implements.
    pub supers: Vec<Ty>,
    /// Members in order.
    pub members: Vec<Member>,
    /// Constants of an enum.
    pub constants: Vec<String>,
    /// Where its name is.
    pub at: Span,
    /// Modifiers.
    pub mods: Mods,
}

impl Class {
    /// Name without what it is in.
    #[must_use]
    pub fn simple(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }

    /// The first annotation of one of these names.
    #[must_use]
    pub fn ann(&self, names: &[&str]) -> Option<&Ann> {
        find(&self.anns, names)
    }
}

/// The first annotation of one of these names.
#[must_use]
pub fn find<'a>(anns: &'a [Ann], names: &[&str]) -> Option<&'a Ann> {
    anns.iter().find(|a| names.contains(&a.name.as_str()))
}

/// A read file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// Package.
    pub package: String,
    /// Imports, `.*` kept.
    pub imports: Vec<String>,
    /// Types, outer before inner.
    pub classes: Vec<Class>,
    /// Functions and constants outside classes (Kotlin).
    pub loose: Vec<Member>,
    /// Written in Kotlin.
    pub kotlin: bool,
}

/// Deeper nesting than any real source has.
const DEEPEST: usize = 200;

fn kids(n: Node<'_>) -> Vec<Node<'_>> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

fn child<'t>(n: Node<'t>, kind: &str) -> Option<Node<'t>> {
    kids(n).into_iter().find(|k| k.kind() == kind)
}

/// Reads a file. `None` when it is neither Java nor Kotlin or cannot be parsed.
#[must_use]
pub fn read(src: &str, kotlin: bool) -> Option<Facts> {
    let mut p = Parser::new();
    let (spec, blanked) = if kotlin {
        (
            mod_lang_kotlin::spec(),
            mod_lang_kotlin::blank_multi_dollar(src),
        )
    } else {
        (mod_lang_java::spec(), None)
    };
    p.set_language(&spec.grammar).ok()?;
    let tree = p.parse(blanked.as_deref().unwrap_or(src), None)?;
    let mut r = Reader {
        src,
        out: Facts {
            kotlin,
            ..Facts::default()
        },
    };
    r.file(tree.root_node());
    Some(r.out)
}

struct Reader<'a> {
    src: &'a str,
    out: Facts,
}

impl Reader<'_> {
    fn text(&self, n: Node<'_>) -> &str {
        self.src.get(n.byte_range()).unwrap_or_default()
    }

    fn span_of(&self, from: usize, to: usize, n: Node<'_>) -> Span {
        // Of a node or a part of it on its first line.
        let row = n.start_position();
        let line_start = n.start_byte() - row.column;
        let col = self
            .src
            .get(line_start..from)
            .map_or(0, |t| t.encode_utf16().count());
        Span {
            from,
            to,
            line: u32::try_from(row.row).unwrap_or(0),
            col: u32::try_from(col).unwrap_or(0),
        }
    }

    fn span(&self, n: Node<'_>) -> Span {
        self.span_of(n.start_byte(), n.end_byte(), n)
    }

    fn file(&mut self, root: Node<'_>) {
        for n in kids(root) {
            match n.kind() {
                "package_declaration" | "package_header" => {
                    if let Some(q) = kids(n)
                        .into_iter()
                        .rfind(|k| k.kind().ends_with("identifier"))
                    {
                        self.out.package = self.text(q).to_owned();
                    }
                }
                "import_declaration" | "import" => {
                    let t = self.text(n);
                    let t = t.trim_start_matches("import").trim().trim_end_matches(';');
                    let t = t.trim_start_matches("static ").trim();
                    let t = t.split(" as ").next().unwrap_or(t).trim().to_owned();
                    self.out.imports.push(t);
                }
                "function_declaration" | "property_declaration" => {
                    if let Some(m) = self.member(n) {
                        self.out.loose.push(m);
                    }
                }
                _ => self.class(n, "", 0),
            }
        }
    }

    fn class(&mut self, n: Node<'_>, outer: &str, depth: usize) {
        let kind = match n.kind() {
            "class_declaration" if self.out.kotlin => {
                let mut c = n.walk();
                let words: Vec<_> = n.children(&mut c).map(|k| k.kind()).collect();
                let mods = child(n, "modifiers").map_or("", |m| self.text(m));
                if words.contains(&"interface") {
                    "interface"
                } else if mods.split_whitespace().any(|w| w == "enum") {
                    "enum"
                } else if mods.split_whitespace().any(|w| w == "annotation") {
                    "annotation"
                } else {
                    "class"
                }
            }
            "class_declaration" | "record_declaration" | "object_declaration" => "class",
            "interface_declaration" => "interface",
            "enum_declaration" => "enum",
            "annotation_type_declaration" => "annotation",
            _ => return,
        };
        if depth > DEEPEST {
            return;
        }
        let Some(name) = n.child_by_field_name("name") else {
            return;
        };
        let full = if outer.is_empty() {
            self.text(name).to_owned()
        } else {
            format!("{outer}.{}", self.text(name))
        };
        let slot = self.out.classes.len();
        self.out.classes.push(Class {
            name: full.clone(),
            kind,
            anns: self.anns_of(n),
            supers: self.supers(n),
            members: Vec::new(),
            constants: Vec::new(),
            at: self.span(name),
            mods: self.mods(n),
        });
        let mut members = Vec::new();
        // A record's parts and a Kotlin primary constructor.
        if let Some(ps) = n.child_by_field_name("parameters") {
            members.push(self.head(name, ps, Vec::new()));
        }
        if let Some(c) = child(n, "primary_constructor") {
            let anns = self.anns(child(c, "modifiers"));
            if let Some(ps) = child(c, "class_parameters") {
                members.push(self.head(name, ps, anns));
                for p in kids(ps) {
                    let mut cur = p.walk();
                    let held = p
                        .children(&mut cur)
                        .any(|k| matches!(k.kind(), "val" | "var"));
                    if held && let Some(m) = self.held(p) {
                        members.push(m);
                    }
                }
            }
        }
        let mut constants = Vec::new();
        let body = n
            .child_by_field_name("body")
            .or_else(|| child(n, "class_body"))
            .or_else(|| child(n, "enum_class_body"));
        if let Some(b) = body {
            self.body(b, &full, depth, &mut members, &mut constants);
        }
        if let Some(c) = self.out.classes.get_mut(slot) {
            c.members = members;
            c.constants = constants;
        }
    }

    fn body(
        &mut self,
        b: Node<'_>,
        full: &str,
        depth: usize,
        members: &mut Vec<Member>,
        constants: &mut Vec<String>,
    ) {
        for k in kids(b) {
            match k.kind() {
                "field_declaration"
                | "constant_declaration"
                | "method_declaration"
                | "constructor_declaration"
                | "function_declaration"
                | "property_declaration"
                | "secondary_constructor" => members.extend(self.member(k)),
                "enum_constant" | "enum_entry" => {
                    if let Some(i) = k
                        .child_by_field_name("name")
                        .or_else(|| child(k, "identifier"))
                    {
                        constants.push(self.text(i).to_owned());
                    }
                }
                "enum_body_declarations" => self.body(k, full, depth, members, constants),
                "companion_object" => {
                    if let Some(b) = child(k, "class_body") {
                        for m in kids(b) {
                            if let Some(mut m) = self.member(m) {
                                m.mods.fixed = true;
                                members.push(m);
                            }
                        }
                    }
                }
                _ => self.class(k, full, depth + 1),
            }
        }
    }

    fn supers(&self, n: Node<'_>) -> Vec<Ty> {
        let mut out = Vec::new();
        for k in kids(n) {
            match k.kind() {
                "superclass" => out.extend(kids(k).into_iter().map(|t| self.ty(t))),
                "super_interfaces" | "extends_interfaces" => {
                    for l in kids(k) {
                        out.extend(kids(l).into_iter().map(|t| self.ty(t)));
                    }
                }
                "delegation_specifiers" => {
                    for d in kids(k) {
                        let inner = kids(d).into_iter().next().unwrap_or(d);
                        let t = child(inner, "user_type").unwrap_or(inner);
                        if t.kind() == "user_type" {
                            out.push(self.ty(t));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn ty(&self, n: Node<'_>) -> Ty {
        match n.kind() {
            "nullable_type" => {
                let mut t = kids(n)
                    .into_iter()
                    .next()
                    .map(|k| self.ty(k))
                    .unwrap_or_default();
                t.nullable = true;
                t
            }
            "generic_type" | "user_type" => {
                let mut name = String::new();
                let mut args = Vec::new();
                for k in kids(n) {
                    if k.kind() == "type_arguments" {
                        for a in kids(k) {
                            let a = if a.kind() == "type_projection" || a.kind() == "wildcard" {
                                kids(a).into_iter().last().unwrap_or(a)
                            } else {
                                a
                            };
                            args.push(self.ty(a));
                        }
                    } else {
                        if !name.is_empty() {
                            name.push('.');
                        }
                        name.push_str(self.text(k));
                    }
                }
                Ty {
                    name: name.rsplit('.').next().unwrap_or_default().to_owned(),
                    full: name,
                    args,
                    nullable: false,
                }
            }
            "annotated_type" => kids(n)
                .into_iter()
                .last()
                .map(|k| self.ty(k))
                .unwrap_or_default(),
            _ => {
                let full = self.text(n).to_owned();
                Ty {
                    name: full.rsplit('.').next().unwrap_or_default().to_owned(),
                    full,
                    ..Ty::default()
                }
            }
        }
    }

    fn mods(&self, n: Node<'_>) -> Mods {
        let mut m = Mods::default();
        let mut open = false;
        let list = child(n, "modifiers");
        if let Some(l) = list {
            let mut c = l.walk();
            for k in l.children(&mut c) {
                if k.kind().ends_with("annotation") {
                    continue;
                }
                match self.text(k) {
                    "private" => m.private = true,
                    "static" => m.fixed = true,
                    "final" => m.is_final = true,
                    "abstract" | "sealed" => m.is_abstract = true,
                    "open" | "override" => open = true,
                    "lateinit" => m.late = true,
                    "transient" => m.unkept = true,
                    _ => {}
                }
            }
        }
        if self.out.kotlin && !open && !m.is_abstract {
            m.is_final = true;
        }
        m
    }

    fn anns(&self, holder: Option<Node<'_>>) -> Vec<Ann> {
        let Some(holder) = holder else {
            return Vec::new();
        };
        kids(holder)
            .into_iter()
            .filter(|a| matches!(a.kind(), "annotation" | "marker_annotation"))
            .filter_map(|a| self.ann(a))
            .collect()
    }

    /// Those of a declaration. At the top of a Kotlin file `@A @B("x")` can
    /// also be read as an expression, and then stands before the declaration
    /// as a part of its own, `("x")` in brackets behind `@B`.
    fn anns_of(&self, n: Node<'_>) -> Vec<Ann> {
        let mut before = Vec::new();
        let mut at = n
            .prev_named_sibling()
            .filter(|p| self.out.kotlin && p.kind() == "annotated_expression");
        while let Some(e) = at {
            let parts = kids(e);
            at = parts
                .iter()
                .find(|k| k.kind() == "annotated_expression")
                .copied();
            let value = parts
                .iter()
                .find(|k| k.kind() == "parenthesized_expression")
                .and_then(|b| kids(*b).into_iter().next());
            for a in parts.iter().filter(|k| k.kind() == "annotation") {
                before.extend(self.ann(*a));
            }
            if let (Some(last), Some(value)) = (before.last_mut(), value) {
                last.args.push(self.arg("value", value));
            }
        }
        before.extend(self.anns(child(n, "modifiers")));
        before
    }

    fn arg(&self, name: &str, value: Node<'_>) -> Arg {
        let items = if matches!(
            value.kind(),
            "element_value_array_initializer" | "collection_literal"
        ) {
            kids(value)
                .into_iter()
                .map(|v| self.pieces(v))
                .filter(|p| !p.is_empty())
                .collect()
        } else {
            let p = self.pieces(value);
            if p.is_empty() { Vec::new() } else { vec![p] }
        };
        Arg {
            name: name.to_owned(),
            raw: self.text(value).to_owned(),
            items,
        }
    }

    fn ann(&self, a: Node<'_>) -> Option<Ann> {
        let c = child(a, "constructor_invocation").unwrap_or(a);
        let name = a
            .child_by_field_name("name")
            .or_else(|| child(c, "user_type"))?;
        let mut args = Vec::new();
        let list = a
            .child_by_field_name("arguments")
            .or_else(|| child(c, "value_arguments"));
        for arg in list.map(kids).unwrap_or_default() {
            if arg.kind().ends_with("comment") {
                continue;
            }
            let (name, value) = match arg.kind() {
                "element_value_pair" => (
                    arg.child_by_field_name("key")
                        .map_or("value", |k| self.text(k)),
                    arg.child_by_field_name("value"),
                ),
                "value_argument" => {
                    let mut cur = arg.walk();
                    let named = arg.children(&mut cur).any(|k| k.kind() == "=");
                    let k = kids(arg);
                    match k.as_slice() {
                        [n, v] if named => (self.text(*n), Some(*v)),
                        [v, ..] => ("value", Some(*v)),
                        [] => ("value", None),
                    }
                }
                _ => ("value", Some(arg)),
            };
            let Some(value) = value else { continue };
            let new = self.arg(name, value);
            // Several unnamed ones (Kotlin's vararg) are one list.
            if name == "value"
                && let Some(Arg { items: more, .. }) =
                    args.iter_mut().find(|a: &&mut Arg| a.name == "value")
            {
                more.extend(new.items);
                continue;
            }
            args.push(new);
        }
        Some(Ann {
            name: self
                .text(name)
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_owned(),
            args,
            at: self.span(a),
        })
    }

    /// A text or a constant, or several joined by `+`.
    fn pieces(&self, n: Node<'_>) -> Vec<Piece> {
        match n.kind() {
            "string_literal" | "multiline_string_literal" => {
                let raw = self.text(n);
                let q = if raw.starts_with("\"\"\"") && raw.len() >= 6 {
                    3
                } else {
                    1
                };
                let (from, to) = (n.start_byte() + q, n.end_byte().saturating_sub(q));
                let inner = self.src.get(from..to).unwrap_or_default();
                // An offset in the text stays one in the file but for `\$`,
                // which Kotlin needs before a brace.
                vec![Piece::Text(
                    inner.replace("\\$", "$").replace("\\\\", "\\"),
                    self.span_of(from, to.max(from), n),
                )]
            }
            "binary_expression" | "additive_expression" | "parenthesized_expression" => {
                kids(n).into_iter().flat_map(|k| self.pieces(k)).collect()
            }
            "identifier" | "field_access" | "navigation_expression" => {
                vec![Piece::Name(self.text(n).to_owned(), self.span(n))]
            }
            _ => Vec::new(),
        }
    }

    fn params(&self, list: Node<'_>) -> Vec<Param> {
        let mut out: Vec<Param> = Vec::new();
        let mut before = Vec::new();
        for p in kids(list) {
            match p.kind() {
                "parameter_modifiers" => before = self.anns(Some(p)),
                "formal_parameter" | "spread_parameter" => {
                    let (Some(name), Some(ty)) =
                        (p.child_by_field_name("name"), p.child_by_field_name("type"))
                    else {
                        continue;
                    };
                    out.push(Param {
                        name: self.text(name).to_owned(),
                        ty: self.ty(ty),
                        anns: self.anns(child(p, "modifiers")),
                        at: self.span(name),
                        optional: false,
                    });
                }
                "parameter" | "class_parameter" => {
                    let k = kids(p);
                    let i = k.iter().position(|x| x.kind() == "identifier");
                    let Some(i) = i else { continue };
                    let name = k.get(i).copied();
                    let ty = k.get(i + 1).copied();
                    let mut anns = std::mem::take(&mut before);
                    anns.extend(self.anns(child(p, "modifiers")));
                    if let (Some(name), Some(ty)) = (name, ty) {
                        out.push(Param {
                            name: self.text(name).to_owned(),
                            ty: self.ty(ty),
                            anns,
                            at: self.span(name),
                            optional: k.len() > i + 2,
                        });
                    }
                }
                k if k.ends_with("comment") => {}
                // The default of the one before.
                _ => {
                    if let Some(l) = out.last_mut() {
                        l.optional = true;
                    }
                }
            }
        }
        out
    }

    fn head(&self, name: Node<'_>, params: Node<'_>, anns: Vec<Ann>) -> Member {
        Member {
            name: self.text(name).to_owned(),
            kind: Kind::Constructor,
            ty: Ty::default(),
            anns,
            params: self.params(params),
            at: self.span(name),
            whole: self.span(params),
            mods: Mods::default(),
            calls: Vec::new(),
            value: Vec::new(),
            doc: String::new(),
            body: true,
        }
    }

    /// A `val` in a primary constructor is a property too.
    fn held(&self, p: Node<'_>) -> Option<Member> {
        let k = kids(p);
        let i = k.iter().position(|x| x.kind() == "identifier")?;
        let name = *k.get(i)?;
        Some(Member {
            name: self.text(name).to_owned(),
            kind: Kind::Field,
            ty: k.get(i + 1).map(|t| self.ty(*t)).unwrap_or_default(),
            anns: Vec::new(),
            params: Vec::new(),
            at: self.span(name),
            whole: self.span(p),
            mods: self.mods(p),
            calls: Vec::new(),
            value: Vec::new(),
            doc: self.doc(p),
            body: true,
        })
    }

    fn member(&self, n: Node<'_>) -> Option<Member> {
        let anns = self.anns_of(n);
        let (kind, name, ty, params, value) = match n.kind() {
            "field_declaration" | "constant_declaration" => {
                let d = n.child_by_field_name("declarator")?;
                (
                    Kind::Field,
                    d.child_by_field_name("name")?,
                    n.child_by_field_name("type").map(|t| self.ty(t)),
                    Vec::new(),
                    d.child_by_field_name("value"),
                )
            }
            "method_declaration" => (
                Kind::Method,
                n.child_by_field_name("name")?,
                n.child_by_field_name("type").map(|t| self.ty(t)),
                n.child_by_field_name("parameters")
                    .map(|p| self.params(p))
                    .unwrap_or_default(),
                None,
            ),
            "constructor_declaration" => (
                Kind::Constructor,
                n.child_by_field_name("name")?,
                None,
                n.child_by_field_name("parameters")
                    .map(|p| self.params(p))
                    .unwrap_or_default(),
                None,
            ),
            "secondary_constructor" => (
                Kind::Constructor,
                n,
                None,
                child(n, "function_value_parameters")
                    .map(|p| self.params(p))
                    .unwrap_or_default(),
                None,
            ),
            "function_declaration" => {
                let ps = child(n, "function_value_parameters");
                let after = ps.map_or(0, |p| p.end_byte());
                (
                    Kind::Method,
                    n.child_by_field_name("name")?,
                    kids(n)
                        .into_iter()
                        .find(|k| k.start_byte() >= after && k.kind().ends_with("_type"))
                        .map(|t| self.ty(t)),
                    ps.map(|p| self.params(p)).unwrap_or_default(),
                    None,
                )
            }
            "property_declaration" => {
                let v = child(n, "variable_declaration")?;
                let k = kids(v);
                (
                    Kind::Field,
                    child(v, "identifier")?,
                    k.into_iter()
                        .find(|t| t.kind().ends_with("_type"))
                        .map(|t| self.ty(t)),
                    Vec::new(),
                    kids(n).into_iter().find(|k| k.start_byte() >= v.end_byte()),
                )
            }
            _ => return None,
        };
        let mut calls = Vec::new();
        self.calls(n, 0, &mut calls);
        let mut mods = self.mods(n);
        mods.unkept |= value.is_some_and(|v| matches!(v.kind(), "getter" | "property_delegate"));
        Some(Member {
            name: self.text(name).to_owned(),
            kind,
            ty: ty.unwrap_or_default(),
            anns,
            params,
            at: self.span_of(
                name.start_byte(),
                name.end_byte().min(name.start_byte() + 200),
                name,
            ),
            whole: self.span(n),
            mods,
            calls,
            value: value.map(|v| self.pieces(v)).unwrap_or_default(),
            doc: self.doc(n),
            body: value.is_some()
                || n.child_by_field_name("body").is_some()
                || child(n, "function_body").is_some(),
        })
    }

    /// The first sentence of the comment before a declaration.
    fn doc(&self, n: Node<'_>) -> String {
        let Some(c) = n
            .prev_named_sibling()
            .filter(|c| c.kind() == "block_comment")
        else {
            return String::new();
        };
        let t = self.text(c);
        if !t.starts_with("/**") {
            return String::new();
        }
        let words = t
            .trim_start_matches("/**")
            .trim_end_matches("*/")
            .lines()
            .map(|l| l.trim().trim_start_matches('*').trim())
            .take_while(|l| !l.starts_with('@'))
            .collect::<Vec<_>>()
            .join(" ");
        let words = words.trim();
        words
            .find(". ")
            .map_or(words, |i| words.get(..=i).unwrap_or(words))
            .to_owned()
    }

    fn calls(&self, n: Node<'_>, depth: usize, out: &mut Vec<Call>) {
        if depth > DEEPEST {
            return;
        }
        let found = match n.kind() {
            "method_invocation" => n.child_by_field_name("name").map(|name| {
                let on = n
                    .child_by_field_name("object")
                    .map_or("this", |o| self.text(o));
                (name, on.to_owned(), n.child_by_field_name("arguments"))
            }),
            "call_expression" => {
                let k = kids(n);
                let args = child(n, "value_arguments");
                k.first().and_then(|f| match f.kind() {
                    "identifier" => Some((*f, "this".to_owned(), args)),
                    "navigation_expression" => {
                        let parts = kids(*f);
                        let name = parts.last().copied()?;
                        let on = parts.first().map_or("", |o| self.text(*o)).to_owned();
                        Some((name, on, args))
                    }
                    _ => None,
                })
            }
            _ => None,
        };
        if let Some((name, on, args)) = found {
            let list: Vec<Node<'_>> = args
                .map(kids)
                .unwrap_or_default()
                .into_iter()
                .map(|a| {
                    if a.kind() == "value_argument" {
                        kids(a).into_iter().last().unwrap_or(a)
                    } else {
                        a
                    }
                })
                .collect();
            let makes = list.first().and_then(|a| match a.kind() {
                "object_creation_expression" => {
                    a.child_by_field_name("type").map(|t| self.ty(t).name)
                }
                "call_expression" => kids(*a)
                    .into_iter()
                    .next()
                    .map(|f| self.text(f).to_owned())
                    .filter(|t| t.starts_with(char::is_uppercase)),
                _ => None,
            });
            out.push(Call {
                name: self.text(name).to_owned(),
                on,
                pieces: list
                    .iter()
                    .map(|a| self.pieces(*a))
                    .filter(|p| !p.is_empty())
                    .collect(),
                makes,
                at: self.span(name),
            });
        }
        for k in kids(n) {
            // A class in a method has its own `this`.
            if !matches!(k.kind(), "class_body" | "class_declaration") {
                self.calls(k, depth + 1, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const JAVA: &str = r#"package a.b;
import static x.Paths.*;
@RestController
@RequestMapping(value = {"/a", P.B + "/c"}, method = M.GET)
public class K<T> extends Base<Q> implements I {
    static final String C = "/c";
    @Value("${x.y:3}") private int z;
    K(@Qualifier("n") Repo repo, List<Repo> all) {}
    /** Finds it. Slowly. */
    @GetMapping("/{id}") public List<R> get(@PathVariable Long id) {
        this.go(1); events.publishEvent(new Placed(1)); web.get().uri("/x/{id}").go(); return null;
    }
    enum E { A, B }
}
"#;
    const KOTLIN: &str = r#"package a.b
import x.Paths
@RestController
@RequestMapping("/a", "/b")
class K(@Value("\${x.y:3}") private val z: Int, val all: List<Repo>?, n: Int = 1) : Base<Q>(), I {
    @Autowired lateinit var repo: Repo
    @GetMapping("/{id}") suspend fun get(@PathVariable id: Long): R? { events.publishEvent(Placed(1)); go(1); return null }
    companion object { const val C = "/c" }
    enum class E { A, B }
}
"#;

    #[test]
    fn both_languages_give_the_same_facts() {
        for (src, kotlin) in [(JAVA, false), (KOTLIN, true)] {
            let f = read(src, kotlin).unwrap();
            assert_eq!(f.package, "a.b");
            let k = &f.classes[0];
            assert_eq!(
                k.supers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
                ["Base", "I"]
            );
            assert_eq!(k.supers[0].args[0].name, "Q");
            assert_eq!(
                k.ann(&["RequestMapping"]).unwrap().args[0].items.len(),
                2,
                "{kotlin}"
            );
            let m = |n: &str| k.members.iter().find(|m| m.name == n).unwrap();
            let get = m("get");
            assert_eq!(get.kind, Kind::Method);
            assert_eq!(get.params[0].anns[0].name, "PathVariable");
            assert!(
                get.calls
                    .iter()
                    .any(|c| c.name == "publishEvent" && c.makes.as_deref() == Some("Placed"))
            );
            assert!(get.calls.iter().any(|c| c.name == "go" && c.on == "this"));
            assert!(matches!(&m("C").value[0], Piece::Text(t, _) if t == "/c"));
            assert!(m("C").mods.fixed);
            assert_eq!(f.classes[1].name, "K.E");
            assert_eq!(f.classes[1].constants, ["A", "B"]);
            let ctor = k
                .members
                .iter()
                .find(|m| m.kind == Kind::Constructor)
                .unwrap();
            let all = ctor.params.iter().find(|p| p.name == "all").unwrap();
            assert_eq!(all.ty.args[0].name, "Repo");
            assert_eq!(all.ty.nullable, kotlin);
        }
        let f = read(JAVA, false).unwrap();
        assert_eq!(
            f.classes[0]
                .members
                .iter()
                .find(|m| m.name == "get")
                .unwrap()
                .doc,
            "Finds it."
        );
        let f = read(KOTLIN, true).unwrap();
        let ctor = &f.classes[0].members[0];
        assert_eq!(
            ctor.params[0].anns[0].text(&["value"]).unwrap().0,
            "${x.y:3}"
        );
        assert_eq!(
            ctor.params.iter().map(|p| p.optional).collect::<Vec<_>>(),
            [false, false, true]
        );
    }

    /// The grammar reads `@A @B("x")` as an expression here, before the class.
    #[test]
    fn a_kotlin_class_keeps_annotations_that_are_read_as_an_expression() {
        let src = "@Controller\n@RequestMapping(\"/a/{id}\")\nclass K(val r: Repo) {\n}\nx.go(1)\n";
        let mut p = Parser::new();
        p.set_language(&mod_lang_kotlin::spec().grammar).unwrap();
        let tree = p.parse(src, None).unwrap();
        assert_eq!(kids(tree.root_node())[0].kind(), "annotated_expression");
        let k = &read(src, true).unwrap().classes[0];
        let names: Vec<_> = k.anns.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Controller", "RequestMapping"]);
        assert_eq!(k.anns[1].text(&["value"]).unwrap().0, "/a/{id}");
    }
}
