//! Types that read a piece of JSON: a Java record or class, or a Kotlin
//! data class. Objects in lists are read together, so a key that only some
//! have is optional.

use std::collections::BTreeSet;
use std::fmt::Write;

use serde::Deserialize;

use crate::json::Json;

/// What to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// A Java record.
    Record,
    /// A Java class with Lombok's `@Data`.
    Lombok,
    /// A Java class with getters and setters.
    Class,
    /// A Kotlin data class.
    Data,
}

impl Style {
    fn kotlin(self) -> bool {
        self == Self::Data
    }
}

/// What the values of a key have in common.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// Only `null` was seen, or things that do not go together.
    Any,
    Bool,
    Int,
    Long,
    BigInt,
    Real,
    Str,
    /// A class of `java.time` or `java.util` that is written as text.
    Text(&'static str),
    List(Box<Seen>),
    Map(Box<Seen>),
    Obj(Vec<(String, Seen)>),
}

#[derive(Debug, Clone, PartialEq)]
struct Seen {
    kind: Kind,
    /// `null` or missing at least once.
    optional: bool,
    /// Nothing but `null` so far.
    empty: bool,
}

/// Reads JSON as it comes from the clipboard.
///
/// # Errors
/// What is wrong with it, and where.
pub fn read(text: &str) -> Result<Json, String> {
    serde_json::from_str(text.trim().trim_start_matches('\u{feff}'))
        .map_err(|e| format!("this is not JSON: {e}"))
}

fn text_kind(s: &str) -> Kind {
    let b = s.as_bytes();
    let shape = |p: &str| {
        s.len() == p.len()
            && p.bytes().zip(b).all(|(p, c)| match p {
                b'0' => c.is_ascii_digit(),
                b'x' => c.is_ascii_hexdigit(),
                _ => p == *c,
            })
    };
    if shape("xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx") {
        return Kind::Text("java.util.UUID");
    }
    if shape("0000-00-00") {
        return Kind::Text("java.time.LocalDate");
    }
    let Some((date, time)) = s.split_once('T') else {
        return Kind::Str;
    };
    let day = date.len() == 10 && date.bytes().filter(|c| *c == b'-').count() == 2;
    let clock = |t: &str| {
        t.len() >= 5
            && t.as_bytes().get(2) == Some(&b':')
            && t.bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b':' | b'.'))
    };
    if !day || !date.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
        return Kind::Str;
    }
    if let Some(t) = time.strip_suffix('Z') {
        return if clock(t) {
            Kind::Text("java.time.Instant")
        } else {
            Kind::Str
        };
    }
    if let Some((t, off)) = time.rsplit_once(['+', '-']) {
        return if clock(t) && off.len() == 5 && clock(off) {
            Kind::Text("java.time.OffsetDateTime")
        } else {
            Kind::Str
        };
    }
    if clock(time) {
        Kind::Text("java.time.LocalDateTime")
    } else {
        Kind::Str
    }
}

/// Keys that are data, not names: ids, dates, numbers.
fn data_key(k: &str) -> bool {
    !k.is_empty() && (k.bytes().all(|c| c.is_ascii_digit()) || !matches!(text_kind(k), Kind::Str))
}

fn seen(v: &Json) -> Seen {
    let kind = match v {
        Json::Null => {
            return Seen {
                kind: Kind::Any,
                optional: true,
                empty: true,
            };
        }
        Json::Bool(_) => Kind::Bool,
        Json::Int(n) if i32::try_from(*n).is_ok() => Kind::Int,
        Json::Int(n) if i64::try_from(*n).is_ok() => Kind::Long,
        Json::Int(_) => Kind::BigInt,
        Json::Real(_) | Json::Raw(_) => Kind::Real,
        Json::Str(s) => text_kind(s),
        Json::List(l) => Kind::List(Box::new(all(l.iter()))),
        Json::Obj(o) if !o.is_empty() && o.iter().all(|(k, _)| data_key(k)) => {
            Kind::Map(Box::new(all(o.iter().map(|(_, v)| v))))
        }
        Json::Obj(o) if o.is_empty() => Kind::Any,
        Json::Obj(o) => Kind::Obj(o.iter().map(|(k, v)| (k.clone(), seen(v))).collect()),
    };
    Seen {
        // `{}` says nothing of what it may hold, but it is there.
        empty: kind == Kind::Any,
        kind,
        optional: false,
    }
}

