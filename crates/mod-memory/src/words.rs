//! Words: which of them count, how much two texts are alike, and what a
//! sentence of the person says about a place. No model: it has to be quick, the
//! same each time, and to run on this computer.

use crate::note::Scope;

/// Words that say nothing about what a text is about.
const STOP: &[&str] = &[
    "the",
    "and",
    "for",
    "are",
    "was",
    "were",
    "with",
    "that",
    "this",
    "these",
    "those",
    "from",
    "into",
    "have",
    "has",
    "had",
    "not",
    "but",
    "you",
    "your",
    "our",
    "ours",
    "its",
    "they",
    "them",
    "their",
    "will",
    "would",
    "should",
    "could",
    "can",
    "may",
    "might",
    "must",
    "shall",
    "does",
    "did",
    "done",
    "doing",
    "use",
    "uses",
    "used",
    "using",
    "please",
    "always",
    "never",
    "when",
    "where",
    "what",
    "which",
    "who",
    "why",
    "how",
    "than",
    "then",
    "there",
    "here",
    "all",
    "any",
    "every",
    "each",
    "some",
    "more",
    "most",
    "less",
    "only",
    "also",
    "just",
    "instead",
    "like",
    "want",
    "wants",
    "need",
    "needs",
    "make",
    "makes",
    "made",
    "get",
    "gets",
    "let",
    "remember",
    "note",
    "said",
    "say",
    "says",
    "told",
    "tell",
    "again",
    "dont",
    "doesnt",
    "isnt",
    "wont",
    "cant",
    "it",
    "is",
    "in",
    "on",
    "of",
    "to",
    "a",
    "an",
    "as",
    "at",
    "be",
    "by",
    "do",
    "if",
    "i",
    "we",
    "me",
    "my",
    "no",
    "or",
    "so",
    "up",
    "us",
    "am",
    "project",
    "projects",
    "everywhere",
    "organisation",
    "organization",
    "prefer",
    "prefers",
];

/// A word without its most usual ending, so that `tests` is `test`.
fn stem(w: &str) -> &str {
    if !w.is_ascii() || w.len() < 5 {
        return w;
    }
    for end in ["ing", "es", "ed", "s"] {
        if let Some(s) = w.strip_suffix(end)
            && s.len() > 3
            && !(end == "s" && s.ends_with('s'))
        {
            return s;
        }
    }
    w
}

/// The words a text is about, each once. `OrderService` is itself and its parts.
pub(crate) fn words(text: &str) -> Vec<String> {
    split(text, true)
}
/// The same without the parts, for a name.
pub(crate) fn whole_words(text: &str) -> Vec<String> {
    split(text, false)
}
fn split(text: &str, in_parts: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |w: &str| {
        let low = w.to_lowercase().replace(['\'', '’'], "");
        let low = stem(&low).to_owned();
        let counts = low.chars().count() > 1 || !low.is_ascii();
        if counts && !STOP.contains(&low.as_str()) && !out.contains(&low) {
            out.push(low);
        }
    };
    for w in text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '\'' | '’'))) {
        let w = w.trim_matches(['\'', '’', '_']);
        if w.is_empty() {
            continue;
        }
        add(w);
        let parts = parts(w);
        if in_parts && parts.len() > 1 {
            for p in parts.iter().filter(|p| p.len() > 2) {
                add(p);
            }
        }
    }
    out
}

/// `OrderService` in its parts; `order_service` too.
fn parts(w: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for piece in w.split('_') {
        let mut from = 0;
        let mut was_low = false;
        for (i, c) in piece.char_indices() {
            if c.is_uppercase() && was_low {
                out.push(&piece[from..i]);
                from = i;
            }
            was_low = c.is_lowercase() || c.is_ascii_digit();
        }
        if from < piece.len() {
            out.push(&piece[from..]);
        }
    }
    out
}

