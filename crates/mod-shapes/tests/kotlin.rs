//! Java written as Kotlin. `Shop` was compiled with Kotlin 2.1 and prints the
//! same as the Java; set `KOTLIN_HOME` (a Kotlin compiler) to check that again,
//! and `UPDATE=1` to write the expected files anew.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

use mod_shapes::kotlin::convert;

fn at(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/kotlin")
        .join(name)
}

fn body(java: &str) -> String {
    let k = convert(&format!("class A {{\n{java}\n}}\n")).unwrap().text;
    let inner = k
        .split_once("{\n")
        .unwrap()
        .1
        .trim_end()
        .strip_suffix('}')
        .unwrap();
    inner
        .lines()
        .map(|l| l.strip_prefix("    ").unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn whole_files() {
    for name in ["Shop", "Orders"] {
        let java = std::fs::read_to_string(at(&format!("{name}.java"))).unwrap();
        let got = convert(&java).unwrap().text;
        let to = at(&format!("{name}.kt.txt"));
        if std::env::var_os("UPDATE").is_some() {
            std::fs::write(&to, &got).unwrap();
        }
        assert_eq!(got, std::fs::read_to_string(&to).unwrap(), "{name}");
    }
}

#[test]
fn the_kotlin_runs_like_the_java() {
    let Some(home) = std::env::var_os("KOTLIN_HOME").map(PathBuf::from) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (d, java) = (dir.path(), at("Shop.java"));
    let kt = d.join("Shop.kt");
    std::fs::write(
        &kt,
        convert(&std::fs::read_to_string(&java).unwrap())
            .unwrap()
            .text,
    )
    .unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    run(Command::new("javac").arg("-d").arg(d.join("j")).arg(&java));
    run(Command::new(home.join("bin/kotlinc"))
        .args(["-nowarn", "-jvm-target", "21", "-d"])
        .arg(d.join("k"))
        .arg(&kt));
    let of = |class: &str| {
        let path = format!(
            "{}:{}",
            d.join(class).display(),
            home.join("lib/kotlin-stdlib.jar").display()
        );
        run(Command::new("java").args(["-cp", &path, "demo.shop.Shop"]))
    };
    assert_eq!(of("j"), of("k"));
}

#[test]
fn a_broken_file_is_refused() {
    let e = convert("class A {\n  void go( {\n}\n").unwrap_err();
    assert!(e.contains("syntax error on line"), "{e}");
}

#[test]
fn nothing_is_dropped_in_silence() {
    // Spring's `@Value`, not Lombok's.
    let k = convert("class A {\n @Value(\"${a.b}\") private String x;\n}")
        .unwrap()
        .text;
    assert!(
        k.contains("@Value(\"\\${a.b}\")\n    private lateinit var x: String"),
        "{k}"
    );
    // Comments, also in odd places.
    let k = body(
        "// one\nint a; // two\n/* three */ void go(/* four */ int b) { go(/* five */ 1); }\n// six",
    );
    for c in ["one", "two", "three", "four", "five", "six"] {
        assert!(k.contains(c), "{c} is gone:\n{k}");
    }
    let k = convert("class A { void go(Object o) { if (o instanceof P(int x, int y)) { go(x); } } record P(int x, int y) {} }").unwrap();
    assert!(
        k.notes.iter().any(|n| n.message.contains("record's parts")),
        "{:?}",
        k.notes
    );
}

#[test]
fn a_loop_still_counts_before_continue() {
    let k =
        body("void go(int n) { for (int i = 0; i < n; i *= 2) { if (i == 3) continue; go(i); } }");
    assert_eq!(k.matches("i *= 2").count(), 2, "{k}");
    // The end moves, so it is no range.
    let k = body(
        "void go(java.util.List<String> l) { for (int i = 0; i < l.size(); i++) { l.remove(i); } }",
    );
    assert!(k.contains("while (i < l.size)"), "{k}");
}

#[test]
fn switches_keep_their_way() {
    let k = body(
        "int go(int n) { int r = 0; switch (n) { case 1: r++; case 2: r += 2; break; case 3: if (r > 0) break; r = 9; break; } return r; }",
    );
    // One goes on into two, and a `break` in the middle leaves the whole.
    assert_eq!(k.matches("r += 2").count(), 2, "{k}");
    assert!(k.contains("return@run"), "{k}");
}

#[test]
fn null_is_followed() {
    let k = body(
        "String a(String s) { return s == null ? null : s; }\nvoid b() { String x = a(\"q\"); x.trim(); c(null); }\nvoid c(String y) { }\nvoid d(String z) { }",
    );
    assert!(k.contains("fun a(s: String?): String?"), "{k}");
    assert!(k.contains("val x: String = a(\"q\")!!"), "{k}");
    assert!(
        k.contains("fun c(y: String?)") && k.contains("fun d(z: String)"),
        "{k}"
    );
}

#[test]
fn signs_and_numbers() {
    let k = body("long a(int f, char c) { double d = 3; return f & 0xFF | f << 2 + c; }");
    assert!(k.contains("val d = 3.0"), "{k}");
    assert!(k.contains("(f and 0xFF) or (f shl (2 + c.code))"), "{k}");
}

#[test]
fn a_record_with_its_own_reader_keeps_both() {
    let k = convert("record P(String x, int y) { public String x() { return x.trim(); } }")
        .unwrap()
        .text;
    assert!(
        k.starts_with("data class P(private val x: String, @get:JvmName(\"y\") val y: Int)"),
        "{k}"
    );
    assert!(k.contains("fun x(): String"), "{k}");
}

#[test]
fn a_value_set_inside_a_condition() {
    let k = body(
        "void go(java.io.BufferedReader in) { String line; while ((line = in.readLine()) != null && line.startsWith(\"a\")) { line.trim(); } }",
    );
    assert!(k.contains("var line: String?"), "{k}");
    assert!(k.contains("line!!.startsWith(\"a\")"), "{k}");
    let k = body("int go(byte[] b) { return b[0] & 0xFF; }");
    assert!(k.contains("b[0].toInt() and 0xFF"), "{k}");
}

#[tokio::test(flavor = "multi_thread")]
async fn enums_of_other_files_are_found_by_their_constants() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let repo = base.join("repo");
    let write = |rel: &str, text: &str| {
        let p = repo.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "src/a/Order.java",
        "package a;\npublic class Order { public enum State { NEW, PAID } }\n",
    );
    write("src/a/Other.java", "package a;\nenum Other { NEW, OLD }\n");
    write("src/b/Two.java", "package b;\nenum Two { OLD }\n");
    let mut c = core_kernel::KernelConfig::new(core_settings::Paths::under(base.join("home")));
    c.secrets = std::sync::Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_index::IndexModule::bundle(),
        mod_shapes::ShapesModule::bundle(),
    ];
    let k = core_kernel::Kernel::start(c).await.unwrap();
    let go = async |cases: &str| {
        let text = format!(
            "package c;\nclass X {{ int go(Y y) {{ return switch (y.state()) {{ {cases} default -> 0; }}; }} }}"
        );
        let p = serde_json::json!({ "root": repo, "text": text });
        let r = k
            .handle()
            .plugins()
            .invoke("code.to_kotlin", p)
            .await
            .unwrap();
        (
            r["text"].as_str().unwrap().to_owned(),
            r["notes"].as_array().unwrap().len(),
        )
    };
    let (text, notes) = go("case NEW -> 1; case PAID -> 2;").await;
    assert!(
        text.contains("import a.Order\n") && text.contains("Order.State.NEW -> 1"),
        "{text}"
    );
    assert_eq!(notes, 0);
    // Two enums have it: that is said, not guessed.
    let (text, notes) = go("case OLD -> 1;").await;
    assert!(text.contains(" OLD -> 1"), "{text}");
    assert_eq!(notes, 1);
}
