#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The inheritance arrows against the real Eclipse JDT LS: an interface over
//! two modules, an abstract class between, generics, nested and anonymous
//! classes. Skipped unless `JDTLS_HOME` points at an install and Maven and
//! Java 21+ are present.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
    p
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    match k.handle().plugins().invoke(cmd, p).await {
        Ok(v) => v,
        Err(e) => panic!("{cmd}: {e}"),
    }
}

const POM: &str =
    r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>"#;
const PARENT: &str = "<parent><groupId>com.acme</groupId><artifactId>parent</artifactId><version>1.0</version></parent>";

const PAY: &str = "package a;

public interface Pay<T> {
  String send(T what);

  void stop();

  default int tries() { return 1; }

  static int limit() { return 3; }
}
";
const BASE: &str = "package a;

public abstract class Base<T> implements Pay<T> {
  @Override
  public void stop() {}

  protected abstract void log(String line);

  private void quiet() {}
}
";
const CARD: &str = "package a.card;

import a.Base;

public class Card extends Base<String> {
  @Override
  public String send(String what) { return what; }

  @Override
  protected void log(String line) {}

  @Override
  public String toString() { return \"card\"; }

  public static class Gold extends Card {
    @Override
    public String send(String what) { return \"gold\"; }
  }
}
";
const USE: &str = "package b;

import a.Pay;

public class Use {
  Pay<Integer> p = new Pay<Integer>() {
    @Override
    public String send(Integer what) { return \"\"; }

    @Override
    public void stop() {}
  };

  String run() { return p.send(1); }
}
";

/// What a file's arrows say, one line each.
fn marks(v: &Value) -> Vec<String> {
    v["marks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let up: String = m["up"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| format!(" ↑{}", u.as_str().unwrap()))
                .collect();
            format!(
                "{} {} ↓{}{up}",
                m["line"],
                m["name"].as_str().unwrap(),
                m["down"]
            )
        })
        .collect()
}

fn names(v: &Value) -> Vec<String> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            format!(
                "{} ({})",
                i["name"].as_str().unwrap(),
                i["package"].as_str().unwrap_or("-")
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn arrows_up_and_down_a_hierarchy() {
    let Some(home) = std::env::var_os("JDTLS_HOME") else {
        eprintln!("skipped: JDTLS_HOME is not set");
        return;
    };
    let mvn = if cfg!(windows) {
        &["mvn.cmd", "mvn.bat"][..]
    } else {
        &["mvn"][..]
    };
    if mod_lsp::servers::read_jdtls(Path::new(&home)).is_none()
        || mod_build::classpath::on_path(mvn).is_none()
    {
        eprintln!("skipped: no JDT LS install or no Maven");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(
        &root,
        "pom.xml",
        &format!(
            "{POM}<groupId>com.acme</groupId><artifactId>parent</artifactId><version>1.0</version><packaging>pom</packaging><properties><maven.compiler.release>17</maven.compiler.release></properties><modules><module>lib</module><module>app</module></modules></project>"
        ),
    );
    write(
        &root,
        "lib/pom.xml",
        &format!("{POM}{PARENT}<artifactId>lib</artifactId></project>"),
    );
    write(
        &root,
        "app/pom.xml",
        &format!(
            "{POM}{PARENT}<artifactId>app</artifactId><dependencies><dependency><groupId>com.acme</groupId><artifactId>lib</artifactId><version>1.0</version></dependency></dependencies></project>"
        ),
    );
    let pay = write(&root, "lib/src/main/java/a/Pay.java", PAY);
    let base = write(&root, "lib/src/main/java/a/Base.java", BASE);
    let card = write(&root, "lib/src/main/java/a/card/Card.java", CARD);
    let using = write(&root, "app/src/main/java/b/Use.java", USE);

    let mut c = KernelConfig::new(core_settings::Paths::under(t.path().join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_build::BuildSystemModule::bundle(),
        mod_lsp::LspModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    call(
        &k,
        "build.classpath",
        json!({ "path": root, "resolve": true, "timeout_ms": 600_000 }),
    )
    .await;
    call(&k, "lsp.open", json!({ "path": pay })).await;
    call(
        &k,
        "lsp.diagnostics",
        json!({ "path": pay, "wait_ms": 120_000 }),
    )
    .await;

    let of = |f: &PathBuf| json!({ "path": f });
    // The static method, the untouched default method, the private one and the
    // constructor have no arrow.
    assert_eq!(
        marks(&call(&k, "lsp.inheritance", of(&pay)).await),
        ["2 Pay ↓4", "3 send ↓3", "5 stop ↓2"]
    );
    assert_eq!(
        marks(&call(&k, "lsp.inheritance", of(&base)).await),
        ["2 Base ↓2 ↑a.Pay", "4 stop ↓0 ↑a.Pay.stop", "6 log ↓1"]
    );
    assert_eq!(
        marks(&call(&k, "lsp.inheritance", of(&card)).await),
        [
            "4 Card ↓1 ↑a.Base",
            "6 send ↓1 ↑a.Pay.send",
            "9 log ↓0 ↑a.Base.log",
            "12 toString ↓0 ↑java.lang.Object.toString",
            "14 Gold ↓0 ↑a.card.Card",
            "16 send ↓0 ↑a.card.Card.send",
        ]
    );
    // Methods of an anonymous class point up; the class itself says nothing.
    assert_eq!(
        marks(&call(&k, "lsp.inheritance", of(&using)).await),
        ["7 send ↓0 ↑a.Pay.send", "10 stop ↓0 ↑a.Pay.stop"]
    );

    let anonymous = "Anonymous class in Use (b)";
    let send = [anonymous, "Card (a.card)", "Card.Gold (a.card)"];
    let cases: [(&PathBuf, u32, u32, &str, &[&str]); 11] = [
        (
            &pay,
            2,
            18,
            "down",
            &[anonymous, "Base (a)", "Card (a.card)", "Card.Gold (a.card)"],
        ),
        (&pay, 3, 10, "down", &send),
        (&pay, 5, 8, "down", &[anonymous, "Base (a)"]),
        (&pay, 7, 15, "down", &[]),
        (
            &base,
            2,
            24,
            "down",
            &["Card (a.card)", "Card.Gold (a.card)"],
        ),
        (&base, 4, 15, "up", &["Pay (a)"]),
        (&card, 4, 14, "up", &["Base (a)"]),
        (&card, 6, 18, "down", &["Card.Gold (a.card)"]),
        (&card, 12, 18, "up", &["Object (java.lang)"]),
        (&card, 16, 20, "up", &["Card (a.card)"]),
        // From a call, in the other module.
        (&using, 13, 27, "down", &send),
    ];
    for (f, line, character, dir, want) in cases {
        let r = call(
            &k,
            "lsp.relatives",
            json!({ "path": f, "line": line, "character": character, "direction": dir }),
        )
        .await;
        assert_eq!(names(&r), want, "{} {line} {dir}: {r}", f.display());
    }

    // Usages in both modules, in the order asked: the type, `send` (called
    // through the interface), a method nobody calls and the field.
    let count = |f: &PathBuf, at: Value| {
        let q = json!({ "path": f, "at": at });
        let k = &k;
        async move { call(k, "lsp.usages", q).await["counts"].clone() }
    };
    let at = |line: u32, character: u32| json!({ "line": line, "character": character });
    let pay_counts = count(&pay, json!([at(2, 17), at(3, 9), at(7, 14)])).await;
    assert!(pay_counts[0].as_u64().unwrap() >= 4, "{pay_counts}");
    assert_eq!(pay_counts[1], 1);
    assert_eq!(pay_counts[2], 0);
    assert_eq!(count(&using, json!([at(5, 15)])).await, json!([1]));
    k.shutdown().await.unwrap();
}
