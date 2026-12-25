//! What is wrong with the Spring side of a file. Every check stays silent when
//! it would have to guess: a type of a library, a constant that is not found,
//! beans that may come from elsewhere.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;

use crate::config::{Config, canon};
use crate::facts::{Ann, Class, Kind, Member, Piece, Span, find};
use crate::meta::{Jars, Property, wrong};
use crate::model::{Bean, ClassId, Model, Need, join};

/// A change that repairs a problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fix {
    /// What it does.
    pub title: String,
    /// What goes there instead of the problem's own text.
    pub insert: String,
}

/// A problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where.
    pub at: Span,
    /// What, in one sentence.
    pub message: String,
    /// Stops the program, or likely does.
    pub error: bool,
    /// A repair, if there is one that is sure.
    pub fix: Option<Fix>,
}

/// Annotations that work through a proxy around the bean.
const PROXIED: &[&str] = &[
    "Transactional",
    "Async",
    "Cacheable",
    "CachePut",
    "CacheEvict",
    "Retryable",
    "CircuitBreaker",
];

fn warn(at: Span, message: impl Into<String>) -> Problem {
    Problem {
        at,
        message: message.into(),
        error: false,
        fix: None,
    }
}

fn error(at: Span, message: impl Into<String>) -> Problem {
    Problem {
        error: true,
        ..warn(at, message)
    }
}

/// `${key:default}` in a text: the key, whether it has a default, where it is.
#[must_use]
pub fn placeholders(text: &str) -> Vec<(String, bool, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text.get(from..).and_then(|t| t.find("${")) {
        let start = from + i + 2;
        let rest = text.get(start..).unwrap_or_default();
        let end = rest.find([':', '}', '$']).unwrap_or(rest.len());
        let key = rest.get(..end).unwrap_or_default().trim();
        let stop = rest.get(end..).unwrap_or_default();
        // A key made of another key is not known.
        if !key.is_empty() && !stop.starts_with('$') {
            out.push((key.to_owned(), stop.starts_with(':'), start));
        }
        from = start;
    }
    out
}

/// Keys that never stand in a file of the repository.
fn from_outside(key: &str) -> bool {
    !key.chars().any(char::is_lowercase)
        || [
            "random.", "user.", "java.", "os.", "file.", "env.", "project.",
        ]
        .iter()
        .any(|p| key.starts_with(p))
        || key == "PID"
}

impl Model {
    /// Whether keys may come from somewhere this repository does not show.
    fn keys_from_elsewhere(&self) -> bool {
        self.configs.iter().all(|c| c.test)
            || self.configs.iter().any(|c| {
                c.path.contains("bootstrap")
                    || c.config
                        .entries
                        .iter()
                        .any(|e| canon(&e.key).starts_with("spring.config.import"))
            })
            || self.sources.iter().any(|s| {
                s.facts.classes.iter().any(|c| {
                    c.ann(&["PropertySource", "PropertySources", "TestPropertySource"])
                        .is_some()
                })
            })
    }

    /// The application classes a module runs in.
    fn applications(&self, part: usize) -> Vec<&Bean> {
        self.beans
            .iter()
            .filter(|b| b.kind == "application")
            .filter(|b| {
                self.sources.get(b.source).is_some_and(|s| {
                    !s.test
                        && self
                            .parts
                            .get(s.part)
                            .is_some_and(|p| p.reach.contains(&part))
                })
            })
            .collect()
    }

    /// The problems of a source file.
    #[must_use]
    pub fn check_source(&self, path: &str) -> Vec<Problem> {
        let Some(i) = self.sources.iter().position(|s| s.path == path) else {
            return Vec::new();
        };
        let Some(s) = self.sources.get(i) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if !s.test {
            self.check_needs(i, &mut out);
            self.check_paths(i, &mut out);
        }
        let elsewhere = self.keys_from_elsewhere();
        for (j, c) in s.facts.classes.iter().enumerate() {
            let id = (i, j);
            self.check_class(id, c, s.test, &mut out);
            for m in &c.members {
                self.check_member(id, c, m, &mut out);
            }
            if !elsewhere {
                let anns = c.anns.iter().chain(
                    c.members
                        .iter()
                        .flat_map(|m| m.anns.iter().chain(m.params.iter().flat_map(|p| &p.anns))),
                );
                for a in anns.filter(|a| a.name != "ConfigurationProperties") {
                    self.check_keys(a, s.part, &mut out);
                }
            }
        }
        out.sort_by_key(|p| p.at.from);
        out.dedup();
        out
    }

    fn check_keys(&self, a: &Ann, part: usize, out: &mut Vec<Problem>) {
        // Others keep `${}` for themselves.
        let known = [
            "Value",
            "Scheduled",
            "KafkaListener",
            "RabbitListener",
            "JmsListener",
            "SqsListener",
            "FeignClient",
            "RequestMapping",
            "GetMapping",
            "PostMapping",
            "PutMapping",
            "DeleteMapping",
            "PatchMapping",
            "CrossOrigin",
            "HttpExchange",
        ];
        if !known.contains(&a.name.as_str()) {
            return;
        }
        for p in a.args.iter().flat_map(|x| &x.items).flatten() {
            let Piece::Text(t, at) = p else { continue };
            for (key, has_default, from) in placeholders(t) {
                if has_default || from_outside(&key) || self.is_set(&key, part) {
                    continue;
                }
                // Kotlin's `\$` makes the text shorter than what is written.
                let at = if at.to - at.from == t.len() {
                    let before = t.get(..from).unwrap_or_default().encode_utf16().count();
                    Span {
                        from: at.from + from,
                        to: at.from + from + key.len(),
                        line: at.line,
                        col: at.col + u32::try_from(before).unwrap_or(0),
                    }
                } else {
                    *at
                };
                out.push(warn(
                    at,
                    format!("`{key}` is in no configuration file and has no default"),
                ));
            }
        }
    }

