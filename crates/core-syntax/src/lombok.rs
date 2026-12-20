//! Members Lombok will generate, derived from the annotations alone (no JVM,
//! ADR-0040). They join the outline marked `generated`, so the structure, the
//! symbol index and completion know them; each points at the field (or the
//! class name) it comes from.

use tree_sitter::{Node, Tree};

use crate::symbols::{OutlineItem, SymbolKind};
use crate::{LineIndex, Pos, Range};

struct Src<'a> {
    text: &'a str,
    lines: &'a LineIndex,
}

impl Src<'_> {
    fn of(&self, n: Node<'_>) -> &str {
        n.utf8_text(self.text.as_bytes()).unwrap_or_default()
    }
    fn range(&self, n: Node<'_>) -> Range {
        Range {
            start: self.lines.pos(self.text, n.start_byte()),
            end: self.lines.pos(self.text, n.end_byte()),
        }
    }
}

/// Annotations of a declaration: simple name and argument text.
type Annotations = Vec<(String, String)>;

struct Field {
    name: String,
    ty: String,
    is_final: bool,
    has_value: bool,
    notes: Annotations,
    range: Range,
    selection: Range,
}

fn children<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

fn modifiers(src: &Src<'_>, decl: Node<'_>) -> (Annotations, Vec<String>) {
    let mut notes = Vec::new();
    let mut words = Vec::new();
    for m in children(decl)
        .into_iter()
        .filter(|c| c.kind() == "modifiers")
        .flat_map(children)
    {
        if matches!(m.kind(), "annotation" | "marker_annotation") {
            let name = m.child_by_field_name("name").map_or("", |n| src.of(n));
            let name = name.rsplit('.').next().unwrap_or(name).to_owned();
            let args = m
                .child_by_field_name("arguments")
                .map_or("", |n| src.of(n))
                .to_owned();
            notes.push((name, args));
        } else {
            words.push(src.of(m).to_owned());
        }
    }
    (notes, words)
}

fn find<'a>(notes: &'a Annotations, names: &[&str]) -> Option<&'a str> {
    notes
        .iter()
        .find(|(n, _)| names.contains(&n.as_str()))
        .map(|(_, a)| a.as_str())
}

fn fields(src: &Src<'_>, body: Node<'_>) -> Vec<Field> {
    let mut out = Vec::new();
    for decl in members(body)
        .into_iter()
        .filter(|c| c.kind() == "field_declaration")
    {
        let (notes, words) = modifiers(src, decl);
        // Lombok leaves static fields and names starting with `$` alone.
        if words.iter().any(|w| w == "static") {
            continue;
        }
        let Some(ty) = decl.child_by_field_name("type") else {
            continue;
        };
        for v in children(decl)
            .into_iter()
            .filter(|c| c.kind() == "variable_declarator")
        {
            let Some(name) = v.child_by_field_name("name") else {
                continue;
            };
            if src.of(name).starts_with('$') {
                continue;
            }
            out.push(Field {
                name: src.of(name).to_owned(),
                ty: src.of(ty).split_whitespace().collect::<Vec<_>>().join(" "),
                is_final: words.iter().any(|w| w == "final"),
                has_value: v.child_by_field_name("value").is_some(),
                notes: notes.clone(),
                range: src.range(decl),
                selection: src.range(name),
            });
        }
    }
    out
}

/// Declarations of a type body; an enum keeps them one level down.
fn members<'t>(body: Node<'t>) -> Vec<Node<'t>> {
    children(body)
        .into_iter()
        .flat_map(|c| {
            if c.kind() == "enum_body_declarations" {
                children(c)
            } else {
                vec![c]
            }
        })
        .collect()
}