/// How much two texts are about the same, from 0 to 1: the words both have, of
/// those of the shorter one and of all, half each.
pub(crate) fn alike(a: &[u64], b: &[u64]) -> f64 {
    let (mut i, mut j, mut both) = (0, 0, 0);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        both += usize::from(x == y);
        i += usize::from(x <= y);
        j += usize::from(y <= x);
    }
    if both == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)]
    let of = |n: usize| both as f64 / n.max(1) as f64;
    // One word in common says nothing of two long texts, and all of a text of one word.
    f64::midpoint(of(a.len().min(b.len())), of(a.len() + b.len() - both))
}

/// How well texts fit some words, in the order they came: a rare word says
/// more than one that many have. With each, how many of the words it has.
pub(crate) fn scores<'a>(
    asked: &[u64],
    all: impl Iterator<Item = &'a [u64]> + Clone,
) -> Vec<(f64, usize)> {
    use std::collections::HashMap;
    let mut has: HashMap<u64, u32> = asked.iter().map(|w| (*w, 0)).collect();
    let mut texts = 0_u32;
    for t in all.clone() {
        texts += 1;
        for w in t {
            if let Some(n) = has.get_mut(w) {
                *n += 1;
            }
        }
    }
    let weights: HashMap<u64, f64> = has
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(w, n)| {
            (
                w,
                (1.0 + f64::from(texts) / (1.0 + f64::from(n))).ln() + 0.2,
            )
        })
        .collect();
    all.map(|t| {
        t.iter()
            .filter_map(|w| weights.get(w))
            .fold((0.0, 0), |(s, n), w| (s + w, n + 1))
    })
    .collect()
}

/// The words of a text as numbers, in order: quick to compare, small to keep.
pub(crate) fn marks(text: &str) -> Vec<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut out: Vec<u64> = words(text)
        .iter()
        .map(|w| {
            let mut h = DefaultHasher::new();
            w.hash(&mut h);
            h.finish()
        })
        .collect();
    out.sort_unstable();
    out
}

/// What a text turns down: `use A, not B` turns down B.
const NOT: &[&str] = &[
    "not",
    "no",
    "never",
    "don't",
    "dont",
    "without",
    "avoid",
    "instead",
    "stop",
    "over",
    "isn't",
    "doesn't",
    "shouldn't",
    "won't",
    "forbids",
    "nahi",
];
fn denied(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in plain(text)
        .split([',', ';', ':', '(', ')'])
        .flat_map(|p| p.split(". "))
    {
        let all: Vec<&str> = part.split_whitespace().collect();
        if let Some(i) = all
            .iter()
            .position(|w| NOT.contains(&w.trim_matches(|c: char| !c.is_alphanumeric())))
        {
            out.extend(words(&all[i + 1..].join(" ")));
        }
    }
    out
}

/// Whether two texts about the same thing say the opposite: what one turns
/// down, the other one wants.
pub(crate) fn against(a: &str, b: &str) -> bool {
    let (da, db) = (denied(a), denied(b));
    let (wa, wb) = (words(a), words(b));
    da.iter().any(|w| wb.contains(w) && !db.contains(w))
        || db.iter().any(|w| wa.contains(w) && !da.contains(w))
}

/// For other texts than notes.
pub mod texts {
    /// The words of a text as numbers, in order; small words are left out.
    #[must_use]
    pub fn marks(text: &str) -> Vec<u64> {
        super::marks(text)
    }
    /// How well texts fit some words, and how many of them each has.
    #[must_use]
    pub fn scores<'a>(
        asked: &[u64],
        all: impl Iterator<Item = &'a [u64]> + Clone,
    ) -> Vec<(f64, usize)> {
        super::scores(asked, all)
    }
    /// What looks like a secret in a text, named and not repeated.
    #[must_use]
    pub fn secret(text: &str) -> Option<&'static str> {
        super::secret(text)
    }
}

