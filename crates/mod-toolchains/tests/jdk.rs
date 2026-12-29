#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Detection and per-repository choice on fixture directories.

use std::path::Path;
use std::sync::Arc;

use mod_toolchains::{Fit, Probe, Strictness, ToolchainsModule, choose, detect, requirements};
use serde_json::{Value, json};

fn jdk(home: &Path, version: &str, implementor: &str, image: &str) {
    std::fs::create_dir_all(home.join("bin")).unwrap();
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    std::fs::write(home.join("bin").join(exe), "").unwrap();
    std::fs::write(
        home.join("release"),
        format!(
            "IMPLEMENTOR=\"{implementor}\"\nJAVA_VERSION=\"{version}\"\nIMAGE_TYPE=\"{image}\"\n"
        ),
    )
    .unwrap();
}

fn write(root: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join(name), text).unwrap();
}

/// JAVA_HOME = temurin 17; sdkman has temurin 17.0.9, corretto 21 and a
/// JRE 11; a macOS-style bundle has zulu 8; one directory is not a JDK.
fn machine(t: &Path) -> Probe {
    let sdk = t.join("sdkman");
    jdk(&sdk.join("17.0.9-tem"), "17.0.9", "Eclipse Adoptium", "JDK");
    jdk(&sdk.join("21.0.1-amzn"), "21.0.1", "Amazon.com Inc.", "JDK");
    jdk(&sdk.join("11.0.2-jre"), "11.0.2", "Eclipse Adoptium", "JRE");
    std::fs::create_dir_all(sdk.join("not-a-jdk")).unwrap();
    let mac = t.join("jvms");
    jdk(
        &mac.join("zulu-8.jdk/Contents/Home"),
        "1.8.0_392",
        "Azul Systems, Inc.",
        "JDK",
    );
    let home17 = t.join("opt/jdk-17.0.2");
    jdk(&home17, "17.0.2", "Eclipse Adoptium", "JDK");
    Probe {
        java_home: Some(home17.clone()),
        path: vec![home17.join("bin")],
        roots: vec![
            ("sdkman".into(), sdk),
            ("system".into(), mac),
            ("system".into(), t.join("opt")),
        ],
        registry: Vec::new(),
        own: Vec::new(),
    }
}

#[test]
fn detection() {
    let t = tempfile::tempdir().unwrap();
    let found = detect(&machine(t.path()));
    let got: Vec<(u32, &str, Option<&str>)> = found
        .iter()
        .map(|j| (j.major, j.version.as_str(), j.vendor))
        .collect();
    assert_eq!(
        got,
        vec![
            (21, "21.0.1", Some("corretto")),
            (17, "17.0.9", Some("temurin")),
            (17, "17.0.2", Some("temurin")),
            (11, "11.0.2", Some("temurin")),
            (8, "1.8.0_392", Some("zulu")),
        ]
    );
    let home17 = found.iter().find(|j| j.version == "17.0.2").unwrap();
    assert_eq!(home17.sources, vec!["JAVA_HOME", "PATH", "system"]);
    assert!(found.iter().find(|j| j.major == 11).unwrap().jre_only);
}

#[test]
fn repository_requirements_and_choice() {
    let t = tempfile::tempdir().unwrap();
    let jdks = detect(&machine(t.path()));
    let pick = |root: &Path| {
        let c = choose(&jdks, requirements(root));
        (c.jdk.map(|j| j.version), c.fit)
    };
    let repos = t.path().join("repos");

    // Nothing stated: JAVA_HOME.
    let r = repos.join("plain");
    std::fs::create_dir_all(&r).unwrap();
    assert_eq!(pick(&r), (Some("17.0.2".into()), Fit::Default));

    // SDKMAN pin with a full version wins over the Maven level.
    let r = repos.join("sdkman");
    write(&r, ".sdkmanrc", "# pinned\njava=17.0.9-tem\n");
    write(
        &r,
        "pom.xml",
        "<properties><maven.compiler.release>11</maven.compiler.release></properties>",
    );
    let reqs = requirements(&r);
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        (reqs[0].major, reqs[0].vendor, reqs[0].strictness),
        (17, Some("temurin"), Strictness::Exact)
    );
    assert_eq!(pick(&r), (Some("17.0.9".into()), Fit::Matched));

    // .java-version with a vendor prefix.
    let r = repos.join("jenv");
    write(&r, ".java-version", "corretto64-21\n");
    assert_eq!(pick(&r), (Some("21.0.1".into()), Fit::Matched));

    // Gradle toolchain asks for a version nobody has: missing, not a guess.
    let r = repos.join("gradle");
    write(
        &r,
        "build.gradle.kts",
        "java {\n  toolchain {\n    languageVersion.set(JavaLanguageVersion.of(25))\n    vendor.set(JvmVendorSpec.ADOPTIUM)\n  }\n}\n",
    );
    let c = choose(&jdks, requirements(&r));
    assert_eq!(
        (c.fit, c.requirement.as_ref().map(|q| q.vendor)),
        (Fit::Missing, Some(Some("temurin")))
    );

    // Kotlin's jvmToolchain(17) picks the newest 17.
    let r = repos.join("kotlin");
    write(&r, "build.gradle.kts", "kotlin { jvmToolchain(17) }\n");
    assert_eq!(pick(&r), (Some("17.0.9".into()), Fit::Matched));

    // Maven minimum 11: the JRE cannot compile, so the closest newer JDK.
    let r = repos.join("maven");
    write(
        &r,
        "pom.xml",
        "<properties><java.version>11</java.version></properties>",
    );
    assert_eq!(pick(&r), (Some("17.0.9".into()), Fit::Compatible));

    // Gradle sourceCompatibility 1.8: zulu 8.
    let r = repos.join("legacy");
    write(
        &r,
        "build.gradle",
        "sourceCompatibility = JavaVersion.VERSION_1_8\n",
    );
    let reqs = requirements(&r);
    assert_eq!(
        (reqs[0].major, reqs[0].strictness),
        (8, Strictness::Minimum)
    );
    assert_eq!(pick(&r), (Some("1.8.0_392".into()), Fit::Matched));

    // asdf.
    let r = repos.join("asdf");
    write(&r, ".tool-versions", "nodejs 20.1.0\njava temurin-17.0.2\n");
    assert_eq!(pick(&r), (Some("17.0.2".into()), Fit::Matched));
}

