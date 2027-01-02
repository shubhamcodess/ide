//! Indexing, sharing between worktrees, text, symbol and file search.

mod common;

use common::*;
use core_index::TextQuery;

fn q(pattern: &str) -> TextQuery {
    TextQuery {
        pattern: pattern.to_owned(),
        ..TextQuery::default()
    }
}

#[test]
fn worktrees_share_content_and_search_works() {
    let w = world();
    let ix = indexer(&w.cache);
    let a = ix
        .index_worktree(&w.pay)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(a.files, 6, "{a:?}");
    assert_eq!(a.skipped, 1, "logo.bin is binary");
    let b = ix
        .index_worktree(&w.pay_wt)
        .unwrap_or_else(|e| unreachable!("{e}"));
    // Same repository: only the changed and new files are new content;
    // build/ is ignored.
    assert_eq!(b.files, 7, "{b:?}");
    assert_eq!(b.indexed, 2, "{b:?}");
    ix.index_worktree(&w.common)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(ix.pools().len(), 2, "pay and its worktree share one pool");

    // Literal, case-insensitive by default, across every worktree.
    let r = ix
        .search_text(&q("routing payments"), &[])
        .unwrap_or_else(|e| unreachable!("{e}"));
    let hits: Vec<(String, String)> = r
        .files
        .iter()
        .map(|f| {
            (
                f.root
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                f.path.clone(),
            )
        })
        .collect();
    assert!(
        hits.contains(&("pay".into(), "README.md".into())),
        "{hits:?}"
    );
    assert!(
        hits.contains(&(
            "pay-wt".into(),
            "src/main/java/com/acme/pay/PaymentRouter.java".into()
        )),
        "{hits:?}"
    );
    assert!(
        !hits.iter().any(|(_, p)| p == "logo.bin"),
        "binary files are not searched"
    );
    let readme = r
        .files
        .iter()
        .find(|f| f.path == "README.md")
        .unwrap_or_else(|| unreachable!());
    assert_eq!(
        (
            readme.matches[0].line,
            readme.matches[0].col,
            readme.matches[0].end_col
        ),
        (2, 0, 16)
    );

    // Case-sensitive regex limited to one worktree and to Java files.
    let mut rq = q(r"void \w+\(Object");
    rq.case_sensitive = true;
    rq.include = vec!["*.java".into()];
    let r = ix
        .search_text(&rq, std::slice::from_ref(&w.pay_wt))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(r.total, 2, "post and reverse: {r:?}");
    let r = ix
        .search_text(&rq, std::slice::from_ref(&w.pay))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(r.total, 1);

    // Whole word and exclude.
    let mut ww = q("Event");
    ww.whole_word = true;
    ww.case_sensitive = true;
    ww.exclude = vec!["**/events/**".into()];
    let r = ix
        .search_text(&ww, std::slice::from_ref(&w.common))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(r.files.len(), 1, "{r:?}");

    // Bad patterns are errors, not panics.
    assert!(ix.search_text(&q("(unclosed"), &[]).is_err());

    // Symbols: one hit per declaration, with a location per worktree.
    let s = ix
        .search_symbols("PayRou", &[], 10)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let top = s.first().unwrap_or_else(|| unreachable!("no hits"));
    assert_eq!(top.fqn, "com.acme.pay.PaymentRouter");
    assert_eq!(top.locations.len(), 2);
    let s = ix
        .search_symbols("retry", &[], 10)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        s.first().map(|h| h.fqn.as_str()),
        Some("com.acme.common.util.retry")
    );
    let s = ix
        .search_symbols("reverse", std::slice::from_ref(&w.pay), 10)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(
        s.iter().all(|h| h.name != "reverse"),
        "only in the other worktree"
    );

    // Wildcards, in names, in full names and in paths.
    let names = |q: &str| -> Vec<String> {
        ix.search_symbols(q, &[], 10)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .into_iter()
            .map(|h| h.fqn)
            .collect()
    };
    assert_eq!(names("*mentRou*")[0], "com.acme.pay.PaymentRouter");
    assert_eq!(names("pay?ent*er")[0], "com.acme.pay.PaymentRouter");
    assert_eq!(names("com.*.PaymentR*")[0], "com.acme.pay.PaymentRouter");
    assert!(names("com.*.common.PaymentR*").is_empty());
    let f = ix.find_files("*edger", std::slice::from_ref(&w.pay), 5);
    assert_eq!(
        f.first().map(|h| h.path.as_str()),
        Some("src/main/java/com/acme/pay/Ledger.java")
    );
    assert!(!ix.find_files("main/*/Led*.java", &[], 5).is_empty());
    assert!(ix.find_files("*Ledger.kt", &[], 5).is_empty());

    // Files.
    let f = ix.find_files("ledger", std::slice::from_ref(&w.pay), 5);
    assert_eq!(
        f.first().map(|h| h.path.as_str()),
        Some("src/main/java/com/acme/pay/Ledger.java")
    );
    let f = ix.find_files("pr", &[], 5);
    assert!(f.iter().any(|h| h.path.ends_with("PaymentRouter.java")));
}

