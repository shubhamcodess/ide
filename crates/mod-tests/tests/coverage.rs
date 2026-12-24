#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Coverage through the kernel: a Maven build with a Java and a Kotlin
//! module. Runs only with `JACOCO_HOME`, a folder with the two pinned jars
//! (`agent.jar`, `cli.jar`), because it needs Maven and its dependencies too.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_fetch::test_server::{Route, TestServer};
use core_kernel::{Kernel, KernelConfig};
use mod_tests::TestsModule;
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn kernel(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        Arc::new(TestsModule::with_probe(mod_toolchains::Probe::from_env())),
        Arc::new(mod_git::GitModule::default()),
    ];
    Kernel::start(c).await.unwrap()
}

async fn ask(k: &Kernel, cmd: &str, p: Value) -> Result<Value, String> {
    let h = k.handle();
    h.plugins().invoke(cmd, p).await.map_err(|e| e.to_string())
}

const PARENT: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>demo</groupId><artifactId>parent</artifactId><version>1</version><packaging>pom</packaging>
<modules><module>core</module><module>app</module></modules>
<properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties>
<dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.3</version><scope>test</scope></dependency></dependencies>
<build><plugins><plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version></plugin></plugins></build>
</project>"#;

/// A module with coverage of its own, whose settings are to be kept.
const CORE: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<parent><groupId>demo</groupId><artifactId>parent</artifactId><version>1</version></parent><artifactId>core</artifactId>
<build><plugins>
<plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-surefire-plugin</artifactId><configuration><argLine>@{argLine} -Dseen=yes</argLine></configuration></plugin>
<plugin><groupId>org.jacoco</groupId><artifactId>jacoco-maven-plugin</artifactId><version>0.8.8</version>
<configuration><excludes><exclude>**/*Dto.class</exclude></excludes></configuration>
<executions><execution><goals><goal>prepare-agent</goal></goals></execution></executions></plugin>
</plugins></build></project>"#;

const APP: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<parent><groupId>demo</groupId><artifactId>parent</artifactId><version>1</version></parent><artifactId>app</artifactId>
<dependencies><dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.2.20</version></dependency></dependencies>
<build><sourceDirectory>src/main/kotlin</sourceDirectory><testSourceDirectory>src/test/kotlin</testSourceDirectory><plugins>
<plugin><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-maven-plugin</artifactId><version>2.2.20</version>
<executions><execution><id>c</id><goals><goal>compile</goal></goals></execution><execution><id>t</id><goals><goal>test-compile</goal></goals></execution></executions>
<configuration><jvmTarget>17</jvmTarget></configuration></plugin></plugins></build></project>"#;

const CALC: &str = "package demo.core;

public class Calc {
    public int sign(int n) {
        if (n < 0) {
            return -1;
        }
        return n > 0 ? 1 : 0;
    }

    int never() {
        return 7;
    }
}
";

const CALC_TEST: &str = r#"package demo.core;

import static org.junit.jupiter.api.Assertions.assertEquals;
import org.junit.jupiter.api.Test;

class CalcTest {
    @Test void minus() { assertEquals("yes", System.getProperty("seen")); assertEquals(-1, new Calc().sign(-3)); }
    @Test void plus() { assertEquals(1, new Calc().sign(3)); }
}
"#;

const SHOP: &str = r#"@file:JvmName("Shopping")

package demo.app

class Shop {
    fun size(all: List<String>): Int {
        return all.filter { it.isNotEmpty() }
            .size
    }

    fun word(n: Int) = when (n) {
        0 -> "none"
        else -> "some"
    }
}

data class Item(val name: String, val price: Int)

fun top(): Int {
    return 3
}
"#;

const SHOP_TEST: &str = r#"package demo.app

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Nested
import org.junit.jupiter.api.Test

class ShopTest {
    @Test
    fun `counts what has a name`() = assertEquals(1, Shop().size(listOf("a", "")))

    @Nested
    inner class Words {
        @Test
        fun some() = assertEquals("some", Shop().word(4))
    }
}
"#;

fn git(root: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .current_dir(root)
        .status()
        .unwrap();
    assert!(ok.success());
}

/// `line` of a file as `(ran, branches missed, branches)`.
fn line(f: &Value, n: u32) -> (bool, u64, u64) {
    let l = f["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["line"] == n)
        .unwrap_or_else(|| panic!("no line {n} in {f:#}"));
    (
        l["ran"].as_u64().unwrap() > 0,
        l["branches_missed"].as_u64().unwrap(),
        l["branches"].as_u64().unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn java_and_kotlin_lines_tests_changes_and_reports() {
    let Some(jars) = std::env::var_os("JACOCO_HOME").map(PathBuf::from) else {
        eprintln!("skipped: JACOCO_HOME is not set");
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    write(&root, "pom.xml", PARENT);
    write(&root, ".gitignore", "target/\n");
    write(&root, "core/pom.xml", CORE);
    write(&root, "app/pom.xml", APP);
    write(&root, "core/src/main/java/demo/core/Calc.java", CALC);
    write(
        &root,
        "core/src/main/java/demo/core/CalcDto.java",
        "package demo.core;\nclass CalcDto {\n    int a() { return 1; }\n}\n",
    );
    write(
        &root,
        "core/src/test/java/demo/core/CalcTest.java",
        CALC_TEST,
    );
    write(&root, "app/src/main/kotlin/demo/app/Shop.kt", SHOP);
    write(&root, "app/src/test/kotlin/demo/app/ShopTest.kt", SHOP_TEST);
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "one"]);
    let home = t.path().join("home");
    let k = kernel(&home).await;
    let at = |v: Value| {
        let mut v = v;
        v["path"] = json!(root);
        v
    };

    assert!(
        ask(&k, "test.coverage", at(json!({})))
            .await
            .unwrap()
            .is_null()
    );
    let e = ask(&k, "test.run", at(json!({ "coverage": true })))
        .await
        .unwrap_err();
    assert!(e.contains("test.coverage.install"), "{e}");
    let kit = home.join("toolchains/coverage/jacoco-0.8.16");
    std::fs::create_dir_all(&kit).unwrap();
    for j in ["agent.jar", "cli.jar"] {
        std::fs::copy(jars.join(j), kit.join(j)).unwrap();
    }

    let r = ask(&k, "test.run", at(json!({ "coverage": true })))
        .await
        .unwrap();
    assert_eq!(r["coverage"], "running");
    let until = Instant::now() + Duration::from_secs(300);
    let done = loop {
        let s = ask(
            &k,
            "test.status",
            json!({ "id": r["id"], "wait_ms": 30_000 }),
        )
        .await
        .unwrap();
        if s["state"] != "running" {
            break s;
        }
        assert!(Instant::now() < until);
    };
    assert_eq!(done["state"], "passed", "{done:#}");
    assert_eq!(done["coverage"], "ready", "{done:#}");

    let all = ask(&k, "test.coverage", at(json!({}))).await.unwrap();
    let packages = all["packages"].as_array().unwrap();
    assert_eq!(packages.len(), 2, "{all:#}");
    let core = packages.iter().find(|p| p["name"] == "demo.core").unwrap();
    // The other class is left out by the module's own settings.
    assert_eq!(core["classes"].as_array().unwrap().len(), 1, "{all:#}");
    assert_eq!(core["module"], "core");
    assert!(all["notes"][0].as_str().unwrap().contains("left out"));

    let calc = "core/src/main/java/demo/core/Calc.java";
    let f = ask(&k, "test.coverage.file", at(json!({ "file": calc })))
        .await
        .unwrap();
    assert_eq!(line(&f, 5), (true, 0, 2));
    assert_eq!(line(&f, 6), (true, 0, 0));
    assert_eq!(line(&f, 8), (true, 1, 2));
    assert_eq!(line(&f, 12), (false, 0, 0));
    let methods = &f["classes"][0]["methods"];
    assert_eq!(methods[1]["name"], "sign(int)");
    assert_eq!(methods[2]["lines"], json!([0, 1]));

    let shop = "app/src/main/kotlin/demo/app/Shop.kt";
    let f = ask(&k, "test.coverage.file", at(json!({ "file": shop })))
        .await
        .unwrap();
    assert!(line(&f, 7).0 && line(&f, 8).0 && line(&f, 13).0, "{f:#}");
    assert_eq!(line(&f, 12), (true, 1, 2));
    assert!(!line(&f, 20).0, "{f:#}");

    // Which test ran a line, in both languages.
    let who = async |file: &str, n: u32| {
        ask(
            &k,
            "test.coverage.tests",
            at(json!({ "file": file, "line": n })),
        )
        .await
        .unwrap()
    };
    let w = who(calc, 6).await;
    assert_eq!(
        w["tests"],
        json!([{ "class": "demo.core.CalcTest", "method": "minus" }]),
        "{w:#}"
    );
    assert_eq!(who(calc, 5).await["tests"].as_array().unwrap().len(), 2);
    let w = who(calc, 12).await;
    assert!(w["known"] == true && w["tests"].as_array().unwrap().is_empty());
    assert_eq!(
        who(shop, 7).await["tests"],
        json!([{ "class": "demo.app.ShopTest", "method": "counts what has a name" }])
    );
    assert_eq!(
        who(shop, 13).await["tests"],
        json!([{ "class": "demo.app.ShopTest$Words", "method": "some" }])
    );

    // An edit moves the lines; what it changed is not known until a new run.
    let edited = CALC
        .replace("public class", "// why\npublic class")
        .replace("return 7;", "return 8;");
    write(&root, calc, &edited);
    let f = ask(&k, "test.coverage.file", at(json!({ "file": calc })))
        .await
        .unwrap();
    assert_eq!(line(&f, 6), (true, 0, 2));
    assert!(
        f["lines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["line"] != 13)
    );
    assert_eq!(who(calc, 7).await["tests"][0]["method"], "minus");
    let c = ask(&k, "test.coverage.changed", at(json!({})))
        .await
        .unwrap();
    assert_eq!(c["newer"], json!([calc]), "{c:#}");

    // Compared with the main branch: what the tests saw counts.
    write(&root, calc, CALC);
    git(&root, &["checkout", "-q", "-b", "work"]);
    write(
        &root,
        calc,
        &CALC.replace("    int never() {\n        return 7;\n    }\n", ""),
    );
    git(&root, &["commit", "-qam", "two"]);
    git(&root, &["branch", "-qf", "main", "work"]);
    write(&root, calc, CALC);
    for since in ["uncommitted", "branch"] {
        let c = ask(&k, "test.coverage.changed", at(json!({ "since": since })))
            .await
            .unwrap();
        assert_eq!(c["files"][0]["missed"], json!([12]), "{c:#}");
        assert_eq!(c["lines"][0], 0);
        assert!(c["newer"].as_array().unwrap().is_empty());
    }

    // Reports to give away.
    let html = t.path().join("out/html");
    let r = ask(
        &k,
        "test.coverage.export",
        at(json!({ "format": "html", "to": html })),
    )
    .await
    .unwrap();
    assert!(Path::new(r["file"].as_str().unwrap()).is_file());
    assert!(
        html.join("demo.app/Shop.kt.html").is_file(),
        "sources are in it"
    );
    let xml = t.path().join("out/x.xml");
    ask(
        &k,
        "test.coverage.export",
        at(json!({ "format": "xml", "to": xml })),
    )
    .await
    .unwrap();
    assert!(!std::fs::read_to_string(&xml).unwrap().contains("CalcDto"));
    let mine = t.path().join("mine");
    write(&mine, "a.txt", "keep");
    let e = ask(
        &k,
        "test.coverage.export",
        at(json!({ "format": "html", "to": mine })),
    )
    .await
    .unwrap_err();
    assert!(e.contains("not empty"), "{e}");

    // It is still there after a restart, until it is cleared.
    k.shutdown().await.unwrap();
    let k = kernel(&home).await;
    assert_eq!(ask(&k, "test.coverage", at(json!({}))).await.unwrap(), all);
    ask(&k, "test.coverage.clear", at(json!({}))).await.unwrap();
    assert!(
        ask(&k, "test.coverage", at(json!({})))
            .await
            .unwrap()
            .is_null()
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tool_comes_from_a_mirror_with_its_checksum() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(&t.path().join("home")).await;
    let server = TestServer::start().unwrap();
    server.route("/agent.jar", Route::ok(b"PK agent".to_vec()));
    server.route("/cli.jar", Route::ok(b"PK cli".to_vec()));
    let url = |f: &str| format!("{}/{f}", server.base());
    let set = |sum: &str| {
        k.handle()
            .settings()
            .write()
            .unwrap()
            .set_user(
                "tests.coverage.download",
                json!({ "version": "9", "agent": { "url": url("agent.jar"), "sha256": core_fetch::sha256_bytes(b"PK agent") }, "cli": { "url": url("cli.jar"), "sha256": sum } }),
            )
            .unwrap();
    };
    set(&"0".repeat(64));
    assert!(ask(&k, "test.coverage.install", json!({})).await.is_err());
    assert_eq!(
        ask(&k, "test.coverage.tool", json!({})).await.unwrap()["ready"],
        false
    );
    set(&core_fetch::sha256_bytes(b"PK cli"));
    assert_eq!(
        ask(&k, "test.coverage.install", json!({})).await.unwrap(),
        json!({ "installed": true })
    );
    let tool = ask(&k, "test.coverage.tool", json!({})).await.unwrap();
    assert!(tool["ready"] == true && tool["version"] == "9");
    k.shutdown().await.unwrap();
}