    /// Whether a key has a value in a file, itself or below it.
    fn is_set(&self, key: &str, part: usize) -> bool {
        let below = format!("{}.", canon(key));
        self.set_in(key, Some(part)).next().is_some()
            || self.configs.iter().any(|c| {
                c.config
                    .entries
                    .iter()
                    .any(|e| canon(&e.key).starts_with(&below))
            })
            || self
                .keys
                .get(&canon(key))
                .is_some_and(|p| p.default.is_some())
            || key.starts_with("local.")
            || key.starts_with("spring.application")
    }

    /// Whether beans may be made in ways the sources do not show.
    fn beans_from_elsewhere(&self) -> bool {
        self.sources.iter().any(|s| {
            s.facts.classes.iter().any(|c| {
                c.ann(&["ImportResource"]).is_some()
                    || c.anns.iter().any(|a| {
                        a.name.ends_with("Scan")
                            && !matches!(
                                a.name.as_str(),
                                "ComponentScan"
                                    | "ConfigurationPropertiesScan"
                                    | "EntityScan"
                                    | "ServletComponentScan"
                            )
                    })
                    || c.supers.iter().any(|t| {
                        t.name.ends_with("BeanDefinitionRegistrar")
                            || t.name.ends_with("RegistryPostProcessor")
                            || t.name == "BeanRegistrar"
                    })
                    || c.members.iter().any(|m| {
                        m.calls.iter().any(|c| {
                            matches!(
                                c.name.as_str(),
                                "registerBean" | "registerSingleton" | "registerBeanDefinition"
                            )
                        })
                    })
            }) || s
                .facts
                .loose
                .iter()
                .any(|m| m.calls.iter().any(|c| c.name == "beans"))
        })
    }

    fn check_needs(&self, i: usize, out: &mut Vec<Problem>) {
        let Some(part) = self.sources.get(i).map(|s| s.part) else {
            return;
        };
        // A library alone does not say what will be there.
        let apps = self.applications(part);
        if apps.is_empty() {
            return;
        }
        let unknown = self.beans_from_elsewhere();
        for n in self
            .needs
            .iter()
            .filter(|n| n.source == i && n.own && !n.many)
        {
            let fits = self.fits(n);
            if fits.is_empty() {
                if !unknown && !n.optional {
                    out.extend(self.missing(n));
                }
                continue;
            }
            if n.ty.args.is_empty() && !unknown {
                let sure = |b: &&&Bean| !b.conditional && b.profiles.is_empty();
                let together = apps.iter().any(|a| {
                    let reach = self
                        .sources
                        .get(a.source)
                        .and_then(|s| self.parts.get(s.part))
                        .map(|p| &p.reach);
                    fits.iter()
                        .filter(sure)
                        .filter(|b| {
                            reach.is_some_and(|r| {
                                self.sources
                                    .get(b.source)
                                    .is_some_and(|s| r.contains(&s.part))
                            })
                        })
                        .count()
                        > 1
                });
                let ranked = fits.iter().any(|b| {
                    self.class(b.class)
                        .is_some_and(|c| c.ann(&["Priority", "Fallback"]).is_some())
                });
                if together && !ranked && n.qualifier.is_none() {
                    let names: Vec<&str> = fits.iter().map(|b| b.name.as_str()).take(4).collect();
                    out.push(error(
                        n.at,
                        format!(
                            "{} beans fit `{}`: {}. Name one with @Qualifier or mark one @Primary",
                            fits.len(),
                            n.ty.name,
                            names.join(", ")
                        ),
                    ));
                }
            }
            if !n.field
                && !n.optional
                && let Some(ring) = self.ring(n)
            {
                out.push(error(n.at, format!("These beans need each other: {ring}")));
            }
        }
    }

    fn missing(&self, n: &Need) -> Option<Problem> {
        let id = self.resolve(n.source, &n.ty.full)?;
        let c = self.class(id)?;
        // An annotation of a library on it may well make it a bean.
        let plain = |c: &Class| {
            c.anns.iter().all(|a| {
                matches!(
                    a.name.as_str(),
                    "FunctionalInterface"
                        | "Slf4j"
                        | "Data"
                        | "Getter"
                        | "Setter"
                        | "Value"
                        | "Builder"
                        | "RequiredArgsConstructor"
                        | "AllArgsConstructor"
                        | "NoArgsConstructor"
                        | "SuppressWarnings"
                        | "Suppress"
                        | "Deprecated"
                        | "Validated"
                        | "Transactional"
                        | "Log4j2"
                )
            })
        };
        if !plain(c) || matches!(c.kind, "enum" | "annotation") {
            return None;
        }
        if let Some(q) = &n.qualifier
            && self.beans.iter().any(|b| b.types.contains(&n.key))
        {
            return Some(error(
                n.at,
                format!("No bean `{q}` of type `{}`", n.ty.name),
            ));
        }
        if self.beans.iter().any(|b| b.types.contains(&n.key)) {
            return None;
        }
        // Someone who has the type but is no bean is the likely cause.
        let mut near = Vec::new();
        for (i, s) in self.sources.iter().enumerate().filter(|(_, s)| !s.test) {
            for (j, k) in s.facts.classes.iter().enumerate() {
                if k.kind == "class"
                    && !k.mods.is_abstract
                    && self.types_of((i, j)).0.contains(&n.key)
                {
                    if !plain(k) {
                        return None;
                    }
                    near.push(k.simple().to_owned());
                }
            }
        }
        Some(error(
            n.at,
            match near.as_slice() {
                [] => format!("No bean of type `{}`: nothing implements it", n.ty.name),
                [one] if one == c.simple() => {
                    format!("`{one}` is no bean: it needs @Component or a @Bean method")
                }
                more => format!(
                    "No bean of type `{}`: {} needs @Component or a @Bean method",
                    n.ty.name,
                    more.join(" or ")
                ),
            },
        ))
    }

