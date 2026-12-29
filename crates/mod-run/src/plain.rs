//! Applications in a folder without Maven or Gradle: its sources are compiled by the
//! JDK (and a Kotlin compiler that is on this computer), against the jars in `lib` or
//! `libs`, into a folder of our own. Nothing is written into the project.

use std::path::{Path, PathBuf};

/// The first word of a step before a start that is another program than the build tool.
pub const PROGRAM: &str = "$";

/// More than this is no small folder but one that holds several projects.
const MAX_FILES: usize = 5_000;
/// Folders that never hold sources of one's own.
const NOT: &[&str] = &[
    "target",
    "build",
    "out",
    "bin",
    "node_modules",
    "lib",
    "libs",
];

/// What is compiled, and with what.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub roots: Vec<PathBuf>,
    pub java: Vec<PathBuf>,
    pub kotlin: Vec<PathBuf>,
    pub libraries: Vec<PathBuf>,
}

fn is_source(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e, "java" | "kt"))
}

/// The folders whose packages the sources are in.
#[must_use]
pub fn roots(root: &Path) -> Vec<PathBuf> {
    let usual: Vec<PathBuf> = ["src/main/java", "src/main/kotlin"]
        .iter()
        .map(|d| root.join(d))
        .filter(|d| d.is_dir())
        .collect();
    if !usual.is_empty() {
        return usual;
    }
    let src = root.join("src");
    if src.is_dir() {
        return vec![src];
    }
    // The folder itself, when sources lie in it: not one that holds many projects.
    let here = std::fs::read_dir(root).is_ok_and(|d| d.flatten().any(|e| is_source(&e.path())));
    if here {
        vec![root.to_path_buf()]
    } else {
        Vec::new()
    }
}

/// The sources below the roots, those of tests left out.
#[must_use]
pub fn files(root: &Path) -> Vec<PathBuf> {
    let tests = root.join("src").join("test");
    let mut out = Vec::new();
    let mut todo = roots(root);
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                // Only at the top: `com.shop.build` is a package.
                let never = d == root && NOT.contains(&name.as_str());
                if !name.starts_with('.') && !never && p != tests {
                    todo.push(p);
                }
            } else if kind.is_file() && is_source(&p) && name != "module-info.java" {
                out.push(p);
            }
            if out.len() > MAX_FILES {
                return Vec::new();
            }
        }
    }
    out.sort();
    out
}

#[must_use]
pub fn sources(root: &Path) -> Sources {
    let (kotlin, java) = files(root)
        .into_iter()
        .partition(|p| p.extension().is_some_and(|e| e == "kt"));
    let mut libraries: Vec<PathBuf> = ["lib", "libs"]
        .iter()
        .filter_map(|d| std::fs::read_dir(root.join(d)).ok())
        .flat_map(|d| d.flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jar"))
        .collect();
    libraries.sort();
    Sources {
        roots: roots(root),
        java,
        kotlin,
        libraries,
    }
}

/// Where the classes of `root` go.
#[must_use]
pub fn classes(cache: &Path, root: &Path) -> PathBuf {
    cache.join("run-plain").join(mod_build::cache_key(root))
}

/// A Kotlin compiler with its library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kotlin {
    pub jars: Vec<PathBuf>,
    pub stdlib: PathBuf,
}

fn version(v: &str) -> Vec<u32> {
    v.split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

/// One of the Kotlin folder `lib`, as an installed compiler has it.
fn installed(lib: &Path) -> Option<Kotlin> {
    let (main, stdlib) = (
        lib.join("kotlin-compiler.jar"),
        lib.join("kotlin-stdlib.jar"),
    );
    if !main.is_file() || !stdlib.is_file() {
        return None;
    }
    let more = [
        "kotlin-reflect.jar",
        "kotlin-script-runtime.jar",
        "kotlinx-coroutines-core-jvm.jar",
        "annotations-13.0.jar",
        "trove4j.jar",
    ];
    let mut jars = vec![main, stdlib.clone()];
    jars.extend(more.iter().map(|m| lib.join(m)).filter(|p| p.is_file()));
    Some(Kotlin { jars, stdlib })
}

/// The jar `artifact-version.jar` below `store`: Gradle keeps it one folder further down.
fn jar(store: &Path, artifact: &str, version: &str) -> Option<PathBuf> {
    let dir = store.join(artifact).join(version);
    let name = format!("{artifact}-{version}.jar");
    let flat = dir.join(&name);
    if flat.is_file() {
        return Some(flat);
    }
    let found = std::fs::read_dir(&dir).ok()?.flatten();
    found.map(|e| e.path().join(&name)).find(|p| p.is_file())
}

fn versions(store: &Path, artifact: &str) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(store.join(artifact))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    all.sort_by_key(|v| std::cmp::Reverse(version(v)));
    all
}