fn capital(name: &str) -> String {
    let mut c = name.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// `isActive` of a primitive boolean keeps its own `is`.
fn base(f: &Field) -> String {
    if f.ty == "boolean"
        && let Some(rest) = f.name.strip_prefix("is")
        && rest.starts_with(|c: char| !c.is_lowercase())
    {
        return rest.to_owned();
    }
    capital(&f.name)
}

const LOGGERS: &[&str] = &[
    "Slf4j",
    "XSlf4j",
    "Log",
    "Log4j",
    "Log4j2",
    "CommonsLog",
    "JBossLog",
    "Flogger",
    "CustomLog",
];

fn generate(src: &Src<'_>, class: Node<'_>, name: Node<'_>, body: Node<'_>) -> Vec<OutlineItem> {
    let (notes, _) = modifiers(src, class);
    let fields = fields(src, body);
    let written: Vec<String> = members(body)
        .into_iter()
        .filter(|c| c.kind() == "method_declaration")
        .filter_map(|c| c.child_by_field_name("name"))
        .map(|n| src.of(n).to_lowercase())
        .collect();
    let class_name = src.of(name).to_owned();
    let at_class = (src.range(name), src.range(name));
    let mut out: Vec<OutlineItem> = Vec::new();
    let mut add = |name: String, kind: SymbolKind, detail: String, at: (Range, Range)| {
        // A member written by hand wins (Lombok skips it, whatever its case).
        if kind == SymbolKind::Method && written.contains(&name.to_lowercase()) {
            return;
        }
        out.push(OutlineItem {
            name,
            kind,
            detail,
            range: at.0,
            selection: at.1,
            children: Vec::new(),
            generated: true,
        });
    };

    let data = find(&notes, &["Data"]).is_some();
    let value = find(&notes, &["Value"]).is_some();
    let accessors = find(&notes, &["Accessors"]).unwrap_or("");
    let spaceless = |a: &str| a.split_whitespace().collect::<String>();
    let fluent = spaceless(accessors).contains("fluent=true");
    let is_enum = class.kind() == "enum_declaration";
    let none = |a: &str| a.contains("NONE");

    for f in &fields {
        let at = (f.range, f.selection);
        let getter = find(&f.notes, &["Getter"])
            .or_else(|| find(&notes, &["Getter"]))
            .or((data || value).then_some(""));
        if getter.is_some_and(|a| !none(a)) {
            let n = if fluent {
                f.name.clone()
            } else if f.ty == "boolean" {
                format!("is{}", base(f))
            } else {
                format!("get{}", base(f))
            };
            add(n, SymbolKind::Method, "()".to_owned(), at);
        }
        let setter = find(&f.notes, &["Setter"]).or_else(|| {
            (!is_enum)
                .then(|| find(&notes, &["Setter"]).or(data.then_some("")))
                .flatten()
        });
        let param = format!("({} {})", f.ty, f.name);
        if setter.is_some_and(|a| !none(a)) && !f.is_final && !value {
            let n = if fluent {
                f.name.clone()
            } else {
                format!("set{}", base(f))
            };
            add(n, SymbolKind::Method, param.clone(), at);
        }
        let with =
            find(&f.notes, &["With", "Wither"]).or_else(|| find(&notes, &["With", "Wither"]));
        if with.is_some_and(|a| !none(a)) {
            add(format!("with{}", base(f)), SymbolKind::Method, param, at);
        }
    }

    let list = |pick: &dyn Fn(&Field) -> bool| {
        let p: Vec<String> = fields
            .iter()
            .filter(|f| pick(f))
            .map(|f| format!("{} {}", f.ty, f.name))
            .collect();
        format!("({})", p.join(", "))
    };
    if find(&notes, &["NoArgsConstructor"]).is_some() {
        add(
            class_name.clone(),
            SymbolKind::Constructor,
            "()".to_owned(),
            at_class,
        );
    }
    if find(&notes, &["AllArgsConstructor"]).is_some() || value {
        let all = list(&|f| !(f.has_value && (f.is_final || value)));
        add(class_name.clone(), SymbolKind::Constructor, all, at_class);
    }
    if find(&notes, &["RequiredArgsConstructor"]).is_some() {
        let required =
            list(&|f| !f.has_value && (f.is_final || find(&f.notes, &["NonNull"]).is_some()));
        add(
            class_name.clone(),
            SymbolKind::Constructor,
            required,
            at_class,
        );
    }
    if let Some(args) = find(&notes, &["Builder", "SuperBuilder"]) {
        add(
            "builder".to_owned(),
            SymbolKind::Method,
            "()".to_owned(),
            at_class,
        );
        if spaceless(args).contains("toBuilder=true") {
            add(
                "toBuilder".to_owned(),
                SymbolKind::Method,
                "()".to_owned(),
                at_class,
            );
        }
    }
    if notes.iter().any(|(n, _)| LOGGERS.contains(&n.as_str())) {
        add("log".to_owned(), SymbolKind::Field, String::new(), at_class);
    }
    out
}

fn attach(items: &mut [OutlineItem], at: Pos, made: &mut Vec<OutlineItem>) {
    for it in items {
        if it.kind.is_type() && it.selection.start == at {
            it.children.append(made);
            return;
        }
        attach(&mut it.children, at, made);
    }
}

/// Adds the generated members to the outline of a Java file that uses Lombok.
pub(crate) fn add(outline: &mut [OutlineItem], tree: &Tree, text: &str, lines: &LineIndex) {
    if !text.contains("lombok.") {
        return;
    }
    let src = Src { text, lines };
    let mut todo = vec![tree.root_node()];
    while let Some(n) = todo.pop() {
        for c in children(n) {
            if matches!(
                c.kind(),
                "class_declaration"
                    | "enum_declaration"
                    | "class_body"
                    | "enum_body"
                    | "enum_body_declarations"
                    | "interface_declaration"
                    | "interface_body"
                    | "record_declaration"
            ) {
                todo.push(c);
            }
        }
        if !matches!(n.kind(), "class_declaration" | "enum_declaration") {
            continue;
        }
        let (Some(name), Some(body)) =
            (n.child_by_field_name("name"), n.child_by_field_name("body"))
        else {
            continue;
        };
        let mut made = generate(&src, n, name, body);
        if !made.is_empty() {
            attach(outline, src.range(name).start, &mut made);
        }
    }
}
