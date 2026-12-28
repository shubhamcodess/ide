//! From what was heard to what was meant: without "um", with the correction
//! in place of the slip, and with code written as code. All by rule, on this
//! computer; what a rule is not sure of stays as it was said.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::names::{Found, Names};

/// Words of our work the recogniser should expect; also how they are written.
pub const TERMS: &[&str] = &[
    "API",
    "AWS",
    "Avro",
    "Bitbucket",
    "CI",
    "CLI",
    "CORS",
    "CPU",
    "CRUD",
    "CSS",
    "CSV",
    "Docker",
    "Docker Compose",
    "DTO",
    "Dockerfile",
    "Elasticsearch",
    "Flyway",
    "GitHub",
    "GitLab",
    "Gradle",
    "Grafana",
    "GraphQL",
    "gRPC",
    "Helm",
    "Hibernate",
    "HTML",
    "HTTP",
    "HTTPS",
    "IDE",
    "Jackson",
    "Java",
    "JavaScript",
    "JDBC",
    "JDK",
    "Jenkins",
    "Jira",
    "JPA",
    "JSON",
    "JUnit",
    "JVM",
    "JWT",
    "Kafka",
    "Kotlin",
    "Kubernetes",
    "Linux",
    "Liquibase",
    "Lombok",
    "Maven",
    "Micronaut",
    "Mockito",
    "MongoDB",
    "MySQL",
    "OAuth",
    "OpenAPI",
    "Postgres",
    "PostgreSQL",
    "Prometheus",
    "Quarkus",
    "RabbitMQ",
    "README",
    "Redis",
    "REST",
    "SDK",
    "SQL",
    "Spring Boot",
    "SQLite",
    "SSH",
    "SSL",
    "Swagger",
    "Terraform",
    "Testcontainers",
    "TLS",
    "TypeScript",
    "UI",
    "URL",
    "UUID",
    "XML",
    "YAML",
    "kubectl",
    "coroutine",
    "coroutines",
    "enum",
    "endpoint",
    "null pointer exception",
    "refactor",
    "repository",
    "webhook",
];
/// Not told as a word to write so: in a sentence they mean something else.
const PLAIN: &[&str] = &["REST", "CI", "IDE", "enum"];

/// What the recogniser makes of words it hardly knows.
const MISHEARD: &[(&str, &str)] = &[
    (
        r"\b(?:co|core|coral|quo)[- ]?(?:routine|routin)(s?)\b",
        "coroutine$1",
    ),
    (
        r"\b(?:cube|kube|cub|cu)[- ]?(?:control|ctl|cuttle|c t l|be?ctal|ctal)\b",
        "kubectl",
    ),
    (
        r"\bpost[- ]?(?:gres|gress|gray|grace|graze|guz|gus|gas)\b",
        "Postgres",
    ),
    (
        r"\b(?:jason|j son|jay son) (file|body|object|response|array|string|payload)\b",
        "JSON $1",
    ),
    (r"\bj unit\b", "JUnit"),
    (r"\bslash (?:ap|a pi|a pie|a piece|a p i)\b", "slash api"),
    (r"\bcrash loop back ?off\b", "CrashLoopBackOff"),
    (r"\b(?:renane|re name|renain|renam)\b", "rename"),
    (r"\bspringboot\b", "Spring Boot"),
    (r"\bgit hub\b", "GitHub"),
    (r"\bgit lab\b", "GitLab"),
    (r"\bend point(s?)\b", "endpoint$1"),
    (r"\bweb hook(s?)\b", "webhook$1"),
    (r"\bread me file\b", "README file"),
    (r"\b(?:pom|palm|poem|pomme)[. ](?:dot )?xml\b", "pom.xml"),
    (
        r"\brest (end ?points?|api|controllers?|calls?|clients?|services?)\b",
        "REST $1",
    ),
];

const ENDINGS: &str = "java|kt|kts|xml|yaml|yml|json|properties|gradle|md|sql|py|ts|tsx|js|jsx|css|html|sh|toml|txt|proto|csv|go|rs|env|log";