/// The newest one that a build has left in a local repository.
fn left(store: &Path, coroutines: &Path, annotations: &Path) -> Option<Kotlin> {
    let main = "kotlin-compiler-embeddable";
    versions(store, main).into_iter().find_map(|v| {
        let stdlib = jar(store, "kotlin-stdlib", &v)?;
        let mut jars = vec![jar(store, main, &v)?, stdlib.clone()];
        // It needs one, and asks for an older one than itself.
        let reflect = "kotlin-reflect";
        jars.push(jar(store, reflect, &v).or_else(|| {
            let all = versions(store, reflect);
            all.iter()
                .filter(|r| version(r) <= version(&v))
                .find_map(|r| jar(store, reflect, r))
        })?);
        jars.extend(jar(store, "kotlin-script-runtime", &v));
        for (store, own) in [
            (coroutines, "kotlinx-coroutines-core-jvm"),
            (annotations, "annotations"),
        ] {
            let all = versions(store, own);
            jars.push(all.iter().find_map(|v| jar(store, own, v))?);
        }
        Some(Kotlin { jars, stdlib })
    })
}

/// The Kotlin compiler of this computer: an installed one, else one of a build.
#[must_use]
pub fn kotlin() -> Option<Kotlin> {
    let homes = std::env::var_os("KOTLIN_HOME").map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&path)
        .map(|d| d.join("kotlinc"))
        .find(|p| p.is_file())
        .and_then(|p| p.canonicalize().ok())
        .and_then(|p| Some(p.parent()?.parent()?.to_path_buf()));
    if let Some(k) = homes
        .into_iter()
        .chain(on_path)
        .find_map(|h| installed(&h.join("lib")).or_else(|| installed(&h.join("libexec/lib"))))
    {
        return Some(k);
    }
    let home = std::env::home_dir()?;
    let m2 = home.join(".m2/repository/org/jetbrains");
    let gradle = home.join(".gradle/caches/modules-2/files-2.1");
    left(&m2.join("kotlin"), &m2.join("kotlinx"), &m2).or_else(|| {
        left(
            &gradle.join("org.jetbrains.kotlin"),
            &gradle.join("org.jetbrains.kotlinx"),
            &gradle.join("org.jetbrains"),
        )
    })
}

