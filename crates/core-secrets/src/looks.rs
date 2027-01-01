//! Secrets by their look: a key or a password in a text that should have none.
//! Used for files that agents change and for notes that are kept. What is found
//! is named, never repeated.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

/// Something in a line that should not be in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its number, as it was given.
    pub line: usize,
    /// What it is, in words that do not repeat it.
    pub what: &'static str,
    /// It is one by its look, in place of by the name beside it.
    pub sure: bool,
}

/// By their look. Every pattern is a constant that the tests build too.
static LOOKS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"-----BEGIN [A-Z ]*PRIVATE KEY", "a private key"),
        (r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", "an access key of AWS"),
        (
            r"\b(?:gh[opsur]_[A-Za-z0-9]{36,}|github_pat_\w{50,})",
            "a token of GitHub",
        ),
        (r"\bglpat-[\w-]{20,}", "a token of GitLab"),
        (r"\bxox[abprs]-[\w-]{10,}", "a token of Slack"),
        (
            r"\bsk-(?:(?:ant|proj|svcacct)-[\w-]{20,}|[A-Za-z0-9]{32,})",
            "a key of an AI service",
        ),
        (r"\bAIza[\w-]{35}", "a key of Google"),
        (r"\b[rs]k_live_[A-Za-z0-9]{16,}", "a key of Stripe"),
    ]
    .into_iter()
    .filter_map(|(p, what)| Regex::new(p).ok().map(|r| (r, what)))
    .collect()
});
/// By the name beside them; the value is the last group that is there.
static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r#"(?i)[\w.-]*(?:password|passwd|pwd|secret|api[_-]?key|access[_-]?key|secret[_-]?key|(?:auth|access|api)[_-]?token)["']?\s*[:=]\s*(?:"([^"]*)"|'([^']*)')"#,
        r#"(?i)^\s*-?\s*(?:export\s+)?["']?[\w.-]*(?:password|passwd|pwd|secret|api[_-]?key|access[_-]?key|secret[_-]?key|(?:auth|access|api)[_-]?token)["']?\s*[:=]\s*([^\s"'#]+)\s*(?:#.*)?$"#,
        r"(?i)<(?:password|passphrase|secret)>\s*([^<\s]+)\s*</",
        r#"://[^\s/:@"']+:([^\s/@"']+)@"#,
    ]
    .into_iter()
    .filter_map(|p| Regex::new(p).ok())
    .collect()
});

/// Whether a value is written in full, in place of a name for it or a sample.
fn real(value: &str) -> bool {
    let low = value.to_lowercase();
    let stands_for = [
        "${",
        "{{",
        "$(",
        "<",
        "{cipher}",
        "enc(",
        "vault:",
        "classpath:",
        "arn:",
    ];
    let sample = [
        "example",
        "change",
        "placeholder",
        "dummy",
        "sample",
        "your",
        "xxx",
        "***",
        "...",
        "todo",
        "redacted",
        "hidden",
    ];
    value.len() >= 8
        && !value.contains(char::is_whitespace)
        && !value.starts_with(['$', '%', '@', '/'])
        && value.contains(|c: char| c.is_ascii_digit())
        && value.contains(|c: char| c.is_ascii_alphabetic())
        && !stands_for.iter().any(|s| low.contains(s))
        && !sample.iter().any(|s| low.contains(s))
}

fn has_ending(path: &str, of: &[&str]) -> bool {
    let end = Path::new(path).extension().and_then(|e| e.to_str());
    end.is_some_and(|e| of.iter().any(|o| e.eq_ignore_ascii_case(o)))
}

/// The secrets in these numbered lines of a file. What a test makes up is none.
pub fn secrets<'a>(path: &str, lines: impl IntoIterator<Item = (usize, &'a str)>) -> Vec<Found> {
    let low = path.to_lowercase().replace('\\', "/");
    let of_test = ["test/", "tests/", "testing/", "fixtures/", "e2e/"]
        .iter()
        .any(|d| low.starts_with(d) || low.contains(&format!("/{d}")));
    // Without quotes it is a value only where nothing else could stand.
    let plain = has_ending(
        path,
        &[
            "yml",
            "yaml",
            "properties",
            "env",
            "conf",
            "ini",
            "toml",
            "sh",
        ],
    ) || low
        .rsplit('/')
        .next()
        .is_some_and(|n| n.starts_with(".env"));
    let mut out = Vec::new();
    for (line, text) in lines {
        // Made by a machine, or no text at all.
        if text.len() > 4_000 {
            continue;
        }
        if let Some((_, what)) = LOOKS.iter().find(|(r, _)| {
            r.find(text)
                .is_some_and(|m| !m.as_str().contains("EXAMPLE"))
        }) {
            out.push(Found {
                line,
                what,
                sure: true,
            });
            continue;
        }
        let named = !of_test
            && NAMED.iter().enumerate().any(|(i, r)| {
                (i != 1 || plain)
                    && r.captures_iter(text).any(|c| {
                        let value = c.iter().skip(1).flatten().last();
                        value.is_some_and(|v| real(v.as_str()))
                    })
            });
        if named {
            out.push(Found {
                line,
                what: "what looks like a password or a key",
                sure: false,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_secret_is_told_from_a_name_for_one() {
        let one = |path: &str, text: &str| secrets(path, [(7, text)]).first().cloned();
        // Made up here, so that no file of ours holds what looks like one.
        let token = format!("ghp_{}", "a1".repeat(20));
        let sure = one("src/test/A.kt", &format!("val t = \"{token}\"")).unwrap();
        assert!(sure.sure && sure.line == 7);
        let made_up = ["not", "4real", "word"].concat();
        for (path, text) in [
            ("A.java", format!("String password = \"{made_up}\";")),
            ("A.kt", format!("val apiKey = \"{made_up}\"")),
            ("application.yml", format!("  password: {made_up}")),
            ("application.properties", format!("db.password={made_up}")),
            (
                "application.yml",
                format!("url: postgres://me:{made_up}@db/x"),
            ),
            ("settings.xml", format!("<password>{made_up}</password>")),
        ] {
            assert!(one(path, &text).is_some_and(|s| !s.sure), "{text}");
        }
        for (path, text) in [
            ("A.java", "String password = request.getPassword1();"),
            ("A.kt", "val password = \"${DB_PASSWORD1}\""),
            ("application.yml", "  password: ${DB_PASSWORD:local1234}"),
            ("application.yml", "  password-encoder: bcrypt"),
            ("application.yml", "  password: change-me-123"),
            ("a.properties", "password=secret"),
            ("A.java", "// the password: ask in room 12345678"),
            ("src/test/A.java", "String password = \"letmein1234\";"),
            ("A.java", "http://localhost:8080/a@b"),
        ] {
            assert_eq!(one(path, text), None, "{text}");
        }
    }
}
