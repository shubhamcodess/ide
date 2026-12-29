#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Static reading of Maven and Gradle builds, and links between them.

use std::path::Path;

use mod_build::{Project, RootKind, Scope, Tool, links, read};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn mkdir(root: &Path, rel: &str) {
    std::fs::create_dir_all(root.join(rel)).unwrap();
}

/// `common`: a Maven reactor (parent + core + api) that builds
/// com.acme:common-api.
fn maven(root: &Path) {
    write(
        root,
        "pom.xml",
        r#"<?xml version="1.0"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.3.0</version></parent>
  <groupId>com.acme</groupId><artifactId>common-parent</artifactId><version>${revision}</version>
  <packaging>pom</packaging>
  <properties><revision>1.2.0</revision><slf4j.version>2.0.9</slf4j.version></properties>
  <modules><module>core</module><module>api</module></modules>
  <dependencyManagement><dependencies>
    <dependency><groupId>org.slf4j</groupId><artifactId>slf4j-api</artifactId><version>${slf4j.version}</version></dependency>
    <dependency><groupId>com.acme</groupId><artifactId>acme-bom</artifactId><version>5</version><type>pom</type><scope>import</scope></dependency>
  </dependencies></dependencyManagement>
</project>"#,
    );
    write(
        root,
        "core/pom.xml",
        r#"<project>
  <parent><groupId>com.acme</groupId><artifactId>common-parent</artifactId><version>1.2.0</version></parent>
  <artifactId>common-core</artifactId>
  <dependencies>
    <dependency><groupId>org.slf4j</groupId><artifactId>slf4j-api</artifactId></dependency>
    <dependency><groupId>org.projectlombok</groupId><artifactId>lombok</artifactId><version>1.18.30</version><scope>provided</scope></dependency>
  </dependencies>
  <build><sourceDirectory>src/java</sourceDirectory></build>
</project>"#,
    );
    write(
        root,
        "api/pom.xml",
        r#"<project>
  <parent><groupId>com.acme</groupId><artifactId>common-parent</artifactId><version>1.2.0</version></parent>
  <artifactId>common-api</artifactId>
  <dependencies>
    <dependency><groupId>${project.groupId}</groupId><artifactId>common-core</artifactId><version>${project.version}</version></dependency>
    <dependency><groupId>junit</groupId><artifactId>junit</artifactId><version>4.13.2</version><scope>test</scope></dependency>
  </dependencies>
</project>"#,
    );
    mkdir(root, "core/src/java");
    mkdir(root, "core/src/main/java"); // overridden, so not a root
    mkdir(root, "api/src/main/java");
    mkdir(root, "api/src/test/kotlin");
    mkdir(root, "api/target/generated-sources/openapi");
    write(
        root,
        ".mvn/wrapper/maven-wrapper.properties",
        "distributionUrl=x\n",
    );
    write(root, "mvnw", "#!/bin/sh\n");
}

/// `payments`: a Gradle build (Kotlin DSL root, Groovy subproject) that
/// depends on com.acme:common-api.
fn gradle(root: &Path) {
    write(
        root,
        "settings.gradle.kts",
        r#"rootProject.name = "payments"
include("router", ":router:client")
include("legacy")
project(":legacy").projectDir = file("old/legacy")
includeBuild("../build-logic")
"#,
    );
    write(
        root,
        "gradle.properties",
        "group=com.acme.pay\nversion=3.0.0-SNAPSHOT\n",
    );
    write(
        root,
        "gradle/libs.versions.toml",
        r#"[versions]
common = "1.2.0"
mapstruct = "1.5.5.Final"
[libraries]
acme-common-api = { module = "com.acme:common-api", version.ref = "common" }
mapstruct = { group = "org.mapstruct", name = "mapstruct", version.ref = "mapstruct" }
mapstruct-processor = "org.mapstruct:mapstruct-processor:1.5.5.Final"
spring-bom = { module = "org.springframework.boot:spring-boot-dependencies", version = "3.3.0" }
[bundles]
mapping = ["mapstruct"]
"#,
    );
    write(root, "build.gradle.kts", "plugins { java }\n");
    write(
        root,
        "router/build.gradle.kts",
        r#"plugins { java }
dependencies {
    implementation(platform(libs.spring.bom))
    implementation(project(":router:client"))
    implementation(libs.acme.common.api)
    implementation(libs.bundles.mapping)
    annotationProcessor(libs.mapstruct.processor)
    compileOnly("org.projectlombok:lombok:1.18.30")
    runtimeOnly("org.postgresql:postgresql:42.7.1")
    testImplementation("org.junit.jupiter:junit-jupiter:5.10.1")
    implementation(libs.missing.thing)
}
"#,
    );
    write(
        root,
        "router/client/build.gradle.kts",
        "plugins { `java-library` }\n",
    );
    write(
        root,
        "old/legacy/build.gradle",
        r#"apply plugin: 'java'
group = 'com.acme.legacy'
dependencies {
    implementation group: 'com.google.guava', name: 'guava', version: '33.0.0-jre'
    implementation project(':router')
}
"#,
    );
    mkdir(root, "router/src/main/java");
    mkdir(root, "router/src/test/java");
    mkdir(
        root,
        "router/build/generated/sources/annotationProcessor/java/main",
    );
    mkdir(root, "old/legacy/src/main/java");
    mkdir(root, "buildSrc");
}