fn re(text: &str) -> Regex {
    // All patterns are fixed and tried by the tests.
    Regex::new(&format!("(?i){text}")).unwrap_or_else(|_| {
        tracing::error!(pattern = text, "not a pattern");
        NEVER.clone()
    })
}
#[allow(clippy::expect_used)]
static NEVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\s\S]").expect("a fixed pattern"));
static FILLER: LazyLock<Regex> =
    LazyLock::new(|| re(r"(^|[\s,])(?:u+m+|u+h+|u+h?m+|e+rm+|h+m{2,}|mhm)\b[,.]?"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));
static BEFORE_MARK: LazyLock<Regex> = LazyLock::new(|| re(r"\s+([,.;:?!])"));
static COMMAS: LazyLock<Regex> = LazyLock::new(|| re(r",(?:\s*,)+"));
static DOT: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"\s*(?:\bdot\s+|\s\.)({ENDINGS})\b")));
static SLASHED: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?:\b(?:endpoint|path|url|route|under|at|get|post|put|delete|patch)\s+)?(?:\bslash\s+(?:\{?[a-z0-9_-]+\}?)[,]?\s*){2,}|\b(?:endpoint|path|url|route|under|at|get|post|put|delete|patch)\s+slash\s+[a-z0-9_-]+",
    )
});
static SLASH: LazyLock<Regex> = LazyLock::new(|| re(r"\s*\bslash\s+"));
static LINES: LazyLock<Regex> = LazyLock::new(|| {
    re(r"\b(lines?)\s+(?:number\s+|numbers\s+|from\s+)?((?:[a-z]+|\d+)(?:[ -](?:[a-z]+|\d+))*)")
});
static NEW_LINE: LazyLock<Regex> =
    LazyLock::new(|| re(r"[,.]?\s*\b(?:new line|new paragraph)\b[,.]?\s*"));
static RANGE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\blines?\s+(\d+)(?:\s*(?:to|-|–|through|till|until|and)\s*(\d+))?"));
static WRITTEN: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let terms = TERMS
        .iter()
        .filter(|t| !PLAIN.contains(t))
        .map(|t| (re(&format!(r"\b{}\b", regex::escape(t))), *t));
    MISHEARD
        .iter()
        .map(|(from, to)| (re(from), *to))
        .chain(terms)
        .collect()
});

/// What is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ways {
    /// Without "um", and corrected where one corrected oneself.
    pub tidy: bool,
    /// The words of our work, for English.
    pub code: bool,
}

/// A text with the files and lines named in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meant {
    pub text: String,
    pub files: Vec<Found>,
    /// Lines named without a file: of the one that is open.
    pub lines: Option<(u32, u32)>,
}

/// The text one meant. `last`: nothing follows any more, so that names that
/// are only nearly right are looked for too.
#[must_use]
pub fn meant(raw: &str, names: &Names, ways: Ways, last: bool) -> Meant {
    let mut t = raw.to_owned();
    if ways.tidy {
        t = plain(&t);
        t = corrected(&t);
    }
    if !ways.code {
        return Meant {
            text: capital(&spaced(&t)),
            ..Meant::default()
        };
    }
    t = written(&t);
    let (t, mut files) = names.put(&t, last);
    let t = capital(&spaced(&t));
    let mut lines = None;
    for m in RANGE.captures_iter(&t) {
        let n = |i: usize| m.get(i).and_then(|x| x.as_str().parse::<u32>().ok());
        let Some(a) = n(1) else { continue };
        let b = n(2).unwrap_or(a);
        let range = Some((a.min(b), a.max(b)));
        let at = m.get(0).map_or(0, |x| x.start());
        // The file named last before it, else the next one after it.
        let nth = files
            .iter()
            .rposition(|f| t.find(&f.said).is_some_and(|p| p < at))
            .or_else(|| files.iter().position(|f| f.lines.is_none()));
        match nth.and_then(|i| files.get_mut(i)) {
            Some(f) if f.lines.is_none() => f.lines = range,
            Some(_) => {}
            None => lines = lines.or(range),
        }
    }
    Meant {
        text: t,
        files,
        lines,
    }
}

