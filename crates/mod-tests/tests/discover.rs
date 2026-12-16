#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use mod_tests::{Discovery, Finder, Framework, TestClass, TestKind};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

const POM_PARENT: &str = r#"<project><modelVersion>4.0.0</modelVersion>
<groupId>g</groupId><artifactId>parent</artifactId><version>1</version><packaging>pom</packaging>
<modules><module>core</module><module>app</module></modules></project>"#;

fn pom(artifact: &str) -> String {
    format!(
        r#"<project><modelVersion>4.0.0</modelVersion>
<parent><groupId>g</groupId><artifactId>parent</artifactId><version>1</version></parent>
<artifactId>{artifact}</artifactId></project>"#
    )
}

fn maven_fixture(root: &Path) {
    write(root, "pom.xml", POM_PARENT);
    write(root, "core/pom.xml", &pom("core"));
    write(root, "app/pom.xml", &pom("app"));
    write(
        root,
        "core/src/test/java/a/b/CalcTest.java",
        r#"package a.b;

import org.junit.jupiter.api.*;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;

@DisplayName("Calculator")
class CalcTest {
    @Test
    void adds() {}

    @ParameterizedTest(name = "{0}")
    @ValueSource(ints = {1, 2})
    void positive(int n) {}

    @RepeatedTest(3) void again() {}

    @Test @Disabled("flaky on CI") void later() {}

    @Test private void hidden() {}
    @Test static void notATest() {}
    void helper() {}

    @Nested
    @DisplayName("when empty")
    class WhenEmpty {
        @Test @DisplayName("returns zero") void zero() {}
    }

    static class Plain { @Test void inStatic() {} }
}
"#,
    );
    write(
        root,
        "core/src/test/java/a/b/LegacyTest.java",
        r#"package a.b;
import org.junit.Test;
import org.junit.Ignore;
public class LegacyTest {
    @Test public void works() {}
    @Ignore @Test public void skipped() {}
}
"#,
    );
    write(
        root,
        "core/src/test/java/a/b/OldStyleTest.java",
        r#"package a.b;
import junit.framework.TestCase;
public class OldStyleTest extends TestCase {
    public void testOne() {}
    public void testTwo() {}
    public void helper() {}
    public void testWithArg(int x) {}
}
"#,
    );
    write(
        root,
        "core/src/test/java/a/b/NgTest.java",
        r#"package a.b;
import org.testng.annotations.BeforeMethod;
import org.testng.annotations.Test;
@Test
public class NgTest {
    @BeforeMethod public void setUp() {}
    public void first() {}
    @Test(enabled = false) public void off() {}
    void packagePrivate() {}
}
"#,
    );
    write(
        root,
        "core/src/test/java/a/b/NotTests.java",
        r#"package a.b;
import com.example.Test;
class NotTests { @Test void looksLikeOne() {} }
"#,
    );
    // Inheritance across files and packages.
    write(
        root,
        "app/src/test/java/x/base/BaseContract.java",
        r#"package x.base;
import org.junit.jupiter.api.Test;
public abstract class BaseContract {
    @Test void shared() {}
    @Test void overridden() {}
}
"#,
    );
    write(
        root,
        "app/src/test/java/x/impl/ImplTest.java",
        r#"package x.impl;
import x.base.BaseContract;
import org.junit.jupiter.api.Test;
class ImplTest extends BaseContract {
    @Override void overridden() {}
    @Test void own() {}
}
"#,
    );
    write(
        root,
        "app/src/test/kotlin/k/KotlinTest.kt",
        r#"package k

import org.junit.jupiter.api.Test
import org.junit.jupiter.api.Disabled
import org.junit.jupiter.api.Nested

class KotlinTest {
    @Test
    fun `adds two numbers`() {}

    @Test @Disabled fun off() = Unit

    private fun helper() {}

    @Nested
    inner class Inner {
        @Test fun deep() {}
    }
}

class KtStdTest {
    @kotlin.test.Test fun viaKotlinTest() {}
}

abstract class AbstractKt { @Test fun inheritedKt() {} }
class ConcreteKt : AbstractKt()
"#,
    );
}

fn class<'d>(d: &'d Discovery, id: &str) -> &'d TestClass {
    d.modules
        .iter()
        .flat_map(|m| &m.classes)
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no class {id} in {d:#?}"))
}