/// Languages whose notes need not go to projects without them.
const LANGUAGES: &[(&str, &[&str])] = &[
    ("java", &["java"]),
    ("kotlin", &["kotlin", "kt"]),
    ("typescript", &["typescript"]),
    ("javascript", &["javascript"]),
    ("python", &["python"]),
    ("go", &["golang"]),
    ("rust", &["rust"]),
    ("sql", &["sql"]),
];
/// The language of a file, by its ending.
pub(crate) fn language_of(ending: &str) -> Option<&'static str> {
    Some(match ending {
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" => "javascript",
        "py" => "python",
        "go" => "go",
        "rs" => "rust",
        "sql" => "sql",
        _ => return None,
    })
}
/// A language by its name, as it is kept.
pub(crate) fn language(name: &str) -> Option<&'static str> {
    let low = name.trim().to_lowercase();
    LANGUAGES
        .iter()
        .find(|(k, all)| *k == low || all.contains(&low.as_str()))
        .map(|(k, _)| *k)
}
/// Those that a text names.
pub(crate) fn languages_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        if let Some((k, _)) = LANGUAGES
            .iter()
            .find(|(_, all)| all.contains(&w.to_lowercase().as_str()))
            && !out.iter().any(|o| o == k)
        {
            out.push((*k).to_owned());
        }
    }
    out
}

/// One space between words, small letters, plain marks: to find words again.
pub(crate) fn plain(text: &str) -> String {
    let text = text.replace(['’', '‘'], "'").replace(['“', '”'], "\"");
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn has(text: &str, words: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    text.match_indices(words).any(|(i, _)| {
        edge(text[..i].chars().next_back()) && edge(text[i + words.len()..].chars().next())
    })
}

const HERE: &[&str] = &[
    "this project",
    "this repo",
    "this repository",
    "this service",
    "this codebase",
    "this module",
    "this app",
    "only here",
    "just here",
    "here only",
    "in here",
    "current project",
    "current repo",
    "is project mein",
    "is project me",
    "yahan",
];
const AT_WORK: &[&str] = &[
    "our organisation",
    "our organization",
    "the organisation",
    "the organization",
    "this organisation",
    "this organization",
    "my organisation",
    "my organization",
    "our company",
    "the company",
    "this company",
    "company-wide",
    "org-wide",
    "the whole org",
    "our org",
    "this org",
];
const EVERYWHERE: &[&str] = &[
    "everywhere",
    "globally",
    "all projects",
    "all my projects",
    "all of my projects",
    "all our projects",
    "all the projects",
    "all repos",
    "all my repos",
    "all repositories",
    "every project",
    "every repo",
    "every repository",
    "each project",
    "any project",
    "across projects",
    "across all",
    "in general",
    "sab projects",
    "sabhi projects",
    "har project",
    "sab jagah",
    "har jagah",
];

/// The place a sentence names, the narrowest if there are several. `project` and
/// `organisation` are the names of those one is in.
pub(crate) fn place_in(said: &str, project: &str, organisation: &str) -> Option<Scope> {
    let t = plain(said);
    let any = |l: &[&str]| l.iter().any(|w| has(&t, w));
    let name = |n: &str| {
        let n = plain(n);
        n.chars().count() > 2 && has(&t, &n)
    };
    if any(HERE) {
        return Some(Scope::Project);
    }
    if any(AT_WORK) || name(organisation) {
        return Some(Scope::Organisation);
    }
    if any(EVERYWHERE) {
        return Some(Scope::Everywhere);
    }
    // The name of a project alone may be what a sentence is about, which
    // ties it to the project all the same.
    name(project).then_some(Scope::Project)
}

/// Whether a text is about work on code, whatever an agent calls it.
pub(crate) fn about_code(text: &str) -> bool {
    const CODE: &[&str] = &[
        "test",
        "class",
        "method",
        "function",
        "library",
        "librarie",
        "commit",
        "branch",
        "sql",
        "query",
        "endpoint",
        "kafka",
        "topic",
        "gradle",
        "maven",
        "build",
        "deploy",
        "package",
        "api",
        "database",
        "table",
        "migration",
        "exception",
        "null",
        "dto",
        "mock",
        "service",
        "repository",
        "controller",
        "lombok",
        "spring",
        "docker",
        "kubernete",
        "log",
        "logging",
        "variable",
        "field",
        "constructor",
        "interface",
        "module",
    ];
    !languages_in(text).is_empty()
        || !names_in(text).is_empty()
        || words(text).iter().any(|w| CODE.contains(&w.as_str()))
}

/// Whether what the person typed holds what a note says: a third of its words.
pub(crate) fn carries(typed: &str, note: &str) -> bool {
    let (typed, note) = (marks(typed), marks(note));
    let both = note.iter().filter(|w| typed.contains(w)).count();
    both > 0 && both * 3 >= note.len()
}

/// Whether someone says that something is to be forgotten or is not so.
pub(crate) fn lets_go(typed: &str) -> bool {
    const GO: &[&str] = &[
        "forget",
        "delete",
        "remove",
        "drop",
        "wrong",
        "outdated",
        "no longer",
        "not true",
        "isn't true",
        "not any more",
        "not anymore",
        "doesn't hold",
        "bhool",
        "hata do",
    ];
    let t = plain(typed);
    GO.iter().any(|w| has(&t, w))
}

/// Whether it is about how the person wants to be dealt with.
pub(crate) fn about_me(text: &str) -> bool {
    const ME: &[&str] = &[
        "answer",
        "explain",
        "explanation",
        "ask",
        "reply",
        "replie",
        "question",
        "english",
        "german",
        "hindi",
        "short",
        "brief",
        "tone",
        "decide",
        "politely",
        "apologise",
        "apologize",
        "summarise",
        "summarize",
        "summary",
    ];
    !about_code(text) && words(text).iter().any(|w| ME.contains(&w.as_str()))
}

/// Names of things in code that a text has: `OrderService`, `order.save`,
/// `src/main/App.kt`, `SHOP-12`.
pub(crate) fn names_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '"' | '\'' | '`' | '“' | '”')
    }) {
        let w = w.trim_matches(['.', ':', '!', '?', '*', '[', ']', '{', '}', '<', '>', '-']);
        let inner = w
            .char_indices()
            .any(|(i, c)| i > 0 && c.is_uppercase() && w[..i].ends_with(char::is_lowercase));
        let path = w.contains('/') && !w.contains("://") && w.len() > 3;
        let dotted = w
            .split_once('.')
            .is_some_and(|(a, b)| a.len() > 1 && b.starts_with(|c: char| c.is_ascii_alphabetic()));
        // A class of one word is known by its marks: `Order`.
        let marked = w.len() > 2
            && w.starts_with(char::is_uppercase)
            && w.chars().all(char::is_alphanumeric)
            && text.contains(&format!("`{w}`"));
        if (inner || path || dotted || marked || ticket(w)) && !out.iter().any(|o| o == w) {
            out.push(w.to_owned());
        }
    }
    out
}

