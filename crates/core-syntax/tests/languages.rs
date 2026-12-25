//! Java and Kotlin through the engine: tokens, outline, folding, edits.

use std::path::Path;

use core_syntax::{
    Document, FoldKind, Pos, Range, Registry, SymbolKind, TextEdit, Token, TokenKind,
};

fn registry() -> Registry {
    Registry::new()
        .with(&mod_lang_java::spec())
        .and_then(|r| r.with(&mod_lang_kotlin::spec()))
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn doc(lang: &str, text: &str) -> Document {
    let lang = registry().by_id(lang).unwrap_or_else(|| unreachable!());
    Document::new(lang, text.to_owned()).unwrap_or_else(|e| unreachable!("{e}"))
}

fn kind_of(doc: &Document, toks: &[Token], word: &str) -> Option<TokenKind> {
    let byte = doc.text().find(word)?;
    let p = doc.pos(byte);
    toks.iter()
        .find(|t| t.start.line == p.line && t.start.col <= p.col && p.col < t.start.col + t.len)
        .map(|t| t.kind)
}

const JAVA: &str = r#"package com.acme.pay;

import java.util.List;
import java.util.Map;

/**
 * Routes payments.
 */
@Service
public class PaymentRouter implements Router {
    private static final int MAX_RETRIES = 3;
    private final Map<String, Long> limits, caps;

    public PaymentRouter(Map<String, Long> limits) {
        this.limits = limits;
    }

    @Override
    public boolean route(String id, long amount) {
        String msg = "id=\n" + id;
        return amount < MAX_RETRIES && limits.containsKey(id);
    }

    enum Mode { FAST, SAFE }

    record Result(String id, boolean ok) {}
}

interface Router { boolean route(String id, long amount); }
"#;

#[test]
fn java_tokens_outline_folds() {
    let d = doc("java", JAVA);
    let toks = d.tokens();
    assert_eq!(kind_of(&d, &toks, "package"), Some(TokenKind::Keyword));
    assert_eq!(kind_of(&d, &toks, "com.acme"), Some(TokenKind::Namespace));
    assert_eq!(kind_of(&d, &toks, "Routes"), Some(TokenKind::Comment));
    assert_eq!(kind_of(&d, &toks, "Service"), Some(TokenKind::Annotation));
    assert_eq!(kind_of(&d, &toks, "PaymentRouter"), Some(TokenKind::Type));
    assert_eq!(kind_of(&d, &toks, "MAX_RETRIES"), Some(TokenKind::Property));
    assert_eq!(kind_of(&d, &toks, "route("), Some(TokenKind::Function));
    assert_eq!(kind_of(&d, &toks, "id=\\n"), Some(TokenKind::String));
    assert_eq!(kind_of(&d, &toks, "\\n"), Some(TokenKind::Escape));
    assert_eq!(kind_of(&d, &toks, "3;"), Some(TokenKind::Number));
    assert_eq!(kind_of(&d, &toks, "FAST"), Some(TokenKind::Constant));
    assert_eq!(kind_of(&d, &toks, "containsKey"), Some(TokenKind::Function));
    // Tokens never span lines: the Javadoc comment is cut per line.
    assert!(toks.iter().filter(|t| t.kind == TokenKind::Comment).count() >= 3);
    let enc = core_syntax::encode_tokens(&toks);
    assert_eq!(enc.len(), toks.len() * 4);

    let outline = d.outline();
    let names: Vec<(&str, SymbolKind)> =
        outline.iter().map(|o| (o.name.as_str(), o.kind)).collect();
    assert_eq!(
        names,
        vec![
            ("com.acme.pay", SymbolKind::Package),
            ("PaymentRouter", SymbolKind::Class),
            ("Router", SymbolKind::Interface),
        ]
    );
    let class = &outline[1];
    let members: Vec<(&str, SymbolKind)> = class
        .children
        .iter()
        .map(|o| (o.name.as_str(), o.kind))
        .collect();
    assert_eq!(
        members,
        vec![
            ("MAX_RETRIES", SymbolKind::Field),
            ("limits", SymbolKind::Field),
            ("caps", SymbolKind::Field),
            ("PaymentRouter", SymbolKind::Constructor),
            ("route", SymbolKind::Method),
            ("Mode", SymbolKind::Enum),
            ("Result", SymbolKind::Record),
        ]
    );
    assert_eq!(class.children[4].detail, "(String id, long amount)");
    assert_eq!(class.children[5].children.len(), 2);
    assert_eq!(class.selection.start, Pos::new(9, 13));

    let syms = d.symbols();
    let fast = syms.iter().find(|s| s.name == "FAST");
    assert_eq!(
        fast.map(|s| s.container.as_str()),
        Some("PaymentRouter.Mode")
    );

    let folds = d.folding();
    assert!(
        folds
            .iter()
            .any(|f| f.kind == FoldKind::Imports && f.start.line == 2 && f.end.line == 3)
    );
    assert!(
        folds
            .iter()
            .any(|f| f.kind == FoldKind::Comment && f.start.line == 5)
    );
    assert!(
        folds
            .iter()
            .any(|f| f.kind == FoldKind::Region && f.start.line == 9)
    );
    assert!(d.issues().is_empty());
}

const KOTLIN: &str = r#"package com.acme.pay

import kotlin.math.max
import kotlin.math.min

/** A payment. */
@Service
data class Payment(val id: String, var amount: Long = 0) : Base(), Api {
    companion object {
        const val MAX = 10
    }

    fun total(x: Int): Int {
        return max(x, MAX) + 1
    }

    val label: String get() = "p${id}\n"

    enum class Kind { A, B }
}

interface Api {
    fun go()
}

object Registry {
    fun all(): List<Payment> = emptyList()
}

fun <T> top(t: T): T = t
typealias Id = String
"#;

#[test]
fn kotlin_tokens_outline_folds() {
    let d = doc("kotlin", KOTLIN);
    let toks = d.tokens();
    assert_eq!(kind_of(&d, &toks, "data"), Some(TokenKind::Keyword));
    assert_eq!(kind_of(&d, &toks, "fun total"), Some(TokenKind::Keyword));
    assert_eq!(kind_of(&d, &toks, "total"), Some(TokenKind::Function));
    assert_eq!(kind_of(&d, &toks, "Service"), Some(TokenKind::Annotation));
    assert_eq!(kind_of(&d, &toks, "MAX ="), Some(TokenKind::Constant));
    assert_eq!(kind_of(&d, &toks, "\"p"), Some(TokenKind::String));
    assert_eq!(kind_of(&d, &toks, "${"), Some(TokenKind::Escape));
    // The interpolated expression is not coloured as a string.
    assert_ne!(kind_of(&d, &toks, "id}"), Some(TokenKind::String));
    assert_eq!(
        kind_of(&d, &toks, "kotlin.math"),
        Some(TokenKind::Namespace)
    );

    let outline = d.outline();
    let top: Vec<(&str, SymbolKind)> = outline.iter().map(|o| (o.name.as_str(), o.kind)).collect();
    assert_eq!(
        top,
        vec![
            ("com.acme.pay", SymbolKind::Package),
            ("Payment", SymbolKind::Class),
            ("Api", SymbolKind::Interface),
            ("Registry", SymbolKind::Object),
            ("top", SymbolKind::Function),
            ("Id", SymbolKind::TypeAlias),
        ]
    );
    let members: Vec<(&str, SymbolKind)> = outline[1]
        .children
        .iter()
        .map(|o| (o.name.as_str(), o.kind))
        .collect();
    assert_eq!(
        members,
        vec![
            ("id", SymbolKind::Property),
            ("amount", SymbolKind::Property),
            ("Companion", SymbolKind::Object),
            ("total", SymbolKind::Method),
            ("label", SymbolKind::Property),
            ("Kind", SymbolKind::Enum),
        ]
    );
    assert_eq!(
        outline[1].children[2].children[0].kind,
        SymbolKind::Constant
    );
    assert_eq!(outline[3].children[0].kind, SymbolKind::Method);
    assert!(d.folding().iter().any(|f| f.kind == FoldKind::Imports));
}

#[test]
fn incremental_edits_match_a_fresh_parse() {
    let mut d = doc("java", JAVA);
    let line = 19u32; // `String msg = ...`
    d.edit(&[
        TextEdit {
            range: Range {
                start: Pos::new(line, 8),
                end: Pos::new(line, 14),
            },
            text: "CharSequence".to_owned(),
        },
        TextEdit {
            range: Range {
                start: Pos::new(0, 0),
                end: Pos::new(0, 0),
            },
            text: "// head\n".to_owned(),
        },
    ])
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(d.version(), 2);
    assert!(d.text().contains("CharSequence msg"));
    let fresh = doc("java", d.text());
    assert_eq!(d.tokens(), fresh.tokens());
    assert_eq!(d.outline(), fresh.outline());

    // Breaking the syntax reports an issue; a bad position is refused.
    d.edit(&[TextEdit {
        range: Range {
            start: Pos::new(1, 0),
            end: Pos::new(1, 0),
        },
        text: "class {{ ".to_owned(),
    }])
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(!d.issues().is_empty());
    let bad = d.edit(&[TextEdit {
        range: Range {
            start: Pos::new(999, 0),
            end: Pos::new(999, 0),
        },
        text: "x".to_owned(),
    }]);
    assert!(bad.is_err());
    assert_eq!(d.version(), 3);

    // Viewport tokens are the slice of the full token list.
    let all = d.tokens();
    let part = d.tokens_in_lines(10, 12);
    let expected: Vec<Token> = all
        .into_iter()
        .filter(|t| (10..=12).contains(&t.start.line))
        .collect();
    assert_eq!(part, expected);
}

#[test]
fn registry_by_extension() {
    let r = registry();
    assert_eq!(
        r.for_path(Path::new("a/B.java")).map(|l| l.id()),
        Some("java")
    );
    assert_eq!(
        r.for_path(Path::new("build.gradle.KTS")).map(|l| l.id()),
        Some("kotlin")
    );
    assert!(r.for_path(Path::new("README.md")).is_none());
}

#[test]
fn imports_and_references() {
    let java = doc(
        "java",
        "package a.b;\nimport x.y.Z;\nimport x.y.*;\nimport static x.y.Z.go;\nimport static x.y.Z.*;\nclass A { Z.Inner f; java.util.List<String> l; void m() { limits.containsKey(id); foo().bar(); } }\n",
    );
    let info = java.file_info();
    assert_eq!(info.package, "a.b");
    let imps: Vec<(&str, bool, bool)> = info
        .imports
        .iter()
        .map(|i| (i.path.as_str(), i.wildcard, i.is_static))
        .collect();
    assert_eq!(
        imps,
        vec![
            ("x.y.Z", false, false),
            ("x.y", true, false),
            ("x.y.Z.go", false, true),
            ("x.y.Z", true, true)
        ]
    );
    assert_eq!(info.imports[0].binds(), Some("Z"));
    assert_eq!(info.imports[1].binds(), None);

    let at = |d: &Document, word: &str, skip: usize| {
        let byte = d.text().find(word).unwrap_or_default() + skip;
        d.reference_at(d.pos(byte))
    };
    let r = at(&java, "Inner", 1).unwrap_or_else(|| unreachable!());
    assert_eq!(
        (r.name.as_str(), r.qualifier.clone()),
        ("Inner", vec!["Z".to_owned()])
    );
    let r = at(&java, "List<", 0).unwrap_or_else(|| unreachable!());
    assert_eq!(r.qualifier, vec!["java".to_owned(), "util".to_owned()]);
    let r = at(&java, "util.List", 1).unwrap_or_else(|| unreachable!());
    assert_eq!(
        (r.name.as_str(), r.qualifier.clone()),
        ("util", vec!["java".to_owned()])
    );
    let r = at(&java, "containsKey", 0).unwrap_or_else(|| unreachable!());
    assert_eq!(r.qualifier, vec!["limits".to_owned()]);
    let r = at(&java, "bar()", 0).unwrap_or_else(|| unreachable!());
    assert!(r.on_expression);
    // Cursor right after a name still finds it.
    let r = at(&java, "Z.Inner", 1).unwrap_or_else(|| unreachable!());
    assert_eq!(r.name, "Z");

    let kt = doc(
        "kotlin",
        "package a.b\nimport x.y.Z\nimport x.y.*\nimport x.y.Z as Q\nfun f() { val m: Map.Entry<String, Int>? = null; x.y.top(); Q() }\n",
    );
    let info = kt.file_info();
    assert_eq!(info.package, "a.b");
    assert_eq!(info.imports.len(), 3);
    assert!(info.imports[1].wildcard);
    assert_eq!(info.imports[2].binds(), Some("Q"));
    let r = at(&kt, "Entry", 0).unwrap_or_else(|| unreachable!());
    assert_eq!(r.qualifier, vec!["Map".to_owned()]);
    let r = at(&kt, "top", 0).unwrap_or_else(|| unreachable!());
    assert_eq!(r.qualifier, vec!["x".to_owned(), "y".to_owned()]);
}

#[test]
fn kotlin_variables_of_a_body_are_no_members() {
    let text = "val top = 1\nenum class E {\n    A;\n    val e = 1\n    fun f() {\n        val inner = 2\n        run { val deep = 3 }\n    }\n}\nobject O {\n    val o = 1\n    init { val i = 1 }\n}\n";
    let names: Vec<String> = doc("kotlin", text)
        .symbols()
        .into_iter()
        .filter(|s| s.kind == SymbolKind::Property)
        .map(|s| s.name)
        .collect();
    assert_eq!(names, vec!["top", "e", "o"]);
}

#[test]
fn kotlin_multi_dollar_strings_keep_the_outline() {
    let text = "class Topology(\n    @Value($$\"${topic.name}\") topic: String,\n) {\n    fun build() = 1\n}\n";
    let mut d = doc("kotlin", text);
    let names =
        |d: &Document| -> Vec<String> { d.symbols().iter().map(|s| s.name.clone()).collect() };
    assert!(
        names(&d).contains(&"Topology".to_owned()),
        "{:?}",
        names(&d)
    );
    assert!(names(&d).contains(&"build".to_owned()));
    // The text itself is unchanged.
    assert_eq!(d.text(), text);
    // Edits keep working, before and after the string goes away.
    d.edit(&[TextEdit {
        range: Range {
            start: Pos { line: 3, col: 8 },
            end: Pos { line: 3, col: 13 },
        },
        text: "make".to_owned(),
    }])
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(names(&d).contains(&"make".to_owned()), "{:?}", names(&d));
    d.edit(&[TextEdit {
        range: Range {
            start: Pos { line: 1, col: 4 },
            end: Pos { line: 1, col: 33 },
        },
        text: String::new(),
    }])
    .unwrap_or_else(|e| unreachable!("{e}"));
    let fresh = doc("kotlin", d.text());
    assert_eq!(d.outline(), fresh.outline());
    assert!(
        names(&d).contains(&"Topology".to_owned()),
        "{:?}",
        names(&d)
    );
}

const ORDER: &str = "package a;\nimport lombok.*;\n@Data\n@Builder(toBuilder = true)\n@AllArgsConstructor\n@Slf4j\npublic class Order {\n  private static int count;\n  private final Long id;\n  private boolean isPaid;\n  @Getter(AccessLevel.NONE) private String secret;\n  private java.util.List<String> lines;\n  public String getLines() { return \"\"; }\n  static class Plain { int x; }\n}\n";

#[test]
fn lombok_members_in_the_outline() {
    let d = doc("java", ORDER);
    let outline = d.outline();
    let made: Vec<String> = outline
        .iter()
        .flat_map(|i| &i.children)
        .filter(|c| c.generated)
        .map(|c| format!("{}{}", c.name, c.detail))
        .collect();
    assert_eq!(
        made,
        [
            "getId()",
            "isPaid()",
            "setPaid(boolean isPaid)",
            "setSecret(String secret)",
            "setLines(java.util.List<String> lines)",
            "Order(Long id, boolean isPaid, String secret, java.util.List<String> lines)",
            "builder()",
            "toBuilder()",
            "log",
        ]
    );
    // A generated member points at its field.
    let order = outline
        .iter()
        .find(|i| i.name == "Order")
        .unwrap_or_else(|| unreachable!());
    let get = order
        .children
        .iter()
        .find(|c| c.name == "getId")
        .unwrap_or_else(|| unreachable!());
    assert_eq!(get.selection.start.line, 8);
    // Nothing without Lombok.
    let plain = doc("java", "@Data class A { int x; }");
    assert!(
        !plain
            .outline()
            .iter()
            .flat_map(|i| &i.children)
            .any(|c| c.generated)
    );
}

#[test]
fn the_type_before_the_dot() {
    let ty = |text: &str| {
        let at = text.find('|').unwrap_or_else(|| unreachable!());
        let d = doc("java", &text.replace('|', ""));
        d.receiver_type(d.pos(at))
    };
    let t = |s: &str| Some(s.to_owned());
    assert_eq!(ty("class S { void a(Order o) { o.| } }"), t("Order"));
    assert_eq!(ty("class S { void a(Order o) { o.getI| } }"), t("Order"));
    assert_eq!(
        ty("class S { Order o; void a() { String o = \"\"; o.| } }"),
        t("String")
    );
    assert_eq!(
        ty("class S { Order o; void a() { String o = \"\"; this.o.| } }"),
        t("Order")
    );
    assert_eq!(
        ty("class S { void a() { var o = new Order(); o.|\n } }"),
        t("Order")
    );
    assert_eq!(
        ty("class S { void a(List<Order> l) { for (Order x : l) { x.| } } }"),
        t("Order")
    );
    assert_eq!(ty("class S { void a(List<Order> l) { l.| } }"), t("List"));
    assert_eq!(ty("class S { void a() { this.| } }"), t("S"));
    assert_eq!(ty("class S { void a() { Order.| } }"), t("Order"));
    assert_eq!(ty("class S { void b(Order o) {} void a() { o.| } }"), None);
    assert_eq!(ty("class S { void a() { find().| } }"), None);
}

/// What each step of growing from the cursor (`|`) selects.
fn grown(lang: &str, text: &str) -> Vec<String> {
    let at = text.find('|').unwrap_or_default();
    let d = doc(lang, &text.replacen('|', "", 1));
    let p = d.pos(at);
    let all = d.around(Range { start: p, end: p }).unwrap_or_default();
    all.iter()
        .map(|r| {
            let b = |p| d.lines().byte(d.text(), p).unwrap_or_default();
            d.text().get(b(r.start)..b(r.end)).unwrap_or("").to_owned()
        })
        .collect()
}

#[test]
fn a_selection_grows_by_what_the_code_means() {
    let java = "class A {\n    // Adds.\n    int add(int a) {\n        return sum(a, \"one t|wo\");\n    }\n}\n";
    let g = grown("java", java);
    assert_eq!(
        g[..5],
        [
            "one two",
            "\"one two\"",
            "a, \"one two\"",
            "(a, \"one two\")",
            "sum(a, \"one two\")"
        ]
    );
    assert!(g.contains(&"return sum(a, \"one two\");".to_owned()));
    assert!(
        g.iter()
            .any(|s| s.starts_with("// Adds.\n    int add") && s.ends_with('}')),
        "{g:#?}"
    );
    assert_eq!(g.last().map(String::len), Some(java.len() - 1));

    let kotlin = "class A {\n    /** Adds. */\n    fun add(a: Int): Int {\n        return sum(ab|, 2)\n    }\n}\n";
    let g = grown("kotlin", kotlin);
    assert_eq!(g[..3], ["ab", "ab, 2", "(ab, 2)"]);
    assert!(g.contains(&"sum(ab, 2)".to_owned()));
    assert!(g.iter().any(|s| s.starts_with("/** Adds. */\n    fun add")));
}

/// The values that end at the cursor, `=` before one that is the whole statement.
fn ending(lang: &str, body: &str) -> Vec<String> {
    let text = match lang {
        "java" => format!("class A {{\n  void f() {{\n    {body}\n  }}\n}}\n"),
        _ => format!("class A {{\n  fun f() {{\n    {body}\n  }}\n}}\n"),
    };
    let at = text.find('|').unwrap_or_default();
    let d = doc(lang, &text.replacen('|', "", 1));
    d.ending_at(d.pos(at))
        .unwrap_or_default()
        .iter()
        .map(|e| {
            let b = d.lines().byte(d.text(), e.range.start).unwrap_or_default();
            format!(
                "{}{}{}",
                if e.whole { "=" } else { "" },
                d.text().get(b..at).unwrap_or(""),
                if e.statement.is_some() { "" } else { " (in)" }
            )
        })
        .collect()
}

#[test]
fn the_values_before_a_dot_are_known() {
    for lang in ["java", "kotlin"] {
        assert_eq!(ending(lang, "users|"), ["=users"], "{lang}");
        assert_eq!(
            ending(lang, "repo.find(1).name()|"),
            ["=repo.find(1).name()"],
            "{lang}"
        );
        assert_eq!(ending(lang, "a > b|"), ["b", "=a > b"], "{lang}");
        assert_eq!(
            ending(lang, "save(user.name()|)"),
            ["user.name()"],
            "{lang}"
        );
        assert_eq!(
            ending(lang, "while (a.ok()|) { }"),
            ["a.ok() (in)"],
            "{lang}"
        );
    }
    assert_eq!(ending("java", "return a + b|;"), ["b", "a + b"]);
    assert_eq!(ending("java", "new Order(1)|"), ["=new Order(1)"]);
    assert_eq!(ending("java", "run(() -> job.now()|);"), ["job.now() (in)"]);
    assert_eq!(ending("kotlin", "user?.name|"), ["=user?.name"]);
}