fn all<'a>(v: impl Iterator<Item = &'a Json>) -> Seen {
    v.map(seen).reduce(merge).unwrap_or(Seen {
        kind: Kind::Any,
        optional: false,
        empty: true,
    })
}

fn merge(a: Seen, b: Seen) -> Seen {
    let optional = a.optional || b.optional;
    if a.empty || b.empty {
        let empty = a.empty && b.empty;
        let kind = if a.empty { b.kind } else { a.kind };
        return Seen {
            kind,
            optional,
            empty,
        };
    }
    let kind = match (a.kind, b.kind) {
        (a, b) if a == b => a,
        (Kind::Int, Kind::Long) | (Kind::Long, Kind::Int) => Kind::Long,
        (Kind::BigInt, Kind::Int | Kind::Long) | (Kind::Int | Kind::Long, Kind::BigInt) => {
            Kind::BigInt
        }
        (Kind::Real, Kind::Int | Kind::Long | Kind::BigInt)
        | (Kind::Int | Kind::Long | Kind::BigInt, Kind::Real) => Kind::Real,
        (Kind::Str | Kind::Text(_), Kind::Str | Kind::Text(_)) => Kind::Str,
        (Kind::List(a), Kind::List(b)) => Kind::List(Box::new(merge(*a, *b))),
        (Kind::Map(a), Kind::Map(b)) => Kind::Map(Box::new(merge(*a, *b))),
        (Kind::Obj(mut a), Kind::Obj(b)) => {
            for (k, s) in &mut a {
                if !b.iter().any(|(o, _)| o == k) {
                    s.optional = true;
                }
            }
            for (k, mut s) in b {
                if let Some(i) = a.iter().position(|(o, _)| *o == k) {
                    let old = a[i].1.clone();
                    a[i].1 = merge(old, s);
                } else {
                    s.optional = true;
                    a.push((k, s));
                }
            }
            Kind::Obj(a)
        }
        _ => Kind::Any,
    };
    Seen {
        kind,
        optional,
        empty: false,
    }
}

const RESERVED: &[&str] = &[
    "abstract",
    "as",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "fun",
    "goto",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "int",
    "interface",
    "is",
    "long",
    "native",
    "new",
    "null",
    "object",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "void",
    "volatile",
    "when",
    "while",
    "_",
];
/// Of these, the ones only Kotlin keeps for itself.
const KOTLIN_ONLY: &[&str] = &[
    "as",
    "fun",
    "in",
    "is",
    "object",
    "typealias",
    "typeof",
    "val",
    "var",
    "when",
];
/// Names a nested type may not take: the file uses them for something else.
const TAKEN: &[&str] = &[
    "List",
    "Map",
    "String",
    "Integer",
    "Long",
    "Double",
    "Boolean",
    "Object",
    "Any",
    "Int",
    "BigInteger",
    "BigDecimal",
    "Instant",
    "LocalDate",
    "LocalDateTime",
    "OffsetDateTime",
    "UUID",
    "Data",
    "JsonProperty",
    "Override",
    "Record",
    "Enum",
    "Class",
    "Number",
    "Void",
    "Error",
    "Exception",
    "Thread",
    "Process",
    "System",
    "Module",
    "Iterable",
];

fn words(key: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut last = ' ';
    for c in key.chars() {
        if !c.is_alphanumeric() {
            last = ' ';
            continue;
        }
        if last == ' ' || (c.is_uppercase() && !last.is_uppercase()) {
            out.push(String::new());
        }
        if let Some(w) = out.last_mut() {
            w.push(c);
        }
        last = c;
    }
    // `ORDER_ID` is two words, not shouting.
    for w in &mut out {
        if w.chars().count() > 1 && !w.chars().any(char::is_lowercase) {
            *w = w.to_lowercase();
        }
    }
    out
}

