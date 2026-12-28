//! What an answer sounds like when it is read to somebody: the sentences,
//! without the signs, code named instead of read, and words of our work as
//! one says them. By rule; no model is asked for it.

use std::sync::LazyLock;

use regex::{Captures, Regex};

/// Pieces are joined up to this many letters: one breath.
const ENOUGH: usize = 60;
const LONGEST: usize = 320;
/// Longer lists are named, not read.
const LIST: usize = 6;

fn re(text: &str) -> Regex {
    Regex::new(text).unwrap_or_else(|_| {
        tracing::error!(pattern = text, "not a pattern");
        NEVER.clone()
    })
}
#[allow(clippy::expect_used)]
static NEVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\s\S]").expect("a fixed pattern"));
static ITEM: LazyLock<Regex> = LazyLock::new(|| re(r"^(\s*)(?:[-*+]|\d+[.)])\s+(\[[ xX]\]\s+)?"));
static LINK: LazyLock<Regex> = LazyLock::new(|| re(r"!?\[([^\]]*)\]\([^)]*\)"));
static URL: LazyLock<Regex> = LazyLock::new(|| re(r"<?https?://(?:www\.)?([^/\s)>]+)[^\s)>]*>?"));
static CODE: LazyLock<Regex> = LazyLock::new(|| re(r"`+([^`]+)`+"));
static MARKS: LazyLock<Regex> =
    LazyLock::new(|| re(r"\*{1,3}|~~|(^|\W)_{1,2}(\w)|(\w)_{1,2}(\W|$)"));
static TAG: LazyLock<Regex> = LazyLock::new(|| re(r"</?[A-Za-z][^>]*>"));
static HASH: LazyLock<Regex> = LazyLock::new(|| re(r"\b(?:[Cc]ommit\s+)?([0-9a-f]{7,40})\b"));
static PATH: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?:[\w.@~-]*/)+([\w.@-]+)(?::(\d+))?(?:[-:](\d+))?|\b([\w-]+\.(?:java|kts?|xml|ya?ml|json|properties|gradle|md|sql|py|tsx?|jsx?|css|html|sh|toml|txt|rs|go))\b(?::(\d+))?(?:[-:](\d+))?",
    )
});
static HUMP: LazyLock<Regex> = LazyLock::new(|| re(r"\b[A-Za-z]+(?:[a-z][A-Z]|_[A-Za-z])\w*\b"));
static UNIT: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(\d+(?:\.\d+)?)\s?(ms|KB|MB|GB|kB|s|min|px)\b"));
static SAID: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"\be\.\s?g\.,?", "for example"),
        (r"\bi\.\s?e\.,?", "that is"),
        (r"\betc\.", "and so on"),
        (r"\bvs\.?(\s)", "versus$1"),
        (r"\s*(?:→|->|=>|⇒)\s*", " to "),
        (r"\s*(?:≤|<=)\s*", " at most "),
        (r"\s*(?:≥|>=)\s*", " at least "),
        (r"\s*==\s*", " equals "),
        (r"\s*!=\s*", " is not "),
        (r"(\d)\s*[–-]\s*(\d)", "$1 to $2"),
        (r"\s+[–—]\s+|—", ", "),
        (r"\s&\s", " and "),
        (r"\bkubectl\b", "kube control"),
        (r"\bJSON\b", "jason"),
        (r"\bYAML\b", "yammel"),
        (r"\bSQL\b", "sequel"),
        (r"\bMySQL\b", "my sequel"),
        (r"\bPostgreSQL\b|\bPostgres\b", "post gress"),
        (r"\bSQLite\b", "sequel light"),
        (r"\bnginx\b", "engine x"),
        (r"\bOAuth2?\b", "oh auth"),
        (r"\bGUI\b", "gooey"),
        (r"\bregex\b", "rej ex"),
        (r"\bstdin\b", "standard in"),
        (r"\bstdout\b", "standard out"),
        (r"\bstderr\b", "standard error"),
        (r"\benv\b", "environment"),
        (r"\bconfig\b", "config"),
        (r"\brepo\b", "repo"),
        (r"\bPRs\b", "pull requests"),
        (r"\bPR\b", "pull request"),
        (r"\bNPE\b", "null pointer exception"),
        (r"\bDTOs\b", "D T O's"),
        (r"\bJUnit\b", "jay unit"),
        (r"\bpom\.xml\b", "pom X M L"),
        (r"\bCRUD\b", "crud"),
        (r"\bCORS\b", "cors"),
        (r"\bJPA\b", "J P A"),
    ]
    .iter()
    .map(|(a, b)| (re(a), *b))
    .collect()
});