fn names(c: &TestClass) -> Vec<&str> {
    let mut v: Vec<&str> = c.methods.iter().map(|m| m.name.as_str()).collect();
    v.sort_unstable();
    v
}

#[test]
fn finds_junit5_tests_with_their_details() {
    let dir = tempfile::tempdir().unwrap();
    maven_fixture(dir.path());
    let d = Finder::new().discover(dir.path()).unwrap();
    let c = class(&d, "a.b.CalcTest");
    assert_eq!(c.framework, Framework::Junit5);
    assert_eq!(c.display.as_deref(), Some("Calculator"));
    assert_eq!(c.file, "core/src/test/java/a/b/CalcTest.java");
    assert_eq!(c.line, 6);
    assert_eq!(names(c), ["adds", "again", "later", "positive"]);
    let by = |n: &str| c.methods.iter().find(|m| m.name == n).unwrap();
    assert_eq!(by("adds").line, 8);
    assert_eq!(by("positive").kind, TestKind::Parameterized);
    assert_eq!(by("again").kind, TestKind::Repeated);
    assert_eq!(by("later").disabled.as_deref(), Some("flaky on CI"));
    assert!(by("adds").disabled.is_none());

    let nested = class(&d, "a.b.CalcTest$WhenEmpty");
    assert_eq!(nested.nested_in.as_deref(), Some("a.b.CalcTest"));
    assert_eq!(nested.display.as_deref(), Some("when empty"));
    assert_eq!(nested.methods[0].display.as_deref(), Some("returns zero"));
    let plain = class(&d, "a.b.CalcTest$Plain");
    assert!(plain.nested_in.is_none());
}

#[test]
fn finds_junit4_junit3_and_testng() {
    let dir = tempfile::tempdir().unwrap();
    maven_fixture(dir.path());
    let d = Finder::new().discover(dir.path()).unwrap();
    let legacy = class(&d, "a.b.LegacyTest");
    assert_eq!(legacy.framework, Framework::Junit4);
    assert_eq!(names(legacy), ["skipped", "works"]);
    let skipped = legacy.methods.iter().find(|m| m.name == "skipped").unwrap();
    assert_eq!(skipped.disabled.as_deref(), Some(""));

    let old = class(&d, "a.b.OldStyleTest");
    assert_eq!(old.framework, Framework::Junit3);
    assert_eq!(names(old), ["testOne", "testTwo"]);

    let ng = class(&d, "a.b.NgTest");
    assert_eq!(ng.framework, Framework::Testng);
    assert_eq!(names(ng), ["first", "off"]);
    let off = ng.methods.iter().find(|m| m.name == "off").unwrap();
    assert!(off.disabled.is_some());
}

#[test]
fn an_unrelated_test_annotation_is_not_a_test() {
    let dir = tempfile::tempdir().unwrap();
    maven_fixture(dir.path());
    let d = Finder::new().discover(dir.path()).unwrap();
    assert!(
        d.modules
            .iter()
            .flat_map(|m| &m.classes)
            .all(|c| c.id != "a.b.NotTests")
    );
}

#[test]
fn inherited_tests_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    maven_fixture(dir.path());
    let d = Finder::new().discover(dir.path()).unwrap();
    let app = d.modules.iter().find(|m| m.module == "app").unwrap();
    assert_eq!(app.dir, "app");
    // The abstract base is not a runnable class.
    assert!(app.classes.iter().all(|c| c.id != "x.base.BaseContract"));
    let imp = class(&d, "x.impl.ImplTest");
    assert_eq!(names(imp), ["own", "shared"]);
    let shared = imp.methods.iter().find(|m| m.name == "shared").unwrap();
    assert_eq!(
        shared.inherited_from.as_deref(),
        Some("x.base.BaseContract")
    );
    assert_eq!(shared.file, "app/src/test/java/x/base/BaseContract.java");

    let kt = class(&d, "k.KotlinTest");
    assert_eq!(kt.file, "app/src/test/kotlin/k/KotlinTest.kt");
    assert_eq!(names(kt), ["adds two numbers", "off"]);
    assert!(
        kt.methods
            .iter()
            .any(|m| m.name == "off" && m.disabled.is_some())
    );
    let inner = class(&d, "k.KotlinTest$Inner");
    assert_eq!(inner.nested_in.as_deref(), Some("k.KotlinTest"));
    let std = class(&d, "k.KtStdTest");
    assert_eq!(std.framework, Framework::Kotlintest);
    let concrete = class(&d, "k.ConcreteKt");
    assert_eq!(names(concrete), ["inheritedKt"]);
    assert_eq!(d.tool, Some(mod_build::Tool::Maven));
    assert!(d.skipped.is_empty(), "{:?}", d.skipped);
}

