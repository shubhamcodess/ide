#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Planning runs, reading reports, and real runs through Maven and Gradle
//! as supervised jobs. A real run is skipped (with a note) when its tool is
//! not installed.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_kernel::{Kernel, KernelConfig};
use mod_build::classpath::on_path;
use mod_tests::TestsModule;
use mod_tests::report::{self, Outcome};
use mod_tests::runner::{self, Selector};
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn sel(module: Option<&str>, class: Option<&str>, method: Option<&str>) -> Selector {
    Selector {
        module: module.map(str::to_owned),
        class: class.map(str::to_owned),
        method: method.map(str::to_owned),
    }
}

const POM_PARENT: &str = r#"<project><modelVersion>4.0.0</modelVersion>
<groupId>g</groupId><artifactId>parent</artifactId><version>1</version><packaging>pom</packaging>
<modules><module>core</module><module>app</module></modules></project>"#;

fn maven_reactor(root: &Path) {
    write(root, "pom.xml", POM_PARENT);
    for m in ["core", "app"] {
        write(
            root,
            &format!("{m}/pom.xml"),
            &format!(
                "<project><modelVersion>4.0.0</modelVersion><parent><groupId>g</groupId><artifactId>parent</artifactId><version>1</version></parent><artifactId>{m}</artifactId></project>"
            ),
        );
    }
}

#[test]
fn maven_plan_selects_modules_classes_and_methods() {
    let t = tempfile::tempdir().unwrap();
    maven_reactor(t.path());
    let project = mod_build::read(t.path()).unwrap().unwrap();
    let work = t.path().join("work");
    let p = runner::plan(
        &project,
        &[
            sel(Some("core"), Some("a.CalcTest"), Some("adds")),
            sel(Some("core"), Some("a.CalcTest"), Some("subtracts")),
            sel(Some("app"), Some("b.AppTest$Inner"), None),
        ],
        Some(Path::new("/jdk")),
        &work,
        "run-1",
        1000,
        &runner::Fork::default(),
    )
    .unwrap();
    let args = p.spec.args.join(" ");
    assert!(args.contains("-B test -pl app,core -am"), "{args}");
    assert!(
        args.contains("-Dtest=a.CalcTest#adds+subtracts,b.AppTest$Inner"),
        "{args}"
    );
    assert!(args.contains("-Dsurefire.failIfNoSpecifiedTests=false"));
    assert_eq!(
        p.spec.env.get("JAVA_HOME").map(String::as_str),
        Some("/jdk")
    );
    assert_eq!(p.spec.cwd.as_deref(), Some(t.path()));
    assert!(p.shared_dirs);
    assert_eq!(p.report_dirs.len(), 2);
    assert!(
        p.report_dirs
            .iter()
            .all(|d| d.ends_with("target/surefire-reports"))
    );

    // Everything: no module list, no filter.
    let all = runner::plan(
        &project,
        &[],
        None,
        &work,
        "run-2",
        1000,
        &runner::Fork::default(),
    )
    .unwrap();
    let args = all.spec.args.join(" ");
    assert!(!args.contains("-pl") && !args.contains("-Dtest"), "{args}");
    assert_eq!(all.report_dirs.len(), 3);
}

#[test]
fn gradle_plan_uses_tasks_filters_and_its_own_report_folder() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    write(
        root,
        "settings.gradle",
        "rootProject.name = 'demo'\ninclude ':lib', ':svc:api'\n",
    );
    write(root, "build.gradle", "");
    let project = mod_build::read(root).unwrap().unwrap();
    let work = root.join("work");
    let p = runner::plan(
        &project,
        &[
            sel(Some(":lib"), Some("p.LibTest"), Some("ok")),
            sel(Some(":svc:api"), Some("q.ApiTest"), None),
        ],
        None,
        &work,
        "run-1",
        1000,
        &runner::Fork::default(),
    )
    .unwrap();
    let args = p.spec.args.join(" ");
    assert!(args.contains(":lib:test :svc:api:test"), "{args}");
    assert!(
        args.contains("--tests p.LibTest.ok --tests q.ApiTest"),
        "{args}"
    );
    assert!(args.contains("--continue"));
    assert!(work.join("tests.gradle").is_file());
    assert!(!p.shared_dirs);
    assert_eq!(p.report_dirs, [work.join("reports")]);
}

