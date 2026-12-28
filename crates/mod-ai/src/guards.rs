//! What the guards that the IDE brings look for in a step (ADR-0133): a forced
//! push, a change of production, a secret in a file. They only read words;
//! `checks.rs` asks the modules and decides.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::shell_words::{Git, Part};

// ---- branches --------------------------------------------------------------

/// Names that are taken to be shared, beside those protected in the settings.
const SHARED: &[&str] = &[
    "main",
    "master",
    "trunk",
    "develop",
    "development",
    "release*",
];

pub(crate) fn shared(branch: &str, more: &[String]) -> bool {
    SHARED
        .iter()
        .copied()
        .chain(more.iter().map(String::as_str))
        .any(|n| match n.strip_suffix('*') {
            Some(start) => branch.starts_with(start),
            None => n == branch,
        })
}

/// What a push does to branches of the server beside adding to them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Push {
    /// Whatever stands there is replaced.
    pub(crate) forced: bool,
    /// Replaced only when nobody pushed meanwhile.
    pub(crate) lease: bool,
    pub(crate) delete: bool,
    /// The branches; none stands for the one that is checked out.
    pub(crate) to: Vec<String>,
}

/// None: it only adds, or is no push.
pub(crate) fn push(g: &Git<'_>) -> Option<Push> {
    if g.sub != "push" {
        return None;
    }
    let mut p = Push::default();
    let mut names = Vec::new();
    let mut args = g.args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--force" | "--mirror" => p.forced = true,
            "--delete" => p.delete = true,
            "--dry-run" | "--help" => return None,
            "-o" | "--push-option" | "--repo" | "--receive-pack" | "--exec" => {
                args.next();
            }
            a if a.starts_with("--force-with-lease") => p.lease = true,
            a if a.starts_with("--") => {}
            a if a.starts_with('-') && a.len() > 1 => {
                p.forced |= a.contains('f');
                p.delete |= a.contains('d');
                if a.contains('n') {
                    return None;
                }
            }
            a => names.push(a),
        }
    }
    for r in names.iter().skip(1) {
        let bare = r.trim_start_matches('+');
        p.forced |= bare.len() < r.len();
        let to = match bare.split_once(':') {
            Some(("", to)) if !to.is_empty() => {
                p.delete = true;
                to
            }
            Some((_, to)) => to,
            None => bare,
        };
        let to = to.strip_prefix("refs/heads/").unwrap_or(to);
        if !matches!(to, "" | "HEAD" | "@") {
            p.to.push(to.to_owned());
        }
    }
    (p.forced || p.lease || p.delete).then_some(p)
}

// ---- production ------------------------------------------------------------

/// What a command would change, and by what one knows where.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// A cluster: the one named, else the one that is chosen.
    Cluster {
        context: Option<String>,
        config: Option<String>,
    },
    Database,
    Topic,
    /// What a tool for a cloud builds or takes down.
    Cloud,
}

impl Reach {
    pub(crate) fn word(&self) -> &'static str {
        match self {
            Self::Cluster { .. } => "cluster",
            Self::Database => "database",
            Self::Topic => "Kafka",
            Self::Cloud => "cloud",
        }
    }
}

const KUBECTL: &[&str] = &[
    "apply",
    "create",
    "delete",
    "edit",
    "patch",
    "scale",
    "set",
    "replace",
    "label",
    "annotate",
    "drain",
    "cordon",
    "uncordon",
    "taint",
    "exec",
    "cp",
    "run",
    "expose",
    "autoscale",
    "debug",
    "attach",
];
const HELM: &[&str] = &["install", "upgrade", "uninstall", "delete", "rollback"];
const CLOUD: &[&str] = &[
    "apply", "destroy", "import", "taint", "up", "deploy", "delete", "create", "update", "remove",
    "rm", "put", "stop", "start", "restart", "set",
];