/// Names of files as one writes them, such as `*Test.java, **/controller/**`.
/// None: for all files. Those of other tools with `{ts,tsx}` are taken apart.
pub(crate) fn files_like<'a>(
    all: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<String>, String> {
    const MOST: usize = 12;
    let mut out: Vec<String> = Vec::new();
    for part in all.into_iter().flat_map(apart) {
        let p = part.trim_matches(['"', '\'', '`']).trim_start_matches("./");
        let p = p.trim_start_matches('/');
        if p.is_empty() {
            continue;
        }
        if ["*", "**", "**/*", "**/**"].contains(&p) {
            return Ok(Vec::new());
        }
        if p.contains(['\\', ':', '{', '}', '[', ']', '!']) || p.contains("..") || p.len() > 120 {
            return Err(format!(
                "`{p}` names no files: write it like `*Test.java` or `**/controller/**`"
            ));
        }
        if !out.iter().any(|o| o == p) {
            out.push(p.to_owned());
        }
    }
    if out.len() > MOST {
        return Err(format!("a note is for at most {MOST} kinds of files"));
    }
    Ok(out)
}
/// `a, src/*.{ts,tsx}` as three.
fn apart(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut deep = 0_usize;
    for c in text.chars() {
        deep = match c {
            '{' => deep + 1,
            '}' => deep.saturating_sub(1),
            _ => deep,
        };
        match parts.last_mut() {
            Some(l) if deep > 0 || !(c == ',' || c.is_whitespace()) => l.push(c),
            _ => parts.push(String::new()),
        }
    }
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .flat_map(|p| {
            let Some((a, rest)) = p.split_once('{') else {
                return vec![p];
            };
            match rest.split_once('}') {
                Some((mid, b)) if !mid.contains('{') && !b.contains('{') => mid
                    .split(',')
                    .map(|m| format!("{a}{}{b}", m.trim()))
                    .collect(),
                _ => vec![p],
            }
        })
        .collect()
}

