//! Adding a library to a `pom.xml`, `build.gradle` or `build.gradle.kts`, as its other
//! lines are written.

use crate::xml::tree;

/// A library to add.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Add {
    /// `groupId`.
    pub group: String,
    /// `artifactId`.
    pub artifact: String,
    /// Left out where a parent, BOM or platform gives it.
    pub version: Option<String>,
    /// `compile`, `runtime`, `provided`, `test` or `processor`.
    pub scope: String,
}

/// Text put in at a byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Insert {
    /// Where.
    pub at: usize,
    /// What.
    pub text: String,
    /// Where the new line with the library starts in it.
    pub cursor: usize,
}

pub(crate) fn lead_of(text: &str, at: usize) -> &str {
    let line = text
        .get(..at)
        .and_then(|t| t.rfind('\n'))
        .map_or(0, |i| i + 1);
    let l = text.get(line..at).unwrap_or_default();
    l.get(..l.len() - l.trim_start().len()).unwrap_or_default()
}

/// Adds to a pom. `None` when it has no `<project>`; an error in words when it is there.
///
/// # Errors
/// The library is in the file already.
pub fn to_pom(text: &str, add: &Add) -> Result<Option<Insert>, String> {
    let t = tree(text);
    let Some(root) = t
        .root()
        .filter(|r| t.el(*r).is_some_and(|e| e.name == "project"))
    else {
        return Ok(None);
    };
    let list = t.child(root, "dependencies");
    if let Some(l) = list {
        for d in t.children(l) {
            if t.text_of(d, "groupId") == Some(&add.group)
                && t.text_of(d, "artifactId") == Some(&add.artifact)
                && t.text_of(d, "classifier").is_none()
            {
                return Err(format!("{} is in this file already", add.artifact));
            }
        }
    }
    // One step of indentation, as the file has it.
    let unit = t
        .children(root)
        .next()
        .and_then(|c| t.el(c))
        .map(|e| lead_of(text, e.from))
        .filter(|l| !l.is_empty())
        .unwrap_or("    ")
        .to_owned();
    let scope = match add.scope.as_str() {
        "" | "compile" => None,
        "processor" => Some("provided"),
        s => Some(s),
    };
    let block = |lead: &str| {
        let mut b = format!(
            "{lead}<dependency>\n{lead}{unit}<groupId>{}</groupId>\n{lead}{unit}<artifactId>{}</artifactId>\n",
            add.group, add.artifact
        );
        if let Some(v) = &add.version {
            b.push_str(&format!("{lead}{unit}<version>{v}</version>\n"));
        }
        if let Some(s) = scope {
            b.push_str(&format!("{lead}{unit}<scope>{s}</scope>\n"));
        }
        b.push_str(&format!("{lead}</dependency>\n"));
        b
    };
    if let Some(l) = list {
        let Some(e) = t.el(l) else { return Ok(None) };
        let two = format!("{unit}{unit}");
        let lead = t
            .children(l)
            .next()
            .and_then(|c| t.el(c))
            .map_or(two.as_str(), |c| lead_of(text, c.from))
            .to_owned();
        if e.inner.0 == e.to {
            // `<dependencies/>`
            return Ok(None);
        }
        // Before the closing tag's own line.
        let inner = text.get(e.inner.0..e.inner.1).unwrap_or_default();
        let at = e.inner.0 + inner.trim_end().len();
        let tail = if inner
            .get(inner.trim_end().len()..)
            .is_some_and(|t| t.contains('\n'))
        {
            String::new()
        } else {
            format!("\n{}", lead_of(text, e.from))
        };
        let made = format!("\n{}{tail}", block(&lead).trim_end_matches('\n'));
        return Ok(Some(Insert {
            at,
            cursor: 1 + lead.len(),
            text: made,
        }));
    }
    // No list yet: after what comes before it in a pom, else at the end.
    let after = [
        "dependencyManagement",
        "properties",
        "description",
        "name",
        "packaging",
        "version",
        "artifactId",
        "parent",
    ]
    .iter()
    .find_map(|n| t.child(root, n))
    .and_then(|i| t.el(i))
    .map(|e| e.to);
    let Some(at) = after else { return Ok(None) };
    let head = format!("\n\n{unit}<dependencies>\n");
    Ok(Some(Insert {
        at,
        cursor: head.len() + unit.len() * 2,
        text: format!(
            "{head}{}{unit}</dependencies>",
            block(&format!("{unit}{unit}"))
        ),
    }))
}