/// The pieces to read, in order, each a breath long.
#[must_use]
pub fn pieces(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut lines = text.lines().peekable();
    let mut para: Vec<String> = Vec::new();
    // Said once; a second "there is code" tells nothing.
    let (mut code, mut table) = (false, false);
    let end = |para: &mut Vec<String>, out: &mut Vec<String>| {
        if !para.is_empty() {
            sentences(&para.join(" "), out);
            para.clear();
        }
    };
    while let Some(line) = lines.next() {
        let t = line.trim();
        let fence = ["```", "~~~"].iter().find(|f| t.starts_with(**f));
        if let Some(f) = fence {
            end(&mut para, &mut out);
            for l in lines.by_ref() {
                if l.trim().starts_with(f) {
                    break;
                }
            }
            if !code {
                out.push("The code is in the answer.".to_owned());
                code = true;
            }
        } else if t.starts_with('|') {
            end(&mut para, &mut out);
            while lines.next_if(|l| l.trim().starts_with('|')).is_some() {}
            if !table {
                out.push("There is a table in the answer.".to_owned());
                table = true;
            }
        } else if ITEM.is_match(line) {
            end(&mut para, &mut out);
            let mut items = vec![(depth(line), ITEM.replace(line, "").trim().to_owned())];
            let mut tasks = has_box(line);
            while let Some(l) = lines.next_if(|l| {
                ITEM.is_match(l) || (l.starts_with([' ', '\t']) && !l.trim().is_empty())
            }) {
                if ITEM.is_match(l) {
                    tasks |= has_box(l);
                    items.push((depth(l), ITEM.replace(l, "").trim().to_owned()));
                } else if let Some((_, last)) = items.last_mut() {
                    last.push(' ');
                    last.push_str(l.trim());
                }
            }
            let top = items.iter().map(|(d, _)| *d).min().unwrap_or(0);
            let points: Vec<&String> = items
                .iter()
                .filter(|(d, _)| *d == top)
                .map(|(_, t)| t)
                .collect();
            if tasks || points.len() > LIST {
                let what = if tasks { "tasks" } else { "points" };
                out.push(format!(
                    "A list of {} {what} is in the answer.",
                    points.len()
                ));
            } else {
                for p in points {
                    sentences(p, &mut out);
                }
            }
        } else if t.is_empty() || t.chars().all(|c| matches!(c, '-' | '*' | '_' | '=')) {
            end(&mut para, &mut out);
        } else if t.starts_with('#') {
            end(&mut para, &mut out);
            sentences(t.trim_start_matches('#'), &mut out);
        } else {
            para.push(t.trim_start_matches(['>', ' ']).to_owned());
        }
    }
    end(&mut para, &mut out);
    breaths(out)
}

fn depth(l: &str) -> usize {
    l.len() - l.trim_start().len()
}
fn has_box(l: &str) -> bool {
    ITEM.captures(l).is_some_and(|c| c.get(2).is_some())
}

/// `getOrderTotal` → "get order total"; `MAX_SIZE` → "max size".
fn apart(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, x) in c.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|p| c.get(p));
        let next = c.get(i + 1);
        if *x == '_' || *x == '-' {
            out.push(' ');
            continue;
        }
        let begins = x.is_uppercase()
            && (before.is_some_and(|b| b.is_lowercase() || b.is_ascii_digit())
                || (before.is_some_and(|b| b.is_uppercase())
                    && next.is_some_and(|n| n.is_lowercase())));
        if begins {
            out.push(' ');
        }
        out.push(*x);
    }
    if !name.chars().any(char::is_lowercase) && name.contains('_') {
        out = out.to_lowercase();
    }
    out
}

