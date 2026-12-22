//! Which edits a move needs. Pure: files come in as text, edits go out.
//!
//! Every name is looked up as it was before the move (own type, import, same
//! package, star import), then written as it must be after it. Full names in
//! code, comments, strings and configuration follow too; the name of a
//! package only when nothing of it stays behind.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::source::{self, Lang, Source};

/// A file that may be touched.
#[derive(Debug, Clone)]
pub struct File {
    /// Full path.
    pub path: PathBuf,
    /// Its text, with unsaved changes.
    pub text: String,
}

/// Replace a range of bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// What goes.
    pub at: Range<usize>,
    /// What comes.
    pub text: String,
}

/// What to do in the code.
#[derive(Debug, Default)]
pub struct Plan {
    /// Edits by file (by its path before the move), front to back.
    pub edits: BTreeMap<PathBuf, Vec<Edit>>,
    /// What the person should know.
    pub notes: BTreeSet<String>,
}

/// A place that uses something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    /// File.
    pub path: PathBuf,
    /// Where.
    pub at: Range<usize>,
    /// The type or function used.
    pub name: String,
}

struct Item<'f> {
    file: &'f File,
    src: Option<Source>,
}

fn package_of(fqn: &str) -> &str {
    fqn.rsplit_once('.').map_or("", |(p, _)| p)
}
fn last(fqn: &str) -> &str {
    fqn.rsplit('.').next().unwrap_or(fqn)
}
fn full(package: &str, name: &str) -> String {
    if package.is_empty() {
        name.to_owned()
    } else {
        format!("{package}.{name}")
    }
}
/// `name` is `package` or something below it.
fn within(name: &str, package: &str) -> bool {
    name.strip_prefix(package)
        .is_some_and(|r| r.is_empty() || r.starts_with('.'))
}

fn file_name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}
fn stem(p: &Path) -> &str {
    p.file_stem().and_then(|n| n.to_str()).unwrap_or_default()
}

/// A word that can be part of a package or the name of a type.
#[must_use]
pub fn is_name(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_alphabetic() || f == '_')
        && c.all(|x| x.is_alphanumeric() || x == '_' || x == '$')
}

/// Files whose dotted names belong to the build, not to the code: a group id
/// often reads like a package.
fn is_build(name: &str) -> bool {
    name == "pom.xml"
        || name.ends_with(".gradle")
        || name.ends_with(".gradle.kts")
        || name == "libs.versions.toml"
}

/// The source folder a file lies in and what its package has before the
/// folders below it (Kotlin may leave the common part out).
#[must_use]
pub fn source_root(dir: &Path, package: &str) -> Option<(PathBuf, String)> {
    let parts: Vec<&str> = package.split('.').filter(|s| !s.is_empty()).collect();
    let mut at = dir.to_path_buf();
    let mut left = parts.len();
    while left > 0 && at.file_name().and_then(|n| n.to_str()) == parts.get(left - 1).copied() {
        at.pop();
        left -= 1;
    }
    if left == 0 {
        return Some((at, String::new()));
    }
    conventional(&at)
        .filter(|root| *root == at)
        .map(|root| (root, parts.get(..left).unwrap_or_default().join(".")))
}

/// `src/<set>/java` or `src/<set>/kotlin` above a folder, or the folder itself.
#[must_use]
pub fn conventional(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|a| {
            matches!(file_name(a), "java" | "kotlin")
                && a.parent()
                    .and_then(Path::parent)
                    .is_some_and(|s| file_name(s) == "src")
        })
        .map(Path::to_path_buf)
}

/// The package of a file once it lies in `dir`; `None` when that cannot be told.
#[must_use]
pub fn package_in(dir: &Path, from_dir: &Path, package: &str) -> Option<String> {
    let (root, before) = source_root(from_dir, package)?;
    let (root, before) = match dir.strip_prefix(&root) {
        Ok(_) => (root, before),
        Err(_) => (conventional(dir)?, before),
    };
    let rel = dir.strip_prefix(&root).ok()?;
    let mut out = before;
    for s in rel.components() {
        let s = s.as_os_str().to_str().filter(|s| is_name(s))?;
        out = full(&out, s);
    }
    Some(out)
}

