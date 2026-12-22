//! Types, names and annotations.

use tree_sitter::Node;

use super::{Conv, field, kids};

/// Kotlin's own words that are plain names in Java.
pub(super) fn word(name: &str) -> String {
    const HARD: &[&str] = &[
        "as",
        "fun",
        "in",
        "is",
        "object",
        "typealias",
        "typeof",
        "val",
        "var",
        "when",
    ];
    if HARD.contains(&name) || name.contains('$') {
        format!("`{name}`")
    } else {
        name.to_owned()
    }
}

pub(super) fn primitive(java: &str) -> Option<&'static str> {
    Some(match java {
        "int" => "Int",
        "long" => "Long",
        "short" => "Short",
        "byte" => "Byte",
        "char" => "Char",
        "boolean" => "Boolean",
        "float" => "Float",
        "double" => "Double",
        _ => return None,
    })
}

/// Whether a well-known annotation takes several values here, where others take one.
fn takes_many(annotation: &str, key: &str) -> bool {
    match key {
        "value" => {
            (annotation.ends_with("Mapping") && annotation != "Mapping")
                || matches!(
                    annotation,
                    "Cacheable"
                        | "CacheEvict"
                        | "CachePut"
                        | "ComponentScan"
                        | "Import"
                        | "ExtendWith"
                        | "ConditionalOnClass"
                )
        }
        "name" => matches!(
            annotation,
            "ConditionalOnProperty" | "Bean" | "ConditionalOnClass"
        ),
        _ => false,
    }
}

/// Collections of which Kotlin has one type to read and one to change.
const TWO: &[&str] = &[
    "List",
    "Set",
    "Map",
    "Collection",
    "Iterable",
    "Iterator",
    "ListIterator",
];

/// How many type arguments well-known types take, for raw uses.
fn arity(name: &str) -> usize {
    match name {
        "List" | "Set" | "Collection" | "Iterable" | "Iterator" | "ArrayList" | "LinkedList"
        | "HashSet" | "Class" | "Comparable" | "Comparator" | "Optional" | "Stream"
        | "Supplier" | "Consumer" | "Predicate" | "Callable" | "Future" | "CompletableFuture"
        | "ThreadLocal" | "ResponseEntity" | "Queue" | "Deque" | "Enum" => 1,
        "Map" | "HashMap" | "LinkedHashMap" | "TreeMap" | "Function" | "Entry" | "BiConsumer"
        | "ConcurrentHashMap" => 2,
        _ => 0,
    }
}