#[test]
fn maven_reactor() {
    let t = tempfile::tempdir().unwrap();
    maven(t.path());
    let p = read(t.path()).unwrap().unwrap();
    assert_eq!((p.tool, p.wrapper), (Tool::Maven, true));
    let names: Vec<&str> = p.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["common-parent", "common-core", "common-api"]);
    let core = &p.modules[1];
    assert_eq!(core.dir, "core");
    let c = core.coords.as_ref().unwrap();
    assert_eq!(
        (c.group.as_str(), c.version.as_deref()),
        ("com.acme", Some("1.2.0"))
    );
    // Managed version filled in from the parent, with its property.
    let slf = core
        .dependencies
        .iter()
        .find(|d| d.coords.artifact == "slf4j-api")
        .unwrap();
    assert_eq!(
        (slf.coords.version.as_deref(), slf.scope),
        (Some("2.0.9"), Scope::Compile)
    );
    assert_eq!(
        core.dependencies
            .iter()
            .find(|d| d.coords.artifact == "lombok")
            .unwrap()
            .scope,
        Scope::Provided
    );
    assert_eq!(
        core.sources
            .iter()
            .map(|s| s.path.as_str())
            .collect::<Vec<_>>(),
        ["core/src/java"]
    );
    let api = &p.modules[2];
    assert_eq!(api.depends_on, ["common-core"]);
    assert_eq!(api.dependencies.len(), 1);
    let kinds: Vec<(&str, RootKind)> = api
        .sources
        .iter()
        .map(|s| (s.path.as_str(), s.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("api/src/main/java", RootKind::Main),
            ("api/src/test/kotlin", RootKind::Test),
            ("api/target/generated-sources/openapi", RootKind::Generated)
        ]
    );
    assert!(p.notes.iter().any(|n| n.contains("BOM")));
    assert!(
        p.notes
            .iter()
            .any(|n| n.contains("spring-boot-starter-parent"))
    );
    assert_eq!(
        p.build_files,
        [
            ".mvn/wrapper/maven-wrapper.properties",
            "api/pom.xml",
            "core/pom.xml",
            "pom.xml"
        ]
    );
}

#[test]
fn gradle_build() {
    let t = tempfile::tempdir().unwrap();
    gradle(t.path());
    let p = read(t.path()).unwrap().unwrap();
    assert_eq!((p.tool, p.wrapper), (Tool::Gradle, false));
    let names: Vec<(&str, &str)> = p
        .modules
        .iter()
        .map(|m| (m.name.as_str(), m.dir.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            (":", ""),
            (":router", "router"),
            (":router:client", "router/client"),
            (":legacy", "old/legacy")
        ]
    );
    let router = &p.modules[1];
    let c = router.coords.as_ref().unwrap();
    assert_eq!(
        (c.group.as_str(), c.artifact.as_str(), c.version.as_deref()),
        ("com.acme.pay", "router", Some("3.0.0-SNAPSHOT"))
    );
    assert_eq!(router.depends_on, [":router:client"]);
    let deps: Vec<(String, Option<&str>, Scope)> = router
        .dependencies
        .iter()
        .map(|d| (d.coords.key(), d.coords.version.as_deref(), d.scope))
        .collect();
    assert_eq!(
        deps,
        [
            (
                "org.springframework.boot:spring-boot-dependencies".to_owned(),
                Some("3.3.0"),
                Scope::Platform
            ),
            (
                "com.acme:common-api".to_owned(),
                Some("1.2.0"),
                Scope::Compile
            ),
            (
                "org.mapstruct:mapstruct".to_owned(),
                Some("1.5.5.Final"),
                Scope::Compile
            ),
            (
                "org.mapstruct:mapstruct-processor".to_owned(),
                Some("1.5.5.Final"),
                Scope::Processor
            ),
            (
                "org.projectlombok:lombok".to_owned(),
                Some("1.18.30"),
                Scope::Provided
            ),
            (
                "org.postgresql:postgresql".to_owned(),
                Some("42.7.1"),
                Scope::Runtime
            ),
            (
                "org.junit.jupiter:junit-jupiter".to_owned(),
                Some("5.10.1"),
                Scope::Test
            ),
        ]
    );
    let generated = router
        .sources
        .iter()
        .find(|s| s.kind == RootKind::Generated)
        .unwrap();
    assert_eq!(
        generated.path,
        "router/build/generated/sources/annotationProcessor/java/main"
    );
    let legacy = &p.modules[3];
    assert_eq!(legacy.coords.as_ref().unwrap().group, "com.acme.legacy");
    assert_eq!(legacy.depends_on, [":router"]);
    assert_eq!(
        legacy.dependencies[0].coords.key(),
        "com.google.guava:guava"
    );
    assert_eq!(legacy.sources[0].path, "old/legacy/src/main/java");
    for needle in ["libs.missing.thing", "build-logic", "buildSrc"] {
        assert!(
            p.notes.iter().any(|n| n.contains(needle)),
            "{needle} in {:?}",
            p.notes
        );
    }
}