/// Whether a command could change something that others live on. Looking at a
/// cluster or a cloud is free; a program for a database or a topic can do both.
pub(crate) fn reach(p: &Part) -> Option<Reach> {
    // An option that takes a value could stand before: any word counts.
    let does = |verbs: &[&str]| p.args().iter().any(|a| verbs.contains(&a.as_str()));
    let kafka = p.program().trim_end_matches(".sh").trim_end_matches(".bat");
    match p.program() {
        "kubectl" | "oc" | "helm" => {
            let dry = p
                .args()
                .iter()
                .any(|a| a.starts_with("--dry-run") && a != "--dry-run=none");
            let rolls = does(&["rollout"]) && does(&["restart", "undo", "pause", "resume"]);
            let verbs = if p.program() == "helm" { HELM } else { KUBECTL };
            (!dry && (rolls || does(verbs))).then(|| Reach::Cluster {
                context: p
                    .option(&["--context", "--kube-context", "--cluster"])
                    .map(str::to_owned),
                config: p.option(&["--kubeconfig"]).map(str::to_owned).or_else(|| {
                    let own = p.env.iter().find(|(k, _)| k == "KUBECONFIG");
                    own.map(|(_, v)| v.clone())
                }),
            })
        }
        "psql" | "mysql" | "mariadb" | "mongosh" | "mongo" | "redis-cli" | "sqlplus" | "sqlcmd"
        | "cqlsh" | "clickhouse-client" | "pg_restore" | "pg_dump" | "mysqldump" | "dropdb"
        | "createdb" | "liquibase" | "flyway" => Some(Reach::Database),
        _ if kafka == "kafka-console-producer"
            || (kafka.starts_with("kafka-")
                && p.args().iter().any(|a| {
                    matches!(
                        a.as_str(),
                        "--create"
                            | "--alter"
                            | "--delete"
                            | "--reset-offsets"
                            | "--execute"
                            | "--offset-json-file"
                    )
                })) =>
        {
            Some(Reach::Topic)
        }
        "kcat" | "kafkacat" => p
            .args()
            .iter()
            .any(|a| a.starts_with("-P"))
            .then_some(Reach::Topic),
        "terraform" | "tofu" | "pulumi" | "gcloud" | "aws" | "az" => {
            does(CLOUD).then_some(Reach::Cloud)
        }
        _ => None,
    }
}

/// The word in a name or an address that speaks of production.
pub(crate) fn production<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    texts.into_iter().find(|t| {
        t.to_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| matches!(w, "prod" | "production" | "prd" | "live"))
    })
}

/// The cluster a file for `kubectl` has chosen.
pub(crate) fn chosen_context(config: &str) -> Option<String> {
    config.lines().find_map(|l| {
        let v = l.strip_prefix("current-context:")?.trim();
        let v = v.trim_matches(['"', '\'']);
        (!v.is_empty()).then(|| v.to_owned())
    })
}

// ---- secrets ---------------------------------------------------------------

/// Something in a line that should not be in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Secret {
    pub(crate) line: usize,
    pub(crate) what: &'static str,
    /// It is one by its look, in place of by the name beside it.
    pub(crate) sure: bool,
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
pub(crate) fn secrets<'a>(
    path: &str,
    lines: impl IntoIterator<Item = (usize, &'a str)>,
) -> Vec<Secret> {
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
            out.push(Secret {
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
            out.push(Secret {
                line,
                what: "what looks like a password or a key",
                sure: false,
            });
        }
    }
    out
}

