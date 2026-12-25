//! Topic-to-code links: where each topic is produced, consumed and
//! configured in a workspace's Java and Kotlin sources (northstar §13).
//!
//! A fast textual scan, not a compiler: it finds `@KafkaListener`,
//! `subscribe(…)`, Kafka Streams `stream`/`table`/`to`/`through`,
//! `kafkaTemplate.send`, `ProducerRecord` and `streamBridge.send`, and
//! Spring Cloud Stream bindings. Topic arguments may be literals,
//! constants (`static final String`, `const val`, `val`) or `${…}`
//! placeholders, which are looked up in the worktree's `application*.yml`
//! and `.properties` files. What cannot be resolved is listed as written.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

/// Files larger than this are skipped (generated code).
const MAX_FILE: u64 = 2 * 1024 * 1024;
/// Files scanned per worktree at most.
const MAX_FILES: usize = 50_000;

/// One place a topic is used.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Site {
    /// The worktree the file is in.
    pub root: String,
    /// Its path there.
    pub path: String,
    pub file: String,
    pub line: usize,
    /// `consumes`, `produces` or `config`.
    pub role: &'static str,
    /// What was found (`@KafkaListener`, `stream`, `send`, …).
    pub how: String,
    /// The expression as written, when it is not a literal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expr: Option<String>,
}

/// Everything found, by topic.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Links {
    pub topics: BTreeMap<String, Vec<Site>>,
    /// Expressions that could not be turned into topic names.
    pub unresolved: Vec<Site>,
    pub files_scanned: usize,
}

struct Pat {
    re: Regex,
    role: &'static str,
    how: &'static str,
}

fn pat(re: &str, role: &'static str, how: &'static str) -> Option<Pat> {
    Regex::new(re).ok().map(|re| Pat { re, role, how })
}

