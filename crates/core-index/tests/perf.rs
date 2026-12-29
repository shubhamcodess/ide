//! Search budgets from the northstar (§11): text search ≤ 300 ms warm
//! across 10 worktrees, symbol search ≤ 150 ms. Budgets are asserted in
//! release builds only (`cargo test --release -p core-index --test perf`);
//! debug runs use a smaller corpus and only check that search works.

mod common;

use std::time::Instant;

use common::*;
use core_index::TextQuery;

fn java_file(i: usize) -> String {
    let mut s = format!(
        "package com.acme.svc{m};\n\nimport java.util.List;\nimport com.acme.common.*;\n\n/** Handles part {i} of the order flow. */\npublic class OrderHandler{i} {{\n",
        m = i % 40
    );
    for j in 0..12 {
        s.push_str(&format!(
            "    private final List<String> items{j} = List.of(\"a{i}\", \"b{j}\");\n\n    public int computeTotal{j}(int qty, int price) {{\n        int total = qty * price + {j};\n        if (total > {i}) {{ return total - {j}; }}\n        return total;\n    }}\n\n"
        ));
    }
    s.push_str("}\n");
    s
}

#[test]
fn search_budgets() {
    let release = !cfg!(debug_assertions);
    let files = if release { 2500 } else { 150 };
    let worktrees = 10;
    let tmp = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let base = core_index::canonical(tmp.path());
    let main = base.join("svc");
    std::fs::create_dir_all(&main).unwrap_or_else(|e| unreachable!("{e}"));
    git(&main, &["init", "-q"]);
    for i in 0..files {
        write(
            &main,
            &format!("src/main/java/com/acme/svc{}/OrderHandler{i}.java", i % 40),
            &java_file(i),
        );
    }
    write(
        &main,
        "src/main/java/com/acme/svc0/PaymentRouterFactory.java",
        "package com.acme.svc0;\n\npublic class PaymentRouterFactory { String marker = \"needle_7Qz\"; }\n",
    );
    git(&main, &["add", "-A"]);
    git(&main, &["commit", "-q", "-m", "corpus"]);
    let mut roots = vec![main.clone()];
    for n in 1..worktrees {
        let wt = base.join(format!("svc-wt{n}"));
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                &format!("b{n}"),
                wt.to_string_lossy().as_ref(),
            ],
        );
        // Each worktree has its own change.
        write(
            &wt,
            &format!("src/main/java/com/acme/svc1/Change{n}.java"),
            &format!("package com.acme.svc1;\n\nclass Change{n} {{ int computeTotal99 = {n}; }}\n"),
        );
        roots.push(wt);
    }
    let ix = indexer(&base.join("cache"));
    let t = Instant::now();
    for r in &roots {
        ix.index_worktree(r).unwrap_or_else(|e| unreachable!("{e}"));
    }
    let index_ms = t.elapsed().as_millis();
    let pools = ix.pools();
    eprintln!("indexed {worktrees} worktrees x {files} files in {index_ms} ms; pools {pools:?}");

    let queries = [
        TextQuery {
            pattern: "needle_7Qz".into(),
            literal: true,
            ..TextQuery::default()
        },
        TextQuery {
            pattern: r"computeTotal1\d\(".into(),
            ..TextQuery::default()
        },
        TextQuery {
            pattern: "return total - 7".into(),
            literal: true,
            case_sensitive: true,
            max_results: 500,
            ..TextQuery::default()
        },
        TextQuery {
            pattern: r"items\d+ = List\.of".into(),
            max_results: 2000,
            ..TextQuery::default()
        },
    ];
    for q in &queries {
        ix.search_text(q, &[])
            .unwrap_or_else(|e| unreachable!("{e}")); // warm
        let mut worst = 0u128;
        for _ in 0..3 {
            let t = Instant::now();
            let r = ix
                .search_text(q, &[])
                .unwrap_or_else(|e| unreachable!("{e}"));
            worst = worst.max(t.elapsed().as_millis());
            assert!(r.total > 0, "{}", q.pattern);
        }
        eprintln!("text {:?}: {worst} ms", q.pattern);
        if release {
            assert!(worst <= 300, "text search {:?} took {worst} ms", q.pattern);
        }
    }
    let r = ix
        .search_text(&queries[0], &[])
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(r.files.len(), worktrees, "one hit per worktree");

    for sq in [
        "PayRouFac",
        "computeTotal",
        "OrderHandler12",
        "ordhan",
        "*Handler*2",
    ] {
        ix.search_symbols(sq, &[], 50)
            .unwrap_or_else(|e| unreachable!("{e}"));
        let mut worst = 0u128;
        for _ in 0..3 {
            let t = Instant::now();
            let s = ix
                .search_symbols(sq, &[], 50)
                .unwrap_or_else(|e| unreachable!("{e}"));
            worst = worst.max(t.elapsed().as_millis());
            assert!(!s.is_empty(), "{sq}");
        }
        eprintln!("symbols {sq:?}: {worst} ms");
        if release {
            assert!(worst <= 150, "symbol search {sq:?} took {worst} ms");
        }
    }
    let s = ix
        .search_symbols("PayRouFac", &[], 5)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(s.first().map(|h| h.locations.len()), Some(worktrees));

    let t = Instant::now();
    let f = ix.find_files("OrdHan12", &[], 50);
    eprintln!("files: {} ms", t.elapsed().as_millis());
    assert!(!f.is_empty());
}
