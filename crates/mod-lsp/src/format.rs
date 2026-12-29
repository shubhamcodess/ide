//! Formatting settings that come from the repository, never from us:
//! EditorConfig for indentation and whitespace, and the Eclipse formatter
//! profile a Java repository already uses (a Spotless `eclipse` config file,
//! a profile file set by the user, or the formatter keys in
//! `.settings/org.eclipse.jdt.core.prefs`). See ADR-0020.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::style::Indent;

/// EditorConfig properties for `file`, read from `.editorconfig` files from
/// the file's directory up to `stop` (inclusive) or a file with
/// `root = true`. Closer files win; later sections win within a file. Keys
/// and values are lower-cased as the specification says.
#[must_use]
pub fn editorconfig(file: &Path, stop: &Path) -> BTreeMap<String, String> {
    let mut configs = Vec::new();
    let mut dir = file.parent();
    while let Some(d) = dir {
        let cfg = d.join(".editorconfig");
        if let Ok(text) = std::fs::read_to_string(&cfg) {
            let root = is_root(&text);
            configs.push((d.to_path_buf(), text));
            if root {
                break;
            }
        }
        if d == stop {
            break;
        }
        dir = d.parent();
    }
    let mut props = BTreeMap::new();
    for (dir, text) in configs.iter().rev() {
        let Ok(rel) = file.strip_prefix(dir) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let mut applies = false;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(sec) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                applies = section_matches(sec, &rel);
                continue;
            }
            if !applies {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                props.insert(k.trim().to_lowercase(), v.trim().to_lowercase());
            }
        }
    }
    props
}

fn is_root(text: &str) -> bool {
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            return false;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("root")
        {
            return v.trim().eq_ignore_ascii_case("true");
        }
    }
    false
}

/// Whether an EditorConfig section glob matches `rel` (a path relative to
/// the `.editorconfig` directory, with `/` separators).
#[must_use]
pub fn section_matches(glob: &str, rel: &str) -> bool {
    let glob = if let Some(g) = glob.strip_prefix('/') {
        g.to_owned()
    } else if glob.contains('/') {
        glob.to_owned()
    } else {
        format!("**/{glob}")
    };
    expand_braces(&glob).iter().any(|g| {
        let g: Vec<char> = g.chars().collect();
        let p: Vec<char> = rel.chars().collect();
        // `**/x` also matches `x` at the top.
        glob_match(&g, &p) || (g.starts_with(&['*', '*', '/']) && glob_match(&g[3..], &p))
    })
}

fn expand_braces(glob: &str) -> Vec<String> {
    let chars: Vec<char> = glob.chars().collect();
    let Some(open) = chars.iter().position(|&c| c == '{') else {
        return vec![glob.to_owned()];
    };
    let mut depth = 0;
    let mut close = None;
    let mut parts = Vec::new();
    let mut start = open + 1;
    for (i, &c) in chars.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    parts.push(chars[start..i].iter().collect::<String>());
                    close = Some(i);
                    break;
                }
            }
            ',' if depth == 1 => {
                parts.push(chars[start..i].iter().collect::<String>());
                start = i + 1;
            }
            _ => {}
        }
    }
    let Some(close) = close else {
        return vec![glob.to_owned()];
    };
    let head: String = chars[..open].iter().collect();
    let tail: String = chars[close + 1..].iter().collect();
    if parts.len() < 2 {
        // `{single}` is literal in EditorConfig.
        let lit = format!("{head}\u{0}{}\u{1}", parts.concat());
        return expand_braces(&format!("{lit}{tail}"))
            .into_iter()
            .map(|s| s.replace('\u{0}', "{").replace('\u{1}', "}"))
            .collect();
    }
    parts
        .iter()
        .flat_map(|p| expand_braces(&format!("{head}{p}{tail}")))
        .collect()
}