#[test]
fn unsafe_or_unknown_selections_are_refused() {
    let t = tempfile::tempdir().unwrap();
    maven_reactor(t.path());
    let project = mod_build::read(t.path()).unwrap().unwrap();
    let bad = [
        sel(Some("nope"), None, None),
        sel(None, Some("a.B;rm"), None),
        sel(None, Some("a.B"), Some("x&calc")),
        sel(None, Some("a.B"), Some("a,b")),
        sel(None, None, Some("lonely")),
    ];
    for s in bad {
        let e = runner::check(&project, std::slice::from_ref(&s));
        assert!(e.is_err(), "{s:?} was accepted");
    }
    assert!(runner::check(&project, &[sel(None, Some("a.B$C"), Some("has spaces 2"))]).is_ok());
}

const SUREFIRE_REPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuite name="demo.CalcTest$Inner" time="0.003" tests="7" errors="1" skipped="1" failures="1">
  <testcase name="broken" classname="demo.CalcTest" time="0.018">
    <failure message="sum ==&gt; expected: &lt;5&gt; but was: &lt;3&gt;" type="org.opentest4j.AssertionFailedError"><![CDATA[org.opentest4j.AssertionFailedError: sum ==> expected: <5> but was: <3>
	at org.junit.jupiter.api.AssertionFailureBuilder.build(AssertionFailureBuilder.java:151)
	at org.junit.jupiter.api.Assertions.assertEquals(Assertions.java:563)
	at demo.CalcTest.broken(CalcTest.java:10)
	at java.base/java.lang.reflect.Method.invoke(Method.java:580)
	at java.base/java.util.ArrayList.forEach(ArrayList.java:1596)
]]></failure>
  </testcase>
  <testcase name="off" classname="demo.CalcTest" time="0.0">
    <skipped message="later"/>
  </testcase>
  <testcase name="adds" classname="demo.CalcTest" time="0.001"/>
  <testcase name="positive(int)[1]" classname="demo.CalcTest" time="0.007"/>
  <testcase name="throwsIt" classname="demo.CalcTest" time="1.25">
    <error message="boom" type="java.lang.IllegalStateException"><![CDATA[java.lang.IllegalStateException: boom
	at demo.CalcTest.throwsIt(CalcTest.java:11)
	at java.base/java.lang.reflect.Method.invoke(Method.java:580)
]]></error>
  </testcase>
  <testcase name="deep" classname="demo.CalcTest$Inner" time="0.001"/>
</testsuite>"#;

#[test]
fn surefire_report_is_read_per_test() {
    let r = report::parse(SUREFIRE_REPORT).unwrap();
    assert_eq!(r.len(), 6);
    let broken = &r[0];
    assert_eq!(broken.outcome, Outcome::Failed);
    assert_eq!(
        broken.message.as_deref(),
        Some("sum ==> expected: <5> but was: <3>")
    );
    assert_eq!(
        broken.exception.as_deref(),
        Some("org.opentest4j.AssertionFailedError")
    );
    let loc = broken.location.as_ref().unwrap();
    assert_eq!((loc.file_name.as_str(), loc.line), ("CalcTest.java", 10));
    let trace = broken.trace.as_deref().unwrap();
    assert!(
        trace.ends_with("at demo.CalcTest.broken(CalcTest.java:10)"),
        "{trace}"
    );
    assert_eq!(r[1].outcome, Outcome::Skipped);
    assert_eq!(r[3].method, "positive");
    assert_eq!(r[3].name, "positive(int)[1]");
    assert_eq!(r[4].outcome, Outcome::Error);
    assert_eq!(r[4].time_ms, 1250);
    assert_eq!(r[5].class, "demo.CalcTest$Inner");
    let c = report::Counts::of(&r);
    assert_eq!(
        (c.total, c.passed, c.failed, c.errors, c.skipped),
        (6, 3, 1, 1, 1)
    );
}