#[test]
fn links_and_fingerprints() {
    let t = tempfile::tempdir().unwrap();
    let (common, payments) = (t.path().join("common"), t.path().join("payments"));
    maven(&common);
    gradle(&payments);
    let projects: Vec<Project> = [&common, &payments]
        .iter()
        .map(|r| read(r).unwrap().unwrap())
        .collect();
    let l = links(&projects);
    assert_eq!(l.len(), 1);
    assert_eq!(
        (
            l[0].from_module.as_str(),
            l[0].to_module.as_str(),
            l[0].artifact.as_str()
        ),
        (":router", "common-api", "com.acme:common-api")
    );
    assert!(l[0].same_version);

    // Line endings do not change the fingerprint; content does.
    let before = projects[0].fingerprint.clone();
    let pom = std::fs::read_to_string(common.join("api/pom.xml")).unwrap();
    std::fs::write(common.join("api/pom.xml"), pom.replace('\n', "\r\n")).unwrap();
    assert_eq!(read(&common).unwrap().unwrap().fingerprint, before);
    std::fs::write(common.join("api/pom.xml"), pom.replace("4.13.2", "4.13.1")).unwrap();
    assert_ne!(read(&common).unwrap().unwrap().fingerprint, before);

    // A folder with no build.
    assert!(read(t.path()).unwrap().is_none());
}

#[test]
fn gradle_includes_over_several_lines() {
    let t = tempfile::tempdir().unwrap();
    let kts = t.path().join("kts");
    write(
        &kts,
        "settings.gradle.kts",
        "rootProject.name = \"streams\"\n\ninclude(\n    \"config\",\n    \"libs:testing\", // shared\n    \"server\"\n)\ninclude(\"tools\")\nincludeBuild(\"x\")\n",
    );
    let names: Vec<String> = mod_build::read(&kts)
        .unwrap()
        .unwrap()
        .modules
        .iter()
        .map(|m| m.name.clone())
        .collect();
    for want in [":config", ":libs:testing", ":server", ":tools"] {
        assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
    }
    assert!(!names.iter().any(|n| n == ":x"), "{names:?}");

    let groovy = t.path().join("groovy");
    write(
        &groovy,
        "settings.gradle",
        "rootProject.name = 'g'\ninclude 'a',\n        'b'\ninclude 'c'\n",
    );
    let names: Vec<String> = mod_build::read(&groovy)
        .unwrap()
        .unwrap()
        .modules
        .iter()
        .map(|m| m.name.clone())
        .collect();
    for want in [":a", ":b", ":c"] {
        assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
    }
}

#[test]
fn builds_below_a_folder_without_one_are_found() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    let put = |p: &str| {
        let f = r.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, "").unwrap();
    };
    for p in [
        "services/b/build.gradle.kts",
        "services/a/pom.xml",
        "services/a/core/pom.xml",
        "target/x/pom.xml",
        ".hidden/pom.xml",
        "other/.git/HEAD",
        "other/svc/pom.xml",
    ] {
        put(p);
    }
    let of = |d: &std::path::Path| mod_build::roots(d);
    assert_eq!(of(r), [r.join("services/a"), r.join("services/b")]);
    assert_eq!(of(&r.join("services/a")), [r.join("services/a")]);
}