#[tokio::test(flavor = "multi_thread")]
async fn through_the_api() {
    use core_kernel::{Kernel, KernelConfig};
    let t = tempfile::tempdir().unwrap();
    let probe = machine(t.path());
    let repo = t.path().join("repo");
    write(&repo, ".java-version", "21\n");
    let mut c = KernelConfig::new(core_settings::Paths::under(t.path().join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(ToolchainsModule::with_probe(probe))];
    let k = Kernel::start(c).await.unwrap();
    let h = k.handle();
    let p = h.plugins();
    let list = p.invoke("jdk.list", Value::Null).await.unwrap();
    assert_eq!(list["jdks"].as_array().unwrap().len(), 5);
    let r = p
        .invoke("jdk.for_repo", json!({ "path": repo }))
        .await
        .unwrap();
    assert_eq!(
        (r["fit"].as_str(), r["jdk"]["version"].as_str()),
        (Some("matched"), Some("21.0.1"))
    );
    assert_eq!(r["requirement"]["file"], ".java-version");
    assert!(r["build_jdk"].is_null());
    // A Gradle that is too old for it runs with the closest JDK it can.
    write(
        &repo.join("gradle/wrapper"),
        "gradle-wrapper.properties",
        "distributionUrl=https\\://services.gradle.org/distributions/gradle-7.6.4-bin.zip\n",
    );
    let r = p
        .invoke("jdk.for_repo", json!({ "path": repo }))
        .await
        .unwrap();
    assert_eq!(r["jdk"]["major"], 21);
    assert_eq!(r["build_jdk"]["version"], "17.0.9");
    assert!(
        p.invoke("jdk.for_repo", json!({ "path": t.path().join("nope") }))
            .await
            .is_err()
    );
}

#[test]
fn registry_entries_are_detected() {
    let t = tempfile::tempdir().unwrap();
    let home = t
        .path()
        .join("Program Files/Eclipse Adoptium/jdk-21.0.5.11-hotspot");
    jdk(&home, "21.0.5", "Eclipse Adoptium", "JDK");
    let probe = Probe {
        registry: vec![home.clone(), t.path().join("gone")],
        ..Probe::default()
    };
    let found = detect(&probe);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].sources, vec!["registry".to_owned()]);
}

#[test]
fn a_level_of_modules_and_shared_scripts_counts() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    write(r, "settings.gradle.kts", "include(\"app\")\n");
    assert!(requirements(r).is_empty());
    write(
        &r.join("app"),
        "build.gradle.kts",
        "java { sourceCompatibility = JavaVersion.VERSION_11 }\n",
    );
    // What the build made is not asked.
    write(&r.join("app/build/tmp"), "x.gradle", "jvmToolchain(25)\n");
    write(
        &r.join("buildSrc/src/main/kotlin"),
        "java-conventions.gradle.kts",
        "java { toolchain { languageVersion.set(JavaLanguageVersion.of(21)) } }\n",
    );
    let got = requirements(r);
    assert_eq!((got[0].major, got[0].strictness), (21, Strictness::Exact));
    assert_eq!(
        got[0].file,
        "buildSrc/src/main/kotlin/java-conventions.gradle.kts"
    );
    // The root's own word wins.
    write(r, "build.gradle.kts", "kotlin { jvmToolchain(17) }\n");
    assert_eq!(requirements(r)[0].major, 17);
}

#[test]
fn spring_boot_says_a_level_when_the_project_does_not() {
    let t = tempfile::tempdir().unwrap();
    let pom = |v: &str, more: &str| {
        format!(
            "<project><parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>{v}</version></parent>{more}</project>"
        )
    };
    write(t.path(), "pom.xml", &pom("3.5.0", ""));
    assert_eq!(requirements(t.path())[0].major, 17);
    write(t.path(), "pom.xml", &pom("2.7.18", ""));
    assert_eq!(requirements(t.path())[0].major, 8);
    write(
        t.path(),
        "pom.xml",
        &pom(
            "3.5.0",
            "<properties><java.version>21</java.version></properties>",
        ),
    );
    assert_eq!(requirements(t.path())[0].major, 21);
}

#[test]
fn a_wrapper_says_which_java_its_gradle_runs_with() {
    let t = tempfile::tempdir().unwrap();
    let of = |v: &str| {
        write(
            &t.path().join("gradle/wrapper"),
            "gradle-wrapper.properties",
            &format!("distributionUrl=https\\://x.example.com/gradle-{v}-all.zip\n"),
        );
        mod_toolchains::gradle_runs_with(t.path())
    };
    assert_eq!(of("6.9.4"), Some((8, 15)));
    assert_eq!(of("8.10.2"), Some((8, 23)));
    assert_eq!(of("9.0.0"), Some((17, 24)));
    assert_eq!(of("4.10"), None);
    assert_eq!(of("12.0"), Some((17, u32::MAX)));
}
