//! Java written as Kotlin (`code.to_kotlin`, ADR-0056).
//!
//! It works on the syntax tree alone: what a file does not say itself (whether
//! a value may be null, what another class declares) is guessed the safe way
//! and noted with its line, so the person knows where to look. Comments and
//! empty lines stay.

mod decl;
mod expr;
mod names;
mod stmt;

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Parser};

/// Something to look at after converting, on a line of the new text from 0.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Note {
    /// The line in the Java text, from 0.
    pub line: usize,
    /// What to look at.
    pub message: String,
}

/// A converted file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    /// The Kotlin.
    pub text: String,
    /// What could not be known.
    pub notes: Vec<Note>,
    /// Constants after `case` whose enum this file does not name, one list for
    /// each `switch`: with their enums, [`convert_with`] writes them in full.
    pub unknown: Vec<Vec<String>>,
}

/// The enum of some constants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumOf {
    /// The constants, as [`Converted::unknown`] lists them.
    pub names: Vec<String>,
    /// What to write before a constant: `Status`, `Order.Status`.
    pub show: String,
    /// The type to import for it.
    pub import: String,
}

/// A name in reach: a local, a parameter or a field.
#[derive(Debug, Clone, Default)]
struct Var {
    /// Its Java type's simple name; empty when unknown.
    ty: String,
    /// The Kotlin type as written, when there is one.
    kotlin: String,
    /// It may be null and the compiler cannot see when it is not.
    bang: bool,
    /// The name it has now, or the expression that stands for it.
    now: Option<String>,
}

/// A parameter of a method in the file.
#[derive(Debug, Clone, Default)]
struct Param {
    name: String,
    /// Its Java type's simple name.
    ty: String,
    /// Where its method starts.
    home: usize,
}

/// What `return` leaves.
#[derive(Debug, Clone)]
enum Leaves {
    /// A method; the Java type it gives.
    Method(String),
    /// A lambda, by its label.
    Lambda(String),
}

/// What `break` and `continue` mean here.
#[derive(Debug, Clone, PartialEq)]
enum Around {
    /// A loop; this is written before a `continue`, as Kotlin has no such `for`.
    Loop(String),
    /// A `when` inside `run`.
    Switch,
}

struct Conv<'a> {
    text: &'a str,
    notes: Vec<Note>,
    /// Comments that are written, by where they start.
    said: HashSet<usize>,
    /// Getters and setters that became properties: method name to property.
    getters: HashMap<String, String>,
    setters: HashMap<String, String>,
    scopes: Vec<HashMap<String, Var>>,
    leaves: Vec<Leaves>,
    around: Vec<Around>,
    /// Enums of this file with their constants.
    enums: HashMap<String, HashSet<String>>,
    interfaces: HashSet<String>,
    extended: HashSet<String>,
    /// Names that may be null, with the method that declares them (0: a field).
    nulls: HashSet<(usize, String)>,
    /// What each imported name is in full.
    imports: HashMap<String, String>,
    /// The Java type of every name here, whoever declares it.
    types: HashMap<String, String>,
    /// Names that get a value inside an expression, where Kotlin loses sight of them.
    inline: HashSet<(usize, String)>,
    /// Enums of constants that other files declare.
    known: Vec<EnumOf>,
    unknown: Vec<Vec<String>>,
    /// Imports the Kotlin needs and the Java did not.
    more_imports: Vec<String>,
    /// Methods that may give null.
    nullable: HashSet<String>,
    /// Methods and constructors here, by name and number of parameters.
    methods: HashMap<(String, usize), Vec<Vec<Param>>>,
    /// Those methods, by where they start.
    homes: HashMap<usize, Node<'a>>,
    /// Methods that stay methods, by name and number of parameters.
    kept: HashSet<(String, usize)>,
    /// Collections of this file are changed, so their types say so.
    changes: bool,
    /// The classes around, innermost last.
    classes: Vec<String>,
    /// In the arguments of an annotation.
    annotation: bool,
}

/// Java source as Kotlin.
///
/// # Errors
/// When the Java has syntax errors: a guess would lose code.
pub fn convert(text: &str) -> Result<Converted, String> {
    convert_with(text, &[])
}