/// Without the sounds one makes while thinking, and no word twice by a slip.
fn plain(t: &str) -> String {
    let mut t = t.to_owned();
    // Two beside each other share the space between them.
    for _ in 0..2 {
        t = FILLER.replace_all(&t, "$1 ").into_owned();
    }
    let t = spaced(&COMMAS.replace_all(&t, ","));
    let t = t.trim_start_matches([',', '.', ' ']);
    let mut out: Vec<&str> = Vec::new();
    for w in t.split(' ') {
        let again = out.last().is_some_and(|l| {
            key(l) == key(w)
                && !l.ends_with([',', '.', '?', '!'])
                && matches!(
                    key(w).as_str(),
                    "the"
                        | "a"
                        | "an"
                        | "i"
                        | "to"
                        | "in"
                        | "of"
                        | "and"
                        | "is"
                        | "it"
                        | "for"
                        | "we"
                        | "you"
                        | "on"
                        | "with"
                        | "my"
                )
        });
        if again {
            out.pop();
        }
        out.push(w);
    }
    out.join(" ")
}

fn key(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_alphanumeric() || *c == '\'')
        .flat_map(char::to_lowercase)
        .collect()
}
fn ends(w: &str) -> bool {
    w.ends_with([',', '.', ';', '?', '!', '\u{2026}', '-', '\u{2014}'])
}

/// How many words from `at` say "that was wrong", and whether all of the
/// sentence before was.
fn marker(words: &[&str], at: usize) -> Option<(usize, bool)> {
    const WAYS: &[&[&str]] = &[
        &["no", "wait"],
        &["wait", "no"],
        &["no", "no"],
        &["no", "sorry"],
        &["sorry", "no"],
        &["no", "actually"],
        &["actually", "no"],
        &["no", "i", "mean"],
        &["no", "i", "meant"],
        &["no", "make", "it"],
        &["no", "make", "that"],
        &["or", "rather"],
        &["scratch", "that"],
        &["strike", "that"],
    ];
    /// Only after a pause, as they are words like others too.
    const PAUSED: &[&[&str]] = &[
        &["i", "mean"],
        &["i", "meant"],
        &["sorry"],
        &["correction"],
        &["wait"],
        &["rather"],
    ];
    let is = |way: &[&str], from: usize| {
        way.iter()
            .enumerate()
            .all(|(i, w)| words.get(from + i).is_some_and(|x| key(x) == *w))
    };
    let mut n = usize::from(
        words
            .get(at)
            .is_some_and(|w| matches!(key(w).as_str(), "oh" | "ah")),
    );
    let paused = at > 0 && words.get(at - 1).is_some_and(|w| ends(w));
    let first = WAYS
        .iter()
        .find(|w| is(w, at + n))
        .or_else(|| PAUSED.iter().find(|w| paused && is(w, at + n)))?;
    let all = matches!(first.first(), Some(&"scratch" | &"strike"));
    n += first.len();
    // "oh no, no, no, wait, sorry"
    while words.get(at + n).is_some_and(|w| {
        matches!(
            key(w).as_str(),
            "no" | "wait" | "sorry" | "actually" | "oh" | "rather"
        )
    }) || is(&["i", "mean"], at + n)
        || is(&["make", "it"], at + n)
        || is(&["make", "that"], at + n)
    {
        n += if is(&["i", "mean"], at + n)
            || is(&["make", "it"], at + n)
            || is(&["make", "that"], at + n)
        {
            2
        } else {
            1
        };
    }
    Some((n, all))
}

