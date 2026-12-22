//! Unified diffs as git prints them, parsed into files, hunks and lines,
//! and partial patches built back from a selection of hunks and lines for
//! staging, unstaging and discarding part of a file.

use serde::Serialize;

/// One line of a hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Line {
    /// ` ` context, `-` removed, `+` added.
    pub(crate) kind: char,
    /// 1-based line in the old side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) old: Option<u32>,
    /// 1-based line in the new side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) new: Option<u32>,
    /// Text without the line ending.
    pub(crate) text: String,
    /// The line has no newline at the end of the file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) no_newline: bool,
}

/// A group of changes with context.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Hunk {
    pub(crate) index: usize,
    pub(crate) old_start: u32,
    pub(crate) old_lines: u32,
    pub(crate) new_start: u32,
    pub(crate) new_lines: u32,
    /// Text after the second `@@` (often the enclosing function).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) section: String,
    pub(crate) lines: Vec<Line>,
}

/// Changes to one file.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct FileDiff {
    pub(crate) path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) old_path: Option<String>,
    /// `modified`, `added`, `deleted`, `renamed`, `copied` or `mode`.
    pub(crate) status: &'static str,
    pub(crate) binary: bool,
    pub(crate) added: u32,
    pub(crate) removed: u32,
    pub(crate) hunks: Vec<Hunk>,
    #[serde(skip)]
    pub(crate) header: Vec<String>,
}

