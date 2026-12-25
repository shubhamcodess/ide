//! Migrations of a project, from its files (ADR-0083): Flyway's by their
//! names, Liquibase's by their changesets. Which of them have run is in the
//! database; the window puts the two together.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::found::{SKIP, read_files};

const DEEP: usize = 14;
/// A changelog that is larger was made by a machine.
const LARGEST: u64 = 4_000_000;

/// The migrations of one module.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Set {
    /// `flyway` or `liquibase`.
    pub tool: &'static str,
    /// Folder of the module, from the project's root; paths have `/`.
    pub module: String,
    /// Where new ones belong.
    pub dir: String,
    /// The table that says which have run.
    pub table: String,
    /// Flyway's files, or the ones that have changesets.
    pub files: Vec<File>,
    /// Liquibase: the first file, and whether it takes a whole folder.
    pub main: Option<String>,
    pub whole_folder: bool,
}

/// One migration, or one changeset of a file.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// `versioned`, `repeatable`, `undo` or `changeset`.
    pub kind: &'static str,
    /// The version as the name of the file has it, or the changeset's id.
    pub version: String,
    /// What it is about, or who wrote the changeset.
    pub name: String,
    /// What Flyway keeps to see that a file was changed.
    pub checksum: Option<i32>,
    pub line: usize,
}

#[derive(Default)]
struct Dirs {
    list: Vec<PathBuf>,
    main: Option<PathBuf>,
    table: Option<String>,
}

fn slashed(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .iter()
        .map(|s| s.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The module's folder: what is before `src`.
fn module_of(p: &Path) -> Option<(PathBuf, bool)> {
    let src = p.ancestors().find(|a| a.ends_with("src"))?;
    let next = p.strip_prefix(src).ok()?.iter().next()?;
    Some((src.parent()?.to_path_buf(), next == "main"))
}

/// Reads the migrations below `root`.
#[must_use]
pub fn read(root: &Path) -> Vec<Set> {
    let mut by: BTreeMap<(PathBuf, &'static str), Dirs> = BTreeMap::new();
    let mut open = vec![(root.to_path_buf(), 0)];
    while let Some((dir, deep)) = open.pop() {
        let tool = if dir.ends_with("db/migration") {
            Some("flyway")
        } else if dir.ends_with("db/changelog") {
            Some("liquibase")
        } else {
            None
        };
        if let Some(tool) = tool {
            // Tests have their own.
            match module_of(&dir) {
                Some((m, true)) => by.entry((m, tool)).or_default().list.push(dir),
                Some(_) => {}
                None => by
                    .entry((root.to_path_buf(), tool))
                    .or_default()
                    .list
                    .push(dir),
            }
            continue;
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if deep < DEEP
                && e.file_type().is_ok_and(|t| t.is_dir())
                && !SKIP.contains(&name.as_str())
            {
                open.push((e.path(), deep + 1));
            }
        }
    }
    for f in read_files(root) {
        let res = f.module().join("src/main/resources");
        let place = |v: &str| {
            if let Some(p) = v.strip_prefix("filesystem:") {
                let own = f.module().join(p);
                return if own.exists() { own } else { root.join(p) };
            }
            res.join(
                v.trim_start_matches("classpath*:")
                    .trim_start_matches("classpath:")
                    .trim_start_matches('/'),
            )
        };
        for v in f.values("spring.flyway.locations") {
            // `db/{vendor}`: what is there for each of them.
            let v = v.split("/{vendor}").next().unwrap_or(&v).to_owned();
            let dir = place(&v);
            // Nothing outside the project is looked at.
            if dir.is_dir() && dir.starts_with(root) && !v.contains("..") {
                by.entry((f.module().to_path_buf(), "flyway"))
                    .or_default()
                    .list
                    .push(dir);
            }
        }
        for v in f.values("spring.liquibase.changelog") {
            let main = place(&v);
            if main.is_file() && main.starts_with(root) && !v.contains("..") {
                let d = by
                    .entry((f.module().to_path_buf(), "liquibase"))
                    .or_default();
                d.list
                    .extend(main.parent().filter(|p| *p != res).map(Path::to_path_buf));
                d.main = Some(main);
            }
        }
        for (tool, key) in [
            ("flyway", "spring.flyway.table"),
            ("liquibase", "spring.liquibase.databasechangelogtable"),
        ] {
            if let (Some(d), Some(t)) = (
                by.get_mut(&(f.module().to_path_buf(), tool)),
                f.values(key).pop(),
            ) {
                d.table = Some(t);
            }
        }
    }
    by.into_iter()
        .map(|((module, tool), mut d)| {
            // One below another is read with it.
            d.list.sort();
            let all = d.list.clone();
            d.list
                .retain(|p| !all.iter().any(|o| o != p && p.starts_with(o)));
            d.list.dedup();
            let mut paths: Vec<PathBuf> = d.main.iter().cloned().collect();
            for dir in &d.list {
                below(dir, 0, &mut paths);
            }
            paths.sort();
            paths.dedup();
            let mut files = Vec::new();
            for p in &paths {
                let rel = slashed(root, p);
                if tool == "flyway" {
                    files.extend(flyway(p, rel));
                } else {
                    files.extend(changesets(&text(p), &rel));
                }
            }
            let main = d.main.or_else(|| {
                paths
                    .iter()
                    .find(|p| {
                        p.file_name()
                            .is_some_and(|n| n.to_string_lossy().contains("master"))
                    })
                    .cloned()
            });
            // The folder for new ones is the one with resources.
            let dir = d
                .list
                .iter()
                .find(|p| p.iter().any(|s| s == "resources"))
                .or(d.list.first())
                .cloned()
                .or_else(|| main.as_ref()?.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| module.clone());
            Set {
                tool,
                module: slashed(root, &module),
                dir: slashed(root, &dir),
                table: d.table.unwrap_or_else(|| {
                    if tool == "flyway" {
                        "flyway_schema_history"
                    } else {
                        "databasechangelog"
                    }
                    .to_owned()
                }),
                files,
                whole_folder: main
                    .as_ref()
                    .is_some_and(|m| text(m).contains("includeAll")),
                main: main.map(|m| slashed(root, &m)),
            }
        })
        .collect()
}

fn below(dir: &Path, deep: usize, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() && deep < 6 => below(&e.path(), deep + 1, out),
            Ok(t) if t.is_file() => out.push(e.path()),
            _ => {}
        }
    }
}

fn text(p: &Path) -> String {
    if std::fs::metadata(p).map_or(true, |m| m.len() > LARGEST) {
        return String::new();
    }
    std::fs::read(p)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// `V2_1__add_code.sql`; also those that are written in Java or Kotlin.
fn flyway(p: &Path, path: String) -> Option<File> {
    let name = p.file_name()?.to_string_lossy().into_owned();
    let (stem, ext) = name.rsplit_once('.')?;
    if !matches!(ext, "sql" | "java" | "kt") {
        return None;
    }
    let (head, about) = stem.split_once("__")?;
    let mut c = head.chars();
    let kind = match c.next()? {
        'V' => "versioned",
        'R' => "repeatable",
        'U' => "undo",
        _ => return None,
    };
    let version = c.as_str();
    let numbers = version
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '_'));
    if !numbers || (kind == "repeatable") != version.is_empty() {
        return None;
    }
    Some(File {
        path,
        kind,
        version: version.to_owned(),
        name: about.replace('_', " "),
        checksum: (ext == "sql").then(|| checksum(&text(p))),
        line: 0,
    })
}