/// The one name of a class or method that a search is for, if that is all it is for.
pub(crate) fn name_in(pattern: &str) -> Option<String> {
    let mut p = pattern.trim();
    for lead in ["^", "\\b", "\\<"] {
        p = p.strip_prefix(lead).unwrap_or(p).trim_start();
    }
    // What stands before a name where it is declared or used.
    let words = [
        "class",
        "interface",
        "object",
        "enum",
        "record",
        "fun",
        "new",
        "implements",
        "extends",
        "import",
    ];
    for w in words {
        if let Some(rest) = p.strip_prefix(w)
            && rest.starts_with([' ', '\\'])
        {
            let rest = rest
                .strip_prefix("\\s+")
                .or_else(|| rest.strip_prefix("\\s*"));
            p = rest.unwrap_or(p.strip_prefix(w).unwrap_or(p)).trim_start();
        }
    }
    for tail in ["$", "\\b", "\\>", "(", "\\(", "\\s*", ".*", "\\.", "."] {
        p = p.strip_suffix(tail).unwrap_or(p).trim_end();
    }
    p = p
        .strip_prefix("\\.")
        .or_else(|| p.strip_prefix('.'))
        .unwrap_or(p);
    let name = p.len() > 3
        && p.starts_with(|c: char| c.is_ascii_alphabetic())
        && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        // A word of plain language or a constant is no name of a class or method.
        && p.chars().any(|c| c.is_ascii_lowercase())
        && p.chars().any(|c| c.is_ascii_uppercase());
    name.then(|| p.to_owned())
}

/// All of them, where a search is for one or the other.
pub(crate) fn names_in(pattern: &str) -> Vec<String> {
    let p = pattern.trim().trim_start_matches('(').trim_end_matches(')');
    let whole = if p.contains('|') { p } else { pattern };
    whole
        .split('|')
        .filter_map(|one| name_in(one.strip_suffix('\\').unwrap_or(one)))
        .collect()
}

/// What a `grep` or `rg` over the whole project is for, when it is names
/// and Java or Kotlin may have it. `nth` is its place in the line: a later one
/// without a path reads what another command said.
pub(crate) fn searched(nth: usize, p: &Part) -> Vec<String> {
    pattern_of(nth, p).map_or_else(Vec::new, |p| names_in(&p))
}