pub(crate) fn unquote(s: &str) -> String {
    let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return s.to_owned();
    };
    let mut bytes = Vec::new();
    let mut it = inner.bytes().peekable();
    while let Some(b) = it.next() {
        if b != b'\\' {
            bytes.push(b);
            continue;
        }
        match it.next() {
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(d @ b'0'..=b'7') => {
                let mut v = u32::from(d - b'0');
                for _ in 0..2 {
                    if let Some(&n @ b'0'..=b'7') = it.peek() {
                        v = v * 8 + u32::from(n - b'0');
                        it.next();
                    }
                }
                bytes.push(u8::try_from(v).unwrap_or(b'?'));
            }
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn side(s: &str, prefix: &str) -> Option<String> {
    let s = unquote(s.trim_end_matches('\t'));
    if s == "/dev/null" {
        return None;
    }
    Some(s.strip_prefix(prefix).map_or(s.clone(), str::to_owned))
}

fn range(s: &str) -> (u32, u32) {
    let s = s.trim_start_matches(['-', '+']);
    match s.split_once(',') {
        Some((a, b)) => (a.parse().unwrap_or(0), b.parse().unwrap_or(0)),
        None => (s.parse().unwrap_or(0), 1),
    }
}

/// Parses `git diff` output (no colour, `-p`).
pub(crate) fn parse(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut in_hunk = false;
    let (mut old_no, mut new_no) = (0u32, 0u32);
    for raw in text.split('\n') {
        if let Some(rest) = raw.strip_prefix("diff --git ") {
            in_hunk = false;
            // Fallback names from the `diff --git a/x b/y` line; replaced by
            // `---`/`+++` or rename lines below.
            let path = rest
                .rsplit_once(" b/")
                .map(|(_, b)| unquote(b))
                .unwrap_or_default();
            files.push(FileDiff {
                path,
                old_path: None,
                status: "modified",
                binary: false,
                added: 0,
                removed: 0,
                hunks: Vec::new(),
                header: vec![raw.to_owned()],
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if let Some(h) = raw.strip_prefix("@@ ") {
            let mut parts = h.splitn(3, ' ');
            let old = range(parts.next().unwrap_or(""));
            let new = range(parts.next().unwrap_or(""));
            let section = parts
                .next()
                .and_then(|r| r.strip_prefix("@@"))
                .map(|r| r.trim().to_owned())
                .unwrap_or_default();
            old_no = old.0;
            new_no = new.0;
            let index = file.hunks.len();
            file.hunks.push(Hunk {
                index,
                old_start: old.0,
                old_lines: old.1,
                new_start: new.0,
                new_lines: new.1,
                section,
                lines: Vec::new(),
            });
            in_hunk = true;
            continue;
        }
        if in_hunk {
            let Some(hunk) = file.hunks.last_mut() else {
                continue;
            };
            let mut chars = raw.chars();
            match chars.next() {
                Some(' ') => {
                    hunk.lines.push(Line {
                        kind: ' ',
                        old: Some(old_no),
                        new: Some(new_no),
                        text: chars.as_str().to_owned(),
                        no_newline: false,
                    });
                    old_no += 1;
                    new_no += 1;
                }
                Some('-') => {
                    hunk.lines.push(Line {
                        kind: '-',
                        old: Some(old_no),
                        new: None,
                        text: chars.as_str().to_owned(),
                        no_newline: false,
                    });
                    old_no += 1;
                    file.removed += 1;
                }
                Some('+') => {
                    hunk.lines.push(Line {
                        kind: '+',
                        old: None,
                        new: Some(new_no),
                        text: chars.as_str().to_owned(),
                        no_newline: false,
                    });
                    new_no += 1;
                    file.added += 1;
                }
                Some('\\') => {
                    if let Some(last) = hunk.lines.last_mut() {
                        last.no_newline = true;
                    }
                }
                _ => in_hunk = false,
            }
            if in_hunk {
                continue;
            }
        }
        if raw.is_empty() {
            continue;
        }
        file.header.push(raw.to_owned());
        if let Some(r) = raw.strip_prefix("--- ") {
            file.old_path = side(r, "a/");
            if file.old_path.is_none() {
                file.status = "added";
            }
        } else if let Some(r) = raw.strip_prefix("+++ ") {
            match side(r, "b/") {
                Some(p) => file.path = p,
                None => file.status = "deleted",
            }
        } else if let Some(r) = raw.strip_prefix("rename from ") {
            file.old_path = Some(unquote(r));
            file.status = "renamed";
        } else if let Some(r) = raw.strip_prefix("rename to ") {
            file.path = unquote(r);
            file.status = "renamed";
        } else if let Some(r) = raw.strip_prefix("copy from ") {
            file.old_path = Some(unquote(r));
            file.status = "copied";
        } else if let Some(r) = raw.strip_prefix("copy to ") {
            file.path = unquote(r);
            file.status = "copied";
        } else if raw.starts_with("new file mode") {
            file.status = "added";
        } else if raw.starts_with("deleted file mode") {
            file.status = "deleted";
        } else if raw.starts_with("Binary files") || raw == "GIT binary patch" {
            file.binary = true;
        } else if raw.starts_with("old mode") && file.status == "modified" {
            file.status = "mode";
        }
    }
    for f in &mut files {
        if f.old_path.as_deref() == Some(f.path.as_str()) {
            f.old_path = None;
        }
        if f.status == "mode" && !f.hunks.is_empty() {
            f.status = "modified";
        }
    }
    files
}

/// Which part of a file to act on.
#[derive(Debug, Clone, Default)]
pub(crate) struct Selection {
    /// Whole hunks, by index.
    pub(crate) hunks: Vec<usize>,
    /// Single lines: (hunk index, line index within the hunk).
    pub(crate) lines: Vec<(usize, usize)>,
}

impl Selection {
    pub(crate) fn is_empty(&self) -> bool {
        self.hunks.is_empty() && self.lines.is_empty()
    }
}

/// Builds a patch holding only the selected changes of `file`.
///
/// `reverse` is for patches applied with `--reverse` (unstage, discard):
/// there an unselected added line stays as context and an unselected
/// removed line is dropped; forward it is the other way round.
/// Returns `None` when the selection holds no change.
pub(crate) fn select(file: &FileDiff, sel: &Selection, reverse: bool) -> Option<String> {
    let whole_file =
        file.hunks.iter().all(|h| sel.hunks.contains(&h.index)) && sel.lines.is_empty();
    let mut body = String::new();
    let mut delta: i64 = 0;
    let mut any = false;
    for hunk in &file.hunks {
        let whole = sel.hunks.contains(&hunk.index);
        let picked: Vec<usize> = sel
            .lines
            .iter()
            .filter(|(h, _)| *h == hunk.index)
            .map(|(_, l)| *l)
            .collect();
        if !whole && picked.is_empty() {
            continue;
        }
        let mut out: Vec<(char, &Line)> = Vec::new();
        for (i, line) in hunk.lines.iter().enumerate() {
            let chosen = whole || picked.contains(&i);
            match (line.kind, chosen) {
                (' ', _) | (_, true) => out.push((line.kind, line)),
                ('-', false) if !reverse => out.push((' ', line)),
                ('+', false) if reverse => out.push((' ', line)),
                _ => {}
            }
        }
        if !out.iter().any(|(k, _)| *k != ' ') {
            continue;
        }
        let old_lines = out.iter().filter(|(k, _)| *k != '+').count();
        let new_lines = out.iter().filter(|(k, _)| *k != '-').count();
        let old_start = i64::from(hunk.old_start);
        // An empty side starts one line earlier in git's notation.
        let new_start = if new_lines == 0 {
            old_start + delta - 1
        } else if old_lines == 0 {
            old_start + delta + 1
        } else {
            old_start + delta
        };
        body.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            hunk.old_start,
            old_lines,
            new_start.max(0),
            new_lines
        ));
        for (kind, line) in &out {
            body.push(*kind);
            body.push_str(&line.text);
            body.push('\n');
            if line.no_newline {
                body.push_str("\\ No newline at end of file\n");
            }
        }
        delta += i64::try_from(new_lines).unwrap_or(0) - i64::try_from(old_lines).unwrap_or(0);
        any = true;
    }
    if !any {
        return None;
    }
    let header = if whole_file {
        file.header.join("\n")
    } else {
        let old = file.old_path.as_deref().unwrap_or(&file.path);
        format!(
            "diff --git a/{old} b/{p}\n--- a/{old}\n+++ b/{p}",
            p = file.path
        )
    };
    Some(format!("{header}\n{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/f.txt b/f.txt
index 1111111..2222222 100644
--- a/f.txt
+++ b/f.txt
@@ -1,3 +1,3 @@ fn top
 a
-b
+B
 c
@@ -10,2 +10,3 @@
 x
+y
 z
\\ No newline at end of file
diff --git a/old name.txt b/new name.txt
similarity index 90%
rename from old name.txt
rename to new name.txt
diff --git a/img.png b/img.png
new file mode 100644
index 0000000..3333333
Binary files /dev/null and b/img.png differ
";

    #[test]
    fn parses_files_hunks_and_lines() {
        let files = parse(DIFF);
        assert_eq!(files.len(), 3);
        let f = &files[0];
        assert_eq!(
            (f.path.as_str(), f.status, f.added, f.removed),
            ("f.txt", "modified", 2, 1)
        );
        assert_eq!(f.hunks.len(), 2);
        assert_eq!(f.hunks[0].section, "fn top");
        assert_eq!(f.hunks[0].lines[1].kind, '-');
        assert_eq!(f.hunks[0].lines[1].old, Some(2));
        assert_eq!(f.hunks[1].lines[1].new, Some(11));
        assert!(f.hunks[1].lines[2].no_newline);
        assert_eq!(files[1].status, "renamed");
        assert_eq!(files[1].old_path.as_deref(), Some("old name.txt"));
        assert_eq!(files[1].path, "new name.txt");
        assert_eq!(files[2].status, "added");
        assert!(files[2].binary);
    }

    #[test]
    fn selects_lines_forward_and_reverse() {
        let files = parse(DIFF);
        let sel = Selection {
            hunks: vec![],
            lines: vec![(0, 2)],
        };
        let p = select(&files[0], &sel, false).unwrap_or_default();
        assert!(p.contains("@@ -1,3 +1,4 @@\n a\n b\n+B\n c\n"), "{p}");
        let p = select(&files[0], &sel, true).unwrap_or_default();
        assert!(p.contains("@@ -1,2 +1,3 @@\n a\n+B\n c\n"), "{p}");
        let none = Selection {
            hunks: vec![],
            lines: vec![(0, 0)],
        };
        assert!(select(&files[0], &none, false).is_none());
        let both = Selection {
            hunks: vec![0, 1],
            lines: vec![],
        };
        let p = select(&files[0], &both, false).unwrap_or_default();
        assert!(p.starts_with("diff --git a/f.txt b/f.txt\nindex"));
        assert!(p.contains("\\ No newline at end of file"));
    }
}
