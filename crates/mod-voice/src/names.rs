//! The names of the project: "order service dot java" is `OrderService.java`
//! when there is such a file.

use std::collections::HashMap;

use serde::Serialize;

/// At most so many files are known by name.
pub const MOST: usize = 20_000;
/// So many names are told to the recogniser.
const TOLD: usize = 350;
/// Of these so many are folders, when folders are asked for.
const TOLD_FOLDERS: usize = 120;
/// Folders every project has: they are words the recogniser knows, and no news.
const PLAIN_FOLDERS: &[&str] = &[
    "src",
    "main",
    "test",
    "tests",
    "java",
    "kotlin",
    "resources",
    "com",
    "org",
    "net",
    "in",
    "io",
    "build",
    "target",
    "out",
    "bin",
    "lib",
    "docs",
    "gradle",
    "wrapper",
    "assets",
];
/// The longest name in words.
const LONGEST: usize = 6;
/// Shorter ones are not guessed at.
const GUESS_FROM: usize = 9;

/// A file one named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// The whole path.
    pub path: String,
    /// As it stands in the text now.
    pub said: String,
    pub lines: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Default)]
struct Name {
    /// How it is written.
    text: String,
    /// The files it is; more than one is not a file one can mean by it.
    paths: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Names {
    by: HashMap<String, Name>,
    /// Names of methods and the like, asked for as they are spoken.
    other: HashMap<String, Option<String>>,
    /// Folders to tell the recogniser, the ones nearest to the top first.
    folders: Vec<String>,
}

fn key(t: &str) -> String {
    t.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
/// `OrderService`, `order-service`, `order_service`: more words than one.
fn joined(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    c.windows(2).any(
        |w| matches!(w, [a, b] if (a.is_lowercase() && b.is_uppercase()) || matches!(b, '-' | '_')),
    )
}

impl Names {
    /// Of the files of the project, by whole path.
    #[must_use]
    pub fn of(paths: impl IntoIterator<Item = String>) -> Self {
        let mut by: HashMap<String, Name> = HashMap::new();
        for path in paths.into_iter().take(MOST) {
            let file = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
            let stem = file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s);
            let mut put = |text: &str| {
                let n = by.entry(key(text)).or_insert_with(|| Name {
                    text: text.to_owned(),
                    paths: Vec::new(),
                });
                if !n.paths.contains(&path) {
                    n.paths.push(path.clone());
                }
            };
            if stem != file && !stem.is_empty() {
                put(&file);
            }
            if joined(stem) {
                put(stem);
            }
        }
        by.remove("");
        Self {
            by,
            other: HashMap::new(),
            folders: Vec::new(),
        }
    }

    /// Also the folders these files lie in, below `roots`: for one who steers
    /// the window by voice, and names folders as often as files.
    #[must_use]
    pub fn with_folders(mut self, roots: &[String]) -> Self {
        let mut all: HashMap<String, (usize, String)> = HashMap::new();
        for path in self.by.values().flat_map(|n| &n.paths) {
            let Some(rel) = roots
                .iter()
                .find_map(|r| path.strip_prefix(r.trim_end_matches(['/', '\\'])))
            else {
                continue;
            };
            let parts: Vec<&str> = rel.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
            let above = parts.len().saturating_sub(1);
            for (deep, name) in parts.iter().take(above).enumerate() {
                let k = key(name);
                if k.len() < 3 || PLAIN_FOLDERS.contains(&k.as_str()) {
                    continue;
                }
                let at = all.entry(k).or_insert_with(|| (deep, (*name).to_owned()));
                at.0 = at.0.min(deep);
            }
        }
        let mut list: Vec<(usize, String)> = all.into_values().collect();
        list.sort_unstable();
        self.folders = list
            .into_iter()
            .take(TOLD_FOLDERS)
            .map(|(_, n)| n)
            .collect();
        self
    }

    /// The names the recogniser should expect, short paths first: they are
    /// the project's own more often than what is generated.
    #[must_use]
    pub fn told(&self) -> Vec<String> {
        let mut all: Vec<(&usize, &str)> = Vec::new();
        let sizes: Vec<(usize, &Name)> = self
            .by
            .values()
            .filter(|n| joined(&n.text) && !n.text.contains('.'))
            .map(|n| (n.paths.first().map_or(0, String::len), n))
            .collect();
        for (len, n) in &sizes {
            all.push((len, &n.text));
        }
        all.sort_unstable();
        let mut told = self.folders.clone();
        told.extend(
            all.into_iter()
                .take(TOLD - told.len().min(TOLD))
                .map(|(_, t)| t.to_owned()),
        );
        told
    }

    /// Words said before or after "method", "class" and the like that may be
    /// a name the index knows; each only once.
    #[must_use]
    pub fn asks(&self, text: &str) -> Vec<String> {
        const KINDS: &[&str] = &[
            "method",
            "function",
            "class",
            "interface",
            "field",
            "variable",
            "enum",
            "record",
            "constant",
            "bean",
            "test",
        ];
        const NOT: &[&str] = &[
            "the", "a", "an", "this", "that", "my", "our", "its", "and", "or", "in", "of", "to",
            "for", "called", "named", "rename", "open", "fix", "call", "calls", "look", "at",
            "with", "from", "is", "i", "we", "you",
        ];
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut out = Vec::new();
        let mut take = |list: &[&str]| {
            for n in 1..=list.len() {
                let Some(some) = list.get(..n) else { break };
                let k = key(&some.concat());
                if k.len() >= 4 && !self.by.contains_key(&k) && !self.other.contains_key(&k) {
                    out.push(k);
                }
            }
        };
        for (i, w) in words.iter().enumerate() {
            if !KINDS.contains(&key(w).as_str()) {
                continue;
            }
            let stop =
                |w: &&&str| NOT.contains(&key(w).as_str()) || w.ends_with(['.', ',', '?', '!']);
            let before: Vec<&str> = words
                .get(..i)
                .unwrap_or_default()
                .iter()
                .rev()
                .take_while(|w| !stop(w))
                .take(LONGEST)
                .copied()
                .collect();
            for n in 1..=before.len() {
                let mut some = before.get(..n).unwrap_or_default().to_vec();
                some.reverse();
                let k = key(&some.concat());
                if k.len() >= 4 && !self.by.contains_key(&k) && !self.other.contains_key(&k) {
                    // The longest one is asked too; short ones cost little.
                    take(&[&k]);
                }
            }
            let after: Vec<&str> = words
                .get(i + 1..)
                .unwrap_or_default()
                .iter()
                .skip_while(|w| matches!(key(w).as_str(), "called" | "named"))
                .take(LONGEST)
                .copied()
                .collect();
            let end = after
                .iter()
                .position(|w| ends(w))
                .map_or(after.len(), |e| e + 1);
            take(after.get(..end).unwrap_or_default());
        }
        out.sort_unstable();
        out.dedup();
        out.truncate(12);
        out
    }

    /// What the index answered to one of [`Self::asks`].
    pub fn learn(&mut self, asked: &str, answers: &[String]) {
        let name = answers
            .iter()
            .find(|n| key(n) == asked)
            .or_else(|| {
                answers
                    .iter()
                    .find(|n| asked.len() >= GUESS_FROM && near(&key(n), asked))
            })
            .cloned();
        self.other.insert(asked.to_owned(), name);
    }

    /// Writes the names in the text as they are, and tells which files they are.
    #[must_use]
    pub fn put(&self, text: &str, last: bool) -> (String, Vec<Found>) {
        let mut files: Vec<Found> = Vec::new();
        let lines: Vec<String> = text
            .split('\n')
            .map(|l| self.line(l, last, &mut files))
            .collect();
        (lines.join("\n"), files)
    }

    fn line(&self, text: &str, last: bool, files: &mut Vec<Found>) -> String {
        let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
        let mut out: Vec<String> = Vec::new();
        let mut i = 0;
        'words: while i < words.len() {
            for n in (1..=LONGEST.min(words.len() - i)).rev() {
                let Some(some) = words.get(i..i + n) else {
                    continue;
                };
                // A name does not go on over a pause.
                if some.iter().rev().skip(1).any(|w| ends(w)) {
                    continue;
                }
                let k = key(&some.concat());
                if k.len() < 3 {
                    continue;
                }
                let end = some.last().copied().unwrap_or("");
                let tail = end
                    .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
                    .is_empty();
                let mark: String = if tail {
                    String::new()
                } else {
                    end.chars()
                        .rev()
                        .take_while(|c| !c.is_alphanumeric())
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect()
                };
                if let Some(name) = self.known(&k, some, last) {
                    if let [path] = name.paths.as_slice()
                        && !files.iter().any(|f| f.path == *path)
                    {
                        files.push(Found {
                            path: path.clone(),
                            said: name.text.clone(),
                            lines: None,
                        });
                    }
                    out.push(format!("{}{mark}", name.text));
                    i += n;
                    continue 'words;
                }
                if let Some(Some(name)) = self.other.get(&k)
                    && (n > 1 || joined(name))
                {
                    out.push(format!("{name}{mark}"));
                    i += n;
                    continue 'words;
                }
            }
            if let Some(w) = words.get(i) {
                out.push((*w).to_owned());
            }
            i += 1;
        }
        out.join(" ")
    }