    /// `a → b → a`, when constructors ask for each other in a circle.
    fn ring(&self, start: &Need) -> Option<String> {
        let asks = self.asks.get_or_init(|| {
            let mut asks: HashMap<ClassId, Vec<ClassId>> = HashMap::new();
            for n in self
                .needs
                .iter()
                .filter(|n| !n.field && !n.optional && !n.many)
            {
                if let [b] = self.fits(n).as_slice()
                    && b.kind == "component"
                {
                    asks.entry(n.class).or_default().push(b.class);
                }
            }
            asks
        });
        let first = match self.fits(start).as_slice() {
            [b] if b.kind == "component" => b.class,
            _ => return None,
        };
        // Only constructors of components: `@Bean` methods have their own.
        if !self
            .beans
            .iter()
            .any(|b| b.class == start.class && b.kind == "component")
        {
            return None;
        }
        let mut stack = vec![vec![start.class, first]];
        let mut seen = BTreeSet::new();
        while let Some(way) = stack.pop() {
            let last = *way.last()?;
            if last == start.class {
                let names: Vec<&str> = way
                    .iter()
                    .filter_map(|c| self.class(*c))
                    .map(Class::simple)
                    .collect();
                return Some(names.join(" → "));
            }
            if !seen.insert(last) || way.len() > 12 {
                continue;
            }
            for n in asks.get(&last).into_iter().flatten() {
                let mut w = way.clone();
                w.push(*n);
                stack.push(w);
            }
        }
        None
    }

    fn check_class(&self, id: ClassId, c: &Class, test: bool, out: &mut Vec<Problem>) {
        let kotlin = self.sources.get(id.0).is_some_and(|s| s.facts.kotlin);
        if let Some(a) = c.ann(&["Configuration"])
            && c.mods.is_final
            && !kotlin
            && !a.says("proxyBeanMethods", "false")
        {
            out.push(error(c.at, "A @Configuration class must not be final"));
        }
        if let Some(a) = c.ann(&["ConfigurationProperties"]) {
            if let Some((t, at)) = a.text(&["prefix", "value"])
                && t.chars()
                    .any(|x| !(x.is_ascii_lowercase() || x.is_ascii_digit() || "-.".contains(x)))
            {
                let good = t.split('.').map(crate::config::kebab).collect::<Vec<_>>();
                out.push(Problem {
                    fix: Some(Fix {
                        title: format!("Change to `{}`", good.join(".")),
                        insert: good.join("."),
                    }),
                    ..error(at, "A prefix is written in lower case with dashes")
                });
            }
            let alone = !test
                && self
                    .beans
                    .iter()
                    .any(|b| b.class == id && b.kind == "properties")
                && !self.named_in("EnableConfigurationProperties").contains(&id)
                && !self.named_in("Import").contains(&id)
                && !self
                    .applications(self.sources.get(id.0).map_or(0, |s| s.part))
                    .is_empty();
            let scanned = self.sources.iter().any(|s| {
                s.facts
                    .classes
                    .iter()
                    .any(|c| c.ann(&["ConfigurationPropertiesScan"]).is_some())
            });
            let made = self
                .beans
                .iter()
                .any(|b| b.kind == "method" && b.types.contains(&self.full(id)));
            if alone && !scanned && !made {
                out.push(warn(
                    c.at,
                    "Not registered: name it in @EnableConfigurationProperties or add @ConfigurationPropertiesScan",
                ));
            }
        }
        if !test {
            self.check_scan(id, c, out);
        }
        self.check_queries(id, c, out);
    }

    fn check_scan(&self, id: ClassId, c: &Class, out: &mut Vec<Problem>) {
        let Some(s) = self.sources.get(id.0) else {
            return;
        };
        let is_component = self
            .beans
            .iter()
            .any(|b| b.class == id && b.kind == "component" && b.at == c.at);
        let apps = self.applications(s.part);
        if !is_component || apps.is_empty() || c.ann(&["AutoConfiguration"]).is_some() {
            return;
        }
        let other_scan = self.sources.iter().any(|s| {
            s.facts
                .classes
                .iter()
                .any(|c| c.ann(&["ComponentScan"]).is_some())
        });
        if other_scan || self.named_in("Import").contains(&id) {
            return;
        }
        let under = |p: &str, base: &str| {
            base.is_empty() || p == base || p.strip_prefix(base).is_some_and(|r| r.starts_with('.'))
        };
        let mut bases = Vec::new();
        for a in &apps {
            let Some((c, f)) = self.class(a.class).zip(self.sources.get(a.source)) else {
                return;
            };
            let Some(ann) = c.ann(&["SpringBootApplication"]) else {
                return;
            };
            if ann.arg(&["scanBasePackageClasses"]).is_some() {
                return;
            }
            let named = self.texts(Some(a.class), ann, &["scanBasePackages"]);
            if ann.arg(&["scanBasePackages"]).is_some() && named.is_empty() {
                return;
            }
            if named.is_empty() {
                bases.push(f.facts.package.clone());
            }
            bases.extend(named);
        }
        // An auto-configuration may bring it in when it is another module's.
        let own = apps
            .iter()
            .any(|a| self.sources.get(a.source).is_some_and(|x| x.part == s.part));
        if own && !bases.iter().any(|b| under(&s.facts.package, b)) {
            out.push(warn(
                c.at,
                format!(
                    "Not found when the application starts: it looks in `{}`, this is in `{}`",
                    bases.join("`, `"),
                    s.facts.package
                ),
            ));
        }
    }