/// Puts what one corrected oneself to in the place of the slip.
fn corrected(t: &str) -> String {
    let mut words: Vec<&str> = t.split(' ').filter(|w| !w.is_empty()).collect();
    let mut at = 1;
    while at < words.len() {
        let Some((n, all)) = marker(&words, at) else {
            at += 1;
            continue;
        };
        let after = words.get(at + n..).unwrap_or_default();
        if all {
            // The sentence that ends here goes.
            let from = words
                .get(..at.saturating_sub(1))
                .unwrap_or_default()
                .iter()
                .rposition(|w| w.ends_with(['.', '?', '!']))
                .map_or(0, |i| i + 1);
            words.drain(from..at + n);
            at = from.max(1);
            continue;
        }
        // The words up to the next pause are the correction.
        let len = after
            .iter()
            .position(|w| ends(w))
            .map_or(after.len(), |i| i + 1)
            .min(8);
        let new = after.get(..len).unwrap_or_default();
        let Some(from) = slip(words.get(..at).unwrap_or_default(), new) else {
            at += n;
            continue;
        };
        words.drain(from..at + n);
        at = from + 1;
    }
    words.join(" ")
}

/// Where the slip begins that `new` takes the place of; none when unsure.
fn slip(before: &[&str], new: &[&str]) -> Option<usize> {
    let first = key(new.first()?);
    let near = before.len().saturating_sub(8);
    let number = |w: &str| {
        let k = key(w);
        !k.is_empty() && (k.chars().all(|c| c.is_ascii_digit()) || number_of(&k).is_some())
    };
    // "the payments topic, no wait, the refunds topic"
    if let Some(i) = before.get(near..)?.iter().rposition(|w| key(w) == first) {
        return Some(near + i);
    }
    let last = before.last()?;
    // "the payments topic, no wait, refunds topic"
    if new.len() > 1 && new.last().is_some_and(|w| key(w) == key(last)) {
        return before.len().checked_sub(new.len());
    }
    // "to 20, no, 26"; "use Redis, no wait, Kafka"
    (new.len() == 1 && number(last) == number(new.first()?)).then(|| before.len() - 1)
}

/// Code as it is written: endings, paths, lines, and the terms of our work.
fn written(t: &str) -> String {
    let mut t = NEW_LINE.replace_all(t, "\n").into_owned();
    for (from, to) in WRITTEN.iter() {
        if !from.is_match(&t) {
            continue;
        }
        let new = from.replace_all(&t, |c: &Captures<'_>| {
            let whole = c.get(0).map_or("", |m| m.as_str());
            let at = c.get(0).map_or(0, |m| m.start());
            // `pom.xml` and `kafka-topics` are names already.
            if t.get(..at)
                .is_some_and(|b| b.ends_with(['.', '/', '-', '_']))
            {
                return whole.to_owned();
            }
            let mut out = String::new();
            c.expand(to, &mut out);
            out
        });
        t = new.into_owned();
    }
    let t = DOT.replace_all(&t, |c: &Captures<'_>| {
        format!(".{}", c.get(1).map_or("", |m| m.as_str()).to_lowercase())
    });
    let t = SLASHED.replace_all(&t, |c: &Captures<'_>| {
        let said = c.get(0).map_or("", |m| m.as_str());
        let at = said.to_lowercase().find("slash").unwrap_or(0);
        let (word, path) = said.split_at(at);
        let space = if path.ends_with(char::is_whitespace) {
            " "
        } else {
            ""
        };
        let path = SLASH.replace_all(path, "/").replace([',', ' '], "");
        format!("{word}{}{space}", path.to_lowercase())
    });
    LINES
        .replace_all(&t, |c: &Captures<'_>| {
            let word = c.get(1).map_or("", |m| m.as_str());
            let whole = c.get(0).map_or("", |m| m.as_str());
            let (nums, rest) = numbers(c.get(2).map_or("", |m| m.as_str()));
            if nums.is_empty() {
                whole.to_owned()
            } else {
                format!("{word} {nums}{rest}")
            }
        })
        .into_owned()
}