/// The same, knowing the enums of constants from other files.
///
/// # Errors
/// As [`convert`].
pub fn convert_with(text: &str, known: &[EnumOf]) -> Result<Converted, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&mod_lang_java::spec().grammar)
        .map_err(|e| e.to_string())?;
    let tree = parser
        .parse(text, None)
        .ok_or_else(|| "the Java could not be read".to_owned())?;
    let root = tree.root_node();
    if root.has_error() {
        let line = first_error(root).map_or(0, |n| n.start_position().row) + 1;
        return Err(format!(
            "the Java has a syntax error on line {line}; fix it first"
        ));
    }
    let mut c = Conv::new(text);
    c.known = known.to_vec();
    c.survey(root);
    let mut out = c.file(root);
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    let text = format!("{}\n", out.trim());
    c.notes.sort_by_key(|n| n.line);
    c.notes.dedup();
    c.unknown.dedup();
    Ok(Converted {
        text,
        notes: c.notes,
        unknown: c.unknown,
    })
}

fn first_error(n: Node<'_>) -> Option<Node<'_>> {
    if n.is_error() || n.is_missing() {
        return Some(n);
    }
    let mut w = n.walk();
    n.children(&mut w).find_map(first_error)
}

fn is_comment(n: Node<'_>) -> bool {
    n.kind().ends_with("_comment")
}

/// Named children that are code.
fn kids(n: Node<'_>) -> Vec<Node<'_>> {
    let mut w = n.walk();
    n.named_children(&mut w)
        .filter(|k| !is_comment(*k))
        .collect()
}

fn kid<'t>(n: Node<'t>, kind: &str) -> Option<Node<'t>> {
    kids(n).into_iter().find(|k| k.kind() == kind)
}

fn field<'t>(n: Node<'t>, name: &str) -> Option<Node<'t>> {
    n.child_by_field_name(name)
}

/// Every node inside, itself included, until `f` says not to go deeper.
fn walk<'t>(n: Node<'t>, f: &mut impl FnMut(Node<'t>) -> bool) {
    if !f(n) {
        return;
    }
    let mut w = n.walk();
    for k in n.children(&mut w) {
        walk(k, f);
    }
}