    fn check_member(&self, id: ClassId, c: &Class, m: &Member, out: &mut Vec<Problem>) {
        if m.kind != Kind::Method {
            return;
        }
        let kotlin = self.sources.get(id.0).is_some_and(|s| s.facts.kotlin);
        if let Some(a) = find(&m.anns, PROXIED) {
            let why = if m.mods.private {
                Some("private")
            } else if m.mods.fixed {
                Some("static")
            } else if m.mods.is_final && !kotlin {
                Some("final")
            } else {
                None
            };
            if let Some(w) = why {
                out.push(warn(
                    a.at,
                    format!("@{} does nothing on a {w} method", a.name),
                ));
            }
        }
        // `this.save()` goes around the proxy.
        for call in m.calls.iter().filter(|c| c.on == "this") {
            let same: Vec<&Member> = c
                .members
                .iter()
                .filter(|o| o.kind == Kind::Method && o.name == call.name)
                .collect();
            let Some(a) = same.first().and_then(|o| find(&o.anns, PROXIED)) else {
                continue;
            };
            let inside = a.name == "Transactional"
                && (find(&m.anns, &["Transactional"]).is_some()
                    || c.ann(&["Transactional"]).is_some())
                && !a.args.iter().any(|x| x.name == "propagation");
            if same.iter().all(|o| find(&o.anns, PROXIED).is_some())
                && !inside
                && m.name != call.name
            {
                out.push(warn(
                    call.at,
                    format!("@{} does nothing here: a call inside the same class does not go through Spring", a.name),
                ));
            }
        }
        if let Some(a) = find(&m.anns, &["Scheduled"]) {
            check_schedule(a, m, out);
        }
        if let Some(a) = find(&m.anns, &["Async"])
            && !m.ty.name.is_empty()
            && !matches!(m.ty.name.as_str(), "void" | "Unit")
            && !m.ty.name.contains("Future")
            && m.ty.name != "CompletionStage"
            && !m.ty.args.iter().any(|_| m.ty.name == "Deferred")
        {
            out.push(warn(
                a.at,
                format!(
                    "@Async gives nothing back for `{}`: return void or a CompletableFuture",
                    m.ty.name
                ),
            ));
        }
        if find(&m.anns, &["Bean"]).is_some() {
            if m.mods.private {
                out.push(error(m.at, "A @Bean method must not be private"));
            } else if m.mods.is_final
                && !kotlin
                && !m.mods.fixed
                && c.ann(&["Configuration"])
                    .is_some_and(|a| !a.says("proxyBeanMethods", "false"))
            {
                out.push(error(m.at, "A @Bean method must not be final"));
            }
        }
        for a in m.anns.iter().chain(&c.anns).filter(|a| a.name == "Profile") {
            if let Some((t, at)) = a.text(&["value"])
                && t.contains('&')
                && t.contains('|')
                && !t.contains('(')
            {
                out.push(error(
                    at,
                    "Put brackets around the parts: `&` and `|` cannot be mixed",
                ));
            }
        }
    }

    /// `@PathVariable` against the path, and paths that are there twice.
    fn check_paths(&self, i: usize, out: &mut Vec<Problem>) {
        let Some(s) = self.sources.get(i) else { return };
        for (j, c) in s.facts.classes.iter().enumerate() {
            for m in c.members.iter().filter(|m| m.kind == Kind::Method) {
                let paths: Vec<&str> = self
                    .endpoints
                    .iter()
                    .filter(|e| {
                        e.source == i && e.at == m.at && matches!(e.kind, "server" | "client")
                    })
                    .map(|e| e.path.as_str())
                    .collect();
                if paths.is_empty() || paths.iter().any(|p| p.contains('…') || p.contains("${")) {
                    continue;
                }
                for p in &m.params {
                    let Some(a) = find(&p.anns, &["PathVariable"]) else {
                        continue;
                    };
                    let named = a.arg(&["value", "name"]).is_some();
                    let name = self
                        .texts(Some((i, j)), a, &["value", "name"])
                        .into_iter()
                        .next();
                    if (named && name.is_none())
                        || a.says("required", "false")
                        || p.ty.name.ends_with("Map")
                    {
                        continue;
                    }
                    let name = name.unwrap_or_else(|| p.name.clone());
                    if !paths.iter().any(|x| variables(x).contains(&name)) {
                        let message = format!(
                            "The path `{}` has no `{{{name}}}`",
                            paths.first().unwrap_or(&"")
                        );
                        // Written as a text, it can be put right when one name is left over.
                        let said = a.text(&["value", "name"]);
                        let taken: Vec<String> = m
                            .params
                            .iter()
                            .filter_map(|o| {
                                let a = find(&o.anns, &["PathVariable"])?;
                                Some(
                                    a.text(&["value", "name"])
                                        .map_or(o.name.clone(), |t| t.0.to_owned()),
                                )
                            })
                            .collect();
                        let mut left = variables(paths.first().unwrap_or(&""));
                        left.retain(|v| !taken.contains(v));
                        let fix = match (said, left.as_slice()) {
                            (Some(_), [one]) => Some(Fix {
                                title: format!("Change to `{one}`"),
                                insert: one.clone(),
                            }),
                            _ => None,
                        };
                        out.push(Problem {
                            fix,
                            ..error(said.map_or(p.at, |t| t.1), message)
                        });
                    }
                }
            }
        }
        let mine = self
            .endpoints
            .iter()
            .filter(|e| e.source == i && e.kind == "server");
        for e in mine.filter(|e| !e.narrow && !e.path.contains('…')) {
            let twin = self.endpoints.iter().find(|o| {
                o.kind == "server"
                    && !o.narrow
                    && (o.source != e.source || o.at != e.at)
                    && o.method == e.method
                    && shape(&o.path) == shape(&e.path)
                    && self.sources.get(o.source).is_some_and(|x| {
                        !self.applications(s.part).is_empty()
                            && self.applications(s.part).iter().any(|a| {
                                self.sources
                                    .get(a.source)
                                    .and_then(|f| self.parts.get(f.part))
                                    .is_some_and(|p| p.reach.contains(&x.part))
                            })
                    })
            });
            if let Some(o) = twin {
                out.push(error(
                    e.at,
                    format!(
                        "`{} {}` is there twice: also in {}",
                        e.method, e.path, o.handler
                    ),
                ));
            }
        }
    }