impl Conv<'_> {
    /// The last name of a type, without arguments; `[]` for arrays.
    pub(super) fn simple(&self, n: Node<'_>) -> String {
        match n.kind() {
            "array_type" => format!(
                "{}{}",
                field(n, "element")
                    .map(|e| self.simple(e))
                    .unwrap_or_default(),
                field(n, "dimensions").map_or("[]", |d| self.t(d))
            ),
            "generic_type" | "annotated_type" => kids(n)
                .into_iter()
                .find(|k| !k.kind().ends_with("annotation"))
                .map(|k| self.simple(k))
                .unwrap_or_default(),
            _ => self
                .t(n)
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned(),
        }
    }

    pub(super) fn ty(&self, n: Node<'_>) -> String {
        match n.kind() {
            "void_type" => "Unit".to_owned(),
            "array_type" => {
                let e = field(n, "element");
                let dims = field(n, "dimensions").map_or(1, |d| self.t(d).matches('[').count());
                let mut out = e.map(|e| self.ty(e)).unwrap_or_default();
                let mut left = dims;
                if e.is_some_and(|e| primitive(self.t(e)).is_some()) {
                    out.push_str("Array");
                    left -= 1;
                }
                for _ in 0..left {
                    out = format!("Array<{out}>");
                }
                out
            }
            "generic_type" => {
                let k = kids(n);
                let base = k.first().map(|b| self.t(*b)).unwrap_or_default();
                let args: Vec<String> = k
                    .get(1)
                    .map(|a| kids(*a))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|a| self.arg(a))
                    .collect();
                if args.is_empty() {
                    return self.named(base);
                }
                // Java's maps take `null` as a value of any kind.
                let mut args = args;
                if base.ends_with("Map")
                    && let [_, v] = args.as_mut_slice()
                    && v == "Any"
                {
                    v.push('?');
                }
                format!("{}<{}>", self.bare(base), args.join(", "))
            }
            "annotated_type" => kids(n)
                .into_iter()
                .rfind(|k| !k.kind().ends_with("annotation"))
                .map(|k| self.ty(k))
                .unwrap_or_default(),
            _ => self.named(self.t(n)),
        }
    }

    fn arg(&self, n: Node<'_>) -> String {
        if n.kind() != "wildcard" {
            return self.ty(n);
        }
        let of = kids(n)
            .into_iter()
            .rfind(|k| !matches!(k.kind(), "super" | "marker_annotation" | "annotation"));
        match of {
            None => "*".to_owned(),
            Some(t)
                if self.t(n).contains("super") && kids(n).iter().any(|k| k.kind() == "super") =>
            {
                format!("in {}", self.ty(t))
            }
            Some(t) => format!("out {}", self.ty(t)),
        }
    }

    /// A type name without arguments, as a type.
    pub(super) fn named(&self, java: &str) -> String {
        let stars = arity(java.rsplit('.').next().unwrap_or_default());
        let base = self.bare(java);
        let language = matches!(
            java,
            "Class" | "Comparable" | "Iterable" | "Enum" | "ThreadLocal"
        );
        let foreign = !language
            && !java.contains('.')
            && match self.imports.get(java) {
                Some(i) => !i.starts_with("java.") && !i.starts_with("org.springframework.http."),
                None => self.imports.get("util").is_none_or(|i| i != "java.util"),
            };
        if stars == 0 || foreign || self.interfaces.contains(java) || self.enums.contains_key(java)
        {
            base
        } else {
            format!("{base}<{}>", vec!["*"; stars].join(", "))
        }
    }

    /// The Kotlin name for a Java type's name.
    pub(super) fn bare(&self, java: &str) -> String {
        if let Some(p) = primitive(java) {
            return p.to_owned();
        }
        let short = java
            .strip_prefix("java.util.")
            .or_else(|| java.strip_prefix("java.lang."))
            .unwrap_or(java);
        match short {
            "Integer" => "Int".to_owned(),
            "Character" => "Char".to_owned(),
            "Object" => "Any".to_owned(),
            "Map.Entry" | "Entry" if self.changes => "MutableMap.MutableEntry".to_owned(),
            "Entry" => "Map.Entry".to_owned(),
            s if TWO.contains(&s) && self.changes => format!("Mutable{s}"),
            s if TWO.contains(&s)
                || matches!(
                    s,
                    "String" | "Long" | "Double" | "Float" | "Short" | "Byte" | "Boolean"
                ) =>
            {
                s.to_owned()
            }
            _ => java.split('.').map(word).collect::<Vec<_>>().join("."),
        }
    }

    /// An annotation, or `None` when Kotlin says it another way.
    pub(super) fn annotation(&mut self, n: Node<'_>, target: &str) -> Option<String> {
        let name = self.name(n);
        let short = name.rsplit('.').next().unwrap_or_default();
        let args = field(n, "arguments");
        let to = if target.is_empty() {
            String::new()
        } else {
            format!("{target}:")
        };
        match short {
            "Override"
            | "FunctionalInterface"
            | "Nullable"
            | "NonNull"
            | "Nonnull"
            | "CheckForNull" => return None,
            "Deprecated" => return Some("@Deprecated(\"\")".to_owned()),
            "Documented" => return Some("@MustBeDocumented".to_owned()),
            "SuppressWarnings" => {
                let all = args
                    .map_or("", |a| self.t(a))
                    .replace("\"unchecked\"", "\"UNCHECKED_CAST\"")
                    .replace("\"deprecation\"", "\"DEPRECATION\"")
                    .replace(['{', '}'], "");
                return Some(format!("@Suppress{all}"));
            }
            "Retention" => {
                let what = args
                    .map_or("", |a| self.t(a))
                    .trim_matches(['(', ')'])
                    .rsplit('.')
                    .next()
                    .unwrap_or_default();
                let what = if what == "CLASS" { "BINARY" } else { what };
                return Some(format!("@Retention(AnnotationRetention.{what})"));
            }
            "Target" => {
                let all: Vec<String> = args
                    .map_or("", |a| self.t(a))
                    .split(',')
                    .filter_map(|x| {
                        x.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.')
                            .rsplit('.')
                            .next()
                    })
                    .filter(|x| !x.is_empty())
                    .map(|x| {
                        let k = match x {
                            "TYPE" => "CLASS",
                            "METHOD" => "FUNCTION",
                            "PARAMETER" => "VALUE_PARAMETER",
                            "ANNOTATION_TYPE" => "ANNOTATION_CLASS",
                            "PACKAGE" => "FILE",
                            "TYPE_USE" => "TYPE",
                            other => other,
                        };
                        format!("AnnotationTarget.{k}")
                    })
                    .collect();
                return Some(format!("@Target({})", all.join(", ")));
            }
            _ => {}
        }
        let was = std::mem::replace(&mut self.annotation, true);
        let inside = args
            .map(|a| self.annotation_args(a, short))
            .unwrap_or_default();
        self.annotation = was;
        Some(format!("@{to}{name}{inside}"))
    }

    fn annotation_args(&mut self, args: Node<'_>, of: &str) -> String {
        /// Parameters of well-known annotations that take several values.
        const MANY: &[&str] = &[
            "produces",
            "consumes",
            "method",
            "path",
            "params",
            "headers",
            "exclude",
            "classes",
            "basePackages",
            "basePackageClasses",
            "cascade",
            "topics",
            "properties",
            "groups",
            "uniqueConstraints",
            "indexes",
            "tags",
            "qualifiedByName",
            "qualifiedBy",
            "controllers",
            "excludeAutoConfiguration",
            "initializers",
            "activeProfiles",
            "uses",
            "imports",
            "queues",
            "bindings",
            "names",
            "attributePaths",
            "scripts",
            "statements",
            "responses",
            "profiles",
            "excludeFilters",
            "includeFilters",
            "columnNames",
            "rollbackFor",
            "noRollbackFor",
            "cacheNames",
            "security",
            "parameters",
            "content",
        ];
        let all: Vec<String> = kids(args)
            .into_iter()
            .map(|a| match a.kind() {
                "element_value_pair" => {
                    let key = field(a, "key").map_or("", |k| self.t(k));
                    let v = field(a, "value");
                    let many = (MANY.contains(&key) || takes_many(of, key))
                        && v.is_some_and(|v| v.kind() != "element_value_array_initializer");
                    let v = v.map(|v| self.annotation_value(v)).unwrap_or_default();
                    if many {
                        format!("{key} = [{v}]")
                    } else {
                        format!("{key} = {v}")
                    }
                }
                // `value` takes any number of values without brackets.
                "element_value_array_initializer" => kids(a)
                    .into_iter()
                    .map(|v| self.annotation_value(v))
                    .collect::<Vec<_>>()
                    .join(", "),
                _ => self.annotation_value(a),
            })
            .collect();
        format!("({})", all.join(", "))
    }

    pub(super) fn annotation_value(&mut self, n: Node<'_>) -> String {
        match n.kind() {
            "element_value_array_initializer" => {
                let all: Vec<String> = kids(n)
                    .into_iter()
                    .map(|v| self.annotation_value(v))
                    .collect();
                format!("[{}]", all.join(", "))
            }
            "annotation" | "marker_annotation" => {
                let s = self.annotation(n, "").unwrap_or_default();
                let s = s.trim_start_matches('@').to_owned();
                if s.ends_with(')') {
                    s
                } else {
                    format!("{s}()")
                }
            }
            _ => self.expr(n),
        }
    }
}