fn file(name: &str, from: Option<&str>, to: Option<&str>) -> String {
    let said = match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() => {
            let end = match end {
                "kt" => "Kotlin",
                "yml" => "yaml",
                "rs" => "Rust",
                "md" => "markdown",
                "py" => "Python",
                "ts" | "tsx" => "TypeScript",
                "js" | "jsx" => "JavaScript",
                e => e,
            };
            // "order service dot java"; other endings are said as what it is.
            if end == "java" || end == "yaml" || end == "properties" || end == "toml" {
                format!("{} dot {end}", apart(stem))
            } else if matches!(
                end,
                "xml" | "json" | "sql" | "css" | "html" | "sh" | "txt" | "go" | "kts"
            ) {
                format!("{} dot {}", apart(stem), end.to_uppercase())
            } else {
                format!("{}, a {end} file,", apart(stem))
            }
        }
        _ => apart(name),
    };
    match (from, to) {
        (Some(a), Some(b)) => format!("{said} lines {a} to {b}"),
        (Some(a), None) => format!("{said} line {a}"),
        _ => said,
    }
}

/// One line as it is said.
fn said(t: &str) -> String {
    let t = LINK.replace_all(t, "$1");
    let t = CODE.replace_all(&t, |c: &Captures<'_>| {
        let code = c.get(1).map_or("", |m| m.as_str()).trim();
        let signs = code
            .chars()
            .filter(|x| {
                !x.is_alphanumeric() && !matches!(x, '_' | '-' | '.' | '/' | ' ' | ':' | '@')
            })
            .count();
        let code = code.trim_end_matches("()");
        // A whole line of code is not worth hearing.
        if signs > 6 || code.split(' ').count() > 6 {
            "the code shown".to_owned()
        } else {
            code.trim_start_matches('@').to_owned()
        }
    });
    let t = URL.replace_all(&t, "$1");
    let t = TAG.replace_all(&t, "");
    let t = MARKS.replace_all(&t, "$1$2$3$4");
    let t: String = t
        .chars()
        .filter(|c| !matches!(u32::from(*c), 0x2600..=0x27BF | 0x1F000..=0x1FAFF | 0xFE0F | 0x200D))
        .collect();
    let mut t = PATH
        .replace_all(&t, |c: &Captures<'_>| {
            let g = |i: usize| c.get(i).map(|m| m.as_str());
            match g(1) {
                // "and/or", "1/2": no path.
                Some(last)
                    if !last.contains('.')
                        && c.get(0)
                            .is_some_and(|m| m.as_str().matches('/').count() == 1)
                        && !c
                            .get(0)
                            .is_some_and(|m| m.as_str().starts_with(['/', '.', '~'])) =>
                {
                    c.get(0).map_or("", |m| m.as_str()).replace('/', " ")
                }
                Some(last) => file(last, g(2), g(3)),
                None => file(g(4).unwrap_or(""), g(5), g(6)),
            }
        })
        .into_owned();
    for (from, to) in SAID.iter() {
        if from.is_match(&t) {
            t = from.replace_all(&t, *to).into_owned();
        }
    }
    let t = HASH.replace_all(&t, |c: &Captures<'_>| {
        let h = c.get(1).map_or("", |m| m.as_str());
        if h.chars().any(|x| x.is_ascii_digit()) && h.chars().any(char::is_alphabetic) {
            "that commit".to_owned()
        } else {
            c.get(0).map_or("", |m| m.as_str()).to_owned()
        }
    });
    let t = UNIT.replace_all(&t, |c: &Captures<'_>| {
        let n = c.get(1).map_or("", |m| m.as_str());
        let u = match c.get(2).map_or("", |m| m.as_str()) {
            "ms" => "millisecond",
            "KB" | "kB" => "kilobyte",
            "MB" => "megabyte",
            "GB" => "gigabyte",
            "min" => "minute",
            "px" => "pixel",
            _ => "second",
        };
        format!("{n} {u}{}", if n == "1" { "" } else { "s" })
    });
    HUMP.replace_all(&t, |c: &Captures<'_>| {
        apart(c.get(0).map_or("", |m| m.as_str()))
    })
    .into_owned()
}