fn glob_match(g: &[char], p: &[char]) -> bool {
    match g.first() {
        None => p.is_empty(),
        Some('*') if g.get(1) == Some(&'*') => {
            let rest = &g[2..];
            (0..=p.len()).any(|i| glob_match(rest, &p[i..]))
        }
        Some('*') => {
            let rest = &g[1..];
            for i in 0..=p.len() {
                if glob_match(rest, &p[i..]) {
                    return true;
                }
                if p.get(i) == Some(&'/') {
                    break;
                }
            }
            false
        }
        Some('?') => p.first().is_some_and(|&c| c != '/') && glob_match(&g[1..], &p[1..]),
        Some('[') => {
            let Some(end) = g.iter().skip(1).position(|&c| c == ']').map(|e| e + 1) else {
                return p.first() == Some(&'[') && glob_match(&g[1..], &p[1..]);
            };
            let Some(&c) = p.first() else {
                return false;
            };
            let set = &g[1..end];
            let (neg, set) = match set.first() {
                Some('!' | '^') => (true, &set[1..]),
                _ => (false, set),
            };
            let mut hit = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == '-' {
                    hit |= set[i] <= c && c <= set[i + 2];
                    i += 3;
                } else {
                    hit |= set[i] == c;
                    i += 1;
                }
            }
            hit != neg && c != '/' && glob_match(&g[end + 1..], &p[1..])
        }
        Some('\\') if g.len() > 1 => p.first() == Some(&g[1]) && glob_match(&g[2..], &p[1..]),
        Some(&c) => {
            let c = match c {
                '\u{0}' => '{',
                '\u{1}' => '}',
                c => c,
            };
            p.first() == Some(&c) && glob_match(&g[1..], &p[1..])
        }
    }
}

/// An Eclipse formatter profile the repository already uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    /// Where it was found (for the status answer).
    pub source: String,
    /// A profile XML file, for JDT LS `java.format.settings.url`.
    pub xml: Option<PathBuf>,
    /// The profile name inside the XML, when it has several.
    pub name: Option<String>,
    /// Formatter keys from a `.settings/org.eclipse.jdt.core.prefs`.
    pub prefs: Vec<(String, String)>,
    /// `tabulation.char` = `space` / `tab` / `mixed`.
    pub tab_char: Option<String>,
    /// `tabulation.size`.
    pub tab_size: Option<u32>,
}

/// The first `"…"` or `'…'` string in `s`.
fn quoted(s: &str) -> Option<&str> {
    let start = s.find(['"', '\''])?;
    let q = s[start..].chars().next()?;
    let rest = &s[start + 1..];
    let end = rest.find(q)?;
    Some(&rest[..end])
}

/// The Spotless `eclipse` config file named by a Maven or Gradle build.
fn spotless_file(root: &Path) -> Option<(PathBuf, String)> {
    if let Ok(pom) = std::fs::read_to_string(root.join("pom.xml"))
        && let Some(at) = pom.find("<eclipse>")
    {
        let block = &pom[at..];
        let block = &block[..block.find("</eclipse>").unwrap_or(block.len())];
        if let Some(f) = block.find("<file>") {
            let rest = &block[f + 6..];
            let value = rest[..rest.find("</file>")?].trim();
            let value = value
                .replace("${project.basedir}/", "")
                .replace("${basedir}/", "")
                .replace("${maven.multiModuleProjectDirectory}/", "");
            return Some((root.join(value), "pom.xml spotless".to_owned()));
        }
    }
    for name in ["build.gradle", "build.gradle.kts"] {
        let Ok(text) = std::fs::read_to_string(root.join(name)) else {
            continue;
        };
        let mut from = 0;
        while let Some(at) = text[from..].find("eclipse") {
            let rest = &text[from + at..];
            // configFile on the same statement chain, close by.
            let cut = rest.char_indices().nth(400).map_or(rest.len(), |(i, _)| i);
            let window = &rest[..cut];
            if let Some(cf) = window.find("configFile")
                && let Some(v) = quoted(&window[cf..])
            {
                return Some((root.join(v), format!("{name} spotless")));
            }
            from += at + "eclipse".len();
        }
    }
    None
}

fn xml_settings(path: &Path, want: Option<&str>) -> (Option<String>, Option<String>, Option<u32>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (None, None, None);
    };
    let mut name = None;
    let mut tab_char = None;
    let mut tab_size = None;
    let mut in_profile = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("<profile") {
            let this = l
                .find("name=")
                .and_then(|i| quoted(&l[i..]))
                .map(str::to_owned);
            in_profile = match (want, &this) {
                (Some(w), Some(t)) => w == t,
                _ => name.is_none(),
            };
            if in_profile && name.is_none() {
                name = this;
            }
            continue;
        }
        if !in_profile || !l.starts_with("<setting") {
            continue;
        }
        let id = l.find("id=").and_then(|i| quoted(&l[i..]));
        let value = l.find("value=").and_then(|i| quoted(&l[i..]));
        match (id, value) {
            (Some("org.eclipse.jdt.core.formatter.tabulation.char"), Some(v)) => {
                tab_char = Some(v.to_owned());
            }
            (Some("org.eclipse.jdt.core.formatter.tabulation.size"), Some(v)) => {
                tab_size = v.parse().ok();
            }
            _ => {}
        }
    }
    (name, tab_char, tab_size)
}