    // ---- derived queries ----

    /// The entity a repository is for, if it is one of ours.
    #[must_use]
    pub fn entity_of(&self, id: ClassId) -> Option<ClassId> {
        let c = self.class(id)?;
        let is = self
            .beans
            .iter()
            .any(|b| b.class == id && b.kind == "repository");
        if !is {
            return None;
        }
        c.supers
            .iter()
            .find(|s| s.args.len() >= 2 || s.name.ends_with("Repository"))
            .and_then(|s| s.args.first())
            .and_then(|t| self.resolve(id.0, &t.full))
    }

    /// The fields of a class with those of what it extends; whether all are known.
    #[must_use]
    pub fn fields(&self, id: ClassId) -> (Vec<(String, crate::facts::Ty, usize)>, bool) {
        let (mut out, mut all) = (Vec::new(), true);
        let mut next = vec![id];
        let mut seen = BTreeSet::new();
        while let Some(id) = next.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(c) = self.class(id) else { continue };
            for m in &c.members {
                if m.kind == Kind::Field && !m.mods.fixed {
                    out.push((m.name.clone(), m.ty.clone(), id.0));
                } else if m.kind == Kind::Method
                    && m.params.is_empty()
                    && let Some(n) = m
                        .name
                        .strip_prefix("get")
                        .or_else(|| m.name.strip_prefix("is"))
                {
                    out.push((crate::model::short(n), m.ty.clone(), id.0));
                }
                if m.kind == Kind::Constructor {
                    out.extend(
                        m.params
                            .iter()
                            .map(|p| (p.name.clone(), p.ty.clone(), id.0)),
                    );
                }
            }
            for s in &c.supers {
                match self.resolve(id.0, &s.full) {
                    Some(up) => next.push(up),
                    None => {
                        all &= matches!(
                            s.name.as_str(),
                            "Serializable" | "Persistable" | "Comparable"
                        );
                    }
                }
            }
        }
        (out, all)
    }

    fn check_queries(&self, id: ClassId, c: &Class, out: &mut Vec<Problem>) {
        let Some(entity) = self.entity_of(id) else {
            return;
        };
        for m in c.members.iter().filter(|m| m.kind == Kind::Method) {
            if m.body
                || m.mods.fixed
                || m.anns.iter().any(|a| {
                    a.name.contains("Query")
                        || matches!(a.name.as_str(), "Procedure" | "Aggregation")
                })
            {
                continue;
            }
            for part in criteria(&m.name) {
                if self.has_property(entity, &part) == Some(false) {
                    let of = self.class(entity).map_or("", Class::simple);
                    out.push(error(
                        m.at,
                        format!(
                            "`{of}` has no `{}`: this query cannot be made",
                            crate::model::short(&part)
                        ),
                    ));
                }
            }
        }
    }

    /// Whether an entity has a property, `CustomerName` also as `customer.name`;
    /// `None` when that cannot be known.
    fn has_property(&self, id: ClassId, name: &str) -> Option<bool> {
        let (fields, all) = self.fields(id);
        let want = crate::model::short(name);
        let same = |n: &str| n == want || n.eq_ignore_ascii_case(name);
        if fields.iter().any(|(n, ..)| same(n)) {
            return Some(true);
        }
        let mut unsure = !all;
        let cuts = name
            .char_indices()
            .skip(1)
            .filter(|(_, c)| c.is_uppercase() || *c == '_')
            .map(|(i, _)| i);
        for cut in cuts {
            let (a, b) = name.split_at(cut);
            let b = b.trim_start_matches('_');
            for (_, ty, source) in fields.iter().filter(|(n, ..)| n.eq_ignore_ascii_case(a)) {
                let ty = ty.args.last().unwrap_or(ty);
                match self.resolve(*source, &ty.full) {
                    Some(next) => match self.has_property(next, b) {
                        Some(true) => return Some(true),
                        Some(false) => {}
                        None => unsure = true,
                    },
                    None => unsure = true,
                }
            }
        }
        if unsure { None } else { Some(false) }
    }

    // ---- configuration files ----

    /// The values a key takes, if they are a fixed set.
    #[must_use]
    pub fn values_of(&self, p: &Property, jars: &Jars) -> Vec<(String, String)> {
        if !p.values.is_empty() {
            return p.values.clone();
        }
        if matches!(p.ty.rsplit('.').next(), Some("Boolean" | "boolean")) {
            return ["true", "false"]
                .map(|v| (v.to_owned(), String::new()))
                .to_vec();
        }
        if p.ty.starts_with("java.") || p.ty.contains(['<', '[']) || !p.ty.contains('.') {
            return Vec::new();
        }
        let all: BTreeSet<_> = self.parts.iter().flat_map(|x| x.jars.clone()).collect();
        let all: Vec<_> = all.into_iter().collect();
        let first = match &p.origin {
            crate::meta::Origin::Library(j) => Some(j.as_path()),
            crate::meta::Origin::Own(..) => None,
        };
        jars.constants(&p.ty, first, &all)
            .iter()
            .map(|c| (c.to_lowercase().replace('_', "-"), String::new()))
            .collect()
    }

    /// The problems of a configuration file.
    #[must_use]
    pub fn check_config(&self, path: &str, c: &Config, yaml: bool, jars: &Jars) -> Vec<Problem> {
        let mut out = Vec::new();
        let part = self.configs.iter().find(|f| f.path == path).map(|f| f.part);
        let elsewhere = self.keys_from_elsewhere();
        let used = self.used_keys();
        let read = !self.keys.is_empty() && self.parts.iter().any(|p| !p.jars.is_empty());
        let mut seen: HashMap<(usize, String), Span> = HashMap::new();
        for e in &c.entries {
            if !e.item && seen.insert((e.doc, e.key.clone()), e.key_at).is_some() {
                out.push(Problem {
                    error: yaml,
                    ..warn(
                        e.key_at,
                        if yaml {
                            format!("`{}` is there twice: the application will not start", e.key)
                        } else {
                            format!("`{}` is there twice: the last one counts", e.key)
                        },
                    )
                });
            }
            if e.holds {
                continue;
            }
            if !elsewhere {
                for (key, has_default, from) in placeholders(&e.value) {
                    if !has_default && !from_outside(&key) && !self.is_set(&key, part.unwrap_or(0))
                    {
                        let quote = usize::from(e.value_at.to - e.value_at.from != e.value.len());
                        out.push(warn(
                            Span {
                                from: e.value_at.from + quote + from,
                                to: e.value_at.from + quote + from + key.len(),
                                ..e.value_at
                            },
                            format!("`{key}` is in no configuration file and has no default"),
                        ));
                    }
                }
            }
            if !read {
                continue;
            }
            let Some(p) = self.property(&e.key) else {
                if self.fresh {
                    out.extend(self.unknown(e, yaml, &used));
                }
                continue;
            };
            if let Some((why, instead)) = &p.gone {
                let mut m = format!("`{}` is not used any more", p.name);
                if let Some(i) = instead {
                    m = format!("{m}: use `{i}`");
                } else if !why.is_empty() {
                    m = format!("{m}. {why}");
                }
                out.push(Problem {
                    fix: instead.as_ref().and_then(|i| rename(&e.key, i, yaml)),
                    ..warn(e.key_at, m)
                });
            }
            // A value below a map or in a list has the type inside.
            let whole = canon(&p.name) == canon(&e.key) && !e.item && !e.key.contains('[');
            if !whole || e.value.is_empty() || p.open() {
                continue;
            }
            if let Some(w) = wrong(&p.ty, &e.value) {
                out.push(error(e.value_at, format!("`{}` takes {w}", p.name)));
            } else if !e.value.contains("${") {
                let fixed = p.values.is_empty() && !p.ty.starts_with("java.lang.");
                let own_enum = matches!(p.origin, crate::meta::Origin::Own(..));
                let values = if fixed || own_enum {
                    self.values_of(p, jars)
                } else {
                    Vec::new()
                };
                if !values.is_empty() && !values.iter().any(|(v, _)| canon(v) == canon(&e.value)) {
                    let list: Vec<&str> = values.iter().map(|(v, _)| v.as_str()).take(8).collect();
                    out.push(error(
                        e.value_at,
                        format!("`{}` takes one of: {}", p.name, list.join(", ")),
                    ));
                }
            }
        }
        out.sort_by_key(|p| p.at.from);
        out
    }

    /// Every key that code or another value reads by name.
    #[must_use]
    pub fn used_keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut text = |t: &str| {
            for (k, ..) in placeholders(t) {
                out.insert(canon(&k));
            }
        };
        for c in self.sources.iter().flat_map(|s| &s.facts.classes) {
            let anns = c.anns.iter().chain(
                c.members
                    .iter()
                    .flat_map(|m| m.anns.iter().chain(m.params.iter().flat_map(|p| &p.anns))),
            );
            for p in anns.flat_map(|a| &a.args).flat_map(|a| &a.items).flatten() {
                if let Piece::Text(t, _) = p {
                    text(t);
                }
            }
        }
        for e in self.configs.iter().flat_map(|c| &c.config.entries) {
            text(&e.value);
        }
        for c in self.sources.iter().flat_map(|s| &s.facts.classes) {
            for m in &c.members {
                for a in m
                    .anns
                    .iter()
                    .chain(&c.anns)
                    .filter(|a| a.name == "ConditionalOnProperty")
                {
                    let prefix = a.text(&["prefix"]).map_or("", |(t, _)| t);
                    for p in a
                        .arg(&["name", "value"])
                        .into_iter()
                        .flat_map(|a| &a.items)
                        .flatten()
                    {
                        if let Piece::Text(t, _) = p {
                            out.insert(canon(&if prefix.is_empty() {
                                t.clone()
                            } else {
                                format!("{prefix}.{t}")
                            }));
                        }
                    }
                }
                for call in m.calls.iter().filter(|c| c.name.contains("Property")) {
                    if let Some(Piece::Text(t, _)) = call.pieces.first().and_then(|p| p.first()) {
                        out.insert(canon(t));
                    }
                }
            }
        }
        out
    }

    fn unknown(
        &self,
        e: &crate::config::Entry,
        yaml: bool,
        used: &BTreeSet<String>,
    ) -> Option<Problem> {
        let c = canon(&e.key);
        if used.contains(&c) || used.iter().any(|u| c.starts_with(&format!("{u}."))) {
            return None;
        }
        let plain = e.key.split('[').next().unwrap_or(&e.key);
        let (parent, last) = plain.rsplit_once('.')?;
        let first = plain.split('.').next().unwrap_or_default();
        let ours = matches!(first, "spring" | "server" | "management");
        if !self.known_below(parent) && !ours {
            return None;
        }
        // The nearest key beside it is what was meant, if it is near enough.
        let below = format!("{}.", canon(parent));
        let near = self
            .keys
            .range(below.clone()..)
            .take_while(|(k, _)| k.starts_with(&below))
            .filter_map(|(_, p)| {
                let depth = parent.split('.').count();
                let name = p.name.split('.').nth(depth)?;
                Some((distance(&canon(name), &canon(last)), name))
            })
            .min()
            .filter(|(d, _)| *d > 0 && *d <= 2);
        let mut p = warn(
            e.key_at,
            if ours {
                format!("No library here knows `{}`", e.key)
            } else {
                format!("Nothing here reads `{}`", e.key)
            },
        );
        if let Some((_, name)) = near {
            p.message = format!("{}. Is it `{name}`?", p.message);
            p.fix = rename(&e.key, &format!("{parent}.{name}"), yaml);
        } else if let Some(k) = self
            .keys
            .iter()
            .filter(|(k, _)| k.len().abs_diff(c.len()) <= 2)
            .map(|(k, p)| (distance(k, &c), &p.name))
            .min()
            .filter(|(d, _)| *d > 0 && *d <= 2)
            .map(|(_, n)| n)
        {
            p.message = format!("{}. Is it `{k}`?", p.message);
            p.fix = rename(&e.key, k, yaml);
        }
        Some(p)
    }
}

