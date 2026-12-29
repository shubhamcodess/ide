//! Folders of sources and resources beside the usual ones: read from where a build file
//! names them, and named there anew. Nothing is written here; the text goes to who asked.

use std::path::Path;

use regex::Regex;

use crate::add::lead_of;
use crate::level::Rewrite;
use crate::model::join;
use crate::xml::{Tree, tree};
use crate::{BuildModule, Project, RootKind, SourceRoot, Tool};

const HELPER: &str = "build-helper-maven-plugin";
const HELPER_VERSION: &str = "3.6.0";

fn plugins<'a>(t: &'a Tree<'_>, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    t.root()
        .and_then(|r| t.path(r, &["build", "plugins"]))
        .into_iter()
        .flat_map(|l| t.children(l))
        .filter(move |p| t.text_of(*p, "artifactId") == Some(name))
}

/// The executions of a plugin that run `goal`.
fn executions(t: &Tree<'_>, plugin: usize, goal: &str) -> Vec<usize> {
    t.child(plugin, "executions")
        .into_iter()
        .flat_map(|l| t.children(l))
        .filter(|e| {
            t.child(*e, "goals")
                .is_some_and(|g| t.children(g).any(|x| t.value(x).0 == goal))
        })
        .collect()
}

fn plain(folder: &str) -> Option<String> {
    let f = folder
        .trim()
        .replace('\\', "/")
        .replace("${project.basedir}/", "")
        .replace("${basedir}/", "")
        .replace("$projectDir/", "");
    let f = f.trim_start_matches("./").trim_end_matches('/');
    (!f.is_empty() && !f.contains('$') && !f.starts_with('/')).then(|| f.to_owned())
}

fn in_pom(text: &str) -> Vec<(String, RootKind)> {
    let t = tree(text);
    let mut out = Vec::new();
    for p in plugins(&t, HELPER) {
        for (goal, kind) in [
            ("add-source", RootKind::Main),
            ("add-test-source", RootKind::Test),
        ] {
            for e in executions(&t, p, goal) {
                let list = t.path(e, &["configuration", "sources"]);
                for s in list.into_iter().flat_map(|l| t.children(l)) {
                    out.extend(plain(t.value(s).0).map(|f| (f, kind)));
                }
            }
        }
    }
    let build = t.root().and_then(|r| t.child(r, "build"));
    for (list, kind) in [
        ("resources", RootKind::Resources),
        ("testResources", RootKind::TestResources),
    ] {
        let list = build.and_then(|b| t.child(b, list));
        for r in list.into_iter().flat_map(|l| t.children(l)) {
            out.extend(t.text_of(r, "directory").and_then(plain).map(|f| (f, kind)));
        }
    }
    out
}