/// A number said in words, up to 99.
fn number_of(w: &str) -> Option<u32> {
    const ONES: &[&str] = &[
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: &[&str] = &[
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let at = |l: &[&str]| l.iter().position(|x| *x == w);
    at(ONES)
        .or_else(|| at(TENS).map(|i| (i + 2) * 10))
        .and_then(|n| u32::try_from(n).ok())
}

/// "twelve to twenty six in the file" → "12 to 26", " in the file".
fn numbers(said: &str) -> (String, String) {
    let words: Vec<&str> = said.split(' ').flat_map(|w| w.split('-')).collect();
    let (mut out, mut i, mut used) = (Vec::<String>::new(), 0, 0);
    while let Some(w) = words.get(i) {
        let k = w.to_lowercase();
        if let Ok(n) = k.parse::<u32>() {
            out.push(n.to_string());
            i += 1;
            used = i;
        } else if let Some(mut n) = number_of(&k) {
            i += 1;
            while let Some(w) = words.get(i).map(|w| w.to_lowercase()) {
                if w == "hundred" {
                    n *= 100;
                } else if w == "and"
                    && n >= 100
                    && words
                        .get(i + 1)
                        .is_some_and(|x| number_of(&x.to_lowercase()).is_some())
                {
                } else if let Some(m) = number_of(&w).filter(|m| {
                    (n >= 100 && n.is_multiple_of(100))
                        || (*m < 10 && n >= 20 && n.is_multiple_of(10))
                }) {
                    n += m;
                } else {
                    break;
                }
                i += 1;
            }
            out.push(n.to_string());
            used = i;
        } else if !out.is_empty()
            && matches!(k.as_str(), "to" | "through" | "till" | "until" | "and")
        {
            out.push(k);
            i += 1;
        } else {
            break;
        }
    }
    while out.last().is_some_and(|w| w.parse::<u32>().is_err()) {
        out.pop();
    }
    let rest = words.get(used..).unwrap_or_default().join(" ");
    (
        out.join(" "),
        if rest.is_empty() {
            rest
        } else {
            format!(" {rest}")
        },
    )
}

fn spaced(t: &str) -> String {
    t.split('\n')
        .map(|l| {
            let l = SPACES.replace_all(l.trim(), " ");
            BEFORE_MARK
                .replace_all(&l, |c: &Captures<'_>| {
                    // " .env" keeps its space, " ." does not.
                    c.get(1).map_or("", |m| m.as_str()).to_owned()
                })
                .into_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A sentence begins with a capital; a name keeps its own.
fn capital(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut begin = true;
    let mut dot = false;
    for (i, c) in t.char_indices() {
        if begin && c.is_alphabetic() {
            let word = t
                .get(i..)
                .and_then(|r| r.split([' ', '\n']).next())
                .unwrap_or("");
            let named = word.chars().skip(1).any(char::is_uppercase)
                || word.contains(['.', '/', '_']) && !word.ends_with('.');
            if named || word.starts_with("kubectl") {
                out.push(c);
            } else {
                out.extend(c.to_uppercase());
            }
            begin = false;
            dot = false;
            continue;
        }
        if c == '\n' || (dot && c == ' ') {
            begin = true;
        } else if !c.is_whitespace() {
            begin = false;
        }
        dot = matches!(c, '.' | '?' | '!');
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(raw: &str) -> String {
        meant(
            raw,
            &Names::default(),
            Ways {
                tidy: true,
                code: true,
            },
            true,
        )
        .text
    }

    #[test]
    fn every_pattern_is_one() {
        for r in [
            &FILLER,
            &SPACES,
            &BEFORE_MARK,
            &COMMAS,
            &DOT,
            &SLASHED,
            &SLASH,
            &LINES,
            &NEW_LINE,
            &RANGE,
        ] {
            assert_ne!(r.as_str(), NEVER.as_str());
        }
        assert!(WRITTEN.iter().all(|(r, _)| r.as_str() != NEVER.as_str()));
    }

    #[test]
    fn thinking_aloud_goes() {
        assert_eq!(
            say("Um, so I want you to, uh, refactor the the invoice repository."),
            "So I want you to, refactor the invoice repository."
        );
        assert_eq!(say("uh um run the tests"), "Run the tests");
        assert_eq!(say("the human error"), "The human error");
        assert_eq!(
            say("I had had it, and that that works"),
            "I had had it, and that that works"
        );
    }

    #[test]
    fn a_correction_takes_the_place_of_the_slip() {
        for (raw, want) in [
            (
                "Add a Kafka consumer for the payments topic. No wait, the refunds topic. And use Spring Boot.",
                "Add a Kafka consumer for the refunds topic. And use Spring Boot.",
            ),
            (
                "Add it to the payments topic, oh no, no, wait, the refunds topic, and use Spring Boot",
                "Add it to the refunds topic, and use Spring Boot",
            ),
            (
                "Look at lines 12 to 20, no, wait, 26.",
                "Look at lines 12 to 26.",
            ),
            (
                "Use Redis, no wait, Kafka for this.",
                "Use Redis, no wait, Kafka for this.",
            ),
            ("Use Redis, no wait, Kafka.", "Use Kafka."),
            (
                "Set it to five, sorry, seven, and go on",
                "Set it to seven, and go on",
            ),
            (
                "In the payments module, I mean refunds module.",
                "In the refunds module.",
            ),
            (
                "Delete the file. Scratch that. Rename the file.",
                "Rename the file.",
            ),
            (
                "Set the timeout to 30, no make it 60.",
                "Set the timeout to 60.",
            ),
        ] {
            assert_eq!(say(raw), want, "{raw}");
        }
    }

    #[test]
    fn what_only_looks_like_a_correction_stays() {
        for t in [
            "There is no wait time here.",
            "I mean the other one.",
            "Say sorry to the user when it fails.",
            "Wait for the lock, then go on.",
            "Is it slow, or rather, does it hang?",
            "Add a wait before the retry.",
        ] {
            assert_eq!(say(t), t);
        }
        // Still speaking: nothing to put there yet.
        assert_eq!(
            say("the payments topic, no wait,"),
            "The payments topic, no wait,"
        );
    }

    #[test]
    fn code_is_written_as_code() {
        for (raw, want) in [
            (
                "Create a REST endpoint slash api slash orders that returns json",
                "Create a REST endpoint /api/orders that returns JSON",
            ),
            (
                "in the palm dot xml bump lombok",
                "In the pom.xml bump Lombok",
            ),
            ("open application dot yaml", "Open application.yaml"),
            (
                "lines twelve to twenty six in the file",
                "Lines 12 to 26 in the file",
            ),
            ("line one hundred and five of it", "Line 105 of it"),
            ("the lines from 1 to 6", "The lines 1 to 6"),
            ("lines of code", "Lines of code"),
            ("use core routines in kotlin", "Use coroutines in Kotlin"),
            ("look at the cube control logs", "Look at the kubectl logs"),
            ("look at the cubectal logs", "Look at the kubectl logs"),
            ("endpoint slash ap slash orders", "Endpoint /api/orders"),
            (
                "fix the post gas connection pool",
                "Fix the Postgres connection pool",
            ),
            (
                "add a rest controller and take the rest of it",
                "Add a REST controller and take the rest of it",
            ),
            ("yes or no slash maybe", "Yes or no slash maybe"),
            (
                "first point new line second point",
                "First point\nSecond point",
            ),
        ] {
            assert_eq!(say(raw), want, "{raw}");
        }
    }

    #[test]
    fn lines_without_a_file_are_told() {
        let ways = Ways {
            tidy: true,
            code: true,
        };
        let m = meant(
            "Explain method lines from 1 to 6",
            &Names::default(),
            ways,
            true,
        );
        assert_eq!(
            (m.text.as_str(), m.lines),
            ("Explain method lines 1 to 6", Some((1, 6)))
        );
    }
}