/// Finds the Eclipse formatter profile of a Java repository: `explicit` (a
/// path relative to `root`, from the `lsp.java.format_profile` setting),
/// then a Spotless `eclipse` config file, then formatter keys in
/// `.settings/org.eclipse.jdt.core.prefs`.
#[must_use]
pub fn java_profile(root: &Path, explicit: Option<&str>) -> Option<Profile> {
    let xml = explicit
        .map(|p| (root.join(p), "setting lsp.java.format_profile".to_owned()))
        .filter(|(p, _)| p.is_file())
        .or_else(|| spotless_file(root).filter(|(p, _)| p.is_file()));
    if let Some((path, source)) = xml {
        let (name, tab_char, tab_size) = xml_settings(&path, None);
        return Some(Profile {
            source,
            xml: Some(path),
            name,
            tab_char,
            tab_size,
            ..Profile::default()
        });
    }
    let prefs_path = root.join(".settings/org.eclipse.jdt.core.prefs");
    let text = std::fs::read_to_string(&prefs_path).ok()?;
    let prefs: Vec<(String, String)> = text
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim().starts_with("org.eclipse.jdt.core.formatter."))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    if prefs.is_empty() {
        return None;
    }
    let get = |k: &str| {
        prefs
            .iter()
            .find(|(key, _)| key == &format!("org.eclipse.jdt.core.formatter.{k}"))
            .map(|(_, v)| v.clone())
    };
    Some(Profile {
        source: ".settings/org.eclipse.jdt.core.prefs".to_owned(),
        tab_char: get("tabulation.char"),
        tab_size: get("tabulation.size").and_then(|v| v.parse().ok()),
        prefs,
        ..Profile::default()
    })
}