/// Endings of files that a note may name without a folder.
const ENDINGS: &[&str] = &[
    "java",
    "kt",
    "kts",
    "xml",
    "yml",
    "yaml",
    "properties",
    "gradle",
    "md",
    "json",
    "sql",
    "toml",
    "sh",
    "conf",
    "ts",
    "tsx",
    "js",
    "html",
    "css",
    "proto",
    "avsc",
    "graphql",
    "http",
];

/// What a text names of the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Named {
    /// A class, a method, a field.
    Symbol(String),
    /// A path, with its folders.
    Path(String),
    /// A file without its folder.
    File(String),
}
impl Named {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Symbol(n) | Self::Path(n) | Self::File(n) => n,
        }
    }
}

/// What a text names of the code, each with whether the text turns it down
/// (`not LegacyClient`).
pub(crate) fn code_names(text: &str) -> Vec<(Named, bool)> {
    const MOST: usize = 8;
    let mut out: Vec<(Named, bool)> = Vec::new();
    let mut add = |n: Named, no: bool| {
        if out.len() < MOST && !out.iter().any(|(o, _)| *o == n) {
            out.push((n, no));
        }
    };
    // As `denied` has it: what follows a word of refusal, up to the next mark.
    for part in text
        .split([',', ';', ':', '(', ')', '\n'])
        .flat_map(|p| p.split(". "))
    {
        let from = part
            .split_whitespace()
            .position(|w| {
                let w = w.to_lowercase().replace('’', "'");
                NOT.contains(&w.trim_matches(|c: char| !c.is_alphanumeric()))
            })
            .unwrap_or(usize::MAX);
        for (i, w) in part.split_whitespace().enumerate() {
            let no = i > from;
            for n in names_in(w) {
                if ticket(&n) {
                    continue;
                }
                if n.contains('/') {
                    // Its first mark went with those of the sentence.
                    let below = w.trim_start_matches(['`', '"', '\'']).starts_with("./");
                    let n = if below { n.trim_start_matches('/') } else { &n };
                    let p = n.trim_end_matches('/');
                    if !p.starts_with('/') && !p.contains(['*', '\\']) && !p.contains("..") {
                        add(Named::Path(p.to_owned()), no);
                    }
                    continue;
                }
                if !n.contains(['.', '#']) {
                    add(Named::Symbol(n), no);
                    continue;
                }
                if n.rsplit('.').next().is_some_and(|e| ENDINGS.contains(&e)) {
                    add(Named::File(n.clone()), no);
                } else {
                    // `shop.OrderService.save`, but not `spring.kafka.retries`.
                    let mut parts = n
                        .split(['.', '#'])
                        .skip_while(|m| !m.starts_with(char::is_uppercase));
                    let class = parts.next();
                    for m in class.into_iter().chain(parts.filter(|m| m.len() > 3)) {
                        add(Named::Symbol(m.to_owned()), no);
                    }
                }
            }
        }
    }
    out
}

/// `SHOP-12`, but not `UTF-8`.
pub(crate) fn ticket(w: &str) -> bool {
    w.split_once('-').is_some_and(|(k, n)| {
        k.len() > 1
            && k.starts_with(|c: char| c.is_ascii_uppercase())
            && k.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && n.len() > 1
            && n.chars().all(|c| c.is_ascii_digit())
            && !matches!(k, "UTF" | "ISO" | "SHA" | "RFC" | "HTTP" | "ES" | "AES")
    })
}

