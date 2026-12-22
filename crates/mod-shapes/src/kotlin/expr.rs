//! Expressions.

use tree_sitter::Node;

use super::names::{primitive, word};
use super::{Conv, Leaves, Param, Var, braces, field, gives_null, kid, kids};

/// Java's own interfaces that a lambda or an anonymous class often is.
const JAVA_INTERFACES: &[&str] = &[
    "Runnable",
    "Callable",
    "Comparator",
    "Comparable",
    "Iterator",
    "Iterable",
    "Function",
    "BiFunction",
    "Supplier",
    "Consumer",
    "BiConsumer",
    "Predicate",
    "BiPredicate",
    "UnaryOperator",
    "BinaryOperator",
    "InvocationHandler",
    "ThreadFactory",
    "AutoCloseable",
    "Closeable",
    "FileFilter",
    "FilenameFilter",
    "RowMapper",
    "Answer",
];
/// Well-known methods that take a `long` first, where Java also takes an `int`.
const LONGS: &[&str] = &[
    "sleep",
    "ofSeconds",
    "ofMillis",
    "ofMinutes",
    "ofHours",
    "ofDays",
    "ofNanos",
    "plusDays",
    "plusHours",
    "plusMinutes",
    "plusSeconds",
    "plusWeeks",
    "plusMonths",
    "plusYears",
    "plusMillis",
    "minusDays",
    "minusHours",
    "minusMinutes",
    "minusSeconds",
    "minusWeeks",
    "minusMonths",
    "minusYears",
    "minusMillis",
    "expireAfterWrite",
    "expireAfterAccess",
    "limit",
    "skip",
    "maximumSize",
    "ofEpochMilli",
    "ofEpochSecond",
];
const COLLECTIONS: &[&str] = &[
    "List",
    "Set",
    "Map",
    "Collection",
    "ArrayList",
    "LinkedList",
    "HashSet",
    "LinkedHashSet",
    "TreeSet",
    "HashMap",
    "LinkedHashMap",
    "TreeMap",
    "Queue",
    "Deque",
    "ArrayDeque",
    "ConcurrentHashMap",
];

/// What needs no brackets as the start of a call.
fn tight(kind: &str) -> bool {
    matches!(
        kind,
        "identifier"
            | "method_invocation"
            | "field_access"
            | "array_access"
            | "this"
            | "super"
            | "string_literal"
            | "parenthesized_expression"
            | "class_literal"
            | "decimal_integer_literal"
            | "character_literal"
            | "true"
            | "false"
            | "null_literal"
            | "scoped_identifier"
            | "decimal_floating_point_literal"
    )
}