/// The world before the move, and what becomes of it.
struct World {
    /// Declared at the top, by package.
    tops: HashMap<String, HashSet<String>>,
    /// Kotlin functions and properties with a receiver, by package.
    extends: HashMap<String, HashSet<String>>,
    /// Java types only their package sees.
    package_only: HashSet<String>,
    /// Old full name of a type or top-level function to the new one.
    names: HashMap<String, String>,
    /// Packages of which everything moves.
    packages: BTreeMap<String, String>,
}

/// How a file came to know a name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Via {
    Own,
    Import,
    Package,
    Star,
}

impl World {
    fn has(&self, package: &str, name: &str) -> bool {
        self.tops.get(package).is_some_and(|t| t.contains(name))
    }

    /// The full name something had before the move.
    fn find(&self, s: &Source, name: &str, qualified: bool) -> Option<(String, Via)> {
        let known = |p: &str| {
            if qualified {
                self.extends.get(p).is_some_and(|t| t.contains(name))
            } else {
                self.has(p, name)
            }
        };
        if !qualified {
            if s.own.contains(name) {
                return None;
            }
            if s.tops.iter().any(|t| t.name == name) {
                return Some((full(&s.package, name), Via::Own));
            }
        }
        if let Some(i) = s.imports.iter().find(|i| i.binds() == Some(name)) {
            return Some((i.path.clone(), Via::Import));
        }
        if known(&s.package) {
            return Some((full(&s.package, name), Via::Package));
        }
        s.imports
            .iter()
            .find(|i| i.star && !i.fixed && known(&i.path))
            .map(|i| (full(&i.path, name), Via::Star))
    }

    /// A dotted name after the move: the longest known part of it is replaced.
    fn moved(&self, dotted: &str) -> Option<String> {
        let mut cut = dotted.len();
        loop {
            let head = dotted.get(..cut)?;
            if head.contains('.')
                && let Some(new) = self.names.get(head)
            {
                return Some(format!("{new}{}", dotted.get(cut..)?));
            }
            cut = head.rfind('.')?;
        }
    }

    fn moved_package(&self, dotted: &str) -> Option<String> {
        let (old, new) = self
            .packages
            .iter()
            .filter(|(old, _)| old.contains('.') && within(dotted, old))
            .max_by_key(|(old, _)| old.len())?;
        Some(format!("{new}{}", dotted.get(old.len()..)?))
    }
}