#[test]
fn second_discovery_reads_only_changed_files() {
    let dir = tempfile::tempdir().unwrap();
    maven_fixture(dir.path());
    let f = Finder::new();
    let first = f.discover(dir.path()).unwrap();
    assert_eq!(first.parsed, first.files);
    assert_eq!(first.files, 8);
    let again = f.discover(dir.path()).unwrap();
    assert_eq!(again.parsed, 0);
    assert_eq!(again.modules, first.modules);
    // Change one file (size changes, so no clock precision matters).
    write(
        dir.path(),
        "core/src/test/java/a/b/LegacyTest.java",
        "package a.b;\nimport org.junit.Test;\npublic class LegacyTest { @Test public void onlyOne() {} }\n",
    );
    let third = f.discover(dir.path()).unwrap();
    assert_eq!(third.parsed, 1);
    assert_eq!(names(class(&third, "a.b.LegacyTest")), ["onlyOne"]);
}

#[test]
fn gradle_modules_and_no_build() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "settings.gradle.kts",
        "rootProject.name = \"demo\"\ninclude(\":lib\")\n",
    );
    write(root, "build.gradle.kts", "");
    write(root, "lib/build.gradle.kts", "plugins { java }\n");
    write(
        root,
        "lib/src/test/java/p/LibTest.java",
        "package p;\nimport org.junit.jupiter.api.Test;\nclass LibTest { @Test void ok() {} }\n",
    );
    let d = Finder::new().discover(root).unwrap();
    assert_eq!(d.tool, Some(mod_build::Tool::Gradle));
    assert_eq!(d.module_of("p.LibTest"), Some(":lib"));
    assert_eq!(d.tests, 1);

    let empty = tempfile::tempdir().unwrap();
    let none = Finder::new().discover(empty.path()).unwrap();
    assert!(none.tool.is_none());
    assert!(none.modules.is_empty());
}

#[test]
fn kotest_specs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "settings.gradle.kts", "rootProject.name = \"svc\"\n");
    write(root, "build.gradle.kts", "plugins { kotlin(\"jvm\") }\n");
    write(
        root,
        "src/test/kotlin/s/TopologyTest.kt",
        r#"package s

import io.kotest.core.spec.style.FunSpec
import io.kotest.core.spec.style.StringSpec

class TopologyTest(
    @Value($$"${topic.name}") topic: String,
) : FunSpec({
    context("fraud rules") {
        test("flags a large transfer") { }
        xtest("later") { }
    }
    test("passes a small one") {
        val name = "x$it"
        test(name) { }
    }
})

class LengthSpec : StringSpec() {
    init {
        "length works" { }
    }
}

abstract class Base : io.kotest.core.spec.style.DescribeSpec()

class Dynamic : Base()

class Plain {
    fun test(s: String, f: () -> Unit) {}
}
"#,
    );
    let d = Finder::new().discover(root).unwrap();
    let topo = class(&d, "s.TopologyTest");
    assert_eq!(topo.framework, Framework::Kotest);
    assert_eq!(
        names(topo),
        ["flags a large transfer", "later", "passes a small one"]
    );
    let flags = &topo.methods[0];
    assert_eq!(
        flags.display.as_deref(),
        Some("fraud rules > flags a large transfer")
    );
    // The Kotlin 2.2 `$$"…"` string above doesn't hide the class.
    assert_eq!(flags.line, 9);
    assert!(topo.methods[1].disabled.is_some());
    assert_eq!(names(class(&d, "s.LengthSpec")), ["length works"]);
    // A spec whose tests are built at run time still shows as a class.
    let dynamic = class(&d, "s.Dynamic");
    assert_eq!(dynamic.framework, Framework::Kotest);
    assert!(dynamic.methods.is_empty());
    assert!(
        d.modules
            .iter()
            .flat_map(|m| &m.classes)
            .all(|c| c.id != "s.Plain" && c.id != "s.Base")
    );
}
