#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mod_build::{Classpath, SetClasspath, Tool};
use mod_lsp::java::{compliance, write_shadow};
use mod_lsp::servers::{Probe, config_dir_name, jdtls_args, read_jdtls};
use mod_lsp::{Language, find_root};

fn touch(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, "x").unwrap();
}

#[test]
fn roots_and_languages() {
    let t = tempfile::tempdir().unwrap();
    let repo = t.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    touch(&repo.join("pom.xml"));
    touch(&repo.join("app/pom.xml"));
    let f = repo.join("app/src/main/java/A.java");
    touch(&f);
    assert_eq!(find_root(&f), repo);
    let loose = t.path().join("loose/B.kt");
    touch(&loose);
    assert_eq!(find_root(&loose), t.path().join("loose"));
    assert_eq!(Language::of(&f), Some(Language::Java));
    assert_eq!(Language::of(&loose), Some(Language::Kotlin));
    assert_eq!(
        Language::of(Path::new("build.gradle.kts")),
        Some(Language::Kotlin)
    );
    assert_eq!(Language::of(Path::new("x.py")), None);
}

#[test]
fn finds_a_jdtls_install() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("jdtls");
    touch(&home.join("plugins/org.eclipse.equinox.launcher_1.6.0.jar"));
    touch(&home.join("plugins/org.eclipse.equinox.launcher_1.7.0.jar"));
    touch(&home.join("plugins/org.eclipse.equinox.launcher.gtk_1.0.jar"));
    let cfg = config_dir_name(std::env::consts::OS, std::env::consts::ARCH);
    std::fs::create_dir_all(home.join(cfg.trim_end_matches("_arm"))).unwrap();
    let ls = read_jdtls(&home).unwrap();
    assert!(
        ls.launcher
            .ends_with("org.eclipse.equinox.launcher_1.7.0.jar")
    );
    assert_eq!(config_dir_name("macos", "aarch64"), "config_mac_arm");
    assert_eq!(config_dir_name("windows", "x86_64"), "config_win");
    assert_eq!(config_dir_name("linux", "x86_64"), "config_linux");
    assert!(read_jdtls(t.path()).is_none());

    let probe = Probe {
        jdtls_dirs: vec![t.path().join("nope"), home.clone()],
        ..Probe::default()
    };
    assert_eq!(probe.find_jdtls(None).unwrap().home, home);
    assert!(probe.find_kotlin(None).is_none());

    let args = jdtls_args(
        &ls,
        Path::new("/c/cfg"),
        Path::new("/c/data"),
        768,
        None,
        None,
    );
    assert!(args.contains(&"-Xmx768m".to_owned()));
    assert!(!args.iter().any(|a| a.contains("SharedArchive")));
    let cached = jdtls_args(
        &ls,
        Path::new("/c/cfg"),
        Path::new("/c/data"),
        768,
        Some(Path::new("/c/classes.jsa")),
        None,
    );
    let lombok = jdtls_args(
        &ls,
        Path::new("/c/cfg"),
        Path::new("/c/data"),
        768,
        Some(Path::new("/c/classes.jsa")),
        Some(Path::new("/m/lombok-1.18.38.jar")),
    );
    let agent = lombok
        .iter()
        .position(|a| a == "-javaagent:/m/lombok-1.18.38.jar")
        .unwrap();
    assert!(agent < lombok.iter().position(|a| a == "-jar").unwrap());
    assert!(!lombok.iter().any(|a| a.contains("SharedArchive")));
    let jar = cached.iter().position(|a| a == "-jar").unwrap();
    let cds = cached
        .iter()
        .position(|a| a == "-XX:SharedArchiveFile=/c/classes.jsa")
        .unwrap();
    assert!(cds < jar);
    let data = args.iter().position(|a| a == "-data").unwrap();
    assert_eq!(args[data + 1], "/c/data");
    assert!(
        args.iter()
            .any(|a| a.starts_with("-Dosgi.sharedConfiguration.area="))
    );
}