fn capital(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn pascal(key: &str) -> String {
    let s: String = words(key).iter().map(|w| capital(w)).collect();
    if s.starts_with(char::is_alphabetic) {
        s
    } else {
        format!("Type{s}")
    }
}

fn camel(key: &str, kotlin: bool) -> String {
    // A name that is one already stays: `orderURL`.
    let fine = key.starts_with(char::is_lowercase) && key.chars().all(char::is_alphanumeric);
    let mut s = if fine {
        key.to_owned()
    } else {
        let w = words(key);
        w.iter()
            .enumerate()
            .map(|(i, w)| if i == 0 { w.to_lowercase() } else { capital(w) })
            .collect()
    };
    if !s.starts_with(char::is_alphabetic) {
        s = format!("value{s}");
    }
    if RESERVED.contains(&s.as_str()) && (kotlin || !KOTLIN_ONLY.contains(&s.as_str())) {
        s.push_str("Value");
    }
    s
}

/// One of a list: `categories` holds a `Category`.
fn singular(name: &str) -> String {
    let cut = |n: usize| name[..name.len() - n].to_owned();
    if name.len() < 4 || name.ends_with("ss") || name.ends_with("us") || name.ends_with("is") {
        name.to_owned()
    } else if name.ends_with("ies") {
        cut(3) + "y"
    } else if ["ches", "shes", "sses", "xes", "zes"]
        .iter()
        .any(|e| name.ends_with(e))
    {
        cut(2)
    } else if name.ends_with('s') {
        cut(1)
    } else {
        name.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Prop {
    key: String,
    name: String,
    ty: String,
    optional: bool,
}

struct Writer {
    style: Style,
    root: String,
    types: Vec<(String, Vec<Prop>)>,
    imports: BTreeSet<&'static str>,
}

impl Writer {
    /// The type of a value; `boxed` where Java takes no primitive.
    fn ty(&mut self, s: &Seen, key: &str, owner: &str, boxed: bool) -> String {
        let k = self.style.kotlin();
        let pick = |kotlin: &str, primitive: &str, object: &str| {
            if k {
                kotlin
            } else if boxed {
                object
            } else {
                primitive
            }
            .to_owned()
        };
        // An id that is small today is not small for ever.
        let id = words(key)
            .last()
            .is_some_and(|w| w.eq_ignore_ascii_case("id"));
        match &s.kind {
            Kind::Any => pick("Any", "Object", "Object"),
            Kind::Bool => pick("Boolean", "boolean", "Boolean"),
            Kind::Int if !id => pick("Int", "int", "Integer"),
            Kind::Int | Kind::Long => pick("Long", "long", "Long"),
            Kind::BigInt => {
                self.imports.insert("java.math.BigInteger");
                "BigInteger".into()
            }
            Kind::Real => pick("Double", "double", "Double"),
            Kind::Str => "String".into(),
            Kind::Text(full) => {
                self.imports.insert(full);
                full.rsplit('.').next().unwrap_or(full).to_owned()
            }
            Kind::List(of) | Kind::Map(of) => {
                let map = matches!(s.kind, Kind::Map(_));
                if !k {
                    self.imports.insert(if map {
                        "java.util.Map"
                    } else {
                        "java.util.List"
                    });
                }
                let one = self.ty(of, &singular(key), owner, true);
                let q = if k && of.optional { "?" } else { "" };
                if map {
                    format!("Map<String, {one}{q}>")
                } else {
                    format!("List<{one}{q}>")
                }
            }
            Kind::Obj(fields) => self.object(fields, &pascal(key), owner),
        }
    }

    fn props(&mut self, fields: &[(String, Seen)], owner: &str) -> Vec<Prop> {
        let mut out: Vec<Prop> = Vec::new();
        for (key, s) in fields {
            let mut name = camel(key, self.style.kotlin());
            let base = name.clone();
            let mut n = 2;
            while out.iter().any(|p| p.name == name) {
                name = format!("{base}{n}");
                n += 1;
            }
            let ty = self.ty(s, key, owner, s.optional);
            if name != *key {
                self.imports
                    .insert("com.fasterxml.jackson.annotation.JsonProperty");
            }
            out.push(Prop {
                key: key.clone(),
                name,
                ty,
                optional: s.optional,
            });
        }
        out
    }

    /// A type for an object; the same one again when it is the same.
    fn object(&mut self, fields: &[(String, Seen)], wanted: &str, owner: &str) -> String {
        let free = |w: &Self, n: &str| {
            n != w.root && !TAKEN.contains(&n) && !w.types.iter().any(|(o, _)| o == n)
        };
        // Its place is kept while what is in it takes names.
        let mut name = wanted.to_owned();
        if !free(self, &name) {
            let slot = self.types.len();
            self.types.push((String::new(), Vec::new()));
            let props = self.props(fields, wanted);
            let same = self
                .types
                .iter()
                .find(|(o, p)| o == wanted && *p == props)
                .map(|(o, _)| o.clone());
            if let Some(o) = same {
                self.types.truncate(slot);
                return o;
            }
            self.types.truncate(slot);
            name = format!("{owner}{wanted}");
            let mut n = 2;
            while !free(self, &name) {
                name = format!("{owner}{wanted}{n}");
                n += 1;
            }
        }
        let slot = self.types.len();
        self.types.push((name.clone(), Vec::new()));
        let props = self.props(fields, &name);
        self.types[slot].1 = props;
        name
    }

    fn annotation(p: &Prop) -> Option<String> {
        (p.name != p.key).then(|| {
            let key = p
                .key
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n");
            format!("@JsonProperty(\"{key}\")")
        })
    }

    fn write(&self, out: &mut String, name: &str, props: &[Prop], nested: &str, depth: usize) {
        let pad = "    ".repeat(depth);
        let line = |out: &mut String, s: &str| {
            let _ = writeln!(out, "{pad}{s}");
        };
        match self.style {
            Style::Record | Style::Data => {
                let kotlin = self.style.kotlin();
                line(
                    out,
                    &if kotlin {
                        format!("data class {name}(")
                    } else {
                        format!("public record {name}(")
                    },
                );
                for (i, p) in props.iter().enumerate() {
                    let a = Self::annotation(p).map_or_else(String::new, |mut a| {
                        // `$` would put a variable into a Kotlin string.
                        if kotlin {
                            a = a.replace('$', "\\$");
                        }
                        a + " "
                    });
                    let body = if kotlin {
                        let end = if p.optional { "? = null" } else { "" };
                        format!("{a}val {}: {}{end},", p.name, p.ty)
                    } else {
                        let comma = if i + 1 < props.len() { "," } else { "" };
                        format!("{a}{} {}{comma}", p.ty, p.name)
                    };
                    line(out, &format!("    {body}"));
                }
                if nested.is_empty() {
                    if kotlin {
                        line(out, ")");
                    } else {
                        line(out, ") {");
                        line(out, "}");
                    }
                } else {
                    line(out, ") {");
                    let _ = write!(out, "\n{nested}");
                    line(out, "}");
                }
            }
            Style::Lombok | Style::Class => {
                if self.style == Style::Lombok {
                    line(out, "@Data");
                }
                let stat = if depth > 0 { "static " } else { "" };
                line(out, &format!("public {stat}class {name} {{"));
                for p in props {
                    if let Some(a) = Self::annotation(p) {
                        line(out, &format!("    {a}"));
                    }
                    line(out, &format!("    private {} {};", p.ty, p.name));
                }
                if self.style == Style::Class {
                    for p in props {
                        let up = capital(&p.name);
                        let get = if p.ty == "boolean" { "is" } else { "get" };
                        out.push('\n');
                        line(out, &format!("    public {} {get}{up}() {{", p.ty));
                        line(out, &format!("        return {};", p.name));
                        line(out, "    }");
                        out.push('\n');
                        line(
                            out,
                            &format!("    public void set{up}({} {}) {{", p.ty, p.name),
                        );
                        line(out, &format!("        this.{0} = {0};", p.name));
                        line(out, "    }");
                    }
                }
                if !nested.is_empty() {
                    let _ = write!(out, "\n{nested}");
                }
                line(out, "}");
            }
        }
    }
}

/// The source of the types that read `v`; the first is `name`, the others are in it.
///
/// # Errors
/// JSON without an object in it.
pub fn source(v: &Json, name: &str, package: &str, style: Style) -> Result<String, String> {
    let mut top = seen(v);
    // A list of objects: the type of one of them.
    while let Kind::List(of) = top.kind {
        top = *of;
    }
    let Kind::Obj(fields) = &top.kind else {
        return Err("this JSON has no object with keys, so there is nothing to make".into());
    };
    let mut w = Writer {
        style,
        root: name.to_owned(),
        types: Vec::new(),
        imports: BTreeSet::new(),
    };
    let props = w.props(fields, name);
    if style == Style::Lombok {
        w.imports.insert("lombok.Data");
    }
    let mut nested = String::new();
    for (i, (n, p)) in w.types.iter().enumerate() {
        if i > 0 {
            nested.push('\n');
        }
        w.write(&mut nested, n, p, "", 1);
    }
    let end = if style.kotlin() { "" } else { ";" };
    let mut out = String::new();
    if !package.is_empty() {
        let _ = write!(out, "package {package}{end}\n\n");
    }
    for i in &w.imports {
        let _ = writeln!(out, "import {i}{end}");
    }
    if !w.imports.is_empty() {
        out.push('\n');
    }
    w.write(&mut out, name, &props, &nested, 0);
    Ok(out)
}