/// Flyway's: CRC-32 of the lines without what ends them.
fn checksum(text: &str) -> i32 {
    let mut crc = u32::MAX;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for b in text.bytes().filter(|b| !matches!(b, b'\n' | b'\r')) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    (!crc).cast_signed()
}

fn changesets(text: &str, path: &str) -> Vec<File> {
    let make = |id: &str, author: &str, line: usize| File {
        path: path.to_owned(),
        kind: "changeset",
        version: id.to_owned(),
        name: author.to_owned(),
        checksum: None,
        line,
    };
    let bare = |s: &str| s.trim().trim_matches(['"', '\'', ',']).trim().to_owned();
    let mut out = Vec::new();
    match path.rsplit('.').next().unwrap_or_default() {
        "sql" => {
            for (i, l) in text.lines().enumerate() {
                let Some(rest) = l.trim_start().strip_prefix("--") else {
                    continue;
                };
                let rest = rest.trim_start();
                if !rest
                    .get(..10)
                    .is_some_and(|w| w.eq_ignore_ascii_case("changeset "))
                {
                    continue;
                }
                let what = rest.get(10..).unwrap_or_default().trim();
                if let Some((author, id)) = what.split_once(':') {
                    let id = id.split_whitespace().next().unwrap_or_default();
                    out.push(make(&bare(id), &bare(author), i));
                }
            }
        }
        "xml" => {
            let mut at = 0;
            while let Some(i) = text.get(at..).and_then(|t| t.find('<')) {
                let from = at + i;
                let rest = text.get(from..).unwrap_or_default();
                if rest.starts_with("<!--") {
                    at = rest.find("-->").map_or(text.len(), |e| from + e);
                    continue;
                }
                let end = rest.find('>').unwrap_or(rest.len());
                let tag = rest.get(..end).unwrap_or_default();
                if tag.starts_with("<changeSet") {
                    let of = |key: &str| {
                        let (_, v) = tag.split_once(&format!(" {key}="))?;
                        let mark = v.chars().next()?;
                        Some(v.get(1..)?.split(mark).next()?.to_owned())
                    };
                    let flat = text.get(..from).map_or(0, |b| b.matches('\n').count());
                    if let (Some(id), Some(author)) = (of("id"), of("author")) {
                        out.push(make(&id, &author, flat));
                    }
                }
                at = from + end.max(1);
            }
        }
        "yaml" | "yml" | "json" => {
            let mut now: Option<(usize, Option<String>, Option<String>)> = None;
            for (i, l) in text.lines().enumerate() {
                let t = l.trim_start_matches([' ', '\t', '-', '{', '"']);
                let Some((key, value)) = t.split_once(':') else {
                    continue;
                };
                match (key.trim_matches(['"', ' ']), &mut now) {
                    ("changeSet", _) => now = Some((i, None, None)),
                    ("id", Some((_, id @ None, _))) => *id = Some(bare(value)),
                    ("author", Some((_, _, a @ None))) => *a = Some(bare(value)),
                    _ => {}
                }
                if let Some((line, Some(id), Some(author))) = &now {
                    out.push(make(id, author, *line));
                    now = None;
                }
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let f = root.join(path);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    }

    #[test]
    fn migrations_of_every_module() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        write(
            r,
            "a/src/main/resources/db/migration/V1__first.sql",
            "create table a (\r\n);\n",
        );
        write(
            r,
            "a/src/main/resources/db/migration/sub/V1_2__add_code.sql",
            "",
        );
        write(r, "a/src/main/resources/db/migration/R__views.sql", "");
        write(r, "a/src/main/resources/db/migration/README.md", "");
        write(r, "a/src/main/kotlin/db/migration/V2__Fill.kt", "");
        write(r, "a/src/test/resources/db/migration/V9__test.sql", "");
        write(r, "a/target/classes/db/migration/V1__first.sql", "");
        write(
            r,
            "b/src/main/resources/application.yml",
            "spring:\n  flyway:\n    locations: classpath:sql/{vendor}\n    table: ran\n",
        );
        write(r, "b/src/main/resources/sql/h2/V3__x.sql", "");
        write(
            r,
            "c/src/main/resources/db/changelog/db.changelog-master.yaml",
            "databaseChangeLog:\n  - changeSet:\n      id: 1\n      author: ann\n      changes:\n        - createTable:\n            id: no\n  - includeAll:\n      path: db/changelog/parts\n",
        );
        write(
            r,
            "c/src/main/resources/db/changelog/parts/two.sql",
            "--liquibase formatted sql\n\n--changeset bob:two splitStatements:false\nselect 1;\n",
        );
        write(
            r,
            "c/src/main/resources/db/changelog/parts/x.xml",
            "<databaseChangeLog>\n<!-- <changeSet id=\"no\" author=\"x\"> -->\n<changeSet author=\"cy\"\n id=\"3\"><sql/></changeSet></databaseChangeLog>",
        );
        let all = read(r);
        let says: Vec<_> = all
            .iter()
            .map(|s| (s.tool, s.module.as_str(), s.dir.as_str(), s.table.as_str()))
            .collect();
        assert_eq!(
            says,
            [
                (
                    "flyway",
                    "a",
                    "a/src/main/resources/db/migration",
                    "flyway_schema_history"
                ),
                ("flyway", "b", "b/src/main/resources/sql", "ran"),
                (
                    "liquibase",
                    "c",
                    "c/src/main/resources/db/changelog",
                    "databasechangelog"
                ),
            ]
        );
        let of = |i: usize| -> Vec<(String, String)> {
            all[i]
                .files
                .iter()
                .map(|f| (f.version.clone(), f.name.clone()))
                .collect()
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            of(0),
            [
                pair("2", "Fill"),
                pair("", "views"),
                pair("1", "first"),
                pair("1_2", "add code")
            ]
        );
        assert_eq!(of(1), [pair("3", "x")]);
        assert_eq!(
            of(2),
            [pair("1", "ann"), pair("two", "bob"), pair("3", "cy")]
        );
        assert!(all[2].whole_folder);
        assert_eq!(all[2].files[1].line, 2);
        // The check value of CRC-32, over two lines.
        assert_eq!(checksum("1234\r\n56789\n"), 0xCBF4_3926_u32.cast_signed());
    }
}