/// The byte after each `{` that opens a top-level block, with its name and its `}`.
fn blocks(text: &str) -> Vec<(String, usize, usize)> {
    let b = text.as_bytes();
    let (mut i, mut deep) = (0, 0_usize);
    let mut word_start = 0;
    let mut open: Option<(String, usize)> = None;
    let mut out = Vec::new();
    while let Some(c) = b.get(i).copied() {
        let rest = text.get(i..).unwrap_or_default();
        if rest.starts_with("//") {
            i += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        if rest.starts_with("/*") {
            i += rest.find("*/").map_or(rest.len(), |n| n + 2);
            continue;
        }
        if matches!(c, b'"' | b'\'') {
            i += 1;
            while b.get(i).is_some_and(|x| *x != c && *x != b'\n') {
                i += if b.get(i) == Some(&b'\\') { 2 } else { 1 };
            }
            i += 1;
            continue;
        }
        match c {
            b'{' => {
                if deep == 0 {
                    let name = text.get(word_start..i).unwrap_or_default().trim();
                    open = Some((name.to_owned(), i + 1));
                }
                deep += 1;
            }
            b'}' => {
                deep = deep.saturating_sub(1);
                if deep == 0
                    && let Some((n, s)) = open.take()
                {
                    out.push((n, s, i));
                }
                word_start = i + 1;
            }
            b'\n' | b';' if deep == 0 => word_start = i + 1,
            _ => {}
        }
        i += 1;
        while !text.is_char_boundary(i) {
            i += 1;
        }
    }
    out
}

/// Adds to a Gradle script; `kotlin` for `build.gradle.kts`.
///
/// # Errors
/// The library is in the file already.
pub fn to_gradle(text: &str, kotlin: bool, add: &Add) -> Result<Insert, String> {
    let key = format!("{}:{}", add.group, add.artifact);
    let list = blocks(text).into_iter().find(|b| b.0 == "dependencies");
    let inside = list
        .as_ref()
        .and_then(|(_, a, b)| text.get(*a..*b))
        .unwrap_or_default();
    if ["\"", "'", ":"]
        .iter()
        .any(|e| inside.contains(&format!("\"{key}{e}")) || inside.contains(&format!("'{key}{e}")))
    {
        return Err(format!("{} is in this file already", add.artifact));
    }
    let config = match add.scope.as_str() {
        "runtime" => "runtimeOnly",
        "provided" => "compileOnly",
        "test" => "testImplementation",
        "processor" if inside.contains("ksp(") => "ksp",
        "processor" if inside.contains("kapt(") || inside.contains("kapt ") => "kapt",
        "processor" => "annotationProcessor",
        _ => "implementation",
    };
    let what = add
        .version
        .as_ref()
        .map_or_else(|| key.clone(), |v| format!("{key}:{v}"));
    let q = if kotlin || inside.matches('"').count() > inside.matches('\'').count() {
        '"'
    } else {
        '\''
    };
    let line = if kotlin || inside.contains("ementation(") {
        format!("{config}({q}{what}{q})")
    } else {
        format!("{config} {q}{what}{q}")
    };
    let Some((_, start, _)) = list else {
        let body = text.trim_end();
        let head = if body.is_empty() { "" } else { "\n\n" };
        return Ok(Insert {
            at: body.len(),
            cursor: head.len() + "dependencies {\n    ".len(),
            text: format!("{head}dependencies {{\n    {line}\n}}"),
        });
    };
    let lead = inside
        .lines()
        .skip(1)
        .find(|l| !l.trim().is_empty())
        .map_or("    ", |l| {
            l.get(..l.len() - l.trim_start().len()).unwrap_or_default()
        });
    let used = inside.trim_end().len();
    let tail = if inside.get(used..).is_some_and(|t| t.contains('\n')) {
        ""
    } else {
        "\n"
    };
    Ok(Insert {
        at: start + used,
        cursor: 1 + lead.len(),
        text: format!("\n{lead}{line}{tail}"),
    })
}
