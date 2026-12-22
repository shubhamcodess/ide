//! What a Java or Kotlin file declares: its types with their fields, read
//! from the syntax tree, so it works on unsaved text and before any
//! language server runs.

use tree_sitter::{Node, Parser};

use crate::json::Json;

/// The language of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    /// Java.
    Java,
    /// Kotlin.
    Kotlin,
}

impl Lang {
    /// By file name.
    #[must_use]
    pub fn of(path: &str) -> Option<Self> {
        match path.rsplit_once('.')?.1 {
            "java" => Some(Self::Java),
            "kt" | "kts" => Some(Self::Kotlin),
            _ => None,
        }
    }
}

/// A type as written: `Map<String, Item[]>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeRef {
    /// Its last name.
    pub name: String,
    /// Byte where that name starts, to look it up; `None` when made up.
    pub at: Option<usize>,
    /// Type arguments; a wildcard is its bound.
    pub args: Vec<TypeRef>,
    /// Array dimensions.
    pub array: usize,
}

/// A field, record component or property.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// Its name in code.
    pub name: String,
    /// The name an annotation gives it.
    pub json: Option<String>,
    /// Its type; `None` when Kotlin infers it.
    pub ty: Option<TypeRef>,
    /// Its initial value, when that is a literal.
    pub value: Option<Json>,
    /// Its own fields are written in place (`@JsonUnwrapped`).
    pub unwrapped: bool,
}

/// How a class names its keys (`@JsonNaming`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// `first_name`
    Snake,
    /// `FirstName`
    Pascal,
    /// `first-name`
    Kebab,
    /// `first.name`
    Dot,
    /// `firstname`
    Lower,
    /// `FIRST_NAME`
    UpperSnake,
}

impl Naming {
    /// A field's key.
    #[must_use]
    pub fn key(self, name: &str) -> String {
        let split = |by: char| {
            let mut out = String::new();
            let c: Vec<char> = name.chars().collect();
            for (i, x) in c.iter().enumerate() {
                // `orderURLPath` is `order_url_path`.
                let starts = x.is_uppercase()
                    && i > 0
                    && (!c[i - 1].is_uppercase() || c.get(i + 1).is_some_and(|n| n.is_lowercase()));
                if starts && !out.ends_with(by) {
                    out.push(by);
                }
                out.extend(x.to_lowercase());
            }
            out
        };
        match self {
            Self::Snake => split('_'),
            Self::Kebab => split('-'),
            Self::Dot => split('.'),
            Self::Lower => name.to_lowercase(),
            Self::UpperSnake => split('_').to_uppercase(),
            Self::Pascal => {
                let mut c = name.chars();
                c.next()
                    .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
            }
        }
    }
}

/// What kind of type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A class, record or data class.
    Class,
    /// An interface: its getters or properties are its fields.
    Interface,
    /// An enum.
    Enum,
}

/// A declared type.
#[derive(Debug, Clone, PartialEq)]
pub struct Type {
    /// Its name.
    pub name: String,
    /// Its kind.
    pub kind: Kind,
    /// Type parameters.
    pub params: Vec<String>,
    /// What it extends and implements.
    pub supers: Vec<TypeRef>,
    /// Its own fields.
    pub fields: Vec<Field>,
    /// An enum's constants as they are written in JSON.
    pub constants: Vec<String>,
    /// Keys left out (`@JsonIgnoreProperties`).
    pub ignored: Vec<String>,
    /// How keys are named.
    pub naming: Option<Naming>,
    /// Its bytes.
    pub span: (usize, usize),
}

struct Ann<'t> {
    name: String,
    args: Option<Node<'t>>,
}

struct Reader<'a> {
    src: &'a str,
    lang: Lang,
    out: Vec<Type>,
}

fn kids<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

fn child<'t>(n: Node<'t>, kind: &str) -> Option<Node<'t>> {
    kids(n).into_iter().find(|k| k.kind() == kind)
}

/// The types of a file, outer before inner. `None` when it cannot be read at all.
#[must_use]
pub fn types(src: &str, lang: Lang) -> Option<Vec<Type>> {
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
        lang,
        out: Vec::new(),
    };
    r.walk(tree.root_node(), 0);
    Some(r.out)
}

