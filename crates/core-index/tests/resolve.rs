//! Tier 0 import resolution across repositories (ADR 0012).

mod common;

use common::*;
use core_index::{Indexer, Resolution, ResolutionStatus as S, ResolvedVia as V};

const ROUTER_PATH: &str = "src/main/java/com/acme/pay/PaymentRouter.java";
const NOTIFIER_PATH: &str = "src/main/kotlin/com/acme/pay/Notifier.kt";

fn setup() -> (World, Indexer) {
    let w = world();
    let ix = indexer(&w.cache);
    for root in [&w.pay, &w.pay_wt, &w.common] {
        ix.index_worktree(root)
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    (w, ix)
}

fn at(ix: &Indexer, w: &World, path: &str, text: &str, needle: &str, offset: usize) -> Resolution {
    ix.resolve(&w.pay, path, text, pos_of(text, needle, offset))
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn fqns(r: &Resolution) -> Vec<&str> {
    r.targets.iter().map(|t| t.fqn.as_str()).collect()
}

#[test]
fn java_rules() {
    let (w, ix) = setup();
    let t = ROUTER;

    // Explicit import, declared in another repository.
    let r = at(&ix, &w, ROUTER_PATH, t, "Money route", 0);
    assert_eq!((r.status, r.via), (S::Resolved, Some(V::Import)), "{r:?}");
    assert_eq!(fqns(&r), ["com.acme.common.Money"]);
    assert!(r.targets[0].locations[0].root.ends_with("common"));

    // Same package; the requester's worktree comes first, the changed copy
    // in the other worktree is listed too.
    let r = at(&ix, &w, ROUTER_PATH, t, "Ledger ledger", 0);
    assert_eq!(
        (r.status, r.via),
        (S::Resolved, Some(V::SamePackage)),
        "{r:?}"
    );
    let roots: Vec<_> = r.targets[0]
        .locations
        .iter()
        .map(|l| l.root.clone())
        .collect();
    assert_eq!(roots, [w.pay.clone(), w.pay_wt.clone()]);

    // Two wildcard imports both declare Event: ambiguous, never a guess.
    let r = at(&ix, &w, ROUTER_PATH, t, "Event e", 0);
    assert_eq!(
        (r.status, r.via),
        (S::Ambiguous, Some(V::WildcardImport)),
        "{r:?}"
    );
    assert_eq!(fqns(&r), ["com.acme.common.Event", "com.acme.events.Event"]);

    // Imported but not in any worktree: a library.
    let r = at(&ix, &w, ROUTER_PATH, t, "Logger log", 0);
    assert_eq!(r.status, S::External, "{r:?}");
    assert_eq!(r.import.as_deref(), Some("org.slf4j.Logger"));

    // java.lang is not indexed: unresolved, with where it may come from.
    let r = at(&ix, &w, ROUTER_PATH, t, "String s", 0);
    assert_eq!(r.status, S::Unresolved, "{r:?}");
    assert!(r.maybe_from.contains(&"java.lang".to_owned()));

    // Nested type through its imported outer type.
    let r = at(&ix, &w, ROUTER_PATH, t, "Currency c", 0);
    assert_eq!(
        (r.status, r.via),
        (S::Resolved, Some(V::Qualified)),
        "{r:?}"
    );
    assert_eq!(fqns(&r), ["com.acme.common.Money.Currency"]);

    // Static member through its type.
    let r = at(&ix, &w, ROUTER_PATH, t, "of(1)", 0);
    assert_eq!(fqns(&r), ["com.acme.common.Money.of"], "{r:?}");

    // Member of a variable: the owner type needs Tier 1, so name only.
    let r = at(&ix, &w, ROUTER_PATH, t, "post(amount)", 0);
    assert_eq!(r.status, S::Approximate, "{r:?}");
    assert_eq!(fqns(&r), ["com.acme.pay.Ledger.post"]);

    // Same file.
    let r = at(&ix, &w, ROUTER_PATH, t, "ledger.post", 0);
    assert_eq!((r.status, r.via), (S::Resolved, Some(V::SameFile)), "{r:?}");
    assert_eq!(r.targets[0].locations[0].path, ROUTER_PATH);
}

#[test]
fn kotlin_rules() {
    let (w, ix) = setup();
    let t = NOTIFIER;

    // Imported top-level function.
    let r = at(&ix, &w, NOTIFIER_PATH, t, "retry(3)", 0);
    assert_eq!((r.status, r.via), (S::Resolved, Some(V::Import)), "{r:?}");
    assert_eq!(fqns(&r), ["com.acme.common.util.retry"]);

    // Import alias.
    let r = at(&ix, &w, NOTIFIER_PATH, t, "Wait(10)", 0);
    assert_eq!((r.status, r.via), (S::Resolved, Some(V::Alias)), "{r:?}");
    assert_eq!(fqns(&r), ["com.acme.common.util.Backoff"]);

    // Same package, declared in Java.
    let r = at(&ix, &w, NOTIFIER_PATH, t, "PaymentRouter()", 0);
    assert_eq!(
        (r.status, r.via),
        (S::Resolved, Some(V::SamePackage)),
        "{r:?}"
    );

    // Default imports are not indexed.
    let r = at(&ix, &w, NOTIFIER_PATH, t, "println", 0);
    assert_eq!(r.status, S::Unresolved, "{r:?}");
    assert!(r.maybe_from.contains(&"kotlin.io".to_owned()));
}

#[test]
fn unsaved_text_is_used() {
    let (w, ix) = setup();
    let text = ROUTER.replace(
        "import com.acme.common.Money;\n",
        "import com.acme.common.Money;\nimport com.acme.pay.Ledger;\n",
    );
    let r = at(&ix, &w, ROUTER_PATH, &text, "Ledger ledger", 0);
    assert_eq!(r.via, Some(V::Import), "{r:?}");
    let r = ix
        .resolve(
            &w.pay,
            "notes.txt",
            "hello",
            core_syntax::Pos { line: 0, col: 1 },
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(r.status, S::Unresolved);
}

#[test]
fn members_after_a_dot_with_lombok_and_a_superclass() {
    let t = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let root = t.path().join("repo");
    let put = |rel: &str, text: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap_or(&root))
            .unwrap_or_else(|e| unreachable!("{e}"));
        std::fs::write(p, text).unwrap_or_else(|e| unreachable!("{e}"));
    };
    put(
        "a/Base.java",
        "package a;\nimport lombok.Getter;\n@Getter\npublic class Base {\n  private Long id;\n}\n",
    );
    put(
        "b/Order.java",
        "package b;\nimport a.Base;\nimport lombok.Data;\n@Data\npublic class Order extends Base {\n  private String name;\n  void ship() {}\n}\n",
    );
    let ix = indexer(&t.path().join("cache"));
    ix.index_worktree(&root)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let text = "package c;\nimport b.Order;\nclass Shop {\n  void run(Order order) {\n    order.\n  }\n}\n";
    let pos = core_syntax::Pos { line: 4, col: 10 };
    let got = ix
        .members(&root, "c/Shop.java", text, pos)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let names: Vec<&str> = got.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["name", "ship", "getName", "setName", "id", "getId"]);
    assert!(got[2].generated && !got[1].generated);
    assert_eq!(got[5].class, "Base");
    // A Lombok builder chain, with nested calls in its arguments.
    put(
        "b/Item.java",
        "package b;\nimport lombok.Builder;\n@Builder\npublic class Item {\n  private Long id;\n  private String name;\n}\n",
    );
    ix.index_worktree(&root)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let chain = |code: &str| {
        let text = format!(
            "package c;\nimport b.Item;\nclass Shop {{\n  void run() {{\n{code}\n  }}\n}}\n"
        );
        let pos = core_syntax::Pos {
            line: 4,
            col: u32::try_from(code.len()).unwrap_or(0),
        };
        ix.members(&root, "c/Shop.java", &text, pos)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .iter()
            .map(|m| m.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(chain("Item.builder()."), ["id", "name", "build"]);
    assert_eq!(
        chain("Item.builder().id(f(1, g())).na"),
        ["id", "name", "build"]
    );
    assert!(chain("Item.builder().id(1).build().").is_empty());
}