/// Every line but empty ones one step in.
fn deeper(s: &str) -> String {
    s.lines()
        .map(|l| {
            if l.is_empty() {
                String::new()
            } else {
                format!("    {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `{ … }` with what is inside on lines of its own.
fn braces(inner: &str) -> String {
    if inner.trim().is_empty() {
        "{\n}".to_owned()
    } else {
        format!("{{\n{}\n}}", deeper(inner))
    }
}

/// Methods that change the collection they are called on.
const CHANGES: &[&str] = &[
    "add",
    "addAll",
    "put",
    "putAll",
    "putIfAbsent",
    "computeIfAbsent",
    "computeIfPresent",
    "compute",
    "merge",
    "remove",
    "removeAll",
    "removeIf",
    "retainAll",
    "clear",
    "set",
    "sort",
    "replaceAll",
];

impl<'a> Conv<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            notes: Vec::new(),
            said: HashSet::new(),
            getters: HashMap::new(),
            setters: HashMap::new(),
            scopes: vec![HashMap::new()],
            leaves: Vec::new(),
            around: Vec::new(),
            enums: HashMap::new(),
            interfaces: HashSet::new(),
            extended: HashSet::new(),
            nulls: HashSet::new(),
            imports: HashMap::new(),
            types: HashMap::new(),
            nullable: HashSet::new(),
            inline: HashSet::new(),
            known: Vec::new(),
            unknown: Vec::new(),
            more_imports: Vec::new(),
            methods: HashMap::new(),
            homes: HashMap::new(),
            kept: HashSet::new(),
            changes: false,
            classes: Vec::new(),
            annotation: false,
        }
    }

    fn t(&self, n: Node<'_>) -> &'a str {
        self.text.get(n.byte_range()).unwrap_or_default()
    }

    fn name(&self, n: Node<'_>) -> &'a str {
        field(n, "name").map_or("", |x| self.t(x))
    }

    fn note(&mut self, n: Node<'_>, message: impl Into<String>) {
        self.notes.push(Note {
            line: n.start_position().row,
            message: message.into(),
        });
    }

    fn var(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn declare(&mut self, name: &str, v: Var) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name.to_owned(), v);
        }
    }

    /// What can be known of the whole file before writing any of it.
    fn survey(&mut self, root: Node<'a>) {
        let mut changed = Vec::new();
        walk(root, &mut |n| {
            match n.kind() {
                "enum_declaration" => {
                    let all = field(n, "body").map(kids).unwrap_or_default();
                    let names = all
                        .into_iter()
                        .filter(|k| k.kind() == "enum_constant")
                        .map(|k| self.name(k).to_owned())
                        .collect();
                    self.enums.insert(self.name(n).to_owned(), names);
                }
                "interface_declaration" => {
                    self.interfaces.insert(self.name(n).to_owned());
                }
                "superclass" => {
                    if let Some(t) = kids(n).first() {
                        self.extended.insert(self.simple(*t));
                    }
                }
                "import_declaration" => {
                    if let Some(p) = kids(n).first().map(|p| self.t(*p)) {
                        let last = p.rsplit('.').next().unwrap_or_default();
                        self.imports.insert(last.to_owned(), p.to_owned());
                    }
                }
                "formal_parameter" | "enhanced_for_statement" | "resource" => {
                    let ty = field(n, "type").map(|t| self.simple(t)).unwrap_or_default();
                    self.types.insert(self.name(n).to_owned(), ty);
                }
                "variable_declarator" => {
                    let ty = n
                        .parent()
                        .and_then(|p| field(p, "type"))
                        .map(|t| self.simple(t));
                    self.types
                        .insert(self.name(n).to_owned(), ty.unwrap_or_default());
                }
                "method_invocation" if CHANGES.contains(&self.name(n)) => {
                    changed.extend(field(n, "object"))
                }
                "method_invocation" if self.name(n) == "iterator" => self.changes = true,
                _ => {}
            }
            true
        });
        const EITHER: &[&str] = &[
            "",
            "var",
            "List",
            "Set",
            "Map",
            "Collection",
            "Iterable",
            "Iterator",
            "ListIterator",
        ];
        self.changes |= changed.into_iter().any(|o| match o.kind() {
            "identifier" => self
                .types
                .get(self.t(o))
                .is_none_or(|t| EITHER.contains(&t.as_str())),
            "field_access" => {
                let name = field(o, "field").map_or("", |f| self.t(f));
                self.types
                    .get(name)
                    .is_none_or(|t| EITHER.contains(&t.as_str()))
            }
            "method_invocation" => {
                !matches!(self.name(o), "getInstance" | "now" | "valueOf" | "of")
            }
            _ => false,
        });
        self.nullness(root);
        self.properties(root);
    }

    /// Who may be null, by going over the file until nothing new turns up:
    /// a method that gives a name that may be null may give null itself.
    fn nullness(&mut self, root: Node<'a>) {
        walk(root, &mut |n| {
            if matches!(n.kind(), "record_declaration" | "class_declaration") {
                let all = self.made_from(n);
                self.methods
                    .entry((self.name(n).to_owned(), all.len()))
                    .or_default()
                    .push(all);
            }
            if matches!(n.kind(), "method_declaration" | "constructor_declaration") {
                let all: Vec<Param> = field(n, "parameters")
                    .map(kids)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| p.kind() == "formal_parameter")
                    .map(|p| Param {
                        name: self.name(p).to_owned(),
                        ty: field(p, "type").map(|t| self.simple(t)).unwrap_or_default(),
                        home: n.start_byte(),
                    })
                    .collect();
                let key = (self.name(n).to_owned(), all.len());
                self.methods.entry(key).or_default().push(all);
                self.homes.insert(n.start_byte(), n);
            }
            true
        });
        // What is said outright comes first, as it decides how the rest is read.
        walk(root, &mut |n| {
            if n.kind() == "binary_expression" {
                self.nulls_at(n);
            }
            true
        });
        for _ in 0..4 {
            let before = self.nulls.len() + self.nullable.len();
            walk(root, &mut |n| {
                self.nulls_at(n);
                true
            });
            if self.nulls.len() + self.nullable.len() == before {
                break;
            }
        }
    }

    fn nulls_at(&mut self, n: Node<'_>) {
        match n.kind() {
            "binary_expression" => {
                let equality =
                    field(n, "operator").is_some_and(|o| matches!(self.t(o), "==" | "!="));
                if let (true, Some(l), Some(r)) = (equality, field(n, "left"), field(n, "right")) {
                    for (a, b) in [(l, r), (r, l)] {
                        if b.kind() == "null_literal" {
                            self.may_be_null(a);
                        }
                    }
                }
            }
            "assignment_expression" => {
                let alone = n.parent().is_some_and(|p| {
                    matches!(
                        p.kind(),
                        "expression_statement" | "for_statement" | "lambda_expression"
                    )
                });
                if let Some(l) = field(n, "left").filter(|l| !alone && l.kind() == "identifier") {
                    self.inline
                        .insert((self.home(l, self.t(l)), self.t(l).to_owned()));
                }
                if let (Some(l), Some(r)) = (field(n, "left"), field(n, "right"))
                    && self.maybe(r)
                {
                    self.may_be_null(l);
                }
            }
            "variable_declarator" => {
                let Some(v) = field(n, "value") else { return };
                let name = self.name(n);
                let home = self.home(n, name);
                // What is checked may be null, so an interface here that gives it says so.
                if v.kind() == "method_invocation" && self.nulls.contains(&(home, name.to_owned()))
                {
                    let args = field(v, "arguments").map_or(0, |a| kids(a).len());
                    let to = self.name(v).to_owned();
                    let open = self.homes.values().any(|m| {
                        self.name(*m) == to
                            && field(*m, "body").is_none()
                            && field(*m, "parameters").is_some_and(|p| kids(p).len() == args)
                    });
                    if open {
                        self.nullable.insert(to);
                    }
                }
                // A value that is used at once is taken as there, as Java does.
                if gives_null(v) || (self.maybe(v) && (home == 0 || !self.used_at_once(n, name))) {
                    self.nulls.insert((home, name.to_owned()));
                }
            }
            "return_statement" => {
                if kids(n).first().is_some_and(|v| self.maybe(*v))
                    && let Some(m) = method_around(n)
                {
                    self.nullable.insert(self.name(m).to_owned());
                }
            }
            "method_invocation"
            | "object_creation_expression"
            | "explicit_constructor_invocation" => {
                let name = self.called(n);
                let args = field(n, "arguments").map(kids).unwrap_or_default();
                let found: Vec<(usize, String)> = self
                    .methods
                    .get(&(name, args.len()))
                    .into_iter()
                    .flatten()
                    .flat_map(|ps| ps.iter().zip(&args))
                    .filter(|(p, a)| {
                        names::primitive(&p.ty).is_none()
                            && (gives_null(**a) || (self.maybe(**a) && !self.used_in(p)))
                    })
                    .map(|(p, _)| (p.home, p.name.clone()))
                    .collect();
                self.nulls.extend(found);
            }
            _ => {}
        }
    }

    /// The method or class whose code a call runs.
    fn called(&self, call: Node<'_>) -> String {
        match call.kind() {
            "method_invocation" => self.name(call).to_owned(),
            "object_creation_expression" => field(call, "type")
                .map(|t| self.simple(t))
                .unwrap_or_default(),
            "explicit_constructor_invocation" => {
                let Some(c) = class_around(call) else {
                    return String::new();
                };
                if field(call, "constructor").is_some_and(|k| k.kind() == "super") {
                    let base = field(c, "superclass").and_then(|s| kids(s).first().copied());
                    base.map(|b| self.simple(b)).unwrap_or_default()
                } else {
                    self.name(c).to_owned()
                }
            }
            _ => String::new(),
        }
    }

    /// Whether an expression may be null, as far as the file says.
    fn maybe(&self, n: Node<'_>) -> bool {
        match n.kind() {
            "identifier" => self.null_name(n, self.t(n)),
            "field_access" if field(n, "object").is_some_and(|o| o.kind() == "this") => {
                field(n, "field").is_some_and(|f| self.nulls.contains(&(0, self.t(f).to_owned())))
            }
            "method_invocation" => {
                let Some(o) = field(n, "object").filter(|o| o.kind() != "this") else {
                    return self.nullable.contains(self.name(n));
                };
                let ty = self
                    .types
                    .get(self.t(o).trim_start_matches("this."))
                    .map_or("", String::as_str);
                match self.name(n) {
                    // Only a map is asked by a text.
                    "get" => {
                        let by = field(n, "arguments").map(kids).unwrap_or_default();
                        ty.ends_with("Map")
                            || (ty.is_empty() && by.len() == 1 && by[0].kind() == "string_literal")
                    }
                    "getMessage" | "getLocalizedMessage" | "getCause" => {
                        ty.is_empty()
                            || ["Exception", "Error", "Throwable"]
                                .iter()
                                .any(|e| ty.ends_with(e))
                    }
                    _ => false,
                }
            }
            "parenthesized_expression" => kids(n).first().is_some_and(|k| self.maybe(*k)),
            "ternary_expression" => ["consequence", "alternative"]
                .iter()
                .any(|f| field(n, f).is_some_and(|k| self.maybe(k))),
            _ => gives_null(n),
        }
    }

    fn null_name(&self, at: Node<'_>, name: &str) -> bool {
        self.nulls.contains(&(self.home(at, name), name.to_owned()))
    }

    /// The method that declares a name used at `n`, by where it starts; 0 for a field.
    fn home(&self, n: Node<'_>, name: &str) -> usize {
        let Some(m) = method_around(n) else { return 0 };
        let mut found = false;
        walk(m, &mut |k| {
            found |= matches!(
                k.kind(),
                "formal_parameter"
                    | "variable_declarator"
                    | "enhanced_for_statement"
                    | "resource"
                    | "instanceof_expression"
            ) && self.name(k) == name;
            !found
        });
        if found { m.start_byte() } else { 0 }
    }

    /// Whether a local is called on somewhere (`x.go()`) and never checked.
    fn used_at_once(&self, n: Node<'_>, name: &str) -> bool {
        let Some(m) = method_around(n) else {
            return false;
        };
        self.called_on(m, name)
    }

    /// The same for a parameter of a method in the file.
    fn used_in(&self, p: &Param) -> bool {
        let at = self.homes.get(&p.home).copied();
        at.is_some_and(|m| self.called_on(m, &p.name))
    }

    fn called_on(&self, m: Node<'_>, name: &str) -> bool {
        if self.nulls.contains(&(m.start_byte(), name.to_owned())) {
            return false;
        }
        let mut found = false;
        walk(m, &mut |k| {
            let on = match k.kind() {
                "method_invocation" | "field_access" => field(k, "object"),
                "enhanced_for_statement" => field(k, "value"),
                _ => None,
            };
            found |= on.is_some_and(|o| o.kind() == "identifier" && self.t(o) == name);
            !found
        });
        found
    }

    /// Getters and setters of every class here that become properties. A name
    /// that also stays a method somewhere stays one everywhere.
    fn properties(&mut self, root: Node<'_>) {
        let mut classes = Vec::new();
        walk(root, &mut |n| {
            if matches!(
                n.kind(),
                "class_declaration"
                    | "enum_declaration"
                    | "record_declaration"
                    | "interface_declaration"
            ) {
                classes.push(n);
            }
            true
        });
        for round in 0..2 {
            self.getters.clear();
            self.setters.clear();
            let mut gone = HashSet::new();
            for c in &classes {
                gone.extend(self.study_class(*c));
            }
            if round == 0 {
                walk(root, &mut |n| {
                    if n.kind() == "method_declaration" && !gone.contains(&n.start_byte()) {
                        let args = field(n, "parameters").map_or(0, |p| kids(p).len());
                        self.kept.insert((self.name(n).to_owned(), args));
                    }
                    true
                });
            }
        }
    }

    fn may_be_null(&mut self, n: Node<'_>) {
        if n.kind() == "parenthesized_expression" || n.kind() == "assignment_expression" {
            // `(line = in.readLine()) != null`
            if let Some(k) = field(n, "left").or_else(|| kids(n).first().copied()) {
                self.may_be_null(k);
            }
            return;
        }
        let (home, name) = match n.kind() {
            "identifier" => (self.home(n, self.t(n)), self.t(n)),
            "field_access" if field(n, "object").is_some_and(|o| o.kind() == "this") => {
                (0, field(n, "field").map_or("", |f| self.t(f)))
            }
            _ => return,
        };
        self.nulls.insert((home, name.to_owned()));
    }

    /// Writes nodes one under the other with their comments and empty lines.
    fn list<'t>(
        &mut self,
        nodes: &[Node<'t>],
        mut one: impl FnMut(&mut Self, Node<'t>) -> Option<String>,
    ) -> String {
        let mut out = String::new();
        let mut before: Option<Node<'t>> = None;
        for &n in nodes {
            let gap = before.map(|b| {
                self.text
                    .get(b.end_byte()..n.start_byte())
                    .unwrap_or_default()
            });
            let lines = gap.map_or(0, |g| g.matches('\n').count());
            before = Some(n);
            if is_comment(n) {
                if !self.said.insert(n.start_byte()) {
                    continue;
                }
                let c = self.comment(n);
                if lines == 0 && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                    out.push_str(&c);
                    continue;
                }
                start_line(&mut out, lines > 1);
                out.push_str(&c);
                continue;
            }
            let Some(s) = one(self, n) else { continue };
            // Comments in places Kotlin's text has none for go before it.
            let mut lost = Vec::new();
            walk(n, &mut |k| {
                if is_comment(k) && self.said.insert(k.start_byte()) {
                    lost.push(k);
                }
                true
            });
            start_line(&mut out, lines > 1);
            for c in lost {
                out.push_str(&self.comment(c));
                out.push('\n');
            }
            out.push_str(&s);
        }
        out
    }

    /// All children of a body, comments included, without its braces.
    fn all<'t>(n: Node<'t>) -> Vec<Node<'t>> {
        let mut w = n.walk();
        n.named_children(&mut w).collect()
    }

    fn comment(&self, n: Node<'_>) -> String {
        let t = self.t(n).trim_end();
        let mut lines = t.lines();
        let mut out = lines.next().unwrap_or_default().trim_end().to_owned();
        for l in lines {
            let l = l.trim();
            out.push('\n');
            if l.starts_with('*') {
                out.push(' ');
            }
            out.push_str(l);
        }
        // `/*` inside a comment opens another one in Kotlin.
        if t.starts_with("/*") && t.matches("/*").count() > 1 {
            out = format!("/*{}", out[2..].replace("/*", "/ *"));
        }
        out
    }
}

/// The method or constructor around a node; none in a field or an initializer.
fn method_around(n: Node<'_>) -> Option<Node<'_>> {
    let mut at = n;
    loop {
        if matches!(at.kind(), "method_declaration" | "constructor_declaration") {
            return Some(at);
        }
        if at.kind() == "class_body" {
            return None;
        }
        at = at.parent()?;
    }
}

fn class_around(n: Node<'_>) -> Option<Node<'_>> {
    let mut at = n.parent()?;
    while !matches!(
        at.kind(),
        "class_declaration" | "enum_declaration" | "record_declaration"
    ) {
        at = at.parent()?;
    }
    Some(at)
}

fn start_line(out: &mut String, blank: bool) {
    if !out.is_empty() {
        out.push('\n');
        if blank {
            out.push('\n');
        }
    }
}

/// `null`, also as one side of a condition.
fn gives_null(n: Node<'_>) -> bool {
    match n.kind() {
        "null_literal" => true,
        "parenthesized_expression" => kids(n).first().is_some_and(|k| gives_null(*k)),
        "ternary_expression" => ["consequence", "alternative"]
            .iter()
            .any(|f| field(n, f).is_some_and(gives_null)),
        _ => false,
    }
}
