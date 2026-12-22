//! Files, types and their members.

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::names::{primitive, word};
use super::{Conv, Leaves, Var, braces, deeper, field, gives_null, is_comment, kid, kids, walk};

/// Annotations by which something else gives a field its value.
const GIVEN: &[&str] = &[
    "Autowired",
    "Inject",
    "Resource",
    "PersistenceContext",
    "Mock",
    "Spy",
    "InjectMocks",
    "Captor",
    "MockBean",
    "SpyBean",
    "MockitoBean",
    "MockitoSpyBean",
    "LocalServerPort",
    "TempDir",
    "EJB",
];
const LOMBOK: &[&str] = &[
    "Data",
    "Value",
    "Getter",
    "Setter",
    "Builder",
    "SuperBuilder",
    "NoArgsConstructor",
    "AllArgsConstructor",
    "RequiredArgsConstructor",
    "ToString",
    "EqualsAndHashCode",
    "Slf4j",
    "Log4j2",
    "Log",
    "CommonsLog",
    "With",
    "UtilityClass",
    "SneakyThrows",
    "Accessors",
    "FieldDefaults",
    "Singular",
];

#[derive(Debug, Default)]
struct Mods<'t> {
    words: HashSet<&'t str>,
    annotations: Vec<Node<'t>>,
}

impl Mods<'_> {
    fn has(&self, w: &str) -> bool {
        self.words.contains(w)
    }
}

#[derive(Debug, Clone)]
struct Prop<'t> {
    decl: Node<'t>,
    name: String,
    ty: Node<'t>,
    init: Option<Node<'t>>,
    fixed: bool,
    shared: bool,
    private: bool,
    /// Others read it by a getter that is gone, and write it by a setter.
    read: bool,
    written: bool,
    boolean_getter: bool,
    /// It is a parameter of the first constructor, by this name.
    parameter: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Class<'t> {
    props: Vec<Prop<'t>>,
    /// Members that are written elsewhere, by where they start.
    gone: HashSet<usize>,
    /// The constructor that became part of the class line.
    primary: Option<usize>,
    /// Statements of it that became properties.
    stored: HashSet<usize>,
    open: bool,
    /// An enum with constants that write some methods anew.
    varied: bool,
    abstract_: bool,
    interface: bool,
    object: bool,
    /// An inner class: what is static in Java has no place of its own in Kotlin.
    inner: bool,
    has_base: bool,
    /// Its private members are read by the class around it.
    seen_outside: HashSet<String>,
    lombok: bool,
    test: bool,
}

impl<'a> Conv<'a> {
    pub(super) fn file(&mut self, root: Node<'_>) -> String {
        let all = Self::all(root);
        let mut out = self.list(&all, |c, n| match n.kind() {
            "package_declaration" => {
                let p = kids(n)
                    .into_iter()
                    .rfind(|k| !k.kind().ends_with("annotation"))?;
                Some(format!("package {}", c.path(p)))
            }
            "import_declaration" => c.import(n),
            _ => c.declaration(n),
        });
        let mut more = Vec::new();
        for (word, import) in [
            ("LoggerFactory.getLogger", "org.slf4j.LoggerFactory"),
            ("KClass<", "kotlin.reflect.KClass"),
        ] {
            let line = format!("import {import}");
            if out.contains(word) && !out.lines().any(|l| l == line) {
                more.push(line);
            }
        }
        for import in std::mem::take(&mut self.more_imports) {
            let line = format!("import {import}");
            let star = import
                .rsplit_once('.')
                .map(|(p, _)| format!("import {p}.*"));
            let own = import.rsplit_once('.').map(|(p, _)| format!("package {p}"));
            let there = out
                .lines()
                .any(|l| l == line || Some(l) == star.as_deref() || Some(l) == own.as_deref());
            if !there && !more.contains(&line) {
                more.push(line);
            }
        }
        if !more.is_empty() {
            let more = more.join("\n");
            let at = out
                .find("\nimport ")
                .map(|i| i + 1)
                .or_else(|| out.starts_with("import ").then_some(0));
            match at {
                Some(at) => out.insert_str(at, &format!("{more}\n")),
                None => {
                    let end = out
                        .find("package ")
                        .and_then(|i| out[i..].find('\n').map(|e| i + e));
                    match end {
                        Some(e) => out.insert_str(e, &format!("\n\n{more}")),
                        None => out = format!("{more}\n\n{out}"),
                    }
                }
            }
        }
        out
    }

    fn path(&self, n: Node<'_>) -> String {
        self.t(n).split('.').map(word).collect::<Vec<_>>().join(".")
    }

    fn import(&mut self, n: Node<'_>) -> Option<String> {
        let what = kids(n).into_iter().find(|k| k.kind() != "asterisk")?;
        let star = kid(n, "asterisk").is_some();
        let t = self.t(what);
        let gone = [
            "List",
            "Map",
            "Set",
            "Collection",
            "Iterator",
            "ListIterator",
            "Map.Entry",
        ];
        if t.starts_with("lombok")
            || t.strip_prefix("java.util.")
                .is_some_and(|x| gone.contains(&x))
        {
            return None;
        }
        if let Some(x) = t.strip_prefix("java.lang.annotation.")
            && matches!(
                x,
                "Retention" | "RetentionPolicy" | "Target" | "ElementType" | "Documented"
            )
        {
            return None;
        }
        if ["Nullable", "NonNull", "Nonnull", "CheckForNull"]
            .iter()
            .any(|x| t.ends_with(&format!(".{x}")))
        {
            return None;
        }
        Some(format!(
            "import {}{}",
            self.path(what),
            if star { ".*" } else { "" }
        ))
    }