/// The change of a key to another; in YAML only of its last part.
fn rename(from: &str, to: &str, yaml: bool) -> Option<Fix> {
    let title = format!("Change to `{to}`");
    if !yaml {
        return Some(Fix {
            title,
            insert: to.to_owned(),
        });
    }
    let (a, _) = from.rsplit_once('.')?;
    let (b, last) = to.rsplit_once('.')?;
    (canon(a) == canon(b)).then(|| Fix {
        title,
        insert: last.to_owned(),
    })
}

/// How many letters two words differ by.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut before = i;
        let mut left = i + 1;
        let mut next = vec![left];
        for (y, up) in b.iter().zip(row.iter().skip(1)) {
            left = (before + usize::from(x != *y)).min(left + 1).min(up + 1);
            before = *up;
            next.push(left);
        }
        row = next;
    }
    row.last().copied().unwrap_or(0)
}

/// The names in `{}` of a path.
#[must_use]
pub fn variables(path: &str) -> Vec<String> {
    path.split('{')
        .skip(1)
        .filter_map(|p| p.split([':', '}']).next())
        .map(|n| n.trim_start_matches('*').trim().to_owned())
        .collect()
}

/// A path with its variables all the same.
fn shape(path: &str) -> String {
    let mut out = String::new();
    let mut deep = 0;
    for c in join("", path).trim_end_matches('/').chars() {
        match c {
            '{' => {
                deep += 1;
                if deep == 1 {
                    out.push('*');
                }
            }
            '}' => deep -= 1,
            c if deep == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The properties a derived query name asks for: `findByNameAndAgeGreaterThan`
/// is `Name` and `Age`.
#[must_use]
pub fn criteria(name: &str) -> Vec<String> {
    const STARTS: &[&str] = &[
        "find", "read", "get", "query", "search", "stream", "count", "exists", "delete", "remove",
    ];
    // Longer before shorter.
    const ENDS: &[&str] = &[
        "IsGreaterThanEqual",
        "GreaterThanEqual",
        "IsLessThanEqual",
        "LessThanEqual",
        "IsGreaterThan",
        "GreaterThan",
        "IsLessThan",
        "LessThan",
        "IsStartingWith",
        "StartingWith",
        "StartsWith",
        "IsEndingWith",
        "EndingWith",
        "EndsWith",
        "IsNotContaining",
        "NotContaining",
        "NotContains",
        "IsContaining",
        "Containing",
        "Contains",
        "IsNotNull",
        "NotNull",
        "IsNotEmpty",
        "NotEmpty",
        "IsEmpty",
        "Empty",
        "IsNull",
        "Null",
        "IsNotLike",
        "NotLike",
        "IsLike",
        "Like",
        "IsBetween",
        "Between",
        "IsBefore",
        "Before",
        "IsAfter",
        "After",
        "IsNotIn",
        "NotIn",
        "IsIn",
        "In",
        "IsTrue",
        "True",
        "IsFalse",
        "False",
        "MatchesRegex",
        "Matches",
        "Regex",
        "IsNear",
        "Near",
        "IsWithin",
        "Within",
        "Exists",
        "IsNot",
        "Not",
        "Equals",
        "Is",
    ];
    if !STARTS.iter().any(|s| {
        name.strip_prefix(s)
            .is_some_and(|r| r.starts_with(char::is_uppercase))
    }) {
        return Vec::new();
    }
    let Some(i) = name.find("By").filter(|i| {
        name.get(i + 2..)
            .is_some_and(|r| r.starts_with(char::is_uppercase))
    }) else {
        return Vec::new();
    };
    let rest = name.get(i + 2..).unwrap_or_default();
    let (rest, order) = match rest.find("OrderBy") {
        Some(o) => (
            rest.get(..o).unwrap_or_default(),
            rest.get(o + 7..).unwrap_or_default(),
        ),
        None => (rest, ""),
    };
    let rest = rest.strip_suffix("AllIgnoreCase").unwrap_or(rest);
    let mut out: Vec<String> = split_words(rest, &["And", "Or"])
        .into_iter()
        .map(|p| {
            let p = p
                .strip_suffix("IgnoreCase")
                .or_else(|| p.strip_suffix("IgnoringCase"))
                .unwrap_or(&p)
                .to_owned();
            ENDS.iter()
                .find_map(|e| p.strip_suffix(e).filter(|r| !r.is_empty()))
                .unwrap_or(&p)
                .to_owned()
        })
        .collect();
    out.extend(split_words(order, &["Asc", "Desc"]));
    out.retain(|p| !p.is_empty());
    out
}

/// Splits where a word starts that is one of these, not inside another word
/// (`Order` has an `Or`).
pub(crate) fn split_words(text: &str, at: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut i = 0;
    while i < text.len() {
        let rest = text.get(i..).unwrap_or_default();
        if i > from
            && let Some(w) = at.iter().find(|w| {
                rest.strip_prefix(**w)
                    .is_some_and(|r| r.is_empty() || r.starts_with(char::is_uppercase))
            })
        {
            out.push(text.get(from..i).unwrap_or_default().to_owned());
            i += w.len();
            from = i;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push(text.get(from..).unwrap_or_default().to_owned());
    out
}

fn check_schedule(a: &Ann, m: &Member, out: &mut Vec<Problem>) {
    if !m.params.is_empty() {
        out.push(error(a.at, "A @Scheduled method takes no parameters"));
    }
    let given: Vec<&str> = [
        "cron",
        "fixedRate",
        "fixedRateString",
        "fixedDelay",
        "fixedDelayString",
    ]
    .into_iter()
    .filter(|n| a.arg(&[n]).is_some())
    .collect();
    match given.as_slice() {
        [] if a.arg(&["initialDelay", "initialDelayString"]).is_none() => {
            out.push(error(a.at, "Say when: cron, fixedRate or fixedDelay"));
        }
        [_, _, ..] => out.push(error(
            a.at,
            format!("Only one of {} can be given", given.join(" and ")),
        )),
        _ => {}
    }
    if let Some((t, at)) = a.text(&["cron"])
        && !t.contains("${")
        && !t.contains("#{")
        && let Some(why) = bad_cron(t)
    {
        out.push(error(at, why));
    }
}

/// What is wrong with a cron text, if anything.
#[must_use]
pub fn bad_cron(t: &str) -> Option<String> {
    const NAMES: &[(&str, u32, u32, &[&str])] = &[
        ("second", 0, 59, &[]),
        ("minute", 0, 59, &[]),
        ("hour", 0, 23, &[]),
        ("day", 1, 31, &[]),
        (
            "month",
            1,
            12,
            &[
                "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
            ],
        ),
        (
            "day of the week",
            0,
            7,
            &["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"],
        ),
    ];
    let t = t.trim();
    if t == "-"
        || [
            "@yearly",
            "@annually",
            "@monthly",
            "@weekly",
            "@daily",
            "@midnight",
            "@hourly",
        ]
        .contains(&t)
    {
        return None;
    }
    let parts: Vec<&str> = t.split_whitespace().collect();
    if parts.len() != 6 {
        return Some(format!(
            "A cron has 6 parts here (second minute hour day month weekday), this has {}",
            parts.len()
        ));
    }
    for (p, (name, low, high, words)) in parts.iter().zip(NAMES) {
        for one in p.split(',') {
            let (range, step) = one
                .split_once('/')
                .map_or((one, None), |(a, b)| (a, Some(b)));
            let number = |v: &str| {
                words
                    .iter()
                    .position(|w| w.eq_ignore_ascii_case(v))
                    .and_then(|i| u32::try_from(i).ok())
                    .map(|i| i + low)
                    .or_else(|| v.parse().ok())
            };
            let special = matches!(range, "*" | "?")
                || (matches!(*name, "day" | "day of the week") && range.contains(['L', 'W', '#']));
            let good = special
                || range
                    .splitn(2, '-')
                    .all(|v| number(v).is_some_and(|n| (*low..=*high).contains(&n)));
            if !good || step.is_some_and(|s| s.parse::<u32>().map_or(true, |s| s == 0)) {
                return Some(format!("`{one}` is no {name} ({low} to {high})"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn small_readers() {
        assert_eq!(
            placeholders("a ${x.y} ${z:1} ${q:${w}}"),
            [
                ("x.y".to_owned(), false, 4),
                ("z".to_owned(), true, 11),
                ("q".to_owned(), true, 18),
                ("w".to_owned(), false, 22)
            ]
        );
        assert_eq!(
            criteria("findTop3DistinctByNameAndOrderIdInOrderByCreatedAtDesc"),
            ["Name", "OrderId", "CreatedAt"]
        );
        assert_eq!(
            criteria("findByActiveTrueOrAgeGreaterThanEqual"),
            ["Active", "Age"]
        );
        assert!(criteria("findAll").is_empty());
        assert!(bad_cron("0 0 1 * * MON-FRI").is_none());
        assert!(bad_cron("0 */5 * * * ?").is_none());
        assert!(bad_cron("*/5 * * * *").is_some());
        assert!(bad_cron("0 61 * * * *").is_some());
        assert_eq!(shape("/a/{id:[0-9]{3}}/b"), "/a/*/b");
        assert_eq!(distance("datasorce", "datasource"), 1);
    }
}