#[test]
fn gradle_report_names_and_bad_xml() {
    let xml = r#"<testsuites><testsuite name="p.LibTest">
<testcase name="ok()" classname="p.LibTest" time="0.004"/>
<testcase name="[1] 2" classname="p.LibTest" time="0.001"/>
</testsuite></testsuites>"#;
    let r = report::parse(xml).unwrap();
    assert_eq!(r[0].method, "ok");
    assert_eq!(r.len(), 2);
    assert!(report::parse("<testsuite><testcase").is_err());
    assert!(report::parse("<!DOCTYPE x [<!ENTITY a 'b'>]><testsuite/>").is_err());
}

// ---- real runs ------------------------------------------------------------

async fn kernel(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(TestsModule::with_probe(
        mod_toolchains::Probe::from_env(),
    ))];
    Kernel::start(c).await.unwrap()
}

async fn invoke(k: &Kernel, cmd: &str, p: Value) -> Value {
    let h = k.handle();
    let plugins = h.plugins();
    plugins.invoke(cmd, p).await.unwrap()
}

async fn wait(k: &Kernel, id: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(600);
    loop {
        let s = invoke(k, "test.status", json!({ "id": id, "wait_ms": 30_000 })).await;
        if s["state"] != "running" {
            return s;
        }
        assert!(Instant::now() < deadline, "run {id} did not finish");
    }
}

fn tool(names: &[&str]) -> bool {
    let found = on_path(names).is_some();
    if !found {
        eprintln!("skipped: {} is not installed", names[0]);
    }
    found
}

const CALC: &str =
    "package demo;\npublic class Calc { public static int add(int a, int b) { return a + b; } }\n";

const CALC_TEST: &str = r#"package demo;

import static org.junit.jupiter.api.Assertions.assertEquals;
import org.junit.jupiter.api.*;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;

class CalcTest {
    @Test void adds() { assertEquals(3, Calc.add(1, 2)); }
    @Test void broken() { assertEquals(5, Calc.add(1, 2), "sum"); }
    @Test @Disabled("later") void off() {}
    @ParameterizedTest @ValueSource(ints = {1, 2}) void positive(int n) { assertEquals(true, n > 0); }
    @Nested class Inner { @Test void deep() {} }
}
"#;

const SLOW_TEST: &str = r#"package demo;
import org.junit.jupiter.api.Test;
class SlowTest { @Test void sleeps() throws Exception { Thread.sleep(120_000); } }
"#;