fn joined(paths: &[PathBuf]) -> String {
    std::env::join_paths(paths)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What `java` is told to compile the Kotlin sources; Java ones are looked at, too.
#[must_use]
pub fn kotlin_args(k: &Kotlin, s: &Sources, to: &Path, jdk: &Path, major: u32) -> Vec<String> {
    let mut cp = s.libraries.clone();
    cp.push(k.stdlib.clone());
    let mut a = Vec::new();
    if major >= 22 {
        // Else Java's warnings about the compiler stand before what is wrong.
        a.push("--enable-native-access=ALL-UNNAMED".to_owned());
    }
    a.extend([
        "-cp".to_owned(),
        joined(&k.jars),
        "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler".to_owned(),
        "-no-stdlib".to_owned(),
        "-no-reflect".to_owned(),
        "-nowarn".to_owned(),
        "-jdk-home".to_owned(),
        jdk.to_string_lossy().into_owned(),
        "-jvm-target".to_owned(),
        // One that each compiler of the last years knows.
        if major >= 21 {
            "21"
        } else if major >= 17 {
            "17"
        } else if major >= 11 {
            "11"
        } else {
            "1.8"
        }
        .to_owned(),
        "-d".to_owned(),
        to.to_string_lossy().into_owned(),
        "-cp".to_owned(),
        joined(&cp),
    ]);
    a.extend(
        s.kotlin
            .iter()
            .chain(&s.java)
            .map(|p| p.to_string_lossy().into_owned()),
    );
    a
}

/// What `javac` is told, as the text of an argument file.
#[must_use]
pub fn java_args(s: &Sources, stdlib: Option<&Path>, to: &Path, major: u32) -> String {
    let mut cp = vec![to.to_path_buf()];
    cp.extend(s.libraries.iter().cloned());
    cp.extend(stdlib.map(Path::to_path_buf));
    let mut a = vec![
        "-g".to_owned(),
        "-encoding".into(),
        "UTF-8".into(),
        "-nowarn".into(),
    ];
    if major >= 21 && !s.libraries.is_empty() {
        // Since 23 processors in libraries (Lombok) are left out unless asked for.
        a.push("-proc:full".into());
    }
    a.extend(["-d".to_owned(), to.to_string_lossy().into_owned()]);
    a.extend(["-cp".to_owned(), joined(&cp)]);
    a.extend(s.java.iter().map(|p| p.to_string_lossy().into_owned()));
    a.iter()
        .map(|x| format!("\"{}\"\n", x.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect()
}

/// What it starts with: its classes, its files beside them, and libraries.
#[must_use]
pub fn class_path(cache: &Path, root: &Path, kotlin: Option<&Kotlin>) -> Vec<PathBuf> {
    let s = sources(root);
    let mut out = vec![classes(cache, root)];
    let resources = root.join("src/main/resources");
    if resources.is_dir() {
        out.push(resources);
    }
    // Files that lie beside the sources are found there.
    out.extend(s.roots);
    out.extend(s.libraries);
    out.extend(kotlin.map(|k| k.stdlib.clone()));
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn put(root: &Path, files: &[&str]) {
        for f in files {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
    }

    #[test]
    fn sources_are_found_in_three_shapes() {
        let t = tempfile::tempdir().unwrap();
        let usual = t.path().join("usual");
        put(
            &usual,
            &[
                "src/main/java/a/A.java",
                "src/main/kotlin/a/B.kt",
                "src/test/java/a/T.java",
                "lib/x.jar",
                "lib/x.txt",
            ],
        );
        let s = sources(&usual);
        assert_eq!((s.java.len(), s.kotlin.len(), s.libraries.len()), (1, 1, 1));
        let src = t.path().join("src-only");
        put(
            &src,
            &[
                "src/a/A.java",
                "src/a/build/C.java",
                "src/test/T.java",
                "src/module-info.java",
            ],
        );
        assert_eq!(sources(&src).java.len(), 2);
        let flat = t.path().join("flat");
        put(&flat, &["Main.java", "a/B.java", "out/a/Old.java"]);
        assert_eq!(sources(&flat).java.len(), 2);
        // A folder of folders is no application.
        let many = t.path().join("many");
        put(&many, &["one/src/A.java", "two/src/B.java"]);
        assert_eq!(sources(&many), Sources::default());
    }

    #[test]
    fn a_compiler_left_by_a_build_is_found_with_its_library() {
        let t = tempfile::tempdir().unwrap();
        let k = t.path().join("kotlin");
        put(
            &k,
            &[
                "kotlin-compiler-embeddable/2.9.0/kotlin-compiler-embeddable-2.9.0.jar",
                "kotlin-stdlib/2.9.0/kotlin-stdlib-2.9.0.jar",
                "kotlin-reflect/1.6.10/kotlin-reflect-1.6.10.jar",
                "kotlinx-coroutines-core-jvm/1.8.0/kotlinx-coroutines-core-jvm-1.8.0.jar",
                "annotations/13.0/annotations-13.0.jar",
                // Newer, and without its library.
                "kotlin-compiler-embeddable/2.10.0/h/kotlin-compiler-embeddable-2.10.0.jar",
            ],
        );
        let got = left(&k, &k, &k).unwrap();
        assert!(got.stdlib.ends_with("kotlin-stdlib-2.9.0.jar"));
        put(&k, &["kotlin-stdlib/2.10.0/h/kotlin-stdlib-2.10.0.jar"]);
        let got = left(&k, &k, &k).unwrap();
        assert!(got.stdlib.ends_with("kotlin-stdlib-2.10.0.jar"));
    }

    #[test]
    fn an_argument_file_keeps_blanks_and_backslashes() {
        let s = Sources {
            java: vec![PathBuf::from("C:\\my work\\A.java")],
            ..Sources::default()
        };
        let text = java_args(&s, None, Path::new("/out"), 17);
        assert!(text.ends_with("\"C:\\\\my work\\\\A.java\"\n"), "{text}");
    }
}