    /// The name that was said, or one that is nearly it.
    fn known(&self, k: &str, some: &[&str], last: bool) -> Option<&Name> {
        if let Some(n) = self.by.get(k) {
            return Some(n);
        }
        // "the order service" is not a name that begins with "the".
        let small = |w: &&str| w.len() <= 3 && w.chars().all(char::is_lowercase);
        if !last || k.len() < GUESS_FROM || some.first().is_some_and(small) {
            return None;
        }
        let dotted = some
            .last()
            .is_some_and(|w| w.trim_end_matches(['.', ',', '?', '!']).contains('.'));
        let mut only = None;
        for (other, n) in &self.by {
            if n.text.contains('.') == dotted
                && other.len().abs_diff(k.len()) <= 1
                && other.chars().next() == k.chars().next()
                && near(other, k)
            {
                if only.is_some() {
                    return None;
                }
                only = Some(n);
            }
        }
        only
    }
}

fn ends(w: &str) -> bool {
    w.ends_with(['.', ',', ';', ':', '?', '!'])
}

/// One letter apart at most.
fn near(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if b.len() - a.len() > 1 {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let rest = |l: &[char], from: usize| l.get(from..).unwrap_or_default().to_vec();
    if a.len() == b.len() {
        rest(&a, same + 1) == rest(&b, same + 1)
    } else {
        rest(&a, same) == rest(&b, same + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tidy::{Ways, meant};

    fn names() -> Names {
        Names::of(
            [
                "/p/src/main/java/shop/OrderService.java",
                "/p/src/main/kotlin/shop/InvoiceRepository.kt",
                "/p/src/main/java/shop/OrderController.java",
                "/p/src/main/java/shop/Order.java",
                "/p/a/src/main/resources/application.yaml",
                "/p/b/src/main/resources/application.yaml",
                "/p/pom.xml",
            ]
            .map(str::to_owned),
        )
    }
    const WAYS: Ways = Ways {
        tidy: true,
        code: true,
    };

    #[test]
    fn spoken_names_become_the_files() {
        let m = meant(
            "Open the order controller and look at lines twelve to 26 there",
            &names(),
            WAYS,
            true,
        );
        assert_eq!(
            m.text,
            "Open the OrderController and look at lines 12 to 26 there"
        );
        assert_eq!(
            m.files,
            [Found {
                path: "/p/src/main/java/shop/OrderController.java".into(),
                said: "OrderController".into(),
                lines: Some((12, 26)),
            }]
        );
        let m = meant(
            "lines 1 to 6 of invoice repository dot kt",
            &names(),
            WAYS,
            true,
        );
        assert_eq!(m.text, "Lines 1 to 6 of InvoiceRepository.kt");
        assert_eq!(m.files.first().and_then(|f| f.lines), Some((1, 6)));
        let m = meant(
            "In the order service.java, and the pom dot xml.",
            &names(),
            WAYS,
            true,
        );
        assert_eq!(m.text, "In the OrderService.java, and the pom.xml.");
        assert_eq!(m.files.len(), 2);
    }

    #[test]
    fn a_word_is_not_a_name_and_two_files_are_none() {
        let m = meant("Sort the order by date", &names(), WAYS, true);
        assert_eq!(
            (m.text.as_str(), m.files.len()),
            ("Sort the order by date", 0)
        );
        let m = meant("Change application dot yaml", &names(), WAYS, true);
        assert_eq!(
            (m.text.as_str(), m.files.len()),
            ("Change application.yaml", 0)
        );
    }

    #[test]
    fn a_name_nearly_right_is_found_at_the_end() {
        let said = "Fix the order controler now";
        assert_eq!(meant(said, &names(), WAYS, false).text, said);
        assert_eq!(
            meant(said, &names(), WAYS, true).text,
            "Fix the OrderController now"
        );
    }

    #[test]
    fn methods_are_asked_of_the_index() {
        let mut n = names();
        let said = "rename the get oder total method in order service";
        let asks = n.asks(said);
        assert!(asks.contains(&"getodertotal".to_owned()), "{asks:?}");
        for a in asks {
            n.learn(&a, &["getOrderTotal".to_owned()]);
        }
        assert!(n.asks(said).is_empty());
        assert_eq!(
            meant(said, &n, WAYS, true).text,
            "Rename the getOrderTotal method in OrderService"
        );
    }

    #[test]
    fn the_recogniser_is_told_the_joined_names() {
        let t = names().told();
        assert_eq!(t.len(), 3);
        assert!(t.contains(&"OrderService".to_owned()));
    }

    #[test]
    fn folders_are_told_when_one_steers() {
        let n = Names::of(
            [
                "/p/microservices/order-service/src/main/java/shop/OrderService.java",
                "/p/microservices/billing/src/main/kotlin/shop/Tax.kt",
                "/p/README.md",
            ]
            .map(str::to_owned),
        )
        .with_folders(&["/p/".to_owned()]);
        assert_eq!(
            n.told(),
            [
                "microservices",
                "billing",
                "order-service",
                "shop",
                "OrderService"
            ]
        );
        // What is written into a message is not changed by them.
        assert_eq!(
            meant("the micro services", &n, WAYS, true).text,
            "The micro services"
        );
    }
}