fn result<'v>(run: &'v Value, class: &str, name: &str) -> &'v Value {
    run["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["class"] == class && r["name"] == name)
        .unwrap_or_else(|| panic!("no {class} {name} in {run:#}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn maven_runs_all_one_method_and_stops() {
    if !tool(if cfg!(windows) {
        &["mvn.cmd", "mvn.bat"]
    } else {
        &["mvn"]
    }) {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    write(
        &root,
        "pom.xml",
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>demo</groupId><artifactId>demo</artifactId><version>1</version>
<properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties>
<dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.3</version><scope>test</scope></dependency></dependencies>
<build><plugins><plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version></plugin></plugins></build>
</project>"#,
    );
    write(&root, "src/main/java/demo/Calc.java", CALC);
    write(&root, "src/test/java/demo/CalcTest.java", CALC_TEST);
    let k = kernel(t.path()).await;

    let found = invoke(&k, "test.discover", json!({ "path": root })).await;
    assert_eq!(found["tests"], 5, "{found:#}");

    // The whole class: a failure, a skip, two invocations, a nested class.
    let started = invoke(
        &k,
        "test.run",
        json!({ "path": root, "tests": [{ "class": "demo.CalcTest" }] }),
    )
    .await;
    assert_eq!(started["state"], "running");
    assert_eq!(started["tests"][0]["module"], "demo");
    let id = started["id"].as_u64().unwrap();
    let run = wait(&k, id).await;
    eprintln!("maven class run: {} ms", run["elapsed_ms"]);
    assert_eq!(run["state"], "failed", "{run:#}");
    assert_eq!(result(&run, "demo.CalcTest", "adds")["outcome"], "passed");
    let broken = result(&run, "demo.CalcTest", "broken");
    assert_eq!(broken["outcome"], "failed");
    assert_eq!(broken["location"]["line"], 10);
    assert_eq!(result(&run, "demo.CalcTest", "off")["outcome"], "skipped");
    assert_eq!(run["counts"]["total"], 6, "{run:#}");

    // One method.
    let one = invoke(
        &k,
        "test.run",
        json!({ "path": root, "tests": [{ "class": "demo.CalcTest", "method": "adds" }] }),
    )
    .await;
    let run = wait(&k, one["id"].as_u64().unwrap()).await;
    eprintln!("maven one-method run: {} ms", run["elapsed_ms"]);
    assert_eq!(run["state"], "passed", "{run:#}");
    assert_eq!(run["counts"]["total"], 1, "{run:#}");

    // Stop a run that would take two minutes.
    write(&root, "src/test/java/demo/SlowTest.java", SLOW_TEST);
    let slow = invoke(
        &k,
        "test.run",
        json!({ "path": root, "tests": [{ "class": "demo.SlowTest" }] }),
    )
    .await;
    let id = slow["id"].as_u64().unwrap();
    // A second run in the same worktree waits its turn.
    let h = k.handle();
    let busy = h
        .plugins()
        .invoke("test.run", json!({ "path": root }))
        .await;
    assert!(busy.is_err());
    tokio::time::sleep(Duration::from_secs(8)).await;
    let live = invoke(&k, "test.status", json!({ "id": id })).await;
    assert_eq!(live["state"], "running");
    assert!(
        !live["output"].as_array().unwrap().is_empty(),
        "no live output: {live:#}"
    );
    let stop_at = Instant::now();
    let stopped = invoke(&k, "test.stop", json!({ "id": id })).await;
    assert_eq!(stopped["stopped"], true);
    let run = wait(&k, id).await;
    assert_eq!(run["state"], "stopped", "{run:#}");
    assert!(stop_at.elapsed() < Duration::from_secs(30));

    let list = invoke(&k, "test.status", json!({})).await;
    assert_eq!(list["runs"].as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn gradle_runs_a_module_and_reports_per_test() {
    if !tool(if cfg!(windows) {
        &["gradle.bat", "gradle.cmd"]
    } else {
        &["gradle"]
    }) {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    write(
        &root,
        "settings.gradle",
        "rootProject.name = 'demo'\ninclude ':lib'\n",
    );
    write(&root, "build.gradle", "");
    write(
        &root,
        "lib/build.gradle",
        r"plugins { id 'java' }
repositories { mavenCentral() }
dependencies {
    testImplementation 'org.junit.jupiter:junit-jupiter:5.11.3'
    testRuntimeOnly 'org.junit.platform:junit-platform-launcher:1.11.3'
}
test { useJUnitPlatform() }
",
    );
    write(&root, "lib/src/main/java/demo/Calc.java", CALC);
    write(&root, "lib/src/test/java/demo/CalcTest.java", CALC_TEST);
    write(
        &root,
        "lib/src/test/java/demo/ToldTest.java",
        "package demo;\nclass ToldTest {\n  @org.junit.jupiter.api.Test void told() {\n    org.junit.jupiter.api.Assertions.assertEquals(\"tea\", System.getProperty(\"told\"));\n  }\n}\n",
    );
    let k = kernel(t.path()).await;
    // The options reach the JVM of the tests: the debugger and the coverage come this way.
    let told = invoke(
        &k,
        "test.run",
        json!({ "path": root, "tests": [{ "class": "demo.ToldTest" }], "vm_args": ["-Dtold=tea"] }),
    )
    .await;
    let run = wait(&k, told["id"].as_u64().unwrap()).await;
    assert_eq!(run["state"], "passed", "{run:#}");
    let started = invoke(
        &k,
        "test.run",
        json!({ "path": root, "tests": [{ "class": "demo.CalcTest" }] }),
    )
    .await;
    assert_eq!(started["tests"][0]["module"], ":lib");
    let run = wait(&k, started["id"].as_u64().unwrap()).await;
    eprintln!("gradle class run: {} ms", run["elapsed_ms"]);
    assert_eq!(run["state"], "failed", "{run:#}");
    assert_eq!(result(&run, "demo.CalcTest", "adds()")["outcome"], "passed");
    let broken = result(&run, "demo.CalcTest", "broken()");
    assert_eq!(broken["method"], "broken");
    assert_eq!(broken["location"]["line"], 10);
    assert_eq!(
        result(&run, "demo.CalcTest$Inner", "deep()")["outcome"],
        "passed"
    );

    // Running again re-runs (tests are never up to date).
    let again = invoke(
        &k,
        "test.run",
        json!({ "path": root, "tests": [{ "module": ":lib", "class": "demo.CalcTest", "method": "adds" }] }),
    )
    .await;
    let run = wait(&k, again["id"].as_u64().unwrap()).await;
    assert_eq!(run["state"], "passed", "{run:#}");
    assert_eq!(run["counts"]["total"], 1, "{run:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn lenses_for_tests_and_mains() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    maven_reactor(&root);
    write(
        &root,
        "core/src/test/java/a/CalcTest.java",
        "package a;\nimport org.junit.jupiter.api.Test;\nimport org.junit.jupiter.api.Disabled;\nclass CalcTest {\n  @Test void adds() {}\n  @Disabled(\"later\") @Test void later() {}\n  void helper() {}\n}\n",
    );
    write(
        &root,
        "app/src/main/java/b/App.java",
        "package b;\npublic class App {\n  public static void main(String[] args) {}\n}\n",
    );
    let k = kernel(t.path()).await;
    let lens = invoke(
        &k,
        "test.lenses",
        json!({ "path": root, "file": "core/src/test/java/a/CalcTest.java" }),
    )
    .await;
    let l = lens["lenses"].as_array().unwrap();
    assert_eq!(l.len(), 3, "{lens}");
    assert_eq!(l[0]["kind"], "test_class");
    assert_eq!(l[0]["line"], 3);
    assert_eq!(l[1]["target"]["method"], "adds");
    assert_eq!(l[1]["run"]["command"], "test.run");
    assert_eq!(l[1]["run"]["params"]["tests"][0]["module"], "core");
    assert_eq!(l[2]["disabled"], "later");
    // Only Java and Kotlin files have lenses.
    let plan_ok = k
        .handle()
        .plugins()
        .invoke(
            "test.lenses",
            json!({ "path": root, "file": "missing.txt" }),
        )
        .await;
    assert!(plan_ok.is_err());

    let app = root.join("app/src/main/java/b/App.java");
    let lens = invoke(&k, "test.lenses", json!({ "path": root, "file": app })).await;
    let l = lens["lenses"].as_array().unwrap();
    assert_eq!(l.len(), 1, "{lens}");
    assert_eq!(l[0]["kind"], "main");
    assert_eq!(l[0]["target"]["main_class"], "b.App");
    assert_eq!(l[0]["target"]["module"], "app");
    assert_eq!(l[0]["target"]["launch"], "static");
    assert!(l[0]["run"].is_null());
}

#[test]
fn debug_and_options_reach_the_forked_jvm() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(
        t.path().join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>a</artifactId><version>1</version></project>",
    )
    .unwrap();
    let project = mod_build::read(t.path()).unwrap().unwrap();
    let fork = runner::Fork {
        vm_args: vec!["-Da=x y".into()],
        env: [("K".to_owned(), "v".to_owned())].into(),
        debug_port: Some(5005),
        coverage: true,
    };
    let p = runner::plan(&project, &[], None, &t.path().join("w"), "r", 1000, &fork).unwrap();
    let arg = p
        .spec
        .args
        .iter()
        .find(|a| a.starts_with("-Dmaven.surefire.debug="))
        .unwrap();
    assert!(arg.contains("\"-Da=x y\"") && arg.contains("suspend=y,address=127.0.0.1:5005"));
    assert!(p.spec.args.iter().any(|a| a == "-Djacoco.skip=true"));
    assert_eq!(p.spec.env["K"], "v");
}