impl Conv<'_> {
    pub(super) fn f(&mut self, n: Node<'_>, name: &str) -> String {
        field(n, name).map(|k| self.expr(k)).unwrap_or_default()
    }

    /// An expression that a `.` or an operator follows.
    fn atom(&mut self, n: Node<'_>) -> String {
        let s = self.expr(n);
        let anonymous = n.kind() == "object_creation_expression" && s.starts_with("object");
        let creates = n.kind() == "object_creation_expression" && !anonymous;
        let string = n.kind() == "binary_expression"
            && s.starts_with('"')
            && s.ends_with('"')
            && !s.contains(" + ");
        // A pattern's name may stand for a whole cast.
        let cast = n.kind() == "identifier" && s.contains(" as ") && !s.starts_with('(');
        if (tight(n.kind()) || creates || string) && !cast {
            s
        } else {
            format!("({s})")
        }
    }

    /// One side of an operator.
    fn side(&mut self, n: Node<'_>) -> String {
        match n.kind() {
            "ternary_expression"
            | "lambda_expression"
            | "assignment_expression"
            | "cast_expression"
            | "instanceof_expression"
            | "switch_expression" => {
                let s = self.expr(n);
                // A cast to a number is a call.
                if n.kind() == "cast_expression" && !s.contains(" as ") {
                    s
                } else {
                    format!("({s})")
                }
            }
            "binary_expression" => {
                let s = self.expr(n);
                let op = field(n, "operator").map_or("", |o| self.t(o));
                if infix(op).is_some() {
                    format!("({s})")
                } else {
                    s
                }
            }
            _ => self.expr(n),
        }
    }

    /// The Java type of an expression, when the file says it; else empty.
    pub(super) fn type_of(&self, n: Node<'_>) -> String {
        match n.kind() {
            "string_literal" => "String".to_owned(),
            "character_literal" => "char".to_owned(),
            "true" | "false" => "boolean".to_owned(),
            "decimal_integer_literal" | "hex_integer_literal" | "binary_integer_literal" => {
                if self.t(n).ends_with(['l', 'L']) {
                    "long"
                } else {
                    "int"
                }
                .to_owned()
            }
            "decimal_floating_point_literal" => if self.t(n).ends_with(['f', 'F']) {
                "float"
            } else {
                "double"
            }
            .to_owned(),
            "identifier" => self
                .var(self.t(n))
                .map(|v| v.ty.clone())
                .unwrap_or_default(),
            "field_access" if field(n, "object").is_some_and(|o| o.kind() == "this") => {
                let name = field(n, "field").map_or("", |f| self.t(f));
                self.var(name).map(|v| v.ty.clone()).unwrap_or_default()
            }
            "parenthesized_expression" => kids(n)
                .first()
                .map(|k| self.type_of(*k))
                .unwrap_or_default(),
            "object_creation_expression" | "cast_expression" => {
                field(n, "type").map(|t| self.simple(t)).unwrap_or_default()
            }
            "method_invocation"
                if matches!(
                    self.name(n),
                    "length" | "size" | "indexOf" | "intValue" | "hashCode"
                ) =>
            {
                "int".to_owned()
            }
            "method_invocation"
                if matches!(
                    self.name(n),
                    "toString" | "trim" | "substring" | "toUpperCase" | "toLowerCase"
                ) =>
            {
                "String".to_owned()
            }
            "method_invocation" if self.name(n) == "charAt" => "char".to_owned(),
            "instanceof_expression" => "boolean".to_owned(),
            "array_access" => {
                let of = field(n, "array")
                    .map(|a| self.type_of(a))
                    .unwrap_or_default();
                of.strip_suffix("[]").unwrap_or_default().to_owned()
            }
            "binary_expression" => {
                let op = field(n, "operator").map_or("", |o| self.t(o));
                if matches!(op, "&&" | "||" | "==" | "!=" | "<" | ">" | "<=" | ">=") {
                    return "boolean".to_owned();
                }
                if matches!(op, "+" | "-" | "*" | "/" | "%") {
                    let l = field(n, "left")
                        .map(|x| self.type_of(x))
                        .unwrap_or_default();
                    let l = if l == "char" { "int".to_owned() } else { l };
                    let r = field(n, "right")
                        .map(|x| self.type_of(x))
                        .unwrap_or_default();
                    let r = if r == "char" { "int".to_owned() } else { r };
                    ["String", "double", "float", "long", "int"]
                        .iter()
                        .find(|t| l == **t || r == **t)
                        .filter(|t| **t == "String" || (!l.is_empty() && !r.is_empty()))
                        .map(|t| (*t).to_owned())
                        .unwrap_or_default()
                } else {
                    String::new()
                }
            }
            _ => String::new(),
        }
    }

    /// An expression where a value of this Java type is wanted: Kotlin widens no numbers.
    pub(super) fn fit(&mut self, n: Node<'_>, want: &str) -> String {
        if n.kind() == "ternary_expression" {
            let c = self.f(n, "condition");
            let a = field(n, "consequence")
                .map(|x| self.fit(x, want))
                .unwrap_or_default();
            let b = field(n, "alternative")
                .map(|x| self.fit(x, want))
                .unwrap_or_default();
            return format!("if ({c}) {a} else {b}");
        }
        let s = self.expr(n);
        let have = self.type_of(n);
        let literal = !s.is_empty()
            && s.trim_start_matches('-')
                .chars()
                .all(|c| c.is_ascii_digit());
        match (have.as_str(), want) {
            ("int" | "", "double" | "Double") if literal => format!("{s}.0"),
            ("int" | "", "float" | "Float") if literal => format!("{s}f"),
            ("long" | "float" | "int", "double")
            | ("int" | "Integer" | "long", "float")
            | ("int" | "Integer", "long")
                if !literal && self.kotlin_number(n) =>
            {
                let s = self.atom(n);
                format!("{s}.to{}()", primitive(want).unwrap_or_default())
            }
            ("int", "char") if literal => {
                if s == "0" {
                    "'\\u0000'".to_owned()
                } else {
                    format!("{s}.toChar()")
                }
            }
            ("char", "int") => {
                let s = self.atom(n);
                format!("{s}.code")
            }
            _ => s,
        }
    }

    fn kotlin_number(&self, n: Node<'_>) -> bool {
        n.kind() != "identifier" || self.var(self.t(n)).is_some_and(|v| v.now.is_none())
    }

    pub(super) fn expr(&mut self, n: Node<'_>) -> String {
        match n.kind() {
            "identifier" => self.identifier(self.t(n)),
            "this" => "this".to_owned(),
            "super" => "super".to_owned(),
            "null_literal" => "null".to_owned(),
            "true" | "false" => self.t(n).to_owned(),
            "string_literal" => self.string(n),
            "character_literal" => character(self.t(n)),
            "decimal_integer_literal" => self.t(n).replace('l', "L"),
            "hex_integer_literal" | "binary_integer_literal" => self.radix(self.t(n)),
            "octal_integer_literal" => {
                let t = self.t(n).to_lowercase().replace('_', "");
                let (d, long) = t.strip_suffix('l').map_or((t.as_str(), ""), |d| (d, "L"));
                u64::from_str_radix(d, 8).map_or_else(|_| t.clone(), |v| format!("{v}{long}"))
            }
            "decimal_floating_point_literal" => decimal(self.t(n)),
            "hex_floating_point_literal" => {
                self.note(
                    n,
                    "Kotlin has no hexadecimal decimals: write the number out",
                );
                self.t(n).to_owned()
            }
            "parenthesized_expression" => {
                let inner = kids(n).first().map(|k| self.expr(*k)).unwrap_or_default();
                format!("({inner})")
            }
            "class_literal" => {
                let ty = kids(n).first().copied();
                let name = ty.map_or(String::new(), |t| match t.kind() {
                    "array_type" => self.ty(t),
                    "void_type" => "Void.TYPE".to_owned(),
                    _ => self.bare(self.t(t)),
                });
                if name == "Void.TYPE" {
                    name
                } else if self.annotation {
                    format!("{name}::class")
                } else if ty.is_some_and(|t| primitive(self.t(t)).is_some()) {
                    format!("{name}::class.javaPrimitiveType")
                } else if ty.is_some_and(|t| {
                    matches!(
                        self.t(t),
                        "Integer"
                            | "Long"
                            | "Double"
                            | "Boolean"
                            | "Character"
                            | "Float"
                            | "Short"
                            | "Byte"
                    )
                }) {
                    format!("{name}::class.javaObjectType")
                } else {
                    format!("{name}::class.java")
                }
            }
            "field_access" => self.field_access(n),
            "array_access" => {
                let a = field(n, "array")
                    .map(|a| self.receiver(a))
                    .unwrap_or_default();
                format!("{a}[{}]", self.f(n, "index"))
            }
            "method_invocation" => self.call(n),
            "object_creation_expression" => self.creation(n),
            "array_creation_expression" => self.array(n),
            "array_initializer" => {
                let all: Vec<String> = kids(n).into_iter().map(|k| self.expr(k)).collect();
                format!("arrayOf({})", all.join(", "))
            }
            "binary_expression" => self.binary(n),
            "unary_expression" => {
                let op = field(n, "operator").map_or("", |o| self.t(o));
                let Some(x) = field(n, "operand") else {
                    return String::new();
                };
                if op == "~" {
                    return format!("{}.inv()", self.atom(x));
                }
                // `!a.equals(b)`
                if op == "!" {
                    let s = self.expr(x);
                    if x.kind() == "method_invocation"
                        && self.name(x) == "equals"
                        && s.contains(" == ")
                    {
                        return s.replacen(" == ", " != ", 1);
                    }
                    if x.kind() == "parenthesized_expression"
                        && let Some(i) = kids(x)
                            .first()
                            .filter(|k| k.kind() == "instanceof_expression")
                        && field(*i, "name").is_none()
                        && s.contains(" is ")
                    {
                        return s
                            .trim_start_matches('(')
                            .trim_end_matches(')')
                            .replacen(" is ", " !is ", 1);
                    }
                }
                format!("{op}{}", self.atom(x))
            }
            "update_expression" => {
                let x = kids(n).first().map(|k| self.expr(*k)).unwrap_or_default();
                let t = self.t(n);
                let op = if t.contains("++") { "++" } else { "--" };
                if t.starts_with(op) {
                    format!("{op}{x}")
                } else {
                    format!("{x}{op}")
                }
            }
            "ternary_expression" => {
                let (c, a, b) = (
                    self.f(n, "condition"),
                    self.f(n, "consequence"),
                    self.f(n, "alternative"),
                );
                let c = bare_condition(&c);
                format!("if ({c}) {a} else {b}")
            }
            // `a = b` gives no value in Kotlin.
            "assignment_expression" => {
                let left = self.f(n, "left");
                let op = field(n, "operator").map_or("=", |o| self.t(o));
                let right = field(n, "right").map(|r| self.atom(r)).unwrap_or_default();
                if op == "=" {
                    format!("{right}.also {{ {left} = it }}")
                } else {
                    let op = op.trim_end_matches('=');
                    let op = infix(op).unwrap_or(op);
                    format!("({left} {op} {right}).also {{ {left} = it }}")
                }
            }
            "cast_expression" => self.cast(n),
            "instanceof_expression" => self.instance(n),
            "lambda_expression" => self.lambda(n, "l@", true),
            "method_reference" => self.reference(n),
            "switch_expression" => self.when(n, true),
            "annotation" | "marker_annotation" => self.annotation_value(n),
            other => {
                self.note(
                    n,
                    format!("`{}` is left as it was ({other})", first_words(self.t(n))),
                );
                self.t(n).to_owned()
            }
        }
    }

    fn identifier(&self, name: &str) -> String {
        match self.var(name).and_then(|v| v.now.clone()) {
            Some(now) => now,
            None => word(name),
        }
    }

    fn radix(&self, t: &str) -> String {
        let long = t.ends_with(['l', 'L']);
        let clean = t.trim_end_matches(['l', 'L']).replace('_', "");
        let (digits, radix) = match clean.get(..2) {
            Some("0x" | "0X") => (clean.get(2..).unwrap_or_default(), 16),
            _ => (clean.get(2..).unwrap_or_default(), 2),
        };
        // 0xFFFFFFFF is -1 in Java and too large in Kotlin.
        match u64::from_str_radix(digits, radix) {
            Ok(v) if !long && v > 0x7fff_ffff => {
                format!("{}.toInt()", t.trim_end_matches(['l', 'L']))
            }
            Ok(v) if long && v > 0x7fff_ffff_ffff_ffff => {
                format!("{}UL.toLong()", t.trim_end_matches(['l', 'L']))
            }
            _ => t.replace('l', "L"),
        }
    }

    /// What a `.` follows; a value that may be null is taken as not null here, as Java does.
    fn receiver(&mut self, n: Node<'_>) -> String {
        let name = match n.kind() {
            "identifier" => self.t(n),
            "field_access" if field(n, "object").is_some_and(|o| o.kind() == "this") => {
                field(n, "field").map_or("", |f| self.t(f))
            }
            _ => "",
        };
        let s = self.atom(n);
        // A property of another object may have changed since it was checked.
        let property = match n.kind() {
            "method_invocation" => self.getters.get(self.name(n)).cloned(),
            "field_access" if name.is_empty() => field(n, "field").map(|f| self.t(f).to_owned()),
            _ => None,
        };
        let null = property.is_some_and(|p| self.nulls.contains(&(0, p)))
            || (n.kind() == "method_invocation"
                && (self.nullable.contains(self.name(n)) || self.maybe(n)));
        if null || (!name.is_empty() && self.var(name).is_some_and(|v| v.bang)) {
            format!("{s}!!")
        } else {
            s
        }
    }

    fn field_access(&mut self, n: Node<'_>) -> String {
        let (Some(o), Some(f)) = (field(n, "object"), field(n, "field")) else {
            return self.t(n).to_owned();
        };
        let name = self.t(f);
        if name == "this" {
            return format!("this@{}", self.t(o));
        }
        let object = self.t(o);
        if name == "length" && o.kind() != "this" {
            return format!("{}.size", self.receiver(o));
        }
        if o.kind() == "this" {
            // A renamed parameter does not change the field's name.
            return format!("this.{}", word(name));
        }
        let boxed = matches!(
            object,
            "Integer" | "Long" | "Double" | "Float" | "Short" | "Byte" | "Character"
        );
        if boxed && self.var(object).is_none() {
            return match name {
                "MAX_VALUE" | "MIN_VALUE" if !matches!(object, "Double" | "Float") => {
                    format!("{}.{name}", self.bare(object))
                }
                "MAX_VALUE" | "NaN" | "POSITIVE_INFINITY" | "NEGATIVE_INFINITY" => {
                    format!("{object}.{name}")
                }
                _ => format!("java.lang.{object}.{name}"),
            };
        }
        if object == "Boolean" {
            return name.to_lowercase();
        }
        format!("{}.{}", self.receiver(o), word(name))
    }

    /// Arguments without their brackets; the last lambda apart, as Kotlin writes it.
    fn args(&mut self, n: Option<Node<'_>>, label: &str) -> (Vec<String>, Option<String>) {
        let Some(n) = n else {
            return (Vec::new(), None);
        };
        let all = kids(n);
        let called = n.parent().map(|c| self.called(c)).unwrap_or_default();
        let wants = self.wanted(n, all.len());
        let mut out = Vec::new();
        let mut tail = None;
        for (i, a) in all.iter().enumerate() {
            if a.kind() == "lambda_expression" {
                let l = self.lambda(*a, label, false);
                if i + 1 == all.len() {
                    tail = Some(l);
                } else {
                    out.push(l);
                }
            } else {
                let want = wants.get(i).cloned().unwrap_or_default();
                let s = self.fit(*a, &want.ty);
                // One array for any number of values.
                let spread = all.len() == 1
                    && matches!(called.as_str(), "of" | "asList")
                    && self.type_of(*a).ends_with("[]");
                let s = if spread { format!("*{s}") } else { s };
                let sure = !want.name.is_empty()
                    && a.kind() == "method_invocation"
                    && primitive(&want.ty).is_none()
                    && self.maybe(*a)
                    && !self.nulls.contains(&(want.home, want.name));
                out.push(if sure { format!("{s}!!") } else { s });
            }
        }
        (out, tail)
    }

    /// The parameters that a call's arguments go to, when this file declares it once.
    fn wanted(&self, args: Node<'_>, count: usize) -> Vec<Param> {
        let name = args.parent().map(|c| self.called(c)).unwrap_or_default();
        if !self.methods.contains_key(&(name.clone(), count)) {
            let of = |ty: &str| Param {
                name: String::new(),
                ty: ty.to_owned(),
                home: 0,
            };
            if LONGS.contains(&name.as_str()) {
                return vec![of("long")];
            }
            if matches!(name.as_str(), "pow" | "sqrt" | "ceil" | "floor" | "log10") {
                return vec![of("double"); count];
            }
        }
        match self.methods.get(&(name, count)).map(Vec::as_slice) {
            Some([one]) => one.clone(),
            _ => Vec::new(),
        }
    }

    /// Arguments with every lambda among them.
    pub(super) fn passed(&mut self, n: Option<Node<'_>>) -> Vec<String> {
        let (mut all, tail) = self.args(n, "l@");
        all.extend(tail);
        all
    }

    /// `(a, b) { … }`, over several lines where the Java was.
    fn arg_text(&mut self, n: Option<Node<'_>>, label: &str) -> String {
        let (args, tail) = self.args(n, label);
        let broken = n.is_some_and(|n| {
            let all = kids(n);
            all.len() > 1
                && all
                    .windows(2)
                    .any(|w| w[0].end_position().row != w[1].start_position().row)
        });
        let list = if broken && !args.is_empty() {
            format!("(\n{}\n)", super::deeper(&args.join(",\n")))
        } else {
            format!("({})", args.join(", "))
        };
        match tail {
            Some(l) if args.is_empty() => format!(" {l}"),
            Some(l) => format!("{list} {l}"),
            None => list,
        }
    }

    fn call(&mut self, n: Node<'_>) -> String {
        let name = self.name(n);
        let object = field(n, "object");
        let args = field(n, "arguments");
        let given = args.map(kids).unwrap_or_default();
        let ty = object.map(|o| self.type_of(o)).unwrap_or_default();
        let known = |list: &[&str]| list.contains(&ty.as_str());
        let raw = object.map_or("", |o| self.t(o));
        // `a().b()` over several lines stays so.
        let wrapped = object.is_some_and(|o| {
            field(n, "name").is_some_and(|m| m.start_position().row > o.end_position().row)
        });
        let dot = if wrapped { "\n    ." } else { "." };

        // Names that Kotlin has other words for.
        match (raw, name, given.len()) {
            ("System.out", "println" | "print", _) => {
                let a = self.arg_text(args, name);
                return format!("{name}{a}");
            }
            ("String", "valueOf", 1)
            | ("Integer" | "Long" | "Double" | "Boolean", "toString", 1) => {
                return format!("{}.toString()", self.atom(given[0]));
            }
            ("Integer", "parseInt", 1) => return format!("{}.toInt()", self.receiver(given[0])),
            ("Long", "parseLong", 1) => return format!("{}.toLong()", self.receiver(given[0])),
            ("Double", "parseDouble", 1) => {
                return format!("{}.toDouble()", self.receiver(given[0]));
            }
            ("Boolean", "parseBoolean", 1) => {
                return format!("{}.toBoolean()", self.atom(given[0]));
            }
            ("String", "format", _) => {
                let a = self.arg_text(args, name);
                return format!("String.format{a}");
            }
            ("String" | "Long" | "Double" | "Float" | "Short" | "Byte" | "Boolean", _, _)
                if self.var(raw).is_none() =>
            {
                let a = self.arg_text(args, name);
                return format!("java.lang.{raw}.{name}{a}");
            }
            ("List" | "Set", "of", _) if !self.changes => {
                let a = self.arg_text(args, name);
                return format!("{}Of{a}", raw.to_lowercase());
            }
            ("Map", "of", count) if !self.changes && count % 2 == 0 => {
                let all: Vec<String> = given
                    .chunks(2)
                    .map(|p| format!("{} to {}", self.side(p[0]), self.side(p[1])))
                    .collect();
                let broken = given
                    .first()
                    .zip(given.last())
                    .is_some_and(|(a, b)| a.start_position().row != b.start_position().row);
                return if broken {
                    format!("mapOf(\n{}\n)", super::deeper(&all.join(",\n")))
                } else {
                    format!("mapOf({})", all.join(", "))
                };
            }
            (
                "List" | "Set" | "Map" | "Map.Entry" | "Iterable" | "Iterator" | "Collection",
                _,
                _,
            ) if self.var(raw).is_none() => {
                let a = self.arg_text(args, name);
                return format!("java.util.{raw}.{name}{a}");
            }
            ("Arrays", "asList", 1) | ("Stream" | "Arrays", "of", 1)
                if self.type_of(given[0]).ends_with("[]")
                    || (name == "asList"
                        && self.type_of(given[0]).is_empty()
                        && !given[0].kind().ends_with("literal")) =>
            {
                return format!("{raw}.{name}(*{})", self.atom(given[0]));
            }
            ("Objects", "equals", 2) => {
                return format!("{} == {}", self.side(given[0]), self.side(given[1]));
            }
            _ => {}
        }
        let this = object.is_none_or(|o| o.kind() == "this");
        if let Some(o) = object
            && o.kind() != "super"
        {
            match (name, given.len()) {
                ("equals", 1) => {
                    let (a, b) = (self.atom(o), self.side(given[0]));
                    return format!("{a} == {b}");
                }
                ("length", 0) if !known(&["File", "RandomAccessFile"]) => {
                    return format!("{}{dot}length", self.receiver(o));
                }
                ("size", 0) if ty.is_empty() || known(COLLECTIONS) => {
                    return format!("{}{dot}size", self.receiver(o));
                }
                ("keySet", 0) => return format!("{}{dot}keys", self.receiver(o)),
                ("entrySet", 0) => return format!("{}{dot}entries", self.receiver(o)),
                ("values", 0)
                    if o.kind() != "identifier"
                        || known(COLLECTIONS)
                        || !raw.starts_with(char::is_uppercase) =>
                {
                    return format!("{}{dot}values", self.receiver(o));
                }
                ("getKey", 0) => return format!("{}{dot}key", self.receiver(o)),
                ("getValue", 0) => return format!("{}{dot}value", self.receiver(o)),
                ("getMessage", 0) => return format!("{}{dot}message", self.receiver(o)),
                ("getCause", 0) => return format!("{}{dot}cause", self.receiver(o)),
                ("getStackTrace", 0) => return format!("{}{dot}stackTrace", self.receiver(o)),
                ("getClass", 0) => return format!("{}{dot}javaClass", self.receiver(o)),
                ("ordinal", 0) => return format!("{}{dot}ordinal", self.receiver(o)),
                // Of an enum, a record or an annotation; not of a class here that has such a method.
                ("name", 0)
                    if self.enums.contains_key(&ty)
                        || !self.kept.contains(&("name".to_owned(), 0)) =>
                {
                    return format!("{}{dot}name", self.receiver(o));
                }
                ("toArray", 0 | 1)
                    if given
                        .first()
                        .is_none_or(|a| a.kind() == "array_creation_expression") =>
                {
                    return format!("{}{dot}toTypedArray()", self.receiver(o));
                }
                ("build", 0) if self.t(o).starts_with("ResponseEntity.") => {
                    let of = match self.leaves.first() {
                        Some(Leaves::Method(t)) => t
                            .split_once("ResponseEntity<")
                            .map_or("", |x| x.1.trim_end_matches('?')),
                        _ => "",
                    };
                    let of = of
                        .strip_suffix('>')
                        .filter(|x| !x.is_empty() && *x != "*")
                        .unwrap_or("Any")
                        .to_owned();
                    return format!("{}{dot}build<{of}>()", self.receiver(o));
                }
                ("toLowerCase", _) if ty != "Character" => {
                    let a = self.arg_text(args, name);
                    return format!("{}{dot}lowercase{a}", self.receiver(o));
                }
                ("toUpperCase", _) if ty != "Character" => {
                    let a = self.arg_text(args, name);
                    return format!("{}{dot}uppercase{a}", self.receiver(o));
                }
                ("sort", 1)
                    if ty != "Arrays"
                        && ty != "Collections"
                        && o.kind() != "type_identifier"
                        && !raw.starts_with(char::is_uppercase) =>
                {
                    let a = self.arg_text(args, name);
                    return format!("{}{dot}sortWith{a}", self.receiver(o));
                }
                ("strip", 0) => return format!("{}{dot}trim()", self.receiver(o)),
                ("stripLeading", 0) => return format!("{}{dot}trimStart()", self.receiver(o)),
                ("stripTrailing", 0) => return format!("{}{dot}trimEnd()", self.receiver(o)),
                ("formatted", _) => {
                    let a = self.arg_text(args, name);
                    return format!("{}{dot}format{a}", self.receiver(o));
                }
                ("lines", 0) if ty == "String" => {
                    return format!("{}{dot}lines().stream()", self.receiver(o));
                }
                ("concat", 1) if ty == "String" => {
                    return format!("{} + {}", self.receiver(o), self.side(given[0]));
                }
                ("charAt", 1) => return format!("{}[{}]", self.receiver(o), self.expr(given[0])),
                ("getBytes", _) => {
                    let a = self.arg_text(args, name);
                    return format!("{}{dot}toByteArray{a}", self.receiver(o));
                }
                ("equalsIgnoreCase", 1) => {
                    return format!(
                        "{}{dot}equals({}, ignoreCase = true)",
                        self.atom(o),
                        self.expr(given[0])
                    );
                }
                ("compareToIgnoreCase", 1) => {
                    return format!(
                        "{}{dot}compareTo({}, ignoreCase = true)",
                        self.receiver(o),
                        self.expr(given[0])
                    );
                }
                ("replaceAll", 2) => {
                    let (a, b) = (self.atom(given[0]), self.expr(given[1]));
                    return format!("{}{dot}replace({a}.toRegex(), {b})", self.receiver(o));
                }
                ("replaceFirst", 2) => {
                    let (a, b) = (self.atom(given[0]), self.expr(given[1]));
                    return format!("{}{dot}replaceFirst({a}.toRegex(), {b})", self.receiver(o));
                }
                ("matches", 1)
                    if ty == "String"
                        || (given[0].kind() == "string_literal" && !raw.contains("assertThat")) =>
                {
                    return format!(
                        "{}{dot}matches({}.toRegex())",
                        self.receiver(o),
                        self.atom(given[0])
                    );
                }
                ("split", 1) if ty == "String" || given[0].kind() == "string_literal" => {
                    let a = self.atom(given[0]);
                    return format!(
                        "{}{dot}split({a}.toRegex()).dropLastWhile {{ it.isEmpty() }}.toTypedArray()",
                        self.receiver(o)
                    );
                }
                (
                    "intValue" | "longValue" | "doubleValue" | "floatValue" | "shortValue"
                    | "byteValue",
                    0,
                ) => {
                    let to = primitive(name.trim_end_matches("Value")).unwrap_or_default();
                    return format!("{}{dot}to{to}()", self.receiver(o));
                }
                ("booleanValue" | "charValue", 0) => return self.receiver(o),
                ("remove", 1)
                    if known(&["List", "ArrayList", "LinkedList"])
                        && self.type_of(given[0]) == "int" =>
                {
                    return format!("{}{dot}removeAt({})", self.receiver(o), self.expr(given[0]));
                }
                _ => {}
            }
        }
        if this {
            match (name, given.len()) {
                ("getClass", 0) => return "javaClass".to_owned(),
                ("name" | "ordinal", 0)
                    if self
                        .classes
                        .last()
                        .is_some_and(|c| self.enums.contains_key(c)) =>
                {
                    return name.to_owned();
                }
                _ => {}
            }
        }
        if given.is_empty()
            && let Some(p) = self.getters.get(name).cloned()
        {
            return match object {
                Some(o) => format!("{}{dot}{}", self.receiver(o), word(&p)),
                None => word(&p),
            };
        }
        if let ([v], Some(p)) = (given.as_slice(), self.setters.get(name).cloned()) {
            let v = self.expr(*v);
            return match object {
                Some(o) => format!("{}{dot}{} = {v}", self.receiver(o), word(&p)),
                None if self.var(&p).is_some_and(|v| v.now.is_none() && !v.bang) => {
                    format!("this.{} = {v}", word(&p))
                }
                None => format!("this.{} = {v}", word(&p)),
            };
        }
        let types = field(n, "type_arguments")
            .map(|t| self.type_args(t))
            .unwrap_or_default();
        let a = self.arg_text(args, name);
        match object {
            None => format!("{}{types}{a}", word(name)),
            Some(o) if o.kind() == "super" => {
                // `Outer.super.run()`
                let whole = self.t(n);
                match whole.split_once(".super.") {
                    Some((of, _)) if !of.contains('(') => {
                        format!("super<{of}>.{}{types}{a}", word(name))
                    }
                    _ => format!("super.{}{types}{a}", word(name)),
                }
            }
            Some(o) => format!("{}{dot}{}{types}{a}", self.receiver(o), word(name)),
        }
    }

    fn type_args(&self, n: Node<'_>) -> String {
        let all: Vec<String> = kids(n).into_iter().map(|t| self.ty(t)).collect();
        if all.is_empty() {
            String::new()
        } else {
            format!("<{}>", all.join(", "))
        }
    }

    fn creation(&mut self, n: Node<'_>) -> String {
        let Some(ty) = field(n, "type") else {
            return self.t(n).to_owned();
        };
        let args = field(n, "arguments");
        let simple = self.simple(ty);
        let diamond = kid(ty, "type_arguments").is_some_and(|a| kids(a).is_empty());
        let outer = kids(n).into_iter().find(|k| {
            *k != ty
                && !matches!(
                    k.kind(),
                    "argument_list"
                        | "class_body"
                        | "annotation"
                        | "marker_annotation"
                        | "type_arguments"
                )
        });
        let name = match ty.kind() {
            "generic_type" if diamond => kids(ty)
                .first()
                .map(|b| word(self.t(*b)))
                .unwrap_or_default(),
            "generic_type" => self.ty(ty),
            _ if simple == "Object" => "Any".to_owned(),
            _ if simple == "String" && args.is_some_and(|a| kids(a).is_empty()) => {
                return "\"\"".to_owned();
            }
            _ => self.t(ty).to_owned(),
        };
        if let Some(body) = kid(n, "class_body") {
            let none = args.is_none_or(|a| kids(a).is_empty());
            let interface = none
                && (self.interfaces.contains(&simple)
                    || JAVA_INTERFACES.contains(&simple.as_str())
                    || ["Listener", "Callback", "Handler"]
                        .iter()
                        .any(|e| simple.ends_with(e)));
            let known = interface || !none || self.extended.contains(&simple);
            if !known {
                self.note(
                    n,
                    format!("if `{simple}` is an interface, drop the `()` after it"),
                );
            }
            let a = if interface {
                String::new()
            } else {
                self.arg_text(args, &simple)
            };
            let types = if diamond {
                format!("{}{}", name, "<Any>")
            } else {
                self.ty(ty)
            };
            if diamond {
                self.note(n, format!("write the type argument of `{simple}`"));
            }
            let inside = self.anonymous(body);
            return format!("object : {types}{a} {}", braces(&inside));
        }
        let a = self.arg_text(args, &simple);
        match outer {
            Some(o) => format!("{}.{name}{a}", self.receiver(o)),
            None => format!("{name}{a}"),
        }
    }

    fn array(&mut self, n: Node<'_>) -> String {
        let Some(ty) = field(n, "type") else {
            return self.t(n).to_owned();
        };
        let basic = primitive(self.t(ty));
        let name = self.ty(ty);
        if let Some(v) = field(n, "value") {
            let dims = field(n, "dimensions").map_or(1, |d| self.t(d).matches('[').count());
            return self.array_values(v, basic, dims, &name);
        }
        let mut w = n.walk();
        let sizes: Vec<Node<'_>> = n
            .children_by_field_name("dimensions", &mut w)
            .filter(|d| d.kind() == "dimensions_expr")
            .collect();
        let open = kids(n).iter().any(|k| k.kind() == "dimensions");
        let sizes: Vec<String> = sizes
            .into_iter()
            .filter_map(|d| kids(d).last().copied())
            .map(|d| self.expr(d))
            .collect();
        let mut sizes = sizes.into_iter().rev();
        let last = sizes.next().unwrap_or_default();
        let mut out = match basic {
            Some(b) if !open => format!("{b}Array({last})"),
            Some(b) => format!("arrayOfNulls<{b}Array>({last})"),
            None if open => format!("arrayOfNulls<Array<{name}>>({last})"),
            None if last == "0" => format!("arrayOf<{name}>()"),
            None => format!("arrayOfNulls<{name}>({last})"),
        };
        for s in sizes {
            out = format!("Array({s}) {{ {out} }}");
        }
        out
    }

    /// `{1, 2}` of a Java array.
    pub(super) fn array_values(
        &mut self,
        v: Node<'_>,
        basic: Option<&str>,
        dims: usize,
        of: &str,
    ) -> String {
        let java = match basic {
            Some("Double") => "double",
            Some("Float") => "float",
            _ => "",
        };
        let all: Vec<String> = kids(v)
            .into_iter()
            .map(|k| {
                if k.kind() == "array_initializer" {
                    self.array_values(k, basic, dims.saturating_sub(1), of)
                } else {
                    self.fit(k, java)
                }
            })
            .collect();
        let made = match basic {
            Some(b) if dims < 2 => format!("{}ArrayOf", b.to_lowercase()),
            None if all.is_empty() && dims < 2 => format!("arrayOf<{of}>"),
            _ => "arrayOf".to_owned(),
        };
        let broken = v.start_position().row != v.end_position().row && all.len() > 1;
        if broken {
            format!("{made}(\n{}\n)", super::deeper(&all.join(",\n")))
        } else {
            format!("{made}({})", all.join(", "))
        }
    }

    /// One side of a sum or a comparison: a `char` is a number there.
    fn counted_side(&mut self, n: Node<'_>, other: Node<'_>, op: &str) -> String {
        let own = self.type_of(n);
        if matches!(own.as_str(), "byte" | "short") && infix(op).is_some() {
            return format!("{}.toInt()", self.atom(n));
        }
        if own != "char" {
            return self.side(n);
        }
        let with = self.type_of(other);
        let number = match op {
            "+" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>" => true,
            "-" | "<" | ">" | "<=" | ">=" => with != "char",
            _ => false,
        };
        if number {
            format!("{}.code", self.atom(n))
        } else {
            self.side(n)
        }
    }

    fn binary(&mut self, n: Node<'_>) -> String {
        let (Some(l), Some(r)) = (field(n, "left"), field(n, "right")) else {
            return self.t(n).to_owned();
        };
        let op = field(n, "operator").map_or("", |o| self.t(o));
        if op == "+" && self.has_string(n) {
            return self.concat(n);
        }
        let (mut a, mut b) = if matches!(op, "&&" | "||") {
            [l, r]
                .map(|k| {
                    if k.kind() == "instanceof_expression" {
                        self.expr(k)
                    } else {
                        self.side(k)
                    }
                })
                .into()
        } else {
            (self.counted_side(l, r, op), self.counted_side(r, l, op))
        };
        let shown = infix(op).map_or_else(|| op.to_owned(), str::to_owned);
        if infix(op).is_some() {
            // Kotlin's words bind looser than its signs, and all the same.
            for (s, k) in [(&mut a, l), (&mut b, r)] {
                if k.kind() == "binary_expression" && !s.starts_with('(') {
                    *s = format!("({s})");
                }
            }
        }
        let mut shown = shown;
        if matches!(op, "==" | "!=") {
            if l.kind() == "this" || r.kind() == "this" {
                shown.push('=');
            }
            // A number is only ever equal to one of its own kind.
            for (s, k, other) in [(&mut a, l, r), (&mut b, r, l)] {
                if k.kind() == "decimal_integer_literal" {
                    match self.type_of(other).as_str() {
                        "long" | "Long" if !s.ends_with('L') => s.push('L'),
                        "double" | "Double" => s.push_str(".0"),
                        "float" | "Float" => s.push('f'),
                        "char" => *s = format!("{s}.toChar()"),
                        _ => {}
                    }
                }
            }
        }
        let broken = l.end_position().row != r.start_position().row;
        if broken {
            format!("{a} {shown}\n    {b}")
        } else {
            format!("{a} {shown} {b}")
        }
    }

    /// Whether `+` joins texts here.
    fn has_string(&self, n: Node<'_>) -> bool {
        if n.kind() == "binary_expression" && field(n, "operator").is_some_and(|o| self.t(o) == "+")
        {
            return ["left", "right"]
                .iter()
                .any(|f| field(n, f).is_some_and(|k| self.has_string(k)));
        }
        self.type_of(n) == "String"
    }

    fn concat(&mut self, n: Node<'_>) -> String {
        // The parts, left to right; numbers before the first text are added up first.
        let mut parts = vec![n];
        while let Some(first) = parts.first().copied()
            && first.kind() == "binary_expression"
            && self.has_string(first)
            && field(first, "operator").is_some_and(|o| self.t(o) == "+")
            && let (Some(l), Some(r)) = (field(first, "left"), field(first, "right"))
        {
            parts.splice(..1, [l, r]);
        }
        let broken = parts
            .windows(2)
            .any(|w| w[0].end_position().row != w[1].start_position().row);
        let block = parts.iter().any(|p| self.t(*p).starts_with("\"\"\""));
        if broken || block {
            let mut out = String::new();
            for (i, p) in parts.iter().enumerate() {
                let mut s = self.side(*p);
                if i == 0 && self.type_of(*p) != "String" {
                    s = format!("\"${{{s}}}\"");
                }
                if i > 0 {
                    let new = parts[i - 1].end_position().row != p.start_position().row;
                    out.push_str(if new { " +\n    " } else { " + " });
                }
                out.push_str(&s);
            }
            return out;
        }
        let mut out = String::from("\"");
        let mut open = false;
        for p in parts {
            if p.kind() == "string_literal" {
                let s = self.string(p);
                let s = s.get(1..s.len().saturating_sub(1)).unwrap_or_default();
                if open && s.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                    // `$name` would go on into the text.
                    let at = out.rfind('$').unwrap_or(0);
                    out = format!("{}${{{}}}", &out[..at], &out[at + 1..]);
                }
                out.push_str(s);
                open = false;
                continue;
            }
            let s = self.expr(p);
            let plain =
                p.kind() == "identifier" && s.chars().all(|c| c.is_alphanumeric() || c == '_');
            if open {
                open = false;
            }
            if plain {
                out.push('$');
                out.push_str(&s);
                open = true;
            } else {
                out.push_str("${");
                out.push_str(&bare_condition(&s));
                out.push('}');
            }
        }
        out.push('"');
        out
    }

    fn string(&mut self, n: Node<'_>) -> String {
        let t = self.t(n);
        let Some(inner) = t
            .strip_prefix("\"\"\"")
            .and_then(|x| x.strip_suffix("\"\"\""))
        else {
            return format!(
                "\"{}\"",
                escapes(t.get(1..t.len().saturating_sub(1)).unwrap_or_default())
            );
        };
        let inner = inner.split_once('\n').map_or("", |x| x.1);
        let lines: Vec<&str> = inner
            .split('\n')
            .map(|l| l.trim_end_matches('\r'))
            .collect();
        let last = lines.len().saturating_sub(1);
        let by = lines
            .iter()
            .enumerate()
            .filter(|(i, l)| !l.trim().is_empty() || *i == last)
            .map(|(_, l)| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0);
        let lines: Vec<&str> = lines
            .iter()
            .map(|l| l.get(by..).unwrap_or_default().trim_end())
            .collect();
        if inner.contains('\\') || self.annotation {
            let one = lines.join("\\n").replace("\\\\n", "");
            let mut out = String::new();
            let mut back = false;
            for c in one.chars() {
                if c == '"' && !back {
                    out.push('\\');
                }
                back = c == '\\' && !back;
                out.push(c);
            }
            return format!("\"{}\"", escapes(&out));
        }
        let body = lines.join("\n").replace('$', "${'$'}");
        // `trimIndent` drops one last empty line: a text that ends with a line end keeps its own.
        format!("\"\"\"\n{body}{}\"\"\".trimIndent()", "\n")
    }

    fn cast(&mut self, n: Node<'_>) -> String {
        let (Some(ty), Some(v)) = (field(n, "type"), field(n, "value")) else {
            return self.t(n).to_owned();
        };
        if v.kind() == "lambda_expression" {
            let (name, simple) = (self.ty(ty), self.simple(ty));
            return format!("{name} {}", self.lambda(v, &simple, false));
        }
        if let Some(p) = primitive(self.t(ty)) {
            let from = self.type_of(v);
            let s = self.atom(v);
            let boxed = matches!(from.as_str(), "Object" | "T");
            return match p {
                _ if boxed => format!("{s} as {p}"),
                "Boolean" => format!("{s} as Boolean"),
                "Int" if from == "char" => format!("{s}.code"),
                "Char" if from != "int" && !from.is_empty() => format!("{s}.toInt().toChar()"),
                _ => format!("{s}.to{p}()"),
            };
        }
        let may = if gives_null(v) { "?" } else { "" };
        format!("{} as {}{may}", self.side(v), self.ty(ty))
    }

    fn instance(&mut self, n: Node<'_>) -> String {
        let l = field(n, "left").map(|l| self.side(l)).unwrap_or_default();
        if let Some(p) = field(n, "pattern") {
            self.note(
                n,
                "take the record's parts by name: Kotlin has no patterns for them here",
            );
            let ty = kids(p)
                .first()
                .map(|t| self.named(self.t(*t)))
                .unwrap_or_default();
            return format!("{l} is {ty}");
        }
        let Some(r) = field(n, "right") else { return l };
        let ty = self.ty(r);
        if let Some(name) = field(n, "name") {
            // Kotlin knows the type after the check, so the name stands for the value.
            let plain = l
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '`');
            let field = self.var(&l).is_some_and(|v| v.bang);
            let now = if plain && !field {
                l.clone()
            } else {
                format!("({l} as {ty})")
            };
            let java = self.simple(r);
            self.declare(
                self.t(name),
                Var {
                    ty: java,
                    kotlin: ty.clone(),
                    bang: false,
                    now: Some(now),
                },
            );
        }
        format!("{l} is {ty}")
    }

    /// `label` is what `return@` names: the function it is given to, or `l@` of its own.
    pub(super) fn lambda(&mut self, n: Node<'_>, label: &str, own: bool) -> String {
        self.scopes.push(std::collections::HashMap::new());
        let mut names = Vec::new();
        if let Some(p) = field(n, "parameters") {
            match p.kind() {
                "identifier" => names.push((self.t(p).to_owned(), None)),
                "inferred_parameters" => {
                    names.extend(kids(p).into_iter().map(|k| (self.t(k).to_owned(), None)))
                }
                _ => names.extend(kids(p).into_iter().map(|k| {
                    (
                        self.name(k).to_owned(),
                        field(k, "type").filter(|t| self.t(*t) != "var"),
                    )
                })),
            }
        }
        let mut shown = Vec::new();
        for (name, ty) in names {
            let java = ty.map(|t| self.simple(t)).unwrap_or_default();
            self.declare(
                &name,
                Var {
                    ty: java,
                    ..Var::default()
                },
            );
            shown.push(match ty {
                Some(t) => format!("{}: {}", word(&name), self.ty(t)),
                None => word(&name),
            });
        }
        let head = if shown.is_empty() {
            String::new()
        } else {
            format!(" {} ->", shown.join(", "))
        };
        let body = field(n, "body");
        let label = label.trim_end_matches('@');
        let around = std::mem::take(&mut self.around);
        self.leaves.push(Leaves::Lambda(label.to_owned()));
        let out = match body {
            Some(b) if b.kind() == "block" => {
                let inside = self.lambda_block(b);
                if inside.is_empty() {
                    format!("{{{head} }}")
                } else if !inside.contains('\n') && b.start_position().row == b.end_position().row {
                    format!("{{{head} {inside} }}")
                } else {
                    format!("{{{head}\n{}\n}}", super::deeper(&inside))
                }
            }
            Some(b) => {
                let s = self.effect(b);
                format!("{{{head} {s} }}")
            }
            None => String::new(),
        };
        self.leaves.pop();
        self.around = around;
        self.scopes.pop();
        if own && out.contains(&format!("return@{label}")) {
            format!("{label}@{out}")
        } else {
            out
        }
    }

    /// Statements of a lambda: its last `return x` is just `x`.
    fn lambda_block(&mut self, b: Node<'_>) -> String {
        let all = Self::all(b);
        let last = all.iter().rfind(|k| !super::is_comment(**k)).copied();
        self.list(&all, |c, k| {
            if Some(k) == last && k.kind() == "return_statement" {
                return Some(kids(k).first().map(|v| c.expr(*v)).unwrap_or_default());
            }
            c.statement(k)
        })
    }

    fn reference(&mut self, n: Node<'_>) -> String {
        let t = self.t(n);
        let Some((_, name)) = t.rsplit_once("::") else {
            return t.to_owned();
        };
        let name = name.trim();
        let Some(of) = kids(n).first().copied() else {
            return t.to_owned();
        };
        let raw = self.t(of);
        if name == "new" {
            if of.kind() == "array_type" {
                let element = field(of, "element").map(|e| self.ty(e)).unwrap_or_default();
                return format!("{{ arrayOfNulls<{element}>(it) }}");
            }
            let base = kids(of)
                .first()
                .filter(|_| of.kind() == "generic_type")
                .map_or(raw, |b| self.t(*b));
            // `ArrayList::new` has several constructors: a call says which.
            return if base.starts_with("ArrayList")
                || base.starts_with("Hash")
                || base.starts_with("Linked")
                || base.starts_with("Tree")
            {
                format!("{{ {base}() }}")
            } else {
                format!("::{base}")
            };
        }
        if raw == "System.out" {
            return format!("{{ {name}(it) }}");
        }
        if raw == "String" && name == "valueOf" {
            return "{ it.toString() }".to_owned();
        }
        if name == "name"
            && raw != "this"
            && !self.kept.contains(&("name".to_owned(), 0))
            && self.var(raw).is_none()
        {
            return "{ it.name }".to_owned();
        }
        if raw == "ResponseEntity" || (raw == "Optional" && matches!(name, "of" | "ofNullable")) {
            return format!("{{ {raw}.{name}(it) }}");
        }
        if raw.ends_with("Optional") {
            return format!("{{ it.{name}() }}");
        }
        let property = self.getters.get(name).cloned();
        let mapped = match (raw, name) {
            ("Map.Entry" | "Entry", "getKey") => return "{ it.key }".to_owned(),
            ("Map.Entry" | "Entry", "getValue") => return "{ it.value }".to_owned(),
            ("String", "length") => return "{ it.length }".to_owned(),
            ("String", "toLowerCase") => return "{ it.lowercase() }".to_owned(),
            ("String", "toUpperCase") => return "{ it.uppercase() }".to_owned(),
            ("Integer", "intValue") => return "{ it.toInt() }".to_owned(),
            ("Integer", "parseInt" | "valueOf") => return "{ it.toInt() }".to_owned(),
            ("Long", "parseLong" | "valueOf") => return "{ it.toLong() }".to_owned(),
            ("List" | "Set", "of") => return format!("{{ {}Of(it) }}", raw.to_lowercase()),
            ("List" | "Collection" | "Set", "size") => return "{ it.size }".to_owned(),
            ("List" | "Collection" | "Set", "stream") => return "{ it.stream() }".to_owned(),
            _ => property.unwrap_or_else(|| name.to_owned()),
        };
        let of = match of.kind() {
            "this" | "super" => raw.to_owned(),
            "identifier" => self
                .var(raw)
                .map_or_else(|| self.bare(raw), |_| self.identifier(raw)),
            k if k.ends_with("type") || k.ends_with("type_identifier") => self.bare(raw),
            _ => self.atom(of),
        };
        format!("{of}::{}", word(&mapped))
    }
}

