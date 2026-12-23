//! The Java project JDT LS sees: Eclipse project files generated in our
//! cache (never in the repository) from the build model and the cached
//! classpath, so JDT LS starts without running Maven or Gradle itself
//! (ADR-0016).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use mod_build::{Classpath, Project, RootKind};

/// What was generated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shadow {
    /// The directory given to JDT LS as the workspace root.
    pub dir: PathBuf,
    /// Linked source folders.
    pub sources: usize,
    /// Those folders.
    pub folders: Vec<PathBuf>,
    /// Libraries on the classpath.
    pub libraries: usize,
    /// Whether any file changed (a running server must be told).
    pub changed: bool,
}

/// The Java compliance string for a feature version (`1.8` for 8).
#[must_use]
pub fn compliance(major: u32) -> String {
    if major <= 8 {
        format!("1.{}", major.max(1))
    } else {
        major.to_string()
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// A path with `/` separators (Eclipse accepts them on every OS).
fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn project_name(root: &Path) -> String {
    let base = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project");
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "project".to_owned()
    } else {
        clean
    }
}

/// A name for a source folder in the generated project: its path, readable
/// and with a mark of its own (`lib/src` and `lib-src` differ).
pub(crate) fn link_name(path: &str) -> String {
    let clean: String = path
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let mark = path.bytes().fold(5381_u32, |h, b| {
        h.wrapping_mul(33).wrapping_add(u32::from(b))
    });
    format!("src-{clean}-{mark:08x}")
}

/// Writes `dir/.project`, `dir/.classpath` and the compiler and formatter
/// settings (`formatter`: the repository's own formatter keys) for the
/// build at `project.root`. Jars come from `classpath` (all modules and
/// source sets, test-only jars marked as such); class directories inside the
/// worktree are skipped because their sources are linked instead.
///
/// # Errors
/// File-system failures.
pub fn write_shadow(
    dir: &Path,
    project: &Project,
    classpath: Option<&Classpath>,
    java_major: Option<u32>,
    formatter: &[(String, String)],
) -> std::io::Result<Shadow> {
    let root = project
        .root
        .canonicalize()
        .unwrap_or_else(|_| project.root.clone());
    let mut links: Vec<(String, PathBuf, bool)> = Vec::new();
    let mut seen = BTreeSet::new();
    for module in &project.modules {
        for src in &module.sources {
            let test = match src.kind {
                RootKind::Main | RootKind::Generated => false,
                RootKind::Test | RootKind::TestGenerated => true,
                RootKind::Resources | RootKind::TestResources => continue,
            };
            let abs = root.join(&src.path);
            if !abs.is_dir() || !seen.insert(abs.clone()) {
                continue;
            }
            // Named after the folder, so another one coming or going leaves it alone.
            links.push((link_name(&src.path), abs, test));
        }
    }

    let mut main_libs = BTreeSet::new();
    let mut test_libs = BTreeSet::new();
    if let Some(cp) = classpath {
        for sets in cp.modules.values() {
            for (set, paths) in sets {
                let is_test = set.contains("test") || set.contains("Test");
                for p in &paths.compile {
                    let inside = p.starts_with(&root) || p.starts_with(&project.root);
                    if p.is_dir() && inside {
                        continue;
                    }
                    if !p.exists() {
                        continue;
                    }
                    if is_test {
                        test_libs.insert(p.clone());
                    } else {
                        main_libs.insert(p.clone());
                    }
                }
            }
        }
    }
    let test_only: Vec<&PathBuf> = test_libs.difference(&main_libs).collect();

    let mut project_xml =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<projectDescription>\n");
    let _ = writeln!(
        project_xml,
        "  <name>{}</name>",
        xml_escape(&project_name(&root))
    );
    project_xml.push_str(
        "  <comment>Generated; not part of the repository.</comment>\n  <projects></projects>\n  <buildSpec>\n    <buildCommand><name>org.eclipse.jdt.core.javabuilder</name><arguments></arguments></buildCommand>\n  </buildSpec>\n  <natures><nature>org.eclipse.jdt.core.javanature</nature></natures>\n  <linkedResources>\n",
    );
    for (name, abs, _) in &links {
        let _ = writeln!(
            project_xml,
            "    <link><name>{}</name><type>2</type><location>{}</location></link>",
            xml_escape(name),
            xml_escape(&slash(abs))
        );
    }
    project_xml.push_str("  </linkedResources>\n</projectDescription>\n");

    let mut cp_xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<classpath>\n");
    for (name, _, test) in &links {
        if *test {
            let _ = writeln!(
                cp_xml,
                "  <classpathentry kind=\"src\" path=\"{}\" output=\"bin-test\"><attributes><attribute name=\"test\" value=\"true\"/></attributes></classpathentry>",
                xml_escape(name)
            );
        } else {
            let _ = writeln!(
                cp_xml,
                "  <classpathentry kind=\"src\" path=\"{}\"/>",
                xml_escape(name)
            );
        }
    }
    cp_xml.push_str(
        "  <classpathentry kind=\"con\" path=\"org.eclipse.jdt.launching.JRE_CONTAINER\"/>\n",
    );
    let lib = |out: &mut String, p: &Path, test: bool| {
        let sources = p
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".jar"))
            .map(|stem| p.with_file_name(format!("{stem}-sources.jar")))
            .filter(|s| s.is_file());
        let mut entry = format!(
            "  <classpathentry kind=\"lib\" path=\"{}\"",
            xml_escape(&slash(p))
        );
        if let Some(s) = sources {
            let _ = write!(entry, " sourcepath=\"{}\"", xml_escape(&slash(&s)));
        }
        if test {
            entry.push_str("><attributes><attribute name=\"test\" value=\"true\"/></attributes></classpathentry>\n");
        } else {
            entry.push_str("/>\n");
        }
        out.push_str(&entry);
    };
    for p in &main_libs {
        lib(&mut cp_xml, p, false);
    }
    for p in &test_only {
        lib(&mut cp_xml, p, true);
    }
    // Classes made from the repository's Kotlin (`compile`).
    let mut made: Vec<String> = std::fs::read_dir(dir.join(crate::compile::FOLDER))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    made.sort();
    for name in &made {
        let at = PathBuf::from(crate::compile::FOLDER).join(name);
        lib(&mut cp_xml, &at, name.ends_with("-test"));
    }
    cp_xml.push_str("  <classpathentry kind=\"output\" path=\"bin\"/>\n</classpath>\n");

    let mut changed = false;
    std::fs::create_dir_all(dir.join(".settings"))?;
    changed |= write_if_changed(&dir.join(".project"), &project_xml)?;
    changed |= write_if_changed(&dir.join(".classpath"), &cp_xml)?;
    let mut prefs = String::new();
    if let Some(major) = java_major {
        let level = compliance(major);
        let _ = write!(
            prefs,
            "org.eclipse.jdt.core.compiler.codegen.targetPlatform={level}\norg.eclipse.jdt.core.compiler.compliance={level}\norg.eclipse.jdt.core.compiler.source={level}\norg.eclipse.jdt.core.compiler.release=enabled\n"
        );
    }
    // The repository's own formatter keys (ADR-0020).
    for (k, v) in formatter {
        let _ = writeln!(prefs, "{k}={v}");
    }
    let prefs_path = dir.join(".settings/org.eclipse.jdt.core.prefs");
    if prefs.is_empty() {
        if prefs_path.exists() {
            std::fs::remove_file(&prefs_path)?;
            changed = true;
        }
    } else {
        changed |= write_if_changed(
            &prefs_path,
            &format!("eclipse.preferences.version=1\n{prefs}"),
        )?;
    }
    Ok(Shadow {
        dir: dir.to_path_buf(),
        sources: links.len(),
        folders: links.into_iter().map(|(_, abs, _)| abs).collect(),
        libraries: main_libs.len() + test_only.len(),
        changed,
    })
}

pub(crate) fn write_if_changed(path: &Path, text: &str) -> std::io::Result<bool> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(true)
}