    fn mods<'t>(&self, n: Node<'t>) -> Mods<'t>
    where
        'a: 't,
    {
        let mut out = Mods::default();
        let Some(m) = kid(n, "modifiers") else {
            return out;
        };
        let mut w = m.walk();
        for k in m.children(&mut w) {
            if k.kind().ends_with("annotation") {
                out.annotations.push(k);
            } else if !is_comment(k) {
                out.words.insert(self.t(k));
            }
        }
        out
    }

    fn short(&self, n: Node<'_>) -> &'a str {
        self.name(n).rsplit('.').next().unwrap_or_default()
    }

    fn marked(&self, m: &Mods<'_>, any: &[&str]) -> bool {
        m.annotations.iter().any(|a| {
            any.contains(&self.short(*a))
                && (self.short(*a) != "Value" || field(*a, "arguments").is_none())
        })
    }

    /// Annotations one under the other, each with its line end.
    fn annotated(&mut self, m: &Mods<'_>, target: &str, lombok: bool) -> String {
        let mut out = String::new();
        for a in &m.annotations {
            // `@Value("…")` is Spring's, `@Value` alone is Lombok's.
            if lombok
                && LOMBOK.contains(&self.short(*a))
                && !(self.short(*a) == "Value" && field(*a, "arguments").is_some())
            {
                continue;
            }
            if let Some(s) = self.annotation(*a, target) {
                out.push_str(&s);
                out.push('\n');
            }
        }
        out
    }

    pub(super) fn declaration(&mut self, n: Node<'_>) -> Option<String> {
        match n.kind() {
            "class_declaration"
            | "record_declaration"
            | "enum_declaration"
            | "interface_declaration" => Some(self.class(n)),
            "annotation_type_declaration" => Some(self.annotation_type(n)),
            ";" => None,
            other => {
                self.note(n, format!("this is left as it was ({other})"));
                Some(self.t(n).to_owned())
            }
        }
    }

    fn annotation_type(&mut self, n: Node<'_>) -> String {
        let m = self.mods(n);
        let head = self.annotated(&m, "", false);
        let mut all = Vec::new();
        for k in field(n, "body").map(kids).unwrap_or_default() {
            if k.kind() != "annotation_type_element_declaration" {
                self.note(k, "only the values of an annotation are written");
                continue;
            }
            let ty = field(k, "type").map(|t| self.ty(t)).unwrap_or_default();
            let ty = ty.replace("Class<", "KClass<");
            self.annotation = true;
            let v = field(k, "value").map(|v| self.annotation_value(v));
            self.annotation = false;
            let one = ty.starts_with("Array<") && v.as_ref().is_some_and(|v| !v.starts_with('['));
            let v = v
                .map(|v| {
                    if one {
                        format!(" = [{v}]")
                    } else {
                        format!(" = {v}")
                    }
                })
                .unwrap_or_default();
            all.push(format!("val {}: {ty}{v}", word(self.name(k))));
        }
        let args = if all.is_empty() {
            String::new()
        } else {
            format!("({})", all.join(", "))
        };
        format!("{head}annotation class {}{args}", self.name(n))
    }

    fn type_parameters(&self, n: Node<'_>) -> (String, String) {
        let Some(p) = field(n, "type_parameters") else {
            return (String::new(), String::new());
        };
        let mut names = Vec::new();
        let mut wheres = Vec::new();
        for k in kids(p) {
            let name = kid(k, "type_identifier").map_or("", |i| self.t(i));
            let bounds = kid(k, "type_bound").map(kids).unwrap_or_default();
            match bounds.as_slice() {
                // Java's types say nothing about null; Kotlin's calls need values here.
                [] => names.push(name.to_owned()),
                [b] => names.push(format!("{name} : {}", self.ty(*b))),
                many => {
                    names.push(name.to_owned());
                    wheres.extend(many.iter().map(|b| format!("{name} : {}", self.ty(*b))));
                }
            }
        }
        let w = if wheres.is_empty() {
            String::new()
        } else {
            format!(" where {}", wheres.join(", "))
        };
        (format!("<{}>", names.join(", ")), w)
    }

    /// The fields of a body, with the getters and setters that Kotlin writes itself.
    fn study<'t>(&mut self, n: Node<'t>, members: &[Node<'t>], m: &Mods<'t>) -> Class<'t>
    where
        'a: 't,
    {
        let mut c = Class {
            interface: n.kind() == "interface_declaration",
            ..Class::default()
        };
        let (all_read, all_written) = (
            self.marked(m, &["Data", "Getter", "Value"]),
            self.marked(m, &["Data", "Setter"]),
        );
        c.lombok = self.marked(
            m,
            &[
                "Data",
                "Getter",
                "Setter",
                "Value",
                "Builder",
                "SuperBuilder",
                "AllArgsConstructor",
                "RequiredArgsConstructor",
                "NoArgsConstructor",
            ],
        );
        for f in members
            .iter()
            .filter(|k| matches!(k.kind(), "field_declaration" | "constant_declaration"))
        {
            let fm = self.mods(*f);
            let Some(ty) = field(*f, "type") else {
                continue;
            };
            let shared = fm.has("static") || c.interface;
            let mut w = f.walk();
            for d in f.children_by_field_name("declarator", &mut w) {
                let boolean = self.t(ty) == "boolean";
                let read = !shared && (all_read || self.marked(&fm, &["Getter"]));
                let written = !shared && (all_written || self.marked(&fm, &["Setter"]));
                let name = self.name(d).to_owned();
                if read {
                    let up = capital(&name);
                    self.getters.insert(
                        format!("{}{up}", if boolean { "is" } else { "get" }),
                        name.clone(),
                    );
                    if written && !fm.has("final") {
                        self.setters.insert(format!("set{up}"), name.clone());
                    }
                }
                c.props.push(Prop {
                    decl: *f,
                    name,
                    ty,
                    init: field(d, "value"),
                    fixed: fm.has("final") || c.interface || self.marked(m, &["Value"]),
                    shared,
                    private: fm.has("private")
                        || (!shared
                            && self.marked(m, &["Data", "Value", "FieldDefaults"])
                            && !fm.has("public")),
                    read,
                    written: written && !fm.has("final"),
                    boolean_getter: read && boolean,
                    parameter: None,
                });
            }
        }
        for k in members.iter().filter(|k| k.kind() == "method_declaration") {
            let mm = self.mods(*k);
            c.test |= self.marked(&mm, &["Before", "BeforeEach", "BeforeAll", "BeforeClass"]);
            if mm.has("static") || !mm.has("public") || !mm.annotations.is_empty() {
                continue;
            }
            if let Some(i) = self.getter(*k, &c.props) {
                c.props[i].read = true;
                self.getters
                    .insert(self.name(*k).to_owned(), c.props[i].name.clone());
                c.gone.insert(k.start_byte());
            }
        }
        for k in members.iter().filter(|k| k.kind() == "method_declaration") {
            let mm = self.mods(*k);
            if mm.has("static") || !mm.has("public") || !mm.annotations.is_empty() {
                continue;
            }
            if let Some(i) = self.setter(*k, &c.props).filter(|i| c.props[*i].read) {
                c.props[i].written = true;
                self.setters
                    .insert(self.name(*k).to_owned(), c.props[i].name.clone());
                c.gone.insert(k.start_byte());
            }
        }
        c
    }

    fn only_statement<'t>(n: Node<'t>) -> Option<Node<'t>> {
        let b = field(n, "body")?;
        match kids(b).as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    fn getter(&self, m: Node<'_>, props: &[Prop<'_>]) -> Option<usize> {
        if self.kept.contains(&(self.name(m).to_owned(), 0)) {
            return None;
        }
        let of = lower(self.name(m).strip_prefix("get")?);
        if !field(m, "parameters").is_some_and(|p| kids(p).is_empty()) {
            return None;
        }
        let s = Self::only_statement(m).filter(|s| s.kind() == "return_statement")?;
        let v = kids(s)
            .first()
            .map(|v| self.t(*v).trim_start_matches("this."))?;
        let ty = self.t(field(m, "type")?);
        props.iter().position(|p| {
            !p.shared && p.private && p.name == of && p.name == v && self.t(p.ty) == ty
        })
    }

    fn setter(&self, m: Node<'_>, props: &[Prop<'_>]) -> Option<usize> {
        if self.kept.contains(&(self.name(m).to_owned(), 1)) {
            return None;
        }
        let of = lower(self.name(m).strip_prefix("set")?);
        let p = field(m, "parameters").map(kids)?;
        let [p] = p.as_slice() else { return None };
        if self.t(field(m, "type")?) != "void" {
            return None;
        }
        let s = Self::only_statement(m).filter(|s| s.kind() == "expression_statement")?;
        let a = kids(s)
            .first()
            .copied()
            .filter(|a| a.kind() == "assignment_expression" && self.t(*a).contains('='))?;
        let to = self.t(field(a, "left")?);
        if self.t(field(a, "right")?) != self.name(*p)
            || to.trim_start_matches("this.") != of
            || (to == self.name(*p))
        {
            return None;
        }
        let ty = self.t(field(*p, "type")?);
        props
            .iter()
            .position(|x| !x.shared && !x.fixed && x.name == of && self.t(x.ty) == ty)
    }

    /// What `study` finds in a class, for the whole file: the methods that go.
    pub(super) fn study_class(&mut self, n: Node<'_>) -> HashSet<usize> {
        if n.kind() == "record_declaration" {
            for p in field(n, "parameters").map(kids).unwrap_or_default() {
                let x = self.name(p).to_owned();
                if !self.kept.contains(&(x.clone(), 0)) {
                    self.getters.insert(x.clone(), x);
                }
            }
        }
        let members = members_of(n);
        let m = self.mods(n);
        self.study(n, &members, &m).gone
    }

    /// The constructor nobody wrote: of a record, or by Lombok from the fields.
    pub(super) fn made_from(&self, n: Node<'_>) -> Vec<super::Param> {
        let param = |name: &str, ty: Node<'_>| super::Param {
            name: name.to_owned(),
            ty: self.simple(ty),
            home: 0,
        };
        if n.kind() == "record_declaration" {
            let all = field(n, "parameters").map(kids).unwrap_or_default();
            return all
                .into_iter()
                .filter_map(|p| Some(param(self.name(p), field(p, "type")?)))
                .collect();
        }
        if !self.marked(&self.mods(n), &["AllArgsConstructor", "Value", "Data"]) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for f in members_of(n)
            .into_iter()
            .filter(|k| k.kind() == "field_declaration")
        {
            let mut w = f.walk();
            if !self.mods(f).has("static")
                && let Some(ty) = field(f, "type")
            {
                out.extend(
                    f.children_by_field_name("declarator", &mut w)
                        .map(|d| param(self.name(d), ty)),
                );
            }
        }
        out
    }

    fn class(&mut self, n: Node<'_>) -> String {
        let name = self.name(n).to_owned();
        let kind = n.kind();
        let m = self.mods(n);
        let members = members_of(n);
        let constants: Vec<Node<'_>> = if kind == "enum_declaration" {
            members
                .iter()
                .copied()
                .filter(|k| k.kind() == "enum_constant" || is_comment(*k))
                .collect()
        } else {
            Vec::new()
        };
        let constants_end = constants
            .iter()
            .filter(|k| k.kind() == "enum_constant")
            .map(Node::end_byte)
            .max()
            .unwrap_or(0);
        let constants: Vec<Node<'_>> = constants
            .into_iter()
            .filter(|k| {
                k.start_byte() < constants_end
                    || (is_comment(*k)
                        && self.t(*k).starts_with("//")
                        && !self
                            .text
                            .get(constants_end..k.start_byte())
                            .unwrap_or_default()
                            .contains('\n'))
            })
            .collect();
        let taken: HashSet<usize> = constants.iter().map(Node::start_byte).collect();
        let members: Vec<Node<'_>> = members
            .into_iter()
            .filter(|k| k.kind() != "enum_constant" && !taken.contains(&k.start_byte()))
            .collect();

        let mut c = self.study(n, &members, &m);
        c.abstract_ = m.has("abstract");
        c.open = kind == "class_declaration"
            && !m.has("final")
            && (c.abstract_ || m.has("sealed") || self.extended.contains(&name));
        c.varied = constants.iter().any(|k| field(*k, "body").is_some());
        let base = field(n, "superclass").and_then(|s| kids(s).first().copied());
        c.has_base = base.is_some() || field(n, "interfaces").is_some();
        if n.parent().is_some_and(|p| p.kind() != "program") {
            c.seen_outside = self.seen_outside(n, m.has("private"));
        }
        let ctors: Vec<Node<'_>> = members
            .iter()
            .copied()
            .filter(|k| k.kind() == "constructor_declaration")
            .collect();
        c.object = kind == "class_declaration"
            && base.is_none()
            && field(n, "interfaces").is_none()
            && field(n, "type_parameters").is_none()
            && !c.abstract_
            && self.only_shared(&members, &ctors, &m);
        let nested = n.parent().is_some_and(|p| p.kind() == "class_body");
        let inner = kind == "class_declaration"
            && nested
            && !m.has("static")
            && !c.object
            && n.parent()
                .and_then(|b| b.parent())
                .is_some_and(|p| p.kind() != "interface_declaration");
        c.inner = inner;
        self.classes.push(name.clone());
        self.scopes.push(HashMap::new());

        // The constructor in the class line.
        let mut base_args = None;
        let mut head_args = None;
        let mut plain = false;
        let mut before_ctor = String::new();
        if kind == "record_declaration" {
            let ps = field(n, "parameters").map(kids).unwrap_or_default();

            // A record that writes one of its readers itself is a plain data class: there
            // the property stays private beside the method.
            let own: HashSet<&str> = members
                .iter()
                .filter(|k| {
                    k.kind() == "method_declaration"
                        && field(**k, "parameters").is_some_and(|p| kids(p).is_empty())
                })
                .map(|k| self.name(*k))
                .collect();
            plain = ps.iter().any(|p| own.contains(self.name(*p)));
            let ps: Vec<String> = ps
                .into_iter()
                .map(|p| {
                    let name = self.name(p);
                    if own.contains(name) {
                        self.parameter(p, "private val ")
                    } else if plain {
                        format!("@get:JvmName(\"{name}\") {}", self.parameter(p, "val "))
                    } else {
                        self.parameter(p, "val ")
                    }
                })
                .collect();
            head_args = Some(ps);
        } else if !c.object && !c.interface {
            let primary = self.primary(&ctors);
            if let Some(p) = primary {
                let (args, sup) = self.first_constructor(p, &mut c);
                let pm = self.mods(p);
                let marks = self.annotated(&pm, "", false).trim_end().replace('\n', " ");
                let private = pm.has("private") && kind != "enum_declaration";
                if !marks.is_empty() || private || pm.has("protected") {
                    let vis = if private {
                        "private "
                    } else if pm.has("protected") {
                        "protected "
                    } else {
                        ""
                    };
                    let space = if marks.is_empty() { "" } else { " " };
                    before_ctor = format!(" {marks}{space}{vis}constructor");
                }
                base_args = sup;
                head_args = Some(args);
            } else if ctors.is_empty() && c.lombok {
                head_args = self.lombok_constructor(n, &m, &mut c);
            }
        }
        self.fields_in_reach(&c, &members);

        let mut line = self.annotated(&m, "", true);
        if kind == "record_declaration" && !plain {
            line.push_str("@JvmRecord\n");
        }
        for w in ["private", "protected"] {
            if m.has(w) {
                line.push_str(w);
                line.push(' ');
            }
        }
        line.push_str(match kind {
            "record_declaration" => "data class ",
            "enum_declaration" => "enum class ",
            "interface_declaration" if m.has("sealed") => "sealed interface ",
            "interface_declaration" if self.functional(&members, n, &m) => "fun interface ",
            "interface_declaration" => "interface ",
            _ if c.object => "object ",
            _ if m.has("sealed") => "sealed class ",
            _ if c.abstract_ && inner => "abstract inner class ",
            _ if c.abstract_ => "abstract class ",
            _ if c.open && inner => "open inner class ",
            _ if c.open => "open class ",
            _ if inner => "inner class ",
            _ if self.marked(&m, &["Data", "Value"])
                && head_args.as_ref().is_some_and(|a| !a.is_empty()) =>
            {
                "data class "
            }
            _ => "class ",
        });
        line.push_str(&word(&name));
        let (types, wheres) = self.type_parameters(n);
        line.push_str(&types);
        line.push_str(&before_ctor);
        if let Some(a) = &head_args
            && (!a.is_empty() || !before_ctor.is_empty())
        {
            line.push_str(&parameters(a));
        }
        let mut above = Vec::new();
        if let Some(b) = base {
            let secondary = !ctors.is_empty() && head_args.is_none();
            let args = if secondary {
                String::new()
            } else {
                base_args.unwrap_or_else(|| "()".to_owned())
            };
            above.push(format!("{}{args}", self.ty(b)));
        }
        let interfaces = field(n, "interfaces").or_else(|| kid(n, "extends_interfaces"));
        for i in interfaces
            .and_then(|i| kid(i, "type_list"))
            .map(kids)
            .unwrap_or_default()
        {
            above.push(self.ty(i));
        }
        if !above.is_empty() {
            line.push_str(" : ");
            line.push_str(&above.join(", "));
        }
        line.push_str(&wheres);
        if m.annotations.iter().any(|a| {
            matches!(
                self.short(*a),
                "Configuration"
                    | "Transactional"
                    | "Entity"
                    | "Service"
                    | "Component"
                    | "Repository"
                    | "RestController"
                    | "Controller"
            )
        }) && !c.open
        {
            self.note(n, format!("`{name}` is final in Kotlin: the build needs the plugins kotlin-spring and kotlin-jpa, or write `open`"));
        }
        if self.marked(&m, &["Builder", "SuperBuilder", "With"]) {
            self.note(n, "Lombok makes no builder for Kotlin: callers of `builder()` need the constructor with named arguments");
        } else if c.lombok {
            self.note(n, "what Lombok made is written out as Kotlin properties");
        }

        let mut inside = Vec::new();
        if !constants.is_empty() {
            let last = constants
                .iter()
                .rfind(|k| k.kind() == "enum_constant")
                .map(Node::start_byte);
            let more = members.iter().any(|k| !is_comment(*k) && k.kind() != ";");
            let s = self.list(&constants, |s, k| {
                let end = if Some(k.start_byte()) != last {
                    ","
                } else if more {
                    ";"
                } else {
                    ""
                };
                Some(format!("{}{end}", s.enum_constant(k)))
            });
            inside.push(s);
        }
        let logger = self.logger(&m, &name);
        inside.push(self.members(&members, &c, logger));
        let inside: Vec<String> = inside
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect();
        self.scopes.pop();
        self.classes.pop();

        if inside.is_empty() {
            line
        } else {
            format!("{line} {}", braces(&inside.join("\n\n")))
        }
    }

    fn logger(&self, m: &Mods<'_>, name: &str) -> Option<String> {
        self.marked(m, &["Slf4j", "Log4j2", "Log", "CommonsLog"])
            .then(|| format!("private val log = LoggerFactory.getLogger({name}::class.java)"))
    }

    fn enum_constant(&mut self, n: Node<'_>) -> String {
        let m = self.mods(n);
        let marks = self.annotated(&m, "", false).trim_end().replace('\n', " ");
        let marks = if marks.is_empty() {
            marks
        } else {
            format!("{marks} ")
        };
        let args = field(n, "arguments").map(|a| {
            kids(a)
                .into_iter()
                .map(|k| self.expr(k))
                .collect::<Vec<_>>()
                .join(", ")
        });
        let args = args
            .filter(|a| !a.is_empty())
            .map(|a| format!("({a})"))
            .unwrap_or_default();
        let body = field(n, "body").map(|b| {
            let s = self.anonymous(b);
            format!(" {}", braces(&s))
        });
        format!(
            "{marks}{}{args}{}",
            word(self.name(n)),
            body.unwrap_or_default()
        )
    }

    /// Only static members and at most an empty private constructor: an `object`.
    fn only_shared(&self, members: &[Node<'_>], ctors: &[Node<'_>], m: &Mods<'_>) -> bool {
        if self.marked(m, &["UtilityClass"]) {
            return true;
        }
        let [ctor] = ctors else { return false };
        let empty = field(*ctor, "body")
            .is_some_and(|b| kids(b).iter().all(|k| k.kind() == "throw_statement"))
            && field(*ctor, "parameters").is_some_and(|p| kids(p).is_empty());
        let mut some = false;
        let all = members
            .iter()
            .filter(|k| {
                !is_comment(**k) && k.kind() != "constructor_declaration" && k.kind() != ";"
            })
            .all(|k| {
                some = true;
                matches!(
                    k.kind(),
                    "static_initializer"
                        | "enum_declaration"
                        | "interface_declaration"
                        | "record_declaration"
                ) || self.mods(*k).has("static")
            });
        // Its own instance needs a class.
        let name = self.name(*ctor);
        let mut made = false;
        for k in members {
            walk(*k, &mut |x| {
                made |= x.kind() == "object_creation_expression"
                    && field(x, "type").is_some_and(|t| self.t(t) == name);
                true
            });
        }
        empty && self.mods(*ctor).has("private") && some && all && !made
    }

    fn functional(&self, members: &[Node<'_>], n: Node<'_>, m: &Mods<'_>) -> bool {
        let of: Vec<Node<'_>> = members
            .iter()
            .copied()
            .filter(|k| k.kind() == "method_declaration" && field(*k, "body").is_none())
            .collect();
        let one = of.len() == 1 && of.iter().all(|k| field(*k, "type_parameters").is_none());
        one && (self.marked(m, &["FunctionalInterface"])
            || (kid(n, "extends_interfaces").is_none() && m.annotations.is_empty()))
    }

    /// Private members of a nested class that code outside it uses: Kotlin forbids that.
    fn seen_outside(&self, n: Node<'_>, private: bool) -> HashSet<String> {
        let mut top = n;
        while let Some(p) = top.parent() {
            top = p;
        }
        let mut out = HashSet::new();
        walk(top, &mut |k| {
            if k == n && !private {
                return false;
            }
            match k.kind() {
                "field_access" => {
                    if let Some(f) = field(k, "field") {
                        out.insert(self.t(f).to_owned());
                    }
                }
                "method_invocation" if field(k, "object").is_some() => {
                    out.insert(self.name(k).to_owned());
                }
                _ => {}
            }
            true
        });
        out
    }

    /// The constructor all others go through, if there is one.
    fn primary<'t>(&self, ctors: &[Node<'t>]) -> Option<Node<'t>> {
        let calls_this = |k: &Node<'_>| {
            field(*k, "body")
                .and_then(|b| kid(b, "explicit_constructor_invocation"))
                .is_some_and(|e| field(e, "constructor").is_some_and(|c| c.kind() == "this"))
        };
        let mut own = ctors.iter().filter(|k| !calls_this(k));
        match (own.next(), own.next()) {
            (Some(p), None) => Some(*p),
            _ => None,
        }
    }

    fn first_constructor<'t>(
        &mut self,
        p: Node<'t>,
        c: &mut Class<'t>,
    ) -> (Vec<String>, Option<String>) {
        c.primary = Some(p.start_byte());
        let ps = field(p, "parameters").map(kids).unwrap_or_default();
        let body = field(p, "body");
        let statements = body.map(kids).unwrap_or_default();
        for s in &statements {
            let Some(a) = (s.kind() == "expression_statement")
                .then(|| kids(*s).first().copied())
                .flatten()
                .filter(|a| a.kind() == "assignment_expression")
            else {
                continue;
            };
            let (Some(l), Some(r)) = (field(a, "left"), field(a, "right")) else {
                continue;
            };
            let to = self.t(l).trim_start_matches("this.");
            let from = self.t(r);
            if r.kind() != "identifier" || self.t(l) == from {
                continue;
            }
            let Some(param) = ps
                .iter()
                .find(|x| self.name(**x) == from && x.kind() == "formal_parameter")
            else {
                continue;
            };
            let ty = field(*param, "type").map_or("", |t| self.t(t));
            let changed = body.is_some_and(|b| self.assigned_in(b, from));
            let used = c.props.iter().any(|x| x.parameter.as_deref() == Some(from));
            if let Some(x) = c
                .props
                .iter_mut()
                .find(|x| x.name == to && !x.shared && x.init.is_none())
                && self.t(x.ty) == ty
                && !changed
                && !used
                && x.parameter.is_none()
            {
                x.parameter = Some(from.to_owned());
                c.stored.insert(s.start_byte());
            }
        }
        // Names of parameters that took the field's name.
        for x in &c.props {
            if let Some(from) = &x.parameter
                && *from != x.name
            {
                let v = Var {
                    ty: self.simple(x.ty),
                    now: Some(word(&x.name)),
                    ..Var::default()
                };
                self.declare(from, v);
            }
        }
        let mut out = Vec::new();
        for param in ps {
            let from = self.name(param).to_owned();
            let own = c
                .props
                .iter()
                .find(|x| x.parameter.as_deref() == Some(&from))
                .cloned();
            out.push(match own {
                Some(x) => self.stored_parameter(&x, c, None),
                None => self.parameter(param, ""),
            });
        }
        let sup = body
            .and_then(|b| kid(b, "explicit_constructor_invocation"))
            .and_then(|e| {
                field(e, "constructor").filter(|k| k.kind() == "super")?;
                Some(format!(
                    "({})",
                    self.passed(field(e, "arguments")).join(", ")
                ))
            });
        (out, sup)
    }

    /// `private val name: T` in the class line.
    fn stored_parameter(&mut self, x: &Prop<'_>, c: &Class<'_>, default: Option<String>) -> String {
        let m = self.mods(x.decl);
        let mut out = String::new();
        // Its comment comes along.
        let mut before = x.decl.prev_named_sibling();
        let mut comments = Vec::new();
        while let Some(b) = before.filter(|b| is_comment(*b) && b.start_position().row + 1 > 0) {
            let gap = self
                .text
                .get(b.end_byte()..x.decl.start_byte())
                .unwrap_or_default();
            let own_line = b
                .prev_sibling()
                .is_none_or(|p| p.end_position().row != b.start_position().row);
            if gap.contains("\n\n") || !own_line || !self.said.insert(b.start_byte()) {
                break;
            }
            comments.push(self.comment(b));
            before = b.prev_named_sibling();
        }
        for s in comments.into_iter().rev() {
            out.push_str(&s);
            out.push('\n');
        }
        let marks = self.annotated(&m, "field", true);
        out.push_str(&marks.replace('\n', " "));
        if x.boolean_getter && !x.name.starts_with("is") {
            out.push_str(&format!("@get:JvmName(\"is{}\") ", capital(&x.name)));
        }
        let public = x.read || !x.private || c.seen_outside.contains(&x.name);
        if !public {
            out.push_str("private ");
        } else if m.has("protected") && !x.read {
            out.push_str("protected ");
        } else if !x.read && !x.private {
            out.push_str("@JvmField ");
        }
        let changed = !x.fixed && (x.written || !x.private || self.changed_later(x, c));
        let null = primitive(self.t(x.ty)).is_none()
            && (self.is_nullable(&m, 0, &x.name) || default.as_deref() == Some("null"));
        out.push_str(if changed { "var " } else { "val " });
        out.push_str(&format!(
            "{}: {}{}",
            word(&x.name),
            self.ty(x.ty),
            if null { "?" } else { "" }
        ));
        if let Some(d) = default {
            out.push_str(&format!(" = {d}"));
        }
        out
    }

    /// Whether something but the first constructor sets the field.
    fn changed_later(&self, x: &Prop<'_>, c: &Class<'_>) -> bool {
        let Some(body) = x.decl.parent() else {
            return true;
        };
        let mut found = false;
        walk(body, &mut |k| {
            let to = match k.kind() {
                "assignment_expression" => field(k, "left"),
                "update_expression" => kids(k).first().copied(),
                _ => None,
            };
            let stored = k
                .parent()
                .is_some_and(|p| c.stored.contains(&p.start_byte()));
            found |= !stored && to.is_some_and(|t| self.t(t).rsplit('.').next() == Some(&x.name));
            !c.gone.contains(&k.start_byte()) || k.kind() != "method_declaration"
        });
        found
    }

    fn is_nullable(&self, m: &Mods<'_>, at: usize, name: &str) -> bool {
        self.marked(m, &["Nullable", "CheckForNull"])
            || (self.nulls.contains(&(at, name.to_owned()))
                && !self.marked(m, &["NonNull", "Nonnull", "NotNull"]))
    }

    fn lombok_constructor<'t>(
        &mut self,
        n: Node<'t>,
        m: &Mods<'_>,
        c: &mut Class<'t>,
    ) -> Option<Vec<String>> {
        let every = self.marked(m, &["Data", "Value", "AllArgsConstructor", "Builder"]);
        let some = self.marked(m, &["RequiredArgsConstructor"]);
        if !(every || some)
            || self.marked(m, &["SuperBuilder"])
            || n.kind() == "enum_declaration" && !(every || some)
        {
            return None;
        }
        let mut out = Vec::new();
        for i in 0..c.props.len() {
            let x = c.props[i].clone();
            let needed = x.fixed && x.init.is_none();
            if x.shared || (x.fixed && x.init.is_some()) || !(every || needed) {
                continue;
            }
            let java = self.simple(x.ty);
            let default = match x.init {
                Some(v) => {
                    let k = self.ty(x.ty);
                    Some(self.value(v, &java, &k))
                }
                None if x.fixed => None,
                None => Some(empty_value(&java).to_owned()),
            };
            c.props[i].parameter = Some(x.name.clone());
            let s = self.stored_parameter(&x, c, default);
            out.push(s);
        }
        Some(out)
    }

    /// Declares what methods of the class see.
    fn fields_in_reach(&mut self, c: &Class<'_>, members: &[Node<'_>]) {
        for x in &c.props {
            let m = self.mods(x.decl);
            let java = self.simple(x.ty);
            let mut kotlin = self.ty(x.ty);
            let null = self.field_may_be_null(x, c, &m);
            if null {
                kotlin.push('?');
            }
            let bang = null && !x.fixed;
            self.declare(
                &x.name,
                Var {
                    ty: java,
                    kotlin,
                    bang,
                    now: None,
                },
            );
        }
        // Enum constants of this class need no name before them.
        let _ = members;
    }

    fn field_may_be_null(&self, x: &Prop<'_>, c: &Class<'_>, m: &Mods<'_>) -> bool {
        if primitive(self.t(x.ty)).is_some() {
            return false;
        }
        if self.is_nullable(m, 0, &x.name) || x.init.is_some_and(gives_null) {
            return true;
        }
        if x.fixed || x.init.is_some() || self.late(x, c, m) {
            return false;
        }
        x.parameter.is_none() || (c.primary.is_none() && c.lombok)
    }

    fn late(&self, x: &Prop<'_>, c: &Class<'_>, m: &Mods<'_>) -> bool {
        !x.fixed
            && x.init.is_none()
            && primitive(self.t(x.ty)).is_none()
            && (self.marked(m, GIVEN)
                || (c.test && !self.nulls.contains(&(0, x.name.clone())))
                || m.annotations
                    .iter()
                    .any(|a| self.short(*a) == "Value" && field(*a, "arguments").is_some()))
    }

    fn property(&mut self, x: &Prop<'_>, c: &Class<'_>) -> String {
        let m = self.mods(x.decl);
        let mut out = self.annotated(&m, "", true);
        let java = self.simple(x.ty);
        let basic = primitive(&java);
        let null = self.field_may_be_null(x, c, &m);
        let mut ty = self.ty(x.ty);
        if null {
            ty.push('?');
        }
        let late = self.late(x, c, &m) && !null;
        let value = x.init.map(|v| match v.kind() {
            "array_initializer" => {
                let base = java.trim_end_matches("[]").to_owned();
                let of = self.bare(&base);
                self.array_values(v, primitive(&base), java.matches('[').count(), &of)
            }
            _ => self.value(v, &java, &ty),
        });
        let constant = !c.inner
            && x.shared
            && x.fixed
            && (basic.is_some() || java == "String")
            && x.init.is_some_and(|v| self.is_constant(v));
        let public = x.read || !x.private || c.seen_outside.contains(&x.name);
        if !public {
            out.push_str("private ");
        } else if m.has("protected") && !x.read && !c.object && !x.shared {
            out.push_str("protected ");
        }
        if public && !x.read && !constant && !late && !c.interface {
            out.insert_str(0, "@JvmField\n");
        }
        if x.boolean_getter && !x.name.starts_with("is") {
            out.insert_str(0, &format!("@get:JvmName(\"is{}\")\n", capital(&x.name)));
        }
        let fixed = x.fixed
            || (x.private
                && !x.written
                && x.init.is_some()
                && !self.changed_later(x, c)
                && !self.marked(&m, GIVEN)
                && m.annotations.is_empty());
        out.push_str(if constant {
            "const val "
        } else if late {
            "lateinit var "
        } else if fixed {
            "val "
        } else {
            "var "
        });
        out.push_str(&word(&x.name));
        let said = x.init.is_some_and(|v| self.says_type(v, &java, &ty));
        if !said {
            out.push_str(&format!(": {ty}"));
        }
        match value {
            Some(v) => out.push_str(&format!(" = {v}")),
            None if x.fixed || late => {}
            None => out.push_str(&format!(" = {}", empty_value(&java))),
        }
        if x.read && !x.written && !fixed && !late {
            out.push_str("\n    private set");
        }
        out
    }

    fn is_constant(&self, v: Node<'_>) -> bool {
        match v.kind() {
            "string_literal" => !self.t(v).starts_with("\"\"\""),
            "binary_expression" => ["left", "right"]
                .iter()
                .all(|f| field(v, f).is_some_and(|k| self.is_constant(k))),
            "unary_expression" => field(v, "operand").is_some_and(|k| self.is_constant(k)),
            "parenthesized_expression" => kids(v).first().is_some_and(|k| self.is_constant(*k)),
            "null_literal" => false,
            k => k.ends_with("_literal") || matches!(k, "true" | "false"),
        }
    }

    pub(super) fn anonymous(&mut self, body: Node<'_>) -> String {
        let members = Self::all(body);
        let m = Mods::default();
        let was = (self.getters.clone(), self.setters.clone());
        self.classes.push(String::new());
        self.scopes.push(HashMap::new());
        let around = std::mem::take(&mut self.around);
        let c = self.study(body, &members, &m);
        self.fields_in_reach(&c, &members);
        let out = self.members(&members, &c, None);
        self.around = around;
        self.scopes.pop();
        self.classes.pop();
        (self.getters, self.setters) = was;
        out
    }

    fn members(&mut self, all: &[Node<'_>], c: &Class<'_>, logger: Option<String>) -> String {
        // A comment goes with the member after it, or before it on the same line.
        let (mut own, mut shared): (Vec<Node<'_>>, Vec<Node<'_>>) = (Vec::new(), Vec::new());
        let mut waiting: Vec<Node<'_>> = Vec::new();
        let mut last: Option<(Node<'_>, u8)> = None;
        for k in all {
            if is_comment(*k) {
                match last {
                    Some((l, to)) if l.end_position().row == k.start_position().row => match to {
                        0 => own.push(*k),
                        1 => shared.push(*k),
                        _ => {
                            self.said.insert(k.start_byte());
                        }
                    },
                    _ => waiting.push(*k),
                }
                continue;
            }
            let field_gone = k.kind() == "field_declaration"
                && c.props
                    .iter()
                    .filter(|x| x.decl == *k)
                    .all(|x| x.parameter.is_some());
            let to = if c.gone.contains(&k.start_byte()) || field_gone {
                2
            } else if !c.object && !c.inner && self.is_shared(*k, c) {
                1
            } else {
                0
            };
            last = Some((*k, to));
            match to {
                0 => {
                    own.append(&mut waiting);
                    own.push(*k);
                }
                1 => {
                    shared.append(&mut waiting);
                    shared.push(*k);
                }
                _ => {
                    for w in waiting.drain(..) {
                        self.said.insert(w.start_byte());
                    }
                    walk(*k, &mut |x| {
                        if is_comment(x) {
                            self.said.insert(x.start_byte());
                        }
                        true
                    });
                }
            }
        }
        own.append(&mut waiting);
        let mut out = self.list(&own, |s, k| s.member(k, c));
        let mut inside = self.list(&shared, |s, k| s.member(k, c));
        if let Some(l) = logger {
            if c.object {
                out = if out.is_empty() {
                    l
                } else {
                    format!("{l}\n\n{out}")
                };
            } else {
                inside = if inside.is_empty() {
                    l
                } else {
                    format!("{l}\n\n{inside}")
                };
            }
        }
        if !inside.is_empty() {
            let s = format!("companion object {}", braces(&inside));
            out = if out.is_empty() {
                s
            } else {
                format!("{out}\n\n{s}")
            };
        }
        out
    }

    fn is_shared(&self, k: Node<'_>, c: &Class<'_>) -> bool {
        match k.kind() {
            "static_initializer" | "constant_declaration" => true,
            "field_declaration" | "method_declaration" => {
                (c.interface && k.kind() == "field_declaration") || self.mods(k).has("static")
            }
            _ => false,
        }
    }

    fn member(&mut self, n: Node<'_>, c: &Class<'_>) -> Option<String> {
        match n.kind() {
            "field_declaration" | "constant_declaration" => {
                let all: Vec<Prop<'_>> = c
                    .props
                    .iter()
                    .filter(|x| x.decl.start_byte() == n.start_byte() && x.parameter.is_none())
                    .cloned()
                    .collect();
                let all: Vec<String> = all.iter().map(|x| self.property(x, c)).collect();
                (!all.is_empty()).then(|| all.join("\n"))
            }
            "method_declaration" => Some(self.method(n, c)),
            "constructor_declaration" => {
                if c.object {
                    return None;
                }
                if c.primary == Some(n.start_byte()) {
                    let rest: Vec<Node<'_>> = field(n, "body")
                        .map(Self::all)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|s| {
                            !c.stored.contains(&s.start_byte())
                                && s.kind() != "explicit_constructor_invocation"
                        })
                        .collect();
                    if rest.iter().all(|k| is_comment(*k)) {
                        return None;
                    }
                    let ps = field(n, "parameters").map(kids).unwrap_or_default();
                    let s = self.scoped(|s| {
                        for p in ps {
                            let name = s.name(p).to_owned();
                            if s.var(&name).and_then(|v| v.now.as_ref()).is_none() {
                                let ty = field(p, "type").map(|t| s.simple(t)).unwrap_or_default();
                                s.declare(
                                    &name,
                                    Var {
                                        ty,
                                        ..Var::default()
                                    },
                                );
                            }
                        }
                        s.list(&rest, Self::statement)
                    });
                    return Some(format!("init {}", braces(&s)));
                }
                Some(self.constructor(n))
            }
            "compact_constructor_declaration" => {
                let b = field(n, "body")?;
                self.note(
                    n,
                    "parameters cannot be changed in `init`: check what it assigned",
                );
                Some(format!("init {}", braces(&self.inside(b))))
            }
            "block" => Some(format!("init {}", braces(&self.inside(n)))),
            "static_initializer" => {
                kid(n, "block").map(|b| format!("init {}", braces(&self.inside(b))))
            }
            _ => self.declaration(n),
        }
    }

    fn constructor(&mut self, n: Node<'_>) -> String {
        let m = self.mods(n);
        let mut out = self.annotated(&m, "", false);
        for w in ["private", "protected"] {
            if m.has(w) {
                out.push_str(w);
                out.push(' ');
            }
        }
        self.scopes.push(HashMap::new());
        let ps = field(n, "parameters").map(kids).unwrap_or_default();
        let shown: Vec<String> = ps.iter().map(|p| self.parameter(*p, "")).collect();
        out.push_str(&format!("constructor{}", parameters(&shown)));
        let body = field(n, "body");
        if let Some(e) = body.and_then(|b| kid(b, "explicit_constructor_invocation")) {
            let to = field(e, "constructor").map_or("super", |c| self.t(c));
            let a = self.passed(field(e, "arguments"));
            out.push_str(&format!(" : {to}({})", a.join(", ")));
        }
        let b = body.map(|b| self.inside(b)).unwrap_or_default();
        self.scopes.pop();
        if b.is_empty() {
            out
        } else {
            format!("{out} {}", braces(&b))
        }
    }

    fn parameter(&mut self, p: Node<'_>, keyword: &str) -> String {
        let m = self.mods(p);
        let marks = self.annotated(&m, "", true).replace('\n', " ");
        let (name, ty, many) = if p.kind() == "spread_parameter" {
            let k = kids(p);
            let d = k
                .iter()
                .find(|k| k.kind() == "variable_declarator")
                .copied();
            let ty = k
                .iter()
                .find(|k| {
                    !matches!(k.kind(), "modifiers" | "variable_declarator")
                        && !k.kind().ends_with("annotation")
                })
                .copied();
            (d.map_or("", |d| self.name(d)).to_owned(), ty, true)
        } else {
            (self.name(p).to_owned(), field(p, "type"), false)
        };
        let java = ty.map(|t| self.simple(t)).unwrap_or_default();
        let mut kotlin = ty.map(|t| self.ty(t)).unwrap_or_default();
        if field(p, "dimensions").is_some() {
            kotlin = if primitive(&java).is_some() {
                format!("{kotlin}Array")
            } else {
                format!("Array<{kotlin}>")
            };
        }
        if primitive(&java).is_none()
            && !many
            && self.is_nullable(
                &m,
                super::method_around(p).map_or(0, |m| m.start_byte()),
                &name,
            )
        {
            kotlin.push('?');
        }
        if self.var(&name).and_then(|v| v.now.as_ref()).is_none() || keyword.is_empty() {
            let java = if many { format!("{java}[]") } else { java };
            self.declare(
                &name,
                Var {
                    ty: java,
                    kotlin: kotlin.clone(),
                    ..Var::default()
                },
            );
        }
        format!(
            "{marks}{keyword}{}{}: {kotlin}",
            if many { "vararg " } else { "" },
            word(&name)
        )
    }

    fn method(&mut self, n: Node<'_>, c: &Class<'_>) -> String {
        let m = self.mods(n);
        let name = self.name(n);
        let body = field(n, "body");
        let shared = m.has("static");
        let overrides = self.marked(&m, &["Override"]);
        let mut out = self.annotated(&m, "", true);
        if shared && !c.inner && !m.has("private") {
            out.push_str("@JvmStatic\n");
        }
        if m.has("synchronized") {
            out.push_str("@Synchronized\n");
        }
        if let Some(t) = kid(n, "throws").filter(|_| {
            !overrides && !m.has("private") && !(c.interface && body.is_none() && false)
        }) {
            let all: Vec<String> = kids(t)
                .into_iter()
                .map(|t| format!("{}::class", self.bare(self.t(t))))
                .collect();
            out.push_str(&format!("@Throws({})\n", all.join(", ")));
        }
        if m.has("private") && !c.seen_outside.contains(name) {
            out.push_str("private ");
        }
        if m.has("protected") && !overrides && !shared {
            out.push_str("protected ");
        }
        if overrides {
            out.push_str(if m.has("final") && c.open {
                "final override "
            } else {
                "override "
            });
        } else if m.has("abstract") {
            out.push_str("abstract ");
        } else if (c.open || c.varied) && !shared && !m.has("private") && !m.has("final") {
            out.push_str("open ");
        }
        if m.has("native") {
            out.push_str("external ");
        }
        let (types, wheres) = self.type_parameters(n);
        let types = if types.is_empty() {
            types
        } else {
            format!("{types} ")
        };
        self.scopes.push(HashMap::new());
        let around = std::mem::take(&mut self.around);
        let ps = field(n, "parameters").map(kids).unwrap_or_default();
        let mut shown: Vec<String> = ps
            .iter()
            .filter(|p| p.kind() != "receiver_parameter")
            .map(|p| self.parameter(*p, ""))
            .collect();
        if name == "equals" && shown.len() == 1 && shown[0].ends_with(": Any") {
            shown[0].push('?');
        }
        out.push_str(&format!("fun {types}{}{}", word(name), parameters(&shown)));
        let ty = field(n, "type");
        let java = ty.map(|t| self.simple(t)).unwrap_or_default();
        let mut kotlin = ty.map(|t| self.ty(t)).unwrap_or_default();
        if primitive(&java).is_none()
            && java != "void"
            && (self.marked(&m, &["Nullable", "CheckForNull"]) || self.nullable.contains(name))
        {
            kotlin.push('?');
        }
        if java != "void" {
            out.push_str(&format!(": {kotlin}"));
        }
        out.push_str(&wheres);
        if let Some(b) = body {
            self.leaves
                .push(Leaves::Method(format!("{java}\n{kotlin}")));
            let mut inner = self.inside(b);
            // Parameters are fixed in Kotlin.
            let changed: Vec<String> = ps
                .iter()
                .map(|p| self.name(*p))
                .filter(|x| !x.is_empty() && self.assigned_in(b, x))
                .map(|x| format!("var {0} = {0}", word(x)))
                .collect();
            if !changed.is_empty() {
                inner = format!("{}\n{inner}", changed.join("\n"));
            }
            self.leaves.pop();
            out.push(' ');
            out.push_str(&braces(&inner));
        }
        self.around = around;
        self.scopes.pop();
        out
    }
}

/// `(a, b)`, or one under the other when that is too long for a line.
fn parameters(all: &[String]) -> String {
    let long =
        all.iter().map(|a| a.len() + 2).sum::<usize>() > 90 || all.iter().any(|a| a.contains('\n'));
    if long {
        format!("(\n{}\n)", deeper(&all.join(",\n")))
    } else {
        format!("({})", all.join(", "))
    }
}

/// What is in a type's body, comments included.
fn members_of(n: Node<'_>) -> Vec<Node<'_>> {
    let all = field(n, "body").map(Conv::all).unwrap_or_default();
    all.into_iter()
        .flat_map(|k| {
            if k.kind() == "enum_body_declarations" {
                Conv::all(k)
            } else {
                vec![k]
            }
        })
        .collect()
}

fn empty_value(java: &str) -> &'static str {
    match java {
        "int" | "short" | "byte" => "0",
        "long" => "0L",
        "double" => "0.0",
        "float" => "0f",
        "boolean" => "false",
        "char" => "'\\u0000'",
        _ => "null",
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_lowercase().chain(c).collect())
        .unwrap_or_default()
}