#[test]
fn incremental_updates_and_persistence() {
    let w = world();
    {
        let ix = indexer(&w.cache);
        ix.index_worktree(&w.pay)
            .unwrap_or_else(|e| unreachable!("{e}"));
        write(
            &w.pay,
            "src/main/java/com/acme/pay/Fees.java",
            "package com.acme.pay;\n\npublic class FeeCalculator {}\n",
        );
        write(&w.pay, "README.md", "# Pay\n");
        std::fs::remove_file(w.pay.join("src/main/java/com/acme/pay/Ledger.java"))
            .unwrap_or_else(|e| unreachable!("{e}"));
        write(&w.pay, "build/Out.java", "class Out {}\n");
        let rep = ix
            .update_paths(
                &w.pay,
                &[
                    "src/main/java/com/acme/pay/Fees.java".into(),
                    "README.md".into(),
                    "src/main/java/com/acme/pay/Ledger.java".into(),
                    "build/Out.java".into(),
                    ".git/index".into(),
                ],
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(rep.files, 6, "{rep:?}");
        let s = ix
            .search_symbols("FeeCalc", &[], 5)
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(s.first().map(|h| h.name.as_str()), Some("FeeCalculator"));
        let s = ix
            .search_symbols("Ledger", &[], 5)
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(
            s.iter().all(|h| h.name != "Ledger"),
            "deleted file's symbols are gone: {s:?}"
        );
        let r = ix
            .search_text(&q("providers"), &[])
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(r.total, 0);
        assert!(
            ix.find_files("Out.java", &[], 5)
                .iter()
                .all(|h| !h.path.starts_with("build/"))
        );
        ix.flush().unwrap_or_else(|e| unreachable!("{e}"));
    }
    // A new indexer over the same cache reuses every stored content.
    let ix = indexer(&w.cache);
    let rep = ix
        .index_worktree(&w.pay)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(rep.indexed, 0, "{rep:?}");
    let s = ix
        .search_symbols("FeeCalc", &[], 5)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(s.len(), 1);
    assert!(
        ix.remove_worktree(&w.pay)
            .unwrap_or_else(|e| unreachable!("{e}"))
    );
    assert!(
        ix.search_symbols("FeeCalc", &[], 5)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .is_empty()
    );
    assert_eq!(ix.pools().first().map(|p| p.docs), Some(0));
}

#[test]
fn plain_directories_are_walked() {
    let tmp = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    write(
        tmp.path(),
        "a/Hello.java",
        "class Hello { void greet() {} }\n",
    );
    write(tmp.path(), "node_modules/x.js", "greet\n");
    write(tmp.path(), ".hidden/y.txt", "greet\n");
    let ix = indexer(&tmp.path().join("cache-outside"));
    let rep = ix
        .index_worktree(&tmp.path().join("a"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(rep.files, 1);
    let r = ix
        .search_text(&q("greet"), &[])
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(r.total, 1);
}

#[test]
fn a_folder_git_is_held_back_in_is_still_read() {
    let tmp = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let repo = tmp.path().join("held");
    write(&repo, "src/A.java", "class Held {}\n");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    // A partial clone may fetch while it is read, by a program its settings name.
    for (k, v) in [
        ("remote.origin.url", "ssh://host.invalid/a.git"),
        ("remote.origin.promisor", "true"),
        ("extensions.partialClone", "origin"),
        ("core.sshCommand", "never-run-this"),
    ] {
        git(&repo, &["config", k, v]);
    }
    let rep = indexer(&tmp.path().join("cache"))
        .index_worktree(&repo)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(rep.files, 1);
}