/// Deeper nesting than any real source has.
const DEEPEST: usize = 200;

impl Reader<'_> {
    fn text(&self, n: Node<'_>) -> &str {
        self.src.get(n.byte_range()).unwrap_or_default()
    }

    fn walk(&mut self, n: Node<'_>, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        let made = match (self.lang, n.kind()) {
            (
                Lang::Java,
                "class_declaration"
                | "record_declaration"
                | "interface_declaration"
                | "enum_declaration",
            ) => self.java(n),
            (Lang::Kotlin, "class_declaration") => self.kotlin(n),
            _ => None,
        };
        self.out.extend(made);
        for k in kids(n) {
            self.walk(k, depth + 1);
        }
    }

    // ---- annotations ----

    fn annotations<'t>(&self, n: Node<'t>) -> Vec<Ann<'t>> {
        let Some(m) = child(n, "modifiers") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for a in kids(m) {
            if !matches!(a.kind(), "annotation" | "marker_annotation") {
                continue;
            }
            let (name, args) = match self.lang {
                Lang::Java => (
                    a.child_by_field_name("name"),
                    a.child_by_field_name("arguments"),
                ),
                Lang::Kotlin => {
                    let c = child(a, "constructor_invocation").unwrap_or(a);
                    (child(c, "user_type"), child(c, "value_arguments"))
                }
            };
            let Some(name) = name else { continue };
            out.push(Ann {
                name: self
                    .text(name)
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                args,
            });
        }
        out
    }

    /// The strings given to an annotation as `value`, unnamed or by `key`.
    fn strings(&self, a: &Ann<'_>, key: &str) -> Vec<String> {
        let Some(args) = a.args else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for arg in kids(args) {
            let (name, value) = match arg.kind() {
                "element_value_pair" => (
                    arg.child_by_field_name("key"),
                    arg.child_by_field_name("value"),
                ),
                "value_argument" => {
                    let k = kids(arg);
                    match k.as_slice() {
                        [n, v] if n.kind() == "identifier" => (Some(*n), Some(*v)),
                        [v, ..] => (None, Some(*v)),
                        [] => (None, None),
                    }
                }
                _ => (None, Some(arg)),
            };
            if name.map_or("value", |n| self.text(n)) == key
                && let Some(v) = value
            {
                self.literals(v, &mut out);
            }
        }
        out
    }

    fn literals(&self, n: Node<'_>, out: &mut Vec<String>) {
        if n.kind() == "string_literal" {
            out.extend(self.string(n));
            return;
        }
        for k in kids(n) {
            self.literals(k, out);
        }
    }

    /// A plain string literal's text; `None` when something is put into it.
    fn string(&self, n: Node<'_>) -> Option<String> {
        let t = self.text(n);
        if kids(n)
            .iter()
            .any(|k| !matches!(k.kind(), "string_fragment" | "string_content"))
        {
            // Escapes: JSON has the common ones.
            return serde_json::from_str(t).ok();
        }
        if let Some(inner) = t
            .strip_prefix("\"\"\"")
            .and_then(|t| t.strip_suffix("\"\"\""))
        {
            return Some(inner.trim().to_owned());
        }
        Some(t.trim_matches('"').to_owned())
    }

    /// `(key, left out, unwrapped)` from a field's annotations.
    fn marks(&self, n: Node<'_>) -> (Option<String>, bool, bool) {
        let mut key = None;
        let (mut hidden, mut unwrapped) = (false, false);
        for a in self.annotations(n) {
            match a.name.as_str() {
                "JsonProperty" | "SerializedName" | "SerialName" | "JsonGetter" => {
                    key = self
                        .strings(&a, "value")
                        .into_iter()
                        .next()
                        .filter(|s| !s.is_empty());
                    hidden |= a.args.is_some_and(|x| self.text(x).contains("WRITE_ONLY"));
                }
                "JsonIgnore" => {
                    hidden |= !a.args.is_some_and(|x| self.text(x).contains("false"));
                }
                "Transient" | "JsonBackReference" => hidden = true,
                "JsonUnwrapped" => unwrapped = true,
                _ => {}
            }
        }
        (key, hidden, unwrapped)
    }

    fn class_marks(&self, n: Node<'_>) -> (Vec<String>, Option<Naming>) {
        let mut ignored = Vec::new();
        let mut naming = None;
        for a in self.annotations(n) {
            match a.name.as_str() {
                "JsonIgnoreProperties" => ignored = self.strings(&a, "value"),
                "JsonNaming" => {
                    let t = a.args.map_or("", |x| self.text(x));
                    let is = |s: &str| t.contains(s);
                    naming = if is("UpperSnake") {
                        Some(Naming::UpperSnake)
                    } else if is("SnakeCase") {
                        Some(Naming::Snake)
                    } else if is("UpperCamel") || is("PascalCase") {
                        Some(Naming::Pascal)
                    } else if is("KebabCase") {
                        Some(Naming::Kebab)
                    } else if is("LowerDot") {
                        Some(Naming::Dot)
                    } else if is("LowerCase") {
                        Some(Naming::Lower)
                    } else {
                        None
                    };
                }
                _ => {}
            }
        }
        (ignored, naming)
    }

    fn params(&self, n: Node<'_>) -> Vec<String> {
        child(n, "type_parameters").map_or_else(Vec::new, |p| {
            kids(p)
                .into_iter()
                .filter(|t| t.kind() == "type_parameter")
                .filter_map(|t| {
                    kids(t)
                        .into_iter()
                        .find(|k| matches!(k.kind(), "type_identifier" | "identifier"))
                })
                .map(|t| self.text(t).to_owned())
                .collect()
        })
    }

    fn literal(&self, n: Node<'_>) -> Option<Json> {
        let t = self.text(n);
        match n.kind() {
            "string_literal" => self.string(n).map(Json::Str),
            "true" => Some(Json::Bool(true)),
            "false" => Some(Json::Bool(false)),
            "boolean_literal" => Some(Json::Bool(t == "true")),
            "decimal_integer_literal"
            | "decimal_floating_point_literal"
            | "number_literal"
            | "float_literal"
            | "long_literal"
            | "unsigned_literal"
            | "unary_expression" => {
                let t = t.replace('_', "");
                let t = t.trim_end_matches(['L', 'l', 'f', 'F', 'd', 'D', 'u', 'U']);
                t.parse()
                    .map(Json::Int)
                    .ok()
                    .or_else(|| t.parse().map(Json::Real).ok())
            }
            _ => None,
        }
    }

    // ---- Java ----

    fn java(&self, n: Node<'_>) -> Option<Type> {
        let (ignored, naming) = self.class_marks(n);
        let mut t = Type {
            name: self.text(n.child_by_field_name("name")?).to_owned(),
            kind: match n.kind() {
                "enum_declaration" => Kind::Enum,
                "interface_declaration" => Kind::Interface,
                _ => Kind::Class,
            },
            params: self.params(n),
            supers: Vec::new(),
            fields: Vec::new(),
            constants: Vec::new(),
            ignored,
            naming,
            span: (n.start_byte(), n.end_byte()),
        };
        for s in ["superclass", "super_interfaces", "extends_interfaces"]
            .iter()
            .filter_map(|k| child(n, k))
        {
            let list = child(s, "type_list").unwrap_or(s);
            t.supers
                .extend(kids(list).into_iter().filter_map(|x| self.java_type(x)));
        }
        if n.kind() == "record_declaration"
            && let Some(p) = n.child_by_field_name("parameters")
        {
            for c in kids(p) {
                let spread = c.kind() == "spread_parameter";
                let name = c.child_by_field_name("name").or_else(|| {
                    child(c, "variable_declarator").and_then(|d| d.child_by_field_name("name"))
                });
                let ty = c.child_by_field_name("type").or_else(|| {
                    kids(c)
                        .into_iter()
                        .find(|k| !matches!(k.kind(), "modifiers" | "variable_declarator"))
                });
                let (Some(name), Some(ty)) = (name, ty) else {
                    continue;
                };
                let (json, hidden, unwrapped) = self.marks(c);
                if !hidden {
                    t.fields.push(Field {
                        name: self.text(name).to_owned(),
                        json,
                        ty: self.java_type(ty).map(|mut r| {
                            r.array += usize::from(spread);
                            r
                        }),
                        value: None,
                        unwrapped,
                    });
                }
            }
        }
        let body = n.child_by_field_name("body")?;
        for m in kids(body) {
            match m.kind() {
                "field_declaration" => self.java_field(m, &mut t.fields),
                "enum_constant" => {
                    if let Some(name) = m.child_by_field_name("name") {
                        let given = self.marks(m).0;
                        t.constants
                            .push(given.unwrap_or_else(|| self.text(name).to_owned()));
                    }
                }
                "method_declaration" if t.kind == Kind::Interface => {
                    t.fields.extend(self.java_getter(m));
                }
                _ => {}
            }
        }
        Some(t)
    }

    fn java_field(&self, m: Node<'_>, out: &mut Vec<Field>) {
        let words = child(m, "modifiers").map_or("", |x| self.text(x));
        let word = |w: &str| words.split_whitespace().any(|x| x == w);
        let (json, hidden, unwrapped) = self.marks(m);
        if word("static") || word("transient") || hidden {
            return;
        }
        let Some(ty) = m
            .child_by_field_name("type")
            .and_then(|x| self.java_type(x))
        else {
            return;
        };
        for d in kids(m)
            .into_iter()
            .filter(|k| k.kind() == "variable_declarator")
        {
            let Some(name) = d.child_by_field_name("name") else {
                continue;
            };
            let mut ty = ty.clone();
            ty.array += d
                .child_by_field_name("dimensions")
                .map_or(0, |x| self.text(x).matches('[').count());
            out.push(Field {
                name: self.text(name).to_owned(),
                json: json.clone(),
                ty: Some(ty),
                value: d.child_by_field_name("value").and_then(|v| self.literal(v)),
                unwrapped,
            });
        }
    }

    /// `getName()` of an interface is its `name`.
    fn java_getter(&self, m: Node<'_>) -> Option<Field> {
        if m.child_by_field_name("body").is_some()
            || !kids(m.child_by_field_name("parameters")?).is_empty()
        {
            return None;
        }
        let (json, hidden, unwrapped) = self.marks(m);
        let name = self.text(m.child_by_field_name("name")?);
        let ty = self.java_type(m.child_by_field_name("type")?);
        let rest = name
            .strip_prefix("get")
            .or_else(|| name.strip_prefix("is"))?;
        let mut c = rest.chars();
        let first = c.next().filter(|x| x.is_uppercase())?;
        (!hidden).then(|| Field {
            name: first.to_lowercase().chain(c).collect(),
            json,
            ty,
            value: None,
            unwrapped,
        })
    }

    fn java_type(&self, n: Node<'_>) -> Option<TypeRef> {
        let plain = |x: Node<'_>| TypeRef {
            name: self.text(x).to_owned(),
            at: Some(x.start_byte()),
            args: Vec::new(),
            array: 0,
        };
        Some(match n.kind() {
            "generic_type" => {
                let k = kids(n);
                let mut t = self.java_type(*k.first()?)?;
                if let Some(a) = child(n, "type_arguments") {
                    t.args = kids(a)
                        .into_iter()
                        .map(|x| {
                            self.java_type(x).unwrap_or(TypeRef {
                                name: "Object".into(),
                                at: None,
                                args: Vec::new(),
                                array: 0,
                            })
                        })
                        .collect();
                }
                t
            }
            "scoped_type_identifier" => kids(n)
                .into_iter()
                .rfind(|k| k.kind() == "type_identifier")
                .map(plain)?,
            "array_type" => {
                let mut t = self.java_type(n.child_by_field_name("element")?)?;
                t.array += n
                    .child_by_field_name("dimensions")
                    .map_or(1, |d| self.text(d).matches('[').count());
                t
            }
            "wildcard" | "annotated_type" => {
                let k = kids(n);
                k.iter().rev().find_map(|x| self.java_type(*x))?
            }
            "type_identifier" | "integral_type" | "floating_point_type" | "boolean_type" => {
                plain(n)
            }
            _ => return None,
        })
    }

    // ---- Kotlin ----

    fn kotlin(&self, n: Node<'_>) -> Option<Type> {
        let (ignored, naming) = self.class_marks(n);
        let name = n
            .child_by_field_name("name")
            .or_else(|| child(n, "identifier"))?;
        let body = child(n, "enum_class_body").or_else(|| child(n, "class_body"));
        let mut c = n.walk();
        let interface = n.children(&mut c).any(|k| k.kind() == "interface");
        let mut t = Type {
            name: self.text(name).to_owned(),
            kind: if body.is_some_and(|b| b.kind() == "enum_class_body") {
                Kind::Enum
            } else if interface {
                Kind::Interface
            } else {
                Kind::Class
            },
            params: self.params(n),
            supers: Vec::new(),
            fields: Vec::new(),
            constants: Vec::new(),
            ignored,
            naming,
            span: (n.start_byte(), n.end_byte()),
        };
        for s in child(n, "delegation_specifiers").map_or_else(Vec::new, kids) {
            let at = child(s, "constructor_invocation").unwrap_or(s);
            t.supers
                .extend(child(at, "user_type").and_then(|u| self.kotlin_type(u)));
        }
        let ctor = child(n, "primary_constructor")
            .and_then(|p| child(p, "class_parameters"))
            .map_or_else(Vec::new, kids);
        for p in ctor.into_iter().filter(|p| p.kind() == "class_parameter") {
            let mut c = p.walk();
            // Only `val` and `var` are properties.
            if p.children(&mut c)
                .any(|k| matches!(self.text(k), "val" | "var"))
            {
                t.fields.extend(self.kotlin_field(p, p));
            }
        }
        for m in body.map_or_else(Vec::new, kids) {
            match m.kind() {
                "property_declaration" => {
                    if let Some(v) = child(m, "variable_declaration") {
                        t.fields.extend(self.kotlin_field(m, v));
                    }
                }
                "enum_entry" => {
                    if let Some(name) = child(m, "identifier") {
                        let given = self.marks(m).0;
                        t.constants
                            .push(given.unwrap_or_else(|| self.text(name).to_owned()));
                    }
                }
                _ => {}
            }
        }
        Some(t)
    }

    fn kotlin_field(&self, n: Node<'_>, named: Node<'_>) -> Option<Field> {
        let (json, hidden, unwrapped) = self.marks(n);
        let private = child(n, "modifiers").is_some_and(|m| {
            kids(m)
                .iter()
                .any(|k| matches!(self.text(*k), "private" | "protected" | "internal"))
        });
        // `by lazy` and the like are worked out, but they are properties too.
        if hidden || private {
            return None;
        }
        let ty = kids(named).into_iter().find_map(|k| self.kotlin_type(k));
        let last = kids(n).into_iter().next_back();
        let value = last.and_then(|v| self.literal(v));
        let made = |name: &str| TypeRef {
            name: name.into(),
            at: None,
            args: Vec::new(),
            array: 0,
        };
        // `val at = Address()`: the type is what is called.
        let ty = ty.or_else(|| {
            let v = last.filter(|v| v.kind() == "call_expression")?;
            let f = kids(v).into_iter().next()?;
            let name = self.text(f);
            if f.kind() == "identifier" && name.starts_with(char::is_uppercase) {
                return Some(TypeRef {
                    at: Some(f.start_byte()),
                    ..made(name)
                });
            }
            let known = [("List", "List"), ("Set", "List"), ("Map", "Map")];
            known
                .iter()
                .find(|(end, _)| name.to_lowercase().contains(&end.to_lowercase()))
                .map(|(_, t)| made(t))
        });
        Some(Field {
            name: self
                .text(child(named, "identifier")?)
                .trim_matches('`')
                .to_owned(),
            json,
            ty,
            value,
            unwrapped,
        })
    }

    fn kotlin_type(&self, n: Node<'_>) -> Option<TypeRef> {
        match n.kind() {
            "nullable_type" | "type_projection" | "parenthesized_type" => {
                kids(n).into_iter().find_map(|k| self.kotlin_type(k))
            }
            "user_type" => {
                let id = kids(n).into_iter().rfind(|k| k.kind() == "identifier")?;
                Some(TypeRef {
                    name: self.text(id).to_owned(),
                    at: Some(id.start_byte()),
                    args: child(n, "type_arguments").map_or_else(Vec::new, |a| {
                        kids(a)
                            .into_iter()
                            .filter_map(|x| self.kotlin_type(x))
                            .collect()
                    }),
                    array: 0,
                })
            }
            _ => None,
        }
    }
}