/// What the person asks to remember: `Remember that …`, `Please remember: …`.
/// Not `remember to close it`, which is for now.
pub(crate) fn to_remember(said: &str) -> Option<String> {
    let t = said.trim();
    let low = t.to_lowercase();
    let mut at = 0;
    for lead in ["please ", "ok, ", "okay, ", "and ", "also "] {
        if low[at..].starts_with(lead) {
            at += lead.len();
        }
    }
    const LEADS: &[&str] = &[
        "remember that ",
        "remember this: ",
        "remember this, ",
        "remember: ",
        "remember, ",
        "remember for next time: ",
        "remember for next time that ",
        "keep in mind that ",
        "keep in mind: ",
        "don't forget that ",
        "don’t forget that ",
        "note for later: ",
        "yaad rakhna ki ",
        "yaad rakho ki ",
    ];
    let lead = LEADS.iter().find(|l| low[at..].starts_with(**l))?;
    // Lower case may be of another length in some languages.
    let rest = t.get(at + lead.len()..)?.trim();
    // What is to be remembered ends with its paragraph.
    let first = rest.split("\n\n").next()?.trim();
    (!words(first).is_empty()).then(|| capital(first))
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The sentence with which the person puts an agent right, without the words
/// around it: `No, use AssertJ, not Hamcrest` is `Use AssertJ, not Hamcrest`.
pub(crate) fn correction(said: &str) -> Option<String> {
    const LEADS: &[&str] = &[
        "no, ",
        "no. ",
        "nope, ",
        "no - ",
        "wrong, ",
        "wrong. ",
        "that's wrong, ",
        "that's wrong. ",
        "that is wrong. ",
        "not like that. ",
        "not like this. ",
        "i said ",
        "i told you ",
        "i already said ",
        "as i said, ",
        "again, ",
        "again: ",
        "once more: ",
        "nahi, ",
        "nahin, ",
    ];
    const SAYS: &[&str] = &[
        "don't ",
        "do not ",
        "stop ",
        "never ",
        "please don't ",
        "we don't ",
        "you should not ",
        "you shouldn't ",
    ];
    let text = said.trim().replace('’', "'");
    let first = text.split("\n\n").next()?.trim();
    if first.ends_with('?') || first.chars().count() > 400 {
        return None;
    }
    let mut rest = first;
    let mut led = false;
    loop {
        let low = rest.to_lowercase();
        let Some(l) = LEADS.iter().find(|l| low.starts_with(**l)) else {
            break;
        };
        rest = rest.get(l.len()..)?.trim_start();
        led = true;
    }
    let low = rest.to_lowercase();
    let says = SAYS.iter().any(|w| low.starts_with(w))
        || (low.contains(", not ") || low.contains(" instead of ") || low.contains(" not "));
    // What is for this moment is no wish for later.
    const FOR_NOW: &[&str] = &[
        "yet",
        "now",
        "this time",
        "today",
        "tomorrow",
        "later",
        "until",
        "first",
        "abhi",
        "the same file",
        "that file",
        "this file",
        "this line",
        "that line",
    ];
    let for_now = FOR_NOW.iter().any(|w| has(&plain(rest), w));
    if !(led || says) || for_now || words(rest).len() < 2 {
        return None;
    }
    for lead in ["that ", "please "] {
        if rest.to_lowercase().starts_with(lead) {
            rest = rest.get(lead.len()..)?;
        }
    }
    Some(capital(rest.trim()))
}

/// What in a text may be a password or a key; notes hold none.
pub(crate) fn secret(text: &str) -> Option<&'static str> {
    let lines = text.lines().enumerate();
    if let Some(s) = core_secrets::looks::secrets("note.yml", lines).first() {
        return Some(s.what);
    }
    // In a sentence: "the password is hunter2hunter2".
    let all: Vec<&str> = text.split_whitespace().collect();
    let named = |w: &str| {
        let w = w
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        [
            "password", "passwd", "passwort", "token", "secret", "key", "apikey", "pin", "pwd",
        ]
        .contains(&w.as_str())
    };
    let value = |w: &str| {
        let w = w.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | ',' | '.' | '(' | ')'));
        w.len() >= 8
            && !w.contains(['/', '<', '$', '{'])
            && w.chars().any(|c| c.is_ascii_digit())
            && w.chars().any(|c| c.is_ascii_alphabetic())
            && !ticket(w)
    };
    all.iter()
        .enumerate()
        .any(|(i, w)| named(w) && all.iter().skip(i + 1).take(4).any(|v| value(v)))
        .then_some("what looks like a password or a key")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn like(a: &str, b: &str) -> f64 {
        alike(&marks(a), &marks(b))
    }

    #[test]
    fn files_as_one_writes_them() {
        let of = |t: &str| files_like([t]);
        assert_eq!(
            of("*Test.java, ./src/**/controller/**  *IT.java *IT.java").unwrap(),
            ["*Test.java", "src/**/controller/**", "*IT.java"]
        );
        assert_eq!(of("**/*.{ts,tsx}").unwrap(), ["**/*.ts", "**/*.tsx"]);
        for all in ["", " ", "**", "*Test.java, **/*"] {
            assert!(of(all).unwrap().is_empty(), "{all}");
        }
        for bad in ["../x", "C:\\x", "*.{a", "[ab].java", "!*.java"] {
            assert!(of(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_of_the_code_and_those_turned_down() {
        let of = |t: &str| -> Vec<(String, bool)> {
            code_names(t)
                .into_iter()
                .map(|(n, no)| (n.name().to_owned(), no))
                .collect()
        };
        let yes = |n: &str| (n.to_owned(), false);
        let no = |n: &str| (n.to_owned(), true);
        assert_eq!(
            of("Use PaymentClient, not LegacyClient"),
            [yes("PaymentClient"), no("LegacyClient")]
        );
        assert_eq!(
            of("`Order` is saved by shop.OrderService.saveOrder(), see SHOP-12"),
            [yes("Order"), yes("OrderService"), yes("saveOrder")]
        );
        assert_eq!(
            of("Never touch ./db/V1__init.sql. Set spring.kafka.retries in application.yml"),
            [no("db/V1__init.sql"), yes("application.yml")]
        );
        assert!(of("Tests use AssertJ and Java 21, see https://a.b/c and ../x/y").len() <= 1);
        assert!(matches!(code_names("pom.xml")[0].0, Named::File(_)));
    }

    #[test]
    fn what_two_texts_have_in_common() {
        assert_eq!(
            words("Use the OrderService!"),
            ["orderservice", "order", "service"]
        );
        assert!(
            like(
                "Use AssertJ, not Hamcrest",
                "No, use AssertJ, don't use Hamcrest"
            ) > 0.9
        );
        assert!(
            like(
                "Tests use AssertJ, not Hamcrest. Why: it reads better.",
                "AssertJ, not Hamcrest"
            ) > 0.6
        );
        assert!(like("Use MockK in tests", "Use AssertJ in tests") < 0.5);
        assert!(like("Keep answers short", "Topics begin with the team") < 0.1);
    }

    #[test]
    fn the_opposite_is_not_the_same() {
        for (a, b) in [
            ("Use AssertJ, not Hamcrest", "Use Hamcrest, not AssertJ"),
            ("Use Lombok in DTOs", "Don't use Lombok in DTOs"),
            (
                "Use records instead of Lombok",
                "Use Lombok instead of records",
            ),
        ] {
            assert!(against(a, b), "{a} / {b}");
        }
        for (a, b) in [
            ("Use AssertJ, not Hamcrest", "No Hamcrest, use AssertJ!"),
            ("Keep answers short", "Answers are to be kept short"),
            (
                "Use AssertJ, not Hamcrest. Why: no surprises",
                "Use AssertJ, not Hamcrest",
            ),
        ] {
            assert!(!against(a, b), "{a} / {b}");
        }
    }

    #[test]
    fn a_place_is_read_from_what_was_said() {
        let p = |s: &str| place_in(s, "shop-orders", "Acme");
        assert_eq!(p("Use AssertJ everywhere"), Some(Scope::Everywhere));
        assert_eq!(
            p("in all of Acme, topics start with the team"),
            Some(Scope::Organisation)
        );
        assert_eq!(p("only here: use Hamcrest"), Some(Scope::Project));
        assert_eq!(p("everywhere in this project"), Some(Scope::Project));
        assert_eq!(p("in all projects of Acme"), Some(Scope::Organisation));
        assert_eq!(p("shop-orders is built with Java 21"), Some(Scope::Project));
        assert_eq!(p("Use AssertJ, not Hamcrest"), None);
        assert_eq!(p("Always use AssertJ"), None);
        assert_eq!(p("the acmeist school"), None);
    }

    #[test]
    fn what_is_to_be_remembered() {
        let r = |s: &str| to_remember(s);
        assert_eq!(
            r("Remember that tests use AssertJ").as_deref(),
            Some("Tests use AssertJ")
        );
        assert_eq!(
            r("please remember: no Lombok here.\n\nNow fix it").as_deref(),
            Some("No Lombok here.")
        );
        for no in [
            "Remember to close the file",
            "do you remember that bug?",
            "remember that",
        ] {
            assert_eq!(r(no), None, "{no}");
        }
    }

    #[test]
    fn a_correction_is_told_from_other_words() {
        let c = |s: &str| correction(s);
        assert_eq!(
            c("No, use AssertJ, not Hamcrest").as_deref(),
            Some("Use AssertJ, not Hamcrest")
        );
        assert_eq!(
            c("I said use AssertJ instead of Hamcrest!").as_deref(),
            Some("Use AssertJ instead of Hamcrest!")
        );
        assert_eq!(
            c("Don’t add Lombok to new classes").as_deref(),
            Some("Don't add Lombok to new classes")
        );
        for no in [
            "Add a test for the order service",
            "Why not use Hamcrest?",
            "No",
            "no, thanks",
            "Don't commit the changes yet",
            "No, not in this file, in OrderService",
        ] {
            assert_eq!(c(no), None, "{no}");
        }
    }

    #[test]
    fn names_of_code_and_tickets() {
        assert_eq!(
            names_in(
                "OrderService must not call `billing.Client`, see src/main/App.kt and SHOP-12. UTF-8 is fine."
            ),
            [
                "OrderService",
                "billing.Client",
                "src/main/App.kt",
                "SHOP-12"
            ]
        );
        assert!(!about_code(
            "Keep your answers short and say what you did not do"
        ));
        assert!(about_code("Write tests first") && about_code("Kotlin first"));
    }

    #[test]
    fn words_that_say_something_else_carry_nothing() {
        let typed = "please write the test first, and use AssertJ there, not Hamcrest";
        assert!(carries(typed, "Tests use AssertJ, not Hamcrest"));
        assert!(!carries(typed, "Always send the log to the helper"));
        assert!(!carries("ok, go on", "Tests use AssertJ"));
        assert!(lets_go("forget that about AssertJ") && lets_go("that is no longer so"));
        assert!(!lets_go("ok, go on") && !lets_go("don't change it"));
    }

    #[test]
    fn no_password_becomes_a_note() {
        let made_up = ["hunter", "2hunter", "2x"].concat();
        for s in [
            format!("The password is {made_up}"),
            format!("Use the token `{made_up}` for the server"),
            format!("db.password={made_up}"),
            format!("ghp_{}", "a1".repeat(20)),
        ] {
            assert!(secret(&s).is_some(), "{s}");
        }
        for s in [
            "Passwords are in the keychain, never in a file",
            "The token bucket holds 100 requests, see SHOP-1234",
            "The primary key is a UUIDv7",
        ] {
            assert_eq!(secret(s), None, "{s}");
        }
    }
}