fn sentences(text: &str, out: &mut Vec<String>) {
    let t = said(text);
    let words: Vec<&str> = t.split_whitespace().collect();
    let mut now = String::new();
    for w in words {
        if !now.is_empty() {
            now.push(' ');
        }
        now.push_str(w);
        let end = w
            .trim_end_matches(['"', ')', '\''])
            .ends_with(['.', '?', '!', ':']);
        if end || (now.len() > LONGEST / 2 && w.ends_with([',', ';'])) || now.len() > LONGEST {
            out.push(std::mem::take(&mut now));
        }
    }
    if now.chars().any(char::is_alphanumeric) {
        // A point of a list or a title has no end; without one it is sung.
        if !now.ends_with(['.', '?', '!', ':', ',']) {
            now.push('.');
        }
        out.push(now);
    }
}

/// Short ones go together, so that the voice does not begin anew each time.
fn breaths(all: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in all {
        // The first is alone: it is what one waits for.
        let first = out.len() == 1;
        match out.last_mut() {
            Some(l) if !first && l.len() < ENOUGH && l.len() + s.len() < LONGEST => {
                l.push(' ');
                l.push_str(&s);
            }
            _ => out.push(s),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(t: &str) -> String {
        pieces(t).join(" | ")
    }

    #[test]
    fn every_pattern_is_one() {
        for r in [
            &ITEM, &LINK, &URL, &CODE, &MARKS, &TAG, &HASH, &PATH, &HUMP, &UNIT,
        ] {
            assert_ne!(r.as_str(), NEVER.as_str());
        }
        assert!(SAID.iter().all(|(r, _)| r.as_str() != NEVER.as_str()));
    }

    #[test]
    fn signs_are_not_read() {
        assert_eq!(
            all("## Done\n\n**The tests** pass _now_, see [the guide](https://x.y/z) \u{2705}."),
            "Done. | The tests pass now, see the guide ."
        );
        assert_eq!(
            all("Look at https://github.com/a/b/c?d=1 for more."),
            "Look at github.com for more."
        );
    }

    #[test]
    fn code_and_tables_are_named_once() {
        assert_eq!(
            all(
                "I wrote it:\n```java\nint a = 1;\n```\nand this:\n```\nx\n```\nDone now.\n\n| a | b |\n|---|---|\n| 1 | 2 |"
            ),
            "I wrote it: | The code is in the answer. and this: Done now. There is a table in the answer."
        );
    }

    #[test]
    fn a_short_list_is_read_and_a_long_one_named() {
        assert_eq!(
            all("- one thing\n- `getTotal()` is new\n  and fast"),
            "one thing. | get Total is new and fast."
        );
        assert_eq!(
            all("- a\n- b\n- c\n- d\n- e\n- f\n- g"),
            "A list of 7 points is in the answer."
        );
        assert_eq!(
            all("- [x] a\n- [ ] b"),
            "A list of 2 tasks is in the answer."
        );
    }

    #[test]
    fn words_of_our_work_are_said() {
        for (t, want) in [
            (
                "`OrderService.java:42` returns JSON in 12 ms.",
                "Order Service dot java line 42 returns jason in 12 milliseconds.",
            ),
            (
                "See src/main/java/shop/OrderController.java:12-26, e.g. the DTOs.",
                "See Order Controller dot java lines 12 to 26, for example the D T O's.",
            ),
            ("Yes and/or no.", "Yes and or no."),
            (
                "Commit 0d044b6 changed MAX_SIZE.",
                "that commit changed max size.",
            ),
            (
                "Set `a.b(c -> d.e(f), g[1] == 2)` there.",
                "Set the code shown there.",
            ),
            ("10–20 MB vs 1 GB", "10 to 20 megabytes versus 1 gigabyte."),
        ] {
            assert_eq!(all(t), want, "{t}");
        }
    }
}