fn in_script(text: &str) -> Vec<(String, RootKind)> {
    let (Ok(dirs), Ok(word), Ok(set), Ok(what)) = (
        Regex::new(r"\bsrcDirs?\b([^\n}]*)"),
        Regex::new(r#"["']([^"'\n]+)["']"#),
        Regex::new(r"\b(main|test|\w+Test)\b"),
        Regex::new(r"\b(java|kotlin|resources)\b"),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for c in dirs.captures_iter(text) {
        let (Some(all), Some(names)) = (c.get(0), c.get(1)) else {
            continue;
        };
        // The set and the kind are the ones said last before it.
        let before = text.get(..all.start()).unwrap_or_default();
        if before.rsplit('\n').next().is_some_and(|l| l.contains("//")) {
            continue;
        }
        let Some(of) = set.find_iter(before).last() else {
            continue;
        };
        let resources = what
            .find_iter(before)
            .last()
            .is_some_and(|m| m.as_str() == "resources");
        let kind = match (of.as_str() == "main", resources) {
            (true, false) => RootKind::Main,
            (true, true) => RootKind::Resources,
            (false, false) => RootKind::Test,
            (false, true) => RootKind::TestResources,
        };
        for w in word.captures_iter(names.as_str()) {
            out.extend(w.get(1).and_then(|w| plain(w.as_str())).map(|f| (f, kind)));
        }
    }
    out
}

/// The folders that the build file of a module names.
pub(crate) fn declared(root: &Path, dir: &str, tool: Tool) -> Vec<SourceRoot> {
    let files: &[&str] = match tool {
        Tool::Maven => &["pom.xml"],
        Tool::Gradle => &["build.gradle.kts", "build.gradle"],
    };
    let Some(text) = files
        .iter()
        .find_map(|f| std::fs::read_to_string(root.join(join(dir, f))).ok())
    else {
        return Vec::new();
    };
    match tool {
        Tool::Maven => in_pom(&text),
        Tool::Gradle => in_script(&text),
    }
    .into_iter()
    .map(|(f, kind)| SourceRoot {
        path: join(dir, &f),
        kind,
    })
    .collect()
}

/// Puts `block`, indented by two blanks a level, as the last thing into an element.
fn put(text: &str, t: &Tree<'_>, at: usize, block: &str) -> Result<String, String> {
    let e = t
        .el(at)
        .filter(|e| e.inner.0 != e.to)
        .ok_or("an element of the pom.xml is empty; open it and name the folder there")?;
    let unit = t
        .root()
        .and_then(|r| t.children(r).next())
        .and_then(|c| t.el(c))
        .map(|e| lead_of(text, e.from))
        .filter(|l| !l.is_empty())
        .unwrap_or("  ");
    let lead = lead_of(text, e.from);
    let mut new = String::new();
    for l in block.lines() {
        let deep = l.len() - l.trim_start().len();
        new.push_str(lead);
        new.push_str(unit);
        new.push_str(&unit.repeat(deep / 2));
        new.push_str(l.trim_start());
        new.push('\n');
    }
    let end = e.inner.1;
    let head = text.get(..end).unwrap_or_default();
    let line = head.rfind('\n').map_or(0, |i| i + 1);
    let alone = head.get(line..).is_some_and(|l| l.trim().is_empty());
    let mut out = text.to_owned();
    if alone {
        out.insert_str(line, &new);
    } else {
        out.insert_str(end, &format!("\n{new}{lead}"));
    }
    Ok(out)
}

/// Puts it below `path`, whose missing elements are made.
fn below(text: &str, path: &[&str], block: &str) -> Result<String, String> {
    let t = tree(text);
    let mut at = t.root().ok_or("the pom.xml cannot be read")?;
    let mut left = path;
    while let [first, rest @ ..] = left
        && let Some(c) = t.child(at, first)
    {
        at = c;
        left = rest;
    }
    let mut block = block.to_owned();
    for name in left.iter().rev() {
        let inner: String = block.lines().map(|l| format!("  {l}\n")).collect();
        block = format!("<{name}>\n{inner}</{name}>");
    }
    put(text, &t, at, &block)
}

fn to_pom(text: &str, folder: &str, kind: RootKind, usual_there: bool) -> Result<String, String> {
    let (list, item, usual) = match kind {
        RootKind::Resources => ("resources", "resource", "src/main/resources"),
        RootKind::TestResources => ("testResources", "testResource", "src/test/resources"),
        _ => return to_helper(text, folder, kind),
    };
    let one = |f: &str| format!("<{item}>\n  <directory>{f}</directory>\n</{item}>");
    let t = tree(text);
    let has = t.root().and_then(|r| t.path(r, &["build", list])).is_some();
    // Naming one takes the usual one away: it is named, too.
    let block = if has || !usual_there {
        one(folder)
    } else {
        format!("{}\n{}", one(usual), one(folder))
    };
    below(text, &["build", list], &block)
}

fn to_helper(text: &str, folder: &str, kind: RootKind) -> Result<String, String> {
    let (goal, phase, compile) = if kind == RootKind::Test {
        ("add-test-source", "generate-test-sources", "test-compile")
    } else {
        ("add-source", "generate-sources", "compile")
    };
    let run = format!(
        "<execution>\n  <id>{goal}</id>\n  <phase>{phase}</phase>\n  <goals>\n    <goal>{goal}</goal>\n  </goals>\n  <configuration>\n    <sources>\n      <source>{folder}</source>\n    </sources>\n  </configuration>\n</execution>"
    );
    let t = tree(text);
    let helper = plugins(&t, HELPER).next();
    let list = helper.and_then(|p| {
        executions(&t, p, goal)
            .into_iter()
            .find_map(|e| t.path(e, &["configuration", "sources"]))
    });
    let out = if let Some(l) = list {
        put(text, &t, l, &format!("<source>{folder}</source>"))?
    } else if let Some(l) = helper.and_then(|p| t.child(p, "executions")) {
        put(text, &t, l, &run)?
    } else {
        let inner: String = run.lines().map(|l| format!("    {l}\n")).collect();
        let runs = format!("  <executions>\n{inner}  </executions>");
        if let Some(p) = helper {
            put(text, &t, p, runs.replace("\n  ", "\n").trim_start())?
        } else {
            let plugin = format!(
                "<plugin>\n  <groupId>org.codehaus.mojo</groupId>\n  <artifactId>{HELPER}</artifactId>\n  <version>{HELPER_VERSION}</version>\n{runs}\n</plugin>"
            );
            below(text, &["build", "plugins"], &plugin)?
        }
    };
    // A Kotlin compiler that is told its folders sees no others.
    let t = tree(&out);
    let dirs = plugins(&t, "kotlin-maven-plugin").find_map(|p| {
        executions(&t, p, compile)
            .into_iter()
            .chain([p])
            .find_map(|e| t.path(e, &["configuration", "sourceDirs"]))
    });
    match dirs {
        Some(d) => put(
            &out,
            &t,
            d,
            &format!("<sourceDir>${{project.basedir}}/{folder}</sourceDir>"),
        ),
        None => Ok(out),
    }
}

fn to_script(text: &str, folder: &str, kind: RootKind, kotlin: bool) -> String {
    let set = match kind {
        RootKind::Test | RootKind::TestResources => "test",
        _ => "main",
    };
    let mut out = text.trim_end().to_owned();
    out.push_str("\n\n");
    // Lines that both languages of build scripts read.
    if matches!(kind, RootKind::Resources | RootKind::TestResources) {
        out.push_str(&format!(
            "sourceSets[\"{set}\"].resources.srcDir(\"{folder}\")\n"
        ));
        return out;
    }
    out.push_str(&format!(
        "sourceSets[\"{set}\"].java.srcDir(\"{folder}\")\n"
    ));
    if kotlin {
        out.push_str(&format!(
            "kotlin.sourceSets[\"{set}\"].kotlin.srcDir(\"{folder}\")\n"
        ));
    }
    out
}

/// Names one more folder in the build file of a module; `folder` is from the module's.
///
/// # Errors
/// In words: it is named already, or no path below the module.
pub fn add(
    project: &Project,
    module: &BuildModule,
    folder: &str,
    kind: RootKind,
) -> Result<Rewrite, String> {
    let folder = plain(folder)
        .filter(|f| {
            f.split('/').all(|p| !p.is_empty() && p != "..")
                && !f.contains(['<', '>', '&', '"', '\'', '\n'])
        })
        .ok_or_else(|| format!("`{folder}` is no folder inside the module"))?;
    let path = join(&module.dir, &folder);
    if module.sources.iter().any(|s| s.path == path) {
        return Err(format!("{path} is one of its folders already"));
    }
    let file = crate::asked::build_file(project, &module.dir);
    if file.contains("settings.gradle") {
        return Err(format!("{} has no build file of its own", module.name));
    }
    let before = std::fs::read_to_string(project.root.join(&file))
        .map_err(|e| format!("{file} cannot be read: {e}"))?;
    let after = match project.tool {
        Tool::Maven => {
            let usual = if kind == RootKind::TestResources {
                "src/test/resources"
            } else {
                "src/main/resources"
            };
            let there = project.root.join(join(&module.dir, usual)).is_dir();
            to_pom(&before, &folder, kind, there)?
        }
        Tool::Gradle => to_script(
            &before,
            &folder,
            kind,
            crate::structure::kotlin(project, module),
        ),
    };
    Ok(Rewrite {
        file,
        before,
        after,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Project) {
        let t = tempfile::tempdir().unwrap();
        for (f, text) in files {
            let p = t.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let p = crate::read(t.path()).unwrap().unwrap();
        (t, p)
    }

    fn step(t: &tempfile::TempDir, folder: &str, kind: RootKind) -> (String, Vec<SourceRoot>) {
        let p = crate::read(t.path()).unwrap().unwrap();
        let r = add(&p, &p.modules[0], folder, kind).unwrap();
        std::fs::write(t.path().join(&r.file), &r.after).unwrap();
        let now = crate::read(t.path()).unwrap().unwrap();
        (r.after, now.modules[0].sources.clone())
    }

    #[test]
    fn a_pom_names_more_folders() {
        let (t, _) = project(&[
            (
                "pom.xml",
                "<project>\n    <groupId>g</groupId>\n    <artifactId>a</artifactId>\n    <version>1</version>\n    <build>\n        <plugins>\n            <plugin>\n                <artifactId>kotlin-maven-plugin</artifactId>\n                <executions>\n                    <execution>\n                        <goals><goal>compile</goal></goals>\n                        <configuration>\n                            <sourceDirs>\n                                <sourceDir>src/main/kotlin</sourceDir>\n                            </sourceDirs>\n                        </configuration>\n                    </execution>\n                </executions>\n            </plugin>\n        </plugins>\n    </build>\n</project>\n",
            ),
            ("src/main/resources/a.txt", ""),
        ]);
        let (text, now) = step(&t, "src/gen", RootKind::Main);
        assert!(
            text.contains(
                "            <plugin>\n                <groupId>org.codehaus.mojo</groupId>\n"
            ),
            "{text}"
        );
        assert!(text.contains(
            "                                <sourceDir>${project.basedir}/src/gen</sourceDir>\n"
        ), "{text}");
        assert!(
            now.iter()
                .any(|s| s.path == "src/gen" && s.kind == RootKind::Main)
        );
        step(&t, "src/more", RootKind::Main);
        let (text, _) = step(&t, "src/it", RootKind::Test);
        assert_eq!(text.matches(HELPER).count(), 1, "{text}");
        assert_eq!(text.matches("<execution>").count(), 3, "{text}");
        let (text, now) = step(&t, "conf", RootKind::Resources);
        assert!(
            text.contains("<directory>src/main/resources</directory>"),
            "{text}"
        );
        let of = |k| now.iter().filter(|s| s.kind == k).count();
        assert_eq!(
            (
                of(RootKind::Main),
                of(RootKind::Test),
                of(RootKind::Resources)
            ),
            (2, 1, 2)
        );
        let p = crate::read(t.path()).unwrap().unwrap();
        for bad in ["conf", "../x", "/etc", "a<b", ""] {
            assert!(
                add(&p, &p.modules[0], bad, RootKind::Main).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_script_names_more_folders() {
        let (t, _) = project(&[
            ("settings.gradle.kts", "rootProject.name = \"a\"\n"),
            (
                "build.gradle.kts",
                "plugins { kotlin(\"jvm\") version \"2.5.0\" }\n",
            ),
        ]);
        let (text, _) = step(&t, "src/gen", RootKind::Main);
        assert!(text.contains("kotlin.sourceSets[\"main\"].kotlin.srcDir(\"src/gen\")"));
        let (_, now) = step(&t, "conf", RootKind::TestResources);
        assert_eq!(now.len(), 2, "{now:?}");
        assert_eq!(now[1].kind, RootKind::TestResources);
    }

    #[test]
    fn settings_of_a_build_are_no_place_for_folders() {
        let (_t, p) = project(&[
            ("settings.gradle.kts", "include(\"a\")\n"),
            ("a/build.gradle.kts", "plugins { java }\n"),
        ]);
        let root = p.modules.iter().find(|m| m.dir.is_empty()).unwrap();
        assert!(add(&p, root, "src/x", RootKind::Main).is_err());
    }

    #[test]
    fn scripts_say_it_in_many_ways() {
        let got = in_script(
            "sourceSets {\n  main {\n    java { srcDirs 'src/a', \"src/b\" }\n    resources { srcDir 'conf' }\n  }\n  integrationTest { java.srcDir file('src/it') }\n}\nsourceSets.main.java.srcDirs += 'src/c'\n// main.java.srcDir('src/no')\nsourceSets[\"main\"].java.srcDir(layout.buildDirectory.dir(\"$x/gen\"))\n",
        );
        let of = |k| -> Vec<&str> {
            got.iter()
                .filter(|g| g.1 == k)
                .map(|g| g.0.as_str())
                .collect()
        };
        assert_eq!(of(RootKind::Main), ["src/a", "src/b", "src/c"]);
        assert_eq!(of(RootKind::Resources), ["conf"]);
        assert_eq!(of(RootKind::Test), ["src/it"]);
    }
}