fn pattern_of(nth: usize, p: &Part) -> Option<String> {
    let rg = matches!(p.program(), "rg" | "ag");
    if !rg && !matches!(p.program(), "grep" | "egrep" | "fgrep") {
        return None;
    }
    const TAKES: [&str; 14] = [
        "-A",
        "-B",
        "-C",
        "-m",
        "-g",
        "-t",
        "-T",
        "-f",
        "--include",
        "--exclude",
        "--exclude-dir",
        "--glob",
        "--type",
        "--max-count",
    ];
    let code = |v: &str| {
        [".java", ".kt", "java", "kotlin", "kt"]
            .iter()
            .any(|k| v.contains(k))
    };
    let (mut plain, mut pattern, mut deep, mut only) = (Vec::new(), None, rg, Vec::new());
    let mut args = p.args().iter();
    while let Some(a) = args.next() {
        if a == "-e" || a == "--regexp" {
            pattern = args.next().cloned();
        } else if TAKES.contains(&a.as_str()) {
            let v = args.next()?;
            if matches!(a.as_str(), "--include" | "-g" | "--glob" | "-t" | "--type") {
                only.push(v.clone());
            }
        } else if let Some((k, v)) = a.strip_prefix("--").and_then(|a| a.split_once('=')) {
            if matches!(k, "include" | "glob" | "type") {
                only.push(v.to_owned());
            }
        } else if a.starts_with('-') && a.len() > 1 {
            let short = !a.starts_with("--");
            deep |= a == "--recursive" || (short && a.contains(['r', 'R']));
        } else {
            plain.push(a);
        }
    }
    let pattern = match pattern {
        Some(p) => p,
        None if plain.is_empty() => return None,
        None => plain.remove(0).clone(),
    };
    let only: Vec<&String> = only.iter().filter(|v| !v.starts_with('!')).collect();
    let in_files = plain
        .iter()
        .any(|f| std::path::Path::new(f).extension().is_some());
    if !deep
        || in_files
        || (plain.is_empty() && nth > 0)
        || (!only.is_empty() && !only.iter().any(|v| code(v)))
    {
        return None;
    }
    Some(pattern)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::shell_words::{Line, git};

    fn pushes(line: &str) -> Option<Push> {
        let l = Line::of(line);
        l.parts.iter().filter_map(git).find_map(|g| push(&g))
    }

    #[test]
    fn a_push_that_takes_something_away_is_told_from_one_that_adds() {
        for free in [
            "git push",
            "git push -u origin feature/x",
            "git push origin main --follow-tags",
            "git push --force --dry-run",
            "git commit -m 'git push --force'",
            "git fetch --force",
        ] {
            assert_eq!(pushes(free), None, "{free}");
        }
        let p = pushes("git -C svc push -uf origin main").unwrap();
        assert!(p.forced && p.to == ["main"]);
        assert!(
            pushes("git push origin +HEAD:refs/heads/main")
                .unwrap()
                .forced
        );
        assert_eq!(pushes("git push origin :old").unwrap().to, ["old"]);
        assert!(pushes("git push origin --delete old").unwrap().delete);
        let p = pushes("git push --force-with-lease=a:b origin").unwrap();
        assert!(p.lease && !p.forced && p.to.is_empty());
        assert!(shared("release/2.1", &[]) && shared("main", &[]));
        assert!(!shared("feature/main", &[]) && shared("stable", &["stable".into()]));
    }

    #[test]
    fn what_changes_a_place_is_told_from_looking() {
        let of = |line: &str| Line::of(line).parts.iter().find_map(reach);
        for free in [
            "kubectl get pods --context prod",
            "kubectl logs -f x",
            "kubectl apply -f x --dry-run=server",
            "kafka-topics.sh --list",
            "terraform plan",
            "kcat -C -t x",
            "gradle test",
        ] {
            assert_eq!(of(free), None, "{free}");
        }
        assert_eq!(
            of("KUBECONFIG=/a/b kubectl --context shop-prod -n x rollout restart deploy/y"),
            Some(Reach::Cluster {
                context: Some("shop-prod".into()),
                config: Some("/a/b".into()),
            })
        );
        assert!(of("helm upgrade shop ./chart").is_some());
        assert_eq!(of("psql -h db.prod.example -c 'x'"), Some(Reach::Database));
        assert_eq!(of("kafka-topics --delete --topic a"), Some(Reach::Topic));
        assert_eq!(of("terraform apply -auto-approve"), Some(Reach::Cloud));
        assert_eq!(
            production(["a", "db.prod.example"]),
            Some("db.prod.example")
        );
        assert_eq!(production(["product", "delivery"]), None);
        assert_eq!(
            chosen_context("apiVersion: v1\ncurrent-context: \"shop-prod\"\n").as_deref(),
            Some("shop-prod")
        );
    }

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

    #[test]
    fn a_search_for_one_name_in_the_code_is_known() {
        let of = |line: &str| {
            let l = Line::of(line);
            let mut all = l.parts.iter().enumerate();
            all.find_map(|(i, p)| searched(i, p).into_iter().next())
        };
        for line in [
            "grep -rn OrderService .",
            "grep -rn \"class OrderService\" src --include=*.java",
            "cd app && rg '\\bOrderService\\b' src/main",
            "rg -t kotlin \"OrderService(\"",
            "grep -r --include '*.kt' -e OrderService src | head -20",
            "grep -rnE 'implements\\s+OrderService' src",
            "grep -rnE 'OrderService|PriceService' src",
            "cd a; grep -rnE \"/orders\\b|OrderService|orders\\.\" --include='*.java' --include='*.js' . | grep -v x",
            "grep -rn 'OrderService\\|PriceService' src",
        ] {
            assert_eq!(of(line).as_deref(), Some("OrderService"), "{line}");
        }
        for line in [
            "grep -n OrderService src/Order.java",
            "git log | grep OrderService",
            "ls && ls | rg OrderService",
            "grep -rn 'order.price' .",
            "grep -rn TODO .",
            "grep -rn timeout src",
            "grep -rn OrderService --include=*.yml .",
        ] {
            assert_eq!(of(line), None, "{line}");
        }
    }
}