/// Java's signs that are words in Kotlin.
pub(super) fn infix(op: &str) -> Option<&'static str> {
    Some(match op {
        "&" => "and",
        "|" => "or",
        "^" => "xor",
        "<<" => "shl",
        ">>" => "shr",
        ">>>" => "ushr",
        _ => return None,
    })
}

/// A condition without brackets of its own around all of it.
pub(super) fn bare_condition(s: &str) -> String {
    let Some(inner) = s.strip_prefix('(').and_then(|x| x.strip_suffix(')')) else {
        return s.to_owned();
    };
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return s.to_owned();
        }
    }
    inner.to_owned()
}

fn decimal(t: &str) -> String {
    let t = t.trim_end_matches(['d', 'D']);
    let float = t.ends_with(['f', 'F']);
    let body = t.trim_end_matches(['f', 'F']);
    let mut s = if body.starts_with('.') {
        format!("0{body}")
    } else {
        body.to_owned()
    };
    if s.ends_with('.') {
        s.push('0');
    }
    if !float && !s.contains(['.', 'e', 'E']) {
        s.push_str(".0");
    }
    if float { format!("{s}f") } else { s }
}

fn character(t: &str) -> String {
    format!(
        "'{}'",
        escapes(t.get(1..t.len().saturating_sub(1)).unwrap_or_default())
    )
}

/// The inside of a text: `$` means something in Kotlin, and some escapes nothing.
fn escapes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' {
            out.push_str("\\$");
            continue;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('f') => out.push_str("\\u000C"),
            Some('s') => out.push(' '),
            Some('u') => {
                while chars.next_if_eq(&'u').is_some() {}
                out.push_str("\\u");
            }
            Some(d @ '0'..='7') => {
                let mut v = d.to_digit(8).unwrap_or(0);
                let most = if d <= '3' { 2 } else { 1 };
                for _ in 0..most {
                    if let Some(n) = chars.peek().and_then(|c| c.to_digit(8)) {
                        v = v * 8 + n;
                        chars.next();
                    }
                }
                out.push_str(&format!("\\u{v:04X}"));
            }
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn first_words(t: &str) -> String {
    t.lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(40)
        .collect()
}
