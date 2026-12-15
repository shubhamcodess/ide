#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Discovery budgets on a large synthetic test tree. Meaningful in release
//! builds: `cargo test --release -p mod-tests --test perf -- --nocapture`.

use std::path::Path;
use std::time::Instant;

use mod_tests::Finder;

const MODULES: usize = 10;
const FILES_PER_MODULE: usize = 300;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn tree(root: &Path) {
    let modules: Vec<String> = (0..MODULES)
        .map(|m| format!("<module>m{m}</module>"))
        .collect();
    write(
        root,
        "pom.xml",
        &format!(
            "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>p</artifactId><version>1</version><packaging>pom</packaging><modules>{}</modules></project>",
            modules.join("")
        ),
    );
    for m in 0..MODULES {
        write(
            root,
            &format!("m{m}/pom.xml"),
            &format!(
                "<project><modelVersion>4.0.0</modelVersion><parent><groupId>g</groupId><artifactId>p</artifactId><version>1</version></parent><artifactId>m{m}</artifactId></project>"
            ),
        );
        for f in 0..FILES_PER_MODULE {
            let body: String = (0..12)
                .map(|t| {
                    format!(
                        "    @Test\n    void case{t}() {{\n        int x = {t};\n        assertEquals(x, {t});\n    }}\n\n"
                    )
                })
                .collect();
            if f % 2 == 0 {
                write(
                    root,
                    &format!("m{m}/src/test/java/p{m}/s{}/Case{f}Test.java", f % 7),
                    &format!(
                        "package p{m}.s{};\n\nimport org.junit.jupiter.api.Test;\nimport static org.junit.jupiter.api.Assertions.assertEquals;\n\nclass Case{f}Test {{\n{body}}}\n",
                        f % 7
                    ),
                );
            } else {
                let body = body.replace("void ", "fun ").replace("int x", "val x");
                write(
                    root,
                    &format!("m{m}/src/test/kotlin/p{m}/s{}/Case{f}Test.kt", f % 7),
                    &format!(
                        "package p{m}.s{}\n\nimport org.junit.jupiter.api.Test\nimport org.junit.jupiter.api.Assertions.assertEquals\n\nclass Case{f}Test {{\n{body}}}\n",
                        f % 7
                    ),
                );
            }
        }
    }
}

#[test]
fn discovery_of_3000_files_stays_in_budget() {
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path());
    let finder = Finder::new();
    let t = Instant::now();
    let cold = finder.discover(dir.path()).unwrap();
    let cold_ms = t.elapsed().as_millis();
    assert_eq!(cold.files, MODULES * FILES_PER_MODULE);
    assert_eq!(cold.tests, MODULES * FILES_PER_MODULE * 12);
    let t = Instant::now();
    let warm = finder.discover(dir.path()).unwrap();
    let warm_ms = t.elapsed().as_millis();
    assert_eq!(warm.parsed, 0);
    eprintln!(
        "discovery: {} files, {} tests; cold {cold_ms} ms, warm {warm_ms} ms",
        cold.files, cold.tests
    );
    if cfg!(debug_assertions) {
        return;
    }
    assert!(cold_ms < 2_000, "cold discovery took {cold_ms} ms");
    assert!(warm_ms < 300, "warm discovery took {warm_ms} ms");
}