/// Code patterns; group 1 is the topic argument.
static CODE: LazyLock<Vec<Pat>> = LazyLock::new(|| {
    [
        pat(r#"@KafkaListener\s*\((?s:[^)]*?)\btopics\s*=\s*(\{[^}]*\}|\[[^\]]*\]|arrayOf\([^)]*\)|"[^"]*"|[A-Za-z_][\w.]*)"#, "consumes", "@KafkaListener"),
        pat(r#"@KafkaListener\s*\((?s:[^)]*?)\btopicPattern\s*=\s*("[^"]*"|[A-Za-z_][\w.]*)"#, "consumes", "@KafkaListener pattern"),
        pat(r#"\.subscribe\s*\(\s*((?:listOf|setOf|List\.of|Set\.of|Arrays\.asList|Collections\.singletonList|Collections\.singleton)\s*\([^)]*\)|"[^"]*")"#, "consumes", "subscribe"),
        pat(r#"\b(?:builder|streamsBuilder|sb)\s*\.\s*stream\s*(?:<[^>]*>)?\s*\(\s*((?:listOf|List\.of|Arrays\.asList)\s*\([^)]*\)|"[^"]*"|[A-Za-z_][\w.]*)"#, "consumes", "stream"),
        pat(r#"\.\s*(?:globalTable|table)\s*(?:<[^>]*>)?\s*\(\s*("[^"]*"|[A-Z_][\w.]*)"#, "consumes", "table"),
        pat(r#"\.\s*to\s*\(\s*("[^"]*"|[A-Z_][\w.]*)\s*[,)]"#, "produces", "to"),
        pat(r#"\.\s*(?:through|repartition)\s*\(\s*("[^"]*"|[A-Z_][\w.]*)\s*[,)]"#, "produces", "through"),
        pat(r#"(?i:template)\s*\.\s*send(?:Default)?\s*\(\s*("[^"]*"|[A-Za-z_][\w.]*)\s*,"#, "produces", "send"),
        pat(r#"ProducerRecord\s*(?:<[^>]*>)?\s*\(\s*("[^"]*"|[A-Za-z_][\w.]*)\s*,"#, "produces", "ProducerRecord"),
        pat(r#"(?i:bridge)\s*\.\s*send\s*\(\s*("[^"]*"|[A-Za-z_][\w.]*)\s*,"#, "produces", "streamBridge.send"),
    ]
    .into_iter()
    .flatten()
    .collect()
});

static CONST_JAVA: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"\bString\s+([A-Za-z_]\w*)\s*=\s*"([^"]*)"\s*;"#).ok());
static CONST_KT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"\b(?:const\s+)?val\s+([A-Za-z_]\w*)\s*(?::\s*String)?\s*=\s*"([^"]*)""#).ok()
});
static LITERAL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#""([^"]*)"|([A-Za-z_][\w.]*)"#).ok());
static PLACEHOLDER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\$\{([^}:]+)(?::([^}]*))?\}").ok());
static BINDING: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^spring\.cloud\.stream\.bindings\.([^.]+)\.destination$").ok());

fn source_kind(p: &Path) -> Option<&'static str> {
    let name = p.file_name()?.to_str()?;
    let ext = p.extension()?.to_str()?;
    match ext {
        "java" | "kt" => Some("code"),
        "yml" | "yaml" | "properties"
            if name.starts_with("application") || name.starts_with("bootstrap") =>
        {
            Some("config")
        }
        _ => None,
    }
}

fn walk(root: &Path, out: &mut Vec<PathBuf>) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            if out.len() >= MAX_FILES {
                return;
            }
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name();
            let name = name.to_string_lossy();
            if ft.is_dir() {
                if !(name.starts_with('.')
                    || ["build", "target", "node_modules", "out", "bin"].contains(&name.as_ref()))
                {
                    stack.push(p);
                }
            } else if ft.is_file()
                && source_kind(&p).is_some()
                && e.metadata().is_ok_and(|m| m.len() <= MAX_FILE)
            {
                out.push(p);
            }
        }
    }
}

/// Flattens simple YAML (nested maps, `key: value`) into dotted keys.
fn flatten_yaml(text: &str, out: &mut BTreeMap<String, BTreeSet<String>>) {
    let mut stack: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        let content = line.split(" #").next().unwrap_or("");
        if content.trim().is_empty()
            || content.trim_start().starts_with('#')
            || content.trim_start().starts_with('-')
        {
            if content.trim() == "---" {
                stack.clear();
            }
            continue;
        }
        let indent = content.len() - content.trim_start().len();
        let Some((k, v)) = content.trim().split_once(':') else {
            continue;
        };
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            stack.pop();
        }
        let key = k.trim().trim_matches(['"', '\'']);
        let full = stack
            .iter()
            .map(|(_, s)| s.as_str())
            .chain(std::iter::once(key))
            .collect::<Vec<_>>()
            .join(".");
        let v = v.trim().trim_matches(['"', '\'']);
        if v.is_empty() {
            stack.push((indent, key.to_owned()));
        } else {
            out.entry(full).or_default().insert(v.to_owned());
        }
    }
}

fn flatten_props(text: &str, out: &mut BTreeMap<String, BTreeSet<String>>) {
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('#') || l.starts_with('!') {
            continue;
        }
        if let Some((k, v)) = l.split_once(['=', ':']) {
            out.entry(k.trim().to_owned())
                .or_default()
                .insert(v.trim().to_owned());
        }
    }
}

/// Spring's relaxed binding: `my-topic`, `myTopic` and `my_topic` match.
fn relaxed(k: &str) -> String {
    k.chars()
        .filter(|c| *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// `x-$name`: Kotlin puts the name together while the service runs. No topic
/// has a `$` in its name.
fn templated(s: &str) -> bool {
    s.split('$')
        .skip(1)
        .any(|after| after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
}

struct Resolver {
    consts: BTreeMap<String, BTreeSet<String>>,
    props: BTreeMap<String, BTreeSet<String>>,
}

impl Resolver {
    /// Topic names an expression stands for; `None` if it cannot be read.
    fn names(&self, expr: &str) -> Option<BTreeSet<String>> {
        let lit = LITERAL.as_ref()?;
        let mut out = BTreeSet::new();
        let inner = expr
            .trim()
            .trim_start_matches(['{', '['])
            .trim_end_matches(['}', ']']);
        let inner = inner
            .find('(')
            .map_or(inner, |i| inner[i + 1..].trim_end_matches(')'));
        for c in lit.captures_iter(inner) {
            if let Some(s) = c.get(1) {
                out.extend(self.placeholders(s.as_str())?);
            } else if let Some(id) = c.get(2) {
                // `Topics.ORDERS` → `ORDERS`.
                let name = id.as_str().rsplit('.').next().unwrap_or("");
                let vals = self.consts.get(name)?;
                for v in vals {
                    out.extend(self.placeholders(v)?);
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn placeholders(&self, s: &str) -> Option<BTreeSet<String>> {
        self.expand(s, 0)
    }

    /// Placeholders whose values hold placeholders are expanded too, a few
    /// levels deep.
    fn expand(&self, s: &str, depth: usize) -> Option<BTreeSet<String>> {
        let ph = PLACEHOLDER.as_ref()?;
        // Kotlin writes a placeholder of Spring as `\${…}`.
        let plain = s.replace("\\$", "$");
        let s = plain.as_str();
        if templated(s) {
            return None;
        }
        if !s.contains("${") {
            return Some(BTreeSet::from([s.to_owned()]));
        }
        let mut results = BTreeSet::from([String::new()]);
        let mut last = 0;
        for c in ph.captures_iter(s) {
            let m = c.get(0)?;
            let lit = &s[last..m.start()];
            let key = c[1].trim();
            let vals: BTreeSet<String> = self
                .props
                .get(key)
                .cloned()
                .or_else(|| {
                    let r = relaxed(key);
                    self.props
                        .iter()
                        .find(|(k, _)| relaxed(k) == r)
                        .map(|(_, v)| v.clone())
                })
                .or_else(|| c.get(2).map(|d| BTreeSet::from([d.as_str().to_owned()])))?;
            results = results
                .iter()
                .flat_map(|r| vals.iter().map(move |v| format!("{r}{lit}{v}")))
                .collect();
            last = m.end();
        }
        let tail = &s[last..];
        let mut out = BTreeSet::new();
        for r in results {
            let full = format!("{r}{tail}");
            if full.contains("${") && depth < 5 {
                out.extend(self.expand(&full, depth + 1)?);
            } else {
                out.insert(full);
            }
        }
        Some(out)
    }
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}

/// Scans worktrees for topic usage.
#[must_use]
pub fn scan(roots: &[PathBuf]) -> Links {
    let mut links = Links::default();
    for root in roots {
        let mut files = Vec::new();
        walk(root, &mut files);
        files.sort();
        let texts: Vec<(PathBuf, String)> = files
            .into_iter()
            .filter_map(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t)))
            .collect();
        links.files_scanned += texts.len();
        let mut r = Resolver {
            consts: BTreeMap::new(),
            props: BTreeMap::new(),
        };
        for (p, t) in &texts {
            match p.extension().and_then(|e| e.to_str()) {
                Some("yml" | "yaml") => flatten_yaml(t, &mut r.props),
                Some("properties") => flatten_props(t, &mut r.props),
                _ => {
                    for re in [CONST_JAVA.as_ref(), CONST_KT.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        for c in re.captures_iter(t) {
                            r.consts
                                .entry(c[1].to_owned())
                                .or_default()
                                .insert(c[2].to_owned());
                        }
                    }
                }
            }
        }
        let rel = |p: &Path| {
            p.strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        };
        let root_name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file_name = |p: &Path| {
            if roots.len() > 1 {
                format!("{root_name}/{}", rel(p))
            } else {
                rel(p)
            }
        };
        for (p, t) in &texts {
            if source_kind(p) != Some("code") {
                continue;
            }
            for pat in CODE.iter() {
                for c in pat.re.captures_iter(t) {
                    let (Some(all), Some(arg)) = (c.get(0), c.get(1)) else {
                        continue;
                    };
                    let expr = arg.as_str();
                    let site = Site {
                        root: root.to_string_lossy().into_owned(),
                        path: rel(p),
                        file: file_name(p),
                        line: line_of(t, all.start()),
                        role: pat.role,
                        how: pat.how.to_owned(),
                        expr: (!expr.starts_with('"') || expr.contains("${"))
                            .then(|| expr.to_owned()),
                    };
                    match r.names(expr) {
                        Some(names) => {
                            for n in names {
                                links.topics.entry(n).or_default().push(site.clone());
                            }
                        }
                        None => links.unresolved.push(site),
                    }
                }
            }
        }
        // Spring Cloud Stream bindings and `*.topic` settings.
        for (p, t) in &texts {
            if source_kind(p) != Some("config") {
                continue;
            }
            let mut flat = BTreeMap::new();
            match p.extension().and_then(|e| e.to_str()) {
                Some("properties") => flatten_props(t, &mut flat),
                _ => flatten_yaml(t, &mut flat),
            }
            for (k, vals) in flat {
                let binding = BINDING
                    .as_ref()
                    .and_then(|b| b.captures(&k))
                    .map(|c| c[1].to_owned());
                let role = match &binding {
                    Some(b) if b.contains("-in-") || b.ends_with("input") => "consumes",
                    Some(b) if b.contains("-out-") || b.ends_with("output") => "produces",
                    Some(_) => "config",
                    None if k.ends_with(".topic")
                        || k.ends_with(".topics")
                        || k.ends_with("-topic")
                        || k.ends_with("Topic") =>
                    {
                        "config"
                    }
                    None => continue,
                };
                let leaf = k.rsplit('.').next().unwrap_or(&k).to_owned();
                let line = t
                    .lines()
                    .position(|l| l.contains(&leaf))
                    .map_or(1, |i| i + 1);
                for v in vals {
                    for name in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        let names = r.placeholders(name).unwrap_or_default();
                        for n in names {
                            links.topics.entry(n).or_default().push(Site {
                                root: root.to_string_lossy().into_owned(),
                                path: rel(p),
                                file: file_name(p),
                                line,
                                role,
                                how: binding
                                    .as_ref()
                                    .map_or_else(|| k.clone(), |b| format!("binding {b}")),
                                expr: None,
                            });
                        }
                    }
                }
            }
        }
    }
    for sites in links.topics.values_mut() {
        sites.sort();
        sites.dedup();
    }
    links
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (p, t) in files {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        d
    }

    #[test]
    fn finds_producers_consumers_and_config() {
        let d = tree(&[
            (
                "src/main/java/a/Topics.java",
                r#"public final class Topics { public static final String ORDERS = "orders"; public static final String AUDIT = "${app.kafka.audit-topic}"; }"#,
            ),
            (
                "src/main/java/a/Listener.java",
                "class L {\n  @KafkaListener(id = \"x\",\n     topics = {Topics.ORDERS, \"orders-retry\"})\n  void on(String s) {}\n  @KafkaListener(topics = \"${app.kafka.payments}\")\n  void p(String s) {}\n  void send() { kafkaTemplate.send(Topics.AUDIT, k, v); }\n}",
            ),
            (
                "src/main/kotlin/a/Streams.kt",
                "const val BIG = \"big-orders\"\nfun t(builder: StreamsBuilder) {\n  builder.stream<String, Order>(Topics.ORDERS)\n    .filter { _, v -> v.big }\n    .to(BIG, Produced.with(s, o))\n  consumer.subscribe(listOf(\"refunds\", BIG))\n  producer.send(ProducerRecord(\"raw-events\", k, v))\n  builder.table(unknownTopic())\n}",
            ),
            (
                "src/main/resources/application.yml",
                "app:\n  kafka:\n    audit-topic: audit-log\n    payments: payments-${env:dev}\nspring:\n  cloud:\n    stream:\n      bindings:\n        process-in-0:\n          destination: clicks\n        process-out-0:\n          destination: clicks-enriched\nenv: prod\n",
            ),
            (
                "build/generated/Gen.java",
                "class G { void x() { kafkaTemplate.send(\"generated\", v); } }",
            ),
        ]);
        let l = scan(&[d.path().to_path_buf()]);
        let roles = |t: &str| -> Vec<(&'static str, String)> {
            l.topics
                .get(t)
                .map(|s| s.iter().map(|x| (x.role, x.how.clone())).collect())
                .unwrap_or_default()
        };
        assert!(
            roles("orders").contains(&("consumes", "@KafkaListener".into())),
            "{:?}",
            l.topics
        );
        assert!(roles("orders").contains(&("consumes", "stream".into())));
        assert!(roles("orders-retry").contains(&("consumes", "@KafkaListener".into())));
        assert!(
            roles("audit-log").contains(&("produces", "send".into())),
            "constant holding a placeholder"
        );
        assert!(
            roles("payments-prod").contains(&("consumes", "@KafkaListener".into())),
            "nested placeholder"
        );
        assert!(roles("big-orders").contains(&("produces", "to".into())));
        assert!(roles("big-orders").contains(&("consumes", "subscribe".into())));
        assert!(roles("refunds").contains(&("consumes", "subscribe".into())));
        assert!(roles("raw-events").contains(&("produces", "ProducerRecord".into())));
        assert!(roles("clicks").contains(&("consumes", "binding process-in-0".into())));
        assert!(roles("clicks-enriched").contains(&("produces", "binding process-out-0".into())));
        assert!(roles("audit-log").iter().any(|(r, _)| *r == "config"));
        assert!(
            !l.topics.contains_key("generated"),
            "build output is skipped"
        );
        let site = &l.topics["orders"][0];
        assert_eq!(site.file, "src/main/java/a/Listener.java");
        assert_eq!(site.line, 2);
        assert!(l.unresolved.is_empty() || l.unresolved.iter().all(|s| s.how == "table"));
    }

    #[test]
    fn kotlin_templates_are_not_names_and_its_escaped_placeholders_are() {
        let d = tree(&[
            (
                "src/main/kotlin/a/Pay.kt",
                "class P {\n  @KafkaListener(topics = [\"\\${app.pay}\"])\n  fun on(s: String) {}\n  fun out(n: String) { kafkaTemplate.send(\"x-$n\", s) }\n}",
            ),
            (
                "src/main/resources/application.properties",
                "app.pay=payments\n",
            ),
        ]);
        let l = scan(&[d.path().to_path_buf()]);
        assert!(
            l.topics["payments"].iter().any(|s| s.line == 2),
            "{:?}",
            l.topics
        );
        assert_eq!(l.unresolved.len(), 1, "{:?}", l.unresolved);
        assert_eq!(l.unresolved[0].line, 4);
        assert!(!l.topics.keys().any(|t| t.contains('$')));
    }
}
