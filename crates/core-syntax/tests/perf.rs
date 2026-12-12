//! Keystroke path on a 5,000-line file: one incremental edit plus the
//! visible tokens. Budgets are asserted in release builds only
//! (`cargo test --release`); debug builds just run the code.

use std::time::{Duration, Instant};

use core_syntax::{Document, Pos, Range, Registry, TextEdit};

fn big_java(lines: usize) -> String {
    let mut s = String::from("package perf;\n\nimport java.util.List;\n\npublic class Big {\n");
    let mut n = 5;
    let mut i = 0;
    while n < lines - 1 {
        s.push_str(&format!(
            "    /** Method {i}. */\n    public int m{i}(int a, String b) {{\n        int x = a * {i} + b.length(); // calc\n        return x > 10 ? x : \"s{i}\".length();\n    }}\n\n"
        ));
        n += 6;
        i += 1;
    }
    s.push_str("}\n");
    s
}

fn p99(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[(v.len() * 99 / 100).min(v.len() - 1)]
}

#[test]
fn keystroke_on_5k_lines() {
    let lang = Registry::new()
        .with(&mod_lang_java::spec())
        .ok()
        .and_then(|r| r.by_id("java"));
    let Some(lang) = lang else { unreachable!() };
    let text = big_java(5_000);
    let t0 = Instant::now();
    let Ok(mut doc) = Document::new(lang, text) else {
        unreachable!()
    };
    let open = t0.elapsed();
    assert!(doc.lines().line_count() >= 5_000);

    let mut samples = Vec::new();
    for k in 0..200u32 {
        let line = 2_500 + (k % 50) * 6 + 2;
        let t = Instant::now();
        let edit = TextEdit {
            range: Range {
                start: Pos::new(line, 16),
                end: Pos::new(line, 16),
            },
            text: "y".to_owned(),
        };
        assert!(doc.edit(&[edit]).is_ok());
        let toks = doc.tokens_in_lines(line.saturating_sub(30), line + 30);
        samples.push(t.elapsed());
        assert!(!toks.is_empty());
    }
    let p = p99(samples);
    let t = Instant::now();
    let outline = doc.outline();
    let folds = doc.folding();
    let rest = t.elapsed();
    assert!(outline[1].children.len() > 800);
    assert!(folds.len() > 800);
    eprintln!("open {open:?}, keystroke p99 {p:?}, outline+folds {rest:?}");
    if !cfg!(debug_assertions) {
        assert!(open < Duration::from_millis(150), "open took {open:?}");
        assert!(p < Duration::from_millis(8), "keystroke p99 {p:?}");
    }
}