#[test]
fn shadow_project_links_sources_and_lists_jars() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    for d in [
        "lib/src/main/java",
        "app/src/main/java",
        "app/src/test/java",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(
        root.join("pom.xml"),
        r#"<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>p</artifactId><version>1</version><packaging>pom</packaging><modules><module>lib</module><module>app</module></modules></project>"#,
    )
    .unwrap();
    for m in ["lib", "app"] {
        std::fs::write(
            root.join(m).join("pom.xml"),
            format!(r#"<project><modelVersion>4.0.0</modelVersion><parent><groupId>g</groupId><artifactId>p</artifactId><version>1</version></parent><artifactId>{m}</artifactId></project>"#),
        )
        .unwrap();
    }
    let project = mod_build::read(&root).unwrap().unwrap();

    let jars = t.path().join("m2");
    let main_jar = jars.join("slf4j-api-2.0.9.jar");
    let test_jar = jars.join("junit-4.13.jar");
    touch(&main_jar);
    touch(&jars.join("slf4j-api-2.0.9-sources.jar"));
    touch(&test_jar);
    let lib_classes = root.join("lib/target/classes");
    std::fs::create_dir_all(&lib_classes).unwrap();
    let mut sets = BTreeMap::new();
    sets.insert(
        "main".to_owned(),
        SetClasspath {
            compile: vec![lib_classes.clone(), main_jar.clone()],
            runtime: vec![],
        },
    );
    sets.insert(
        "test".to_owned(),
        SetClasspath {
            compile: vec![
                main_jar.clone(),
                test_jar.clone(),
                PathBuf::from("/missing.jar"),
            ],
            runtime: vec![],
        },
    );
    let mut modules = BTreeMap::new();
    modules.insert("app".to_owned(), sets);
    let cp = Classpath {
        tool: Tool::Maven,
        fingerprint: project.fingerprint.clone(),
        java_home: None,
        resolved_at_ms: 0,
        elapsed_ms: 0,
        modules,
    };

    let out = t.path().join("cache/project");
    let s = write_shadow(&out, &project, Some(&cp), Some(17), &[]).unwrap();
    assert!(s.changed);
    assert_eq!(s.sources, 3);
    assert_eq!(s.libraries, 2);
    let classpath = std::fs::read_to_string(out.join(".classpath")).unwrap();
    let project_xml = std::fs::read_to_string(out.join(".project")).unwrap();
    assert!(project_xml.contains("lib/src/main/java</location>"));
    assert!(
        !classpath.contains("target/classes"),
        "sibling output must not be a library"
    );
    assert!(!classpath.contains("missing.jar"));
    assert!(classpath.contains("sourcepath="));
    // junit is test-only, slf4j is not.
    let junit = classpath.lines().find(|l| l.contains("junit")).unwrap();
    assert!(junit.contains("name=\"test\""));
    let slf = classpath
        .lines()
        .find(|l| l.contains("slf4j-api-2.0.9.jar\""))
        .unwrap();
    assert!(!slf.contains("name=\"test\""));
    let prefs = std::fs::read_to_string(out.join(".settings/org.eclipse.jdt.core.prefs")).unwrap();
    assert!(prefs.contains("compliance=17"));
    // Nothing written into the repository, and a second run changes nothing.
    assert!(!root.join(".project").exists());
    assert!(
        !write_shadow(&out, &project, Some(&cp), Some(17), &[])
            .unwrap()
            .changed
    );
    assert_eq!(compliance(8), "1.8");
    assert_eq!(compliance(21), "21");
}

#[test]
fn heap_follows_the_machine() {
    assert_eq!(mod_lsp::default_heap_mb(Some(8 * 1024)), 768);
    assert_eq!(mod_lsp::default_heap_mb(Some(16 * 1024)), 1024);
    assert_eq!(mod_lsp::default_heap_mb(Some(32 * 1024)), 2048);
    assert_eq!(mod_lsp::default_heap_mb(Some(64 * 1024)), 3072);
    assert_eq!(mod_lsp::default_heap_mb(None), 1024);
}

#[test]
fn folders_without_a_build_file_use_conventional_roots() {
    let t = tempfile::tempdir().unwrap();
    let plain = mod_lsp::bare_project(t.path());
    assert_eq!(plain.modules[0].sources[0].path, "");
    std::fs::create_dir_all(t.path().join("src/main/java/a")).unwrap();
    std::fs::create_dir_all(t.path().join("src/test/java/a")).unwrap();
    let p = mod_lsp::bare_project(t.path());
    let roots: Vec<&str> = p.modules[0]
        .sources
        .iter()
        .map(|s| s.path.as_str())
        .collect();
    assert_eq!(roots, ["src/main/java", "src/test/java"]);
    assert!(matches!(
        p.modules[0].sources[1].kind,
        mod_build::RootKind::Test
    ));
}

#[test]
fn only_trusted_folders_run_their_build() {
    let t = tempfile::tempdir().unwrap();
    let repo = t.path().join("work/orders");
    let evil = t.path().join("work-evil");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&evil).unwrap();
    let list = serde_json::json!([t.path().join("work")]);
    assert!(mod_lsp::trusted(Some(&list), &repo));
    assert!(
        !mod_lsp::trusted(Some(&list), &evil),
        "a name that starts the same"
    );
    assert!(!mod_lsp::trusted(
        Some(&list),
        &repo.join("../../work-evil")
    ));
    assert!(!mod_lsp::trusted(None, &repo));
    assert!(!mod_lsp::trusted(Some(&serde_json::json!([""])), &repo));
}