/// A name with what may stand before it: `logging.level.com.a` holds `com.a`.
fn tails<'n>(
    at: &Range<usize>,
    name: &'n str,
) -> impl Iterator<Item = (Range<usize>, &'n str)> + use<'n> {
    let (start, end) = (at.start, at.end);
    std::iter::once(0)
        .chain(name.match_indices('.').map(|(i, _)| i + 1))
        .filter_map(move |i| Some((start + i..end, name.get(i..)?)))
}

/// Dotted names in a text: `com.a.dto.Order`. Each with its place.
fn dotted(text: &str) -> Vec<(Range<usize>, &str)> {
    let b = text.as_bytes();
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !part(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        let mut dots = 0;
        loop {
            while i < b.len() && part(b[i]) {
                i += 1;
            }
            if i + 1 < b.len() && b[i] == b'.' && part(b[i + 1]) {
                dots += 1;
                i += 1;
            } else {
                break;
            }
        }
        // `$x.com.a` and `/com.a` are parts of something longer.
        let before = start.checked_sub(1).map(|p| b[p]);
        if dots > 0
            && !matches!(before, Some(b'.' | b'$' | b'-' | b'@'))
            && let Some(t) = text.get(start..i)
        {
            out.push((start..i, t));
        }
        i = i.max(start + 1);
    }
    out
}

fn world(
    items: &[Item<'_>],
    moved: &BTreeMap<PathBuf, PathBuf>,
    new: &[Option<String>],
    copy: bool,
) -> World {
    let mut w = World {
        tops: HashMap::new(),
        extends: HashMap::new(),
        package_only: HashSet::new(),
        names: HashMap::new(),
        packages: BTreeMap::new(),
    };
    let mut stays: HashSet<&str> = HashSet::new();
    let mut goes: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (it, new) in items.iter().zip(new) {
        let Some(s) = &it.src else { continue };
        for t in &s.tops {
            let set = if t.extends {
                &mut w.extends
            } else {
                &mut w.tops
            };
            set.entry(s.package.clone())
                .or_default()
                .insert(t.name.clone());
            if t.package_only {
                w.package_only.insert(full(&s.package, &t.name));
            }
        }
        let (Some(to), Some(new)) = (moved.get(&it.file.path), new) else {
            stays.insert(&s.package);
            continue;
        };
        goes.entry(&s.package).or_default().insert(new);
        let (old_stem, new_stem) = (stem(&it.file.path), stem(to));
        for t in &s.tops {
            // The type a file is named after takes the file's new name.
            let name = if t.name == old_stem && is_name(new_stem) {
                new_stem
            } else {
                &t.name
            };
            let (a, b) = (full(&s.package, &t.name), full(new, name));
            if a != b {
                w.names.insert(a, b);
            }
        }
    }
    if !copy {
        for (old, news) in &goes {
            if let (1, Some(new)) = (news.len(), news.first())
                && old != new
                && !stays.contains(old)
            {
                w.packages.insert((*old).to_owned(), (*new).to_owned());
            }
        }
    }
    w
}

/// The parent of packages that moved as one is a package too: `com.a.dto`
/// with classes only in `com.a.dto.v1`.
fn folder_packages(
    w: &mut World,
    items: &[Item<'_>],
    moved: &BTreeMap<PathBuf, PathBuf>,
    dirs: &[(PathBuf, PathBuf)],
) {
    for (from, to) in dirs {
        let mut pair: Option<(String, String)> = None;
        let mut same = true;
        for it in items.iter().filter(|i| i.file.path.starts_with(from)) {
            let Some(s) = &it.src else { continue };
            let Some(dir) = it.file.path.parent() else {
                continue;
            };
            let below = dir.strip_prefix(from).map_or(0, |r| r.components().count());
            let up = |p: &str| {
                let parts: Vec<&str> = p.split('.').collect();
                parts
                    .len()
                    .checked_sub(below)
                    .and_then(|n| parts.get(..n))
                    .map(|v| v.join("."))
            };
            let now = package_in(to, from, &up(&s.package).unwrap_or_default());
            match (up(&s.package), now) {
                (Some(a), Some(b)) if !a.is_empty() => match &pair {
                    None => pair = Some((a, b)),
                    Some(p) => same &= p.0 == a && p.1 == b,
                },
                _ => same = false,
            }
        }
        let Some((old, new)) = pair.filter(|p| same && p.0 != p.1) else {
            continue;
        };
        let stays = items.iter().any(|i| {
            !moved.contains_key(&i.file.path)
                && i.src.as_ref().is_some_and(|s| within(&s.package, &old))
        });
        if !stays {
            w.packages.insert(old, new);
        }
    }
}

struct Slot {
    now: Option<String>,
    before: Vec<String>,
    after: Vec<String>,
}

fn statement(lang: Lang, path: &str) -> String {
    match lang {
        Lang::Java => format!("import {path};"),
        Lang::Kotlin => format!("import {path}"),
    }
}

/// From the start of a line to the start of the next one.
fn whole_line(text: &str, at: &Range<usize>) -> Range<usize> {
    let start = text
        .get(..at.start)
        .and_then(|t| t.rfind('\n'))
        .map_or(0, |i| i + 1);
    let end = text
        .get(at.end..)
        .and_then(|t| t.find('\n'))
        .map_or(text.len(), |i| at.end + i + 1);
    start..end
}

/// The import block with what goes, what changes and what is new.
fn imports(
    text: &str,
    s: &Source,
    w: &World,
    new_package: &str,
    moves: bool,
    add: BTreeSet<String>,
) -> Vec<Edit> {
    let mut slots: Vec<Slot> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for i in &s.imports {
        let old = text.get(i.at.clone()).unwrap_or_default();
        let to = if i.star && !i.fixed {
            w.moved(&i.path)
                .or_else(|| w.packages.get(&i.path).cloned())
        } else {
            w.moved(&i.path)
        };
        let path = to.clone().unwrap_or_else(|| i.path.clone());
        let home = if i.star {
            path.as_str()
        } else {
            package_of(&path)
        };
        // What its own package has needs no import.
        let needless = !i.fixed
            && i.alias.is_none()
            && home == new_package
            && (moves || to.is_some())
            && !new_package.is_empty();
        let now = match &to {
            Some(p) => {
                let rel = i.path_at.start - i.at.start..i.path_at.end - i.at.start;
                let mut o = old.to_owned();
                if o.get(rel.clone()).is_some() {
                    o.replace_range(rel, p);
                }
                o
            }
            None => old.to_owned(),
        };
        let twice = to.is_some() && seen.contains(&now);
        seen.insert(now.clone());
        slots.push(Slot {
            now: (!needless && !twice).then_some(now),
            before: Vec::new(),
            after: Vec::new(),
        });
    }
    let new: Vec<String> = add
        .into_iter()
        .filter(|p| !seen.contains(&statement(s.lang, p)))
        .collect();
    let mut out = Vec::new();
    let plain: Vec<usize> = s
        .imports
        .iter()
        .enumerate()
        .filter(|(_, i)| !i.fixed)
        .map(|(n, _)| n)
        .collect();
    if s.imports.is_empty() && !new.is_empty() {
        let block: Vec<String> = new.iter().map(|p| statement(s.lang, p)).collect();
        let block = block.join("\n");
        out.push(match &s.package_at {
            Some((at, _)) => Edit {
                at: at.end..at.end,
                text: format!("\n\n{block}"),
            },
            None => Edit {
                at: 0..0,
                text: format!("{block}\n\n"),
            },
        });
        return out;
    }
    for p in &new {
        let line = statement(s.lang, p);
        // Behind the last one that sorts before it, as the others stand.
        let behind = plain.iter().rev().find(|n| {
            s.imports
                .get(**n)
                .is_some_and(|i| i.path.as_str() < p.as_str())
        });
        match (behind, plain.first()) {
            (Some(n), _) => {
                if let Some(slot) = slots.get_mut(*n) {
                    slot.after.push(line);
                }
            }
            (None, Some(first)) => {
                if let Some(slot) = slots.get_mut(*first) {
                    slot.before.push(line);
                }
            }
            (None, None) => {
                if let Some(slot) = slots.first_mut() {
                    slot.before.push(line);
                }
            }
        }
    }
    let gone = slots
        .iter()
        .all(|s| s.now.is_none() && s.before.is_empty() && s.after.is_empty());
    let count = slots.len();
    for (n, (slot, i)) in slots.into_iter().zip(&s.imports).enumerate() {
        let old = text.get(i.at.clone()).unwrap_or_default();
        if slot.before.is_empty() && slot.after.is_empty() && slot.now.as_deref() == Some(old) {
            continue;
        }
        let mut lines = slot.before;
        lines.extend(slot.now);
        lines.extend(slot.after);
        if lines.is_empty() {
            let mut at = whole_line(text, &i.at);
            // With the last import goes the empty line that set the block apart.
            if gone && n + 1 == count && text.get(at.end..).is_some_and(|t| t.starts_with('\n')) {
                at.end += 1;
            }
            out.push(Edit {
                at,
                text: String::new(),
            });
        } else {
            let text = lines.join("\n");
            if text != old {
                out.push(Edit {
                    at: i.at.clone(),
                    text,
                });
            }
        }
    }
    out
}

/// Reads files, and which packages the moved ones come to.
fn load<'f>(
    files: &'f [File],
    moved: &BTreeMap<PathBuf, PathBuf>,
    notes: &mut BTreeSet<String>,
) -> (Vec<Item<'f>>, Vec<Option<String>>) {
    let items: Vec<Item<'f>> = files
        .iter()
        .map(|file| Item {
            file,
            src: Lang::of(file_name(&file.path)).and_then(|l| source::read(&file.text, l)),
        })
        .collect();
    let mut wrong = BTreeSet::new();
    let new = items
        .iter()
        .map(|it| {
            let s = it.src.as_ref()?;
            let to = moved.get(&it.file.path)?;
            let (a, b) = (it.file.path.parent()?, to.parent()?);
            if a == b {
                return Some(s.package.clone());
            }
            let p = package_in(b, a, &s.package);
            if p.is_none() {
                wrong.insert(b.to_path_buf());
            }
            p
        })
        .collect();
    for d in wrong {
        notes.insert(format!(
            "`{}` is not a package, so package names stay as they are.",
            file_name(&d)
        ));
    }
    (items, new)
}

/// Plans the edits of a move or a copy.
///
/// `moved` names every file that goes somewhere, `dirs` the folders that go as
/// a whole. Of a copy only the copied files change.
#[must_use]
pub fn plan(
    files: &[File],
    moved: &BTreeMap<PathBuf, PathBuf>,
    dirs: &[(PathBuf, PathBuf)],
    copy: bool,
) -> Plan {
    let mut out = Plan::default();
    let (items, new) = load(files, moved, &mut out.notes);
    let mut w = world(&items, moved, &new, copy);
    if !copy {
        folder_packages(&mut w, &items, moved, dirs);
    }
    for (it, new) in items.iter().zip(&new) {
        let moves = moved.contains_key(&it.file.path);
        if copy && !moves {
            continue;
        }
        let edits = match &it.src {
            Some(s) => code(it.file, s, &w, new.as_deref(), &mut out.notes),
            None => plain(it.file, &w, &[]),
        };
        if !edits.is_empty() {
            out.edits.insert(it.file.path.clone(), edits);
        }
    }
    out
}

/// Full names in a text, outside the ranges already dealt with.
fn plain(file: &File, w: &World, skip: &[Range<usize>]) -> Vec<Edit> {
    let build = is_build(file_name(&file.path));
    dotted(&file.text)
        .into_iter()
        .filter(|(at, _)| !skip.iter().any(|s| at.start < s.end && s.start < at.end))
        .filter_map(|(at, name)| {
            tails(&at, name).find_map(|(at, name)| {
                let text = w
                    .moved(name)
                    .or_else(|| (!build).then(|| w.moved_package(name)).flatten())?;
                (text != name).then_some(Edit { at, text })
            })
        })
        .collect()
}

fn code(
    file: &File,
    s: &Source,
    w: &World,
    new_package: Option<&str>,
    notes: &mut BTreeSet<String>,
) -> Vec<Edit> {
    let text = &file.text;
    let to = new_package.unwrap_or(&s.package);
    let moves = to != s.package;
    let mut edits = Vec::new();
    let mut add = BTreeSet::new();
    for n in &s.names {
        let Some((old, via)) = w.find(s, &n.text, n.qualified) else {
            continue;
        };
        let new = w.names.get(&old).unwrap_or(&old);
        let aliased = via == Via::Import
            && s.imports
                .iter()
                .any(|i| i.alias.as_deref() == Some(n.text.as_str()));
        if last(new) != n.text && !aliased {
            edits.push(Edit {
                at: n.at.clone(),
                text: last(new).to_owned(),
            });
        }
        let home = package_of(new);
        if home != to && w.package_only.contains(&old) && package_of(&old) == s.package {
            notes.insert(format!(
                "`{}` is not public: `{}` can no longer see it.",
                last(new),
                full(to, stem(&file.path))
            ));
        }
        if home == to || home.is_empty() {
            continue;
        }
        let needed = match via {
            Via::Package => true,
            // A star import that moves as a whole brings it along.
            Via::Star => {
                package_of(&old) != home
                    && w.packages.get(package_of(&old)).map(String::as_str) != Some(home)
            }
            Via::Own | Via::Import => false,
        };
        if needed {
            add.insert(new.clone());
        }
    }
    if moves {
        match &s.package_at {
            Some((at, _)) if to.is_empty() => edits.push(Edit {
                at: whole_line(text, at),
                text: String::new(),
            }),
            Some((_, name)) => edits.push(Edit {
                at: name.clone(),
                text: to.to_owned(),
            }),
            None => edits.push(Edit {
                at: 0..0,
                text: match s.lang {
                    Lang::Java => format!("package {to};\n\n"),
                    Lang::Kotlin => format!("package {to}\n\n"),
                },
            }),
        }
    }
    let mut skip: Vec<Range<usize>> = s.imports.iter().map(|i| i.at.clone()).collect();
    skip.extend(s.package_at.iter().map(|(at, _)| at.clone()));
    edits.extend(imports(text, s, w, to, moves, add));
    edits.extend(plain(file, w, &skip));
    edits.sort_by_key(|e| (e.at.start, e.at.end));
    // A package line made and imports added at one place are one edit.
    let mut merged: Vec<Edit> = Vec::new();
    for e in edits {
        match merged.last_mut() {
            Some(m) if m.at == e.at && m.at.is_empty() => m.text.push_str(&e.text),
            Some(m) if e.at.start < m.at.end => {}
            _ => merged.push(e),
        }
    }
    merged
}

/// Where files outside `gone` use what the files in it declare.
#[must_use]
pub fn uses(files: &[File], gone: &HashSet<PathBuf>) -> Vec<Use> {
    let none = BTreeMap::new();
    let (items, new) = load(files, &none, &mut BTreeSet::new());
    let w = world(&items, &none, &new, true);
    let mut lost: HashSet<String> = HashSet::new();
    let mut kept: HashSet<String> = HashSet::new();
    for it in &items {
        let Some(s) = &it.src else { continue };
        let set = if gone.contains(&it.file.path) {
            &mut lost
        } else {
            &mut kept
        };
        set.extend(s.tops.iter().map(|t| full(&s.package, &t.name)));
    }
    lost.retain(|n| !kept.contains(n));
    let mut out = Vec::new();
    for it in items.iter().filter(|i| !gone.contains(&i.file.path)) {
        let mut mine = Vec::new();
        let mut skip = Vec::new();
        let mut imported = Vec::new();
        let longest = |name: &str| -> Option<String> {
            let mut head = name;
            loop {
                if head.contains('.') && lost.contains(head) {
                    return Some(head.to_owned());
                }
                head = head.rsplit_once('.')?.0;
            }
        };
        if let Some(s) = &it.src {
            for n in &s.names {
                if let Some((full, _)) = w.find(s, &n.text, n.qualified)
                    && lost.contains(&full)
                {
                    mine.push((n.at.clone(), full));
                }
            }
            for i in &s.imports {
                skip.push(i.at.clone());
                if let Some(full) = longest(&i.path) {
                    imported.push((i.path_at.clone(), full));
                }
            }
            skip.extend(s.package_at.iter().map(|(at, _)| at.clone()));
        }
        for (at, name) in dotted(&it.file.text) {
            if !skip.iter().any(|s| at.start < s.end && s.start < at.end)
                && let Some(full) = tails(&at, name).find_map(|(_, n)| longest(n))
            {
                mine.push((at, full));
            }
        }
        // An import alone still breaks; next to real uses it says nothing new.
        for (at, full) in imported {
            if !mine.iter().any(|(_, f)| *f == full) {
                mine.push((at, full));
            }
        }
        mine.sort_by_key(|(at, _)| at.start);
        out.extend(mine.into_iter().map(|(at, name)| Use {
            path: it.file.path.clone(),
            at,
            name,
        }));
    }
    out
}

/// The text with edits (front to back) applied.
#[must_use]
pub fn apply(text: &str, edits: &[Edit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for e in edits {
        out.push_str(text.get(at..e.at.start).unwrap_or_default());
        out.push_str(&e.text);
        at = e.at.end;
    }
    out.push_str(text.get(at..).unwrap_or_default());
    out
}