/// LSP `FormattingOptions` for a file: EditorConfig first, then the
/// formatter profile's indentation, then the person's. Returns the options and
/// where each came from.
#[must_use]
pub fn options(
    file: &Path,
    root: &Path,
    profile: Option<&Profile>,
    usual: Indent,
) -> (Value, Value) {
    let ec = editorconfig(file, root);
    let mut o = Map::new();
    let mut from = Map::new();
    let style = ec.get("indent_style").map(String::as_str);
    let size = ec
        .get("indent_size")
        .and_then(|v| {
            if v == "tab" {
                ec.get("tab_width")
            } else {
                Some(v)
            }
        })
        .or_else(|| ec.get("tab_width"))
        .and_then(|v| v.parse::<u32>().ok());
    match style {
        Some("tab") => {
            o.insert("insertSpaces".into(), json!(false));
            from.insert("insertSpaces".into(), json!("editorconfig"));
        }
        Some("space") => {
            o.insert("insertSpaces".into(), json!(true));
            from.insert("insertSpaces".into(), json!("editorconfig"));
        }
        _ => {
            let spaces = profile
                .and_then(|p| p.tab_char.as_deref())
                .map(|c| c != "tab");
            o.insert("insertSpaces".into(), json!(spaces.unwrap_or(usual.spaces)));
            from.insert(
                "insertSpaces".into(),
                json!(if spaces.is_some() {
                    "formatter profile"
                } else {
                    "default"
                }),
            );
        }
    }
    if let Some(n) = size {
        o.insert("tabSize".into(), json!(n));
        from.insert("tabSize".into(), json!("editorconfig"));
    } else {
        let n = profile.and_then(|p| p.tab_size);
        o.insert("tabSize".into(), json!(n.unwrap_or(usual.size)));
        from.insert(
            "tabSize".into(),
            json!(if n.is_some() {
                "formatter profile"
            } else {
                "default"
            }),
        );
    }
    for (key, lsp) in [
        ("trim_trailing_whitespace", "trimTrailingWhitespace"),
        ("insert_final_newline", "insertFinalNewline"),
    ] {
        if let Some(v) = ec.get(key) {
            o.insert(lsp.into(), json!(v == "true"));
            from.insert(lsp.into(), json!("editorconfig"));
            if lsp == "insertFinalNewline" && v == "true" {
                o.insert("trimFinalNewlines".into(), json!(true));
            }
        }
    }
    (Value::Object(o), Value::Object(from))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn globs() {
        assert!(section_matches("*", "a/b/C.java"));
        assert!(section_matches("*.java", "a/b/C.java"));
        assert!(!section_matches("*.java", "a/b/C.kt"));
        assert!(section_matches("*.{java,kt}", "C.kt"));
        assert!(section_matches("{*.java,*.kts}", "x/b.kts"));
        assert!(section_matches("src/**.java", "src/a/b/C.java"));
        assert!(!section_matches("src/*.java", "src/a/C.java"));
        assert!(section_matches("/src/*.java", "src/C.java"));
        assert!(section_matches("[Mm]akefile", "Makefile"));
        assert!(!section_matches("[!M]akefile", "Makefile"));
        assert!(section_matches("C?.java", "C1.java"));
        assert!(section_matches("{single}.java", "{single}.java"));
    }

    #[test]
    fn editorconfig_layers_and_options() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::create_dir_all(root.join("svc/src")).unwrap();
        std::fs::write(
            root.join(".editorconfig"),
            "root = true\n[*]\nindent_style = space\nindent_size = 4\ninsert_final_newline = true\n[*.java]\nindent_size = 2\n",
        )
        .unwrap();
        std::fs::write(
            root.join("svc/.editorconfig"),
            "[src/*.java]\nINDENT_STYLE = Tab\n",
        )
        .unwrap();
        let f = root.join("svc/src/A.java");
        let ec = editorconfig(&f, root);
        assert_eq!(ec["indent_style"], "tab");
        assert_eq!(ec["indent_size"], "2");
        let (o, from) = options(&f, root, None, Indent::default());
        assert_eq!(
            o,
            json!({"insertSpaces": false, "tabSize": 2, "insertFinalNewline": true, "trimFinalNewlines": true})
        );
        assert_eq!(from["tabSize"], "editorconfig");
        let (o, from) = options(&root.join("Other.kt"), root, None, Indent::default());
        assert_eq!(o["tabSize"], 4);
        assert_eq!(o["insertSpaces"], true);
        assert_eq!(from["insertSpaces"], "editorconfig");
    }

    #[test]
    fn finds_profiles() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        assert!(java_profile(root, None).is_none());
        std::fs::create_dir_all(root.join(".settings")).unwrap();
        std::fs::write(
            root.join(".settings/org.eclipse.jdt.core.prefs"),
            "eclipse.preferences.version=1\norg.eclipse.jdt.core.formatter.tabulation.char=tab\norg.eclipse.jdt.core.formatter.lineSplit=100\norg.eclipse.jdt.core.compiler.source=17\n",
        )
        .unwrap();
        let p = java_profile(root, None).unwrap();
        assert_eq!(p.prefs.len(), 2);
        assert_eq!(p.tab_char.as_deref(), Some("tab"));
        let (o, from) = options(&root.join("A.java"), root, Some(&p), Indent::default());
        assert_eq!(o["insertSpaces"], false);
        assert_eq!(from["insertSpaces"], "formatter profile");

        std::fs::write(
            root.join("style.xml"),
            "<profiles version=\"21\">\n<profile kind=\"CodeFormatterProfile\" name=\"Team\" version=\"21\">\n<setting id=\"org.eclipse.jdt.core.formatter.tabulation.char\" value=\"space\"/>\n<setting id=\"org.eclipse.jdt.core.formatter.tabulation.size\" value=\"2\"/>\n</profile>\n</profiles>\n",
        )
        .unwrap();
        std::fs::write(
            root.join("build.gradle.kts"),
            "spotless {\n  java {\n    eclipse(\"4.26\").configFile(\"style.xml\")\n  }\n}\n",
        )
        .unwrap();
        let p = java_profile(root, None).unwrap();
        assert_eq!(p.xml.as_deref(), Some(root.join("style.xml").as_path()));
        assert_eq!(p.name.as_deref(), Some("Team"));
        assert_eq!(
            (p.tab_char.as_deref(), p.tab_size),
            (Some("space"), Some(2))
        );
        std::fs::write(
            root.join("pom.xml"),
            "<project><build><plugins><plugin><artifactId>spotless-maven-plugin</artifactId><configuration><java><eclipse><file>${project.basedir}/style.xml</file></eclipse></java></configuration></plugin></plugins></build></project>",
        )
        .unwrap();
        assert_eq!(java_profile(root, None).unwrap().source, "pom.xml spotless");
        assert!(
            java_profile(root, Some("missing.xml"))
                .unwrap()
                .source
                .contains("spotless")
        );
    }
}
