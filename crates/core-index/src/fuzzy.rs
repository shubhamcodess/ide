//! Fuzzy matching for file names and symbol names: the query's characters
//! must appear in order (case-insensitive); matches at word starts, camel
//! humps and in a row score higher, gaps and length score lower.

fn is_sep(c: char) -> bool {
    matches!(c, '/' | '\\' | '_' | '-' | '.' | ' ' | '$' | ':')
}

/// Score of `query` against `cand`, or `None` when it does not match.
/// `query` must already be lower case.
pub(crate) fn score(query: &[char], cand: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let mut qi = 0;
    let mut total = 0i32;
    let mut prev: Option<char> = None;
    let mut last_match: Option<usize> = None;
    let mut first: Option<usize> = None;
    for (i, c) in cand.chars().enumerate() {
        let Some(&q) = query.get(qi) else { break };
        let lc = c.to_lowercase().next().unwrap_or(c);
        if lc == q {
            let mut s = 10;
            match prev {
                None => s += 15,
                Some(p) if is_sep(p) => s += 12,
                Some(p) if p.is_lowercase() && c.is_uppercase() => s += 10,
                Some(p) if !p.is_ascii_digit() && c.is_ascii_digit() => s += 6,
                _ => {}
            }
            if let Some(l) = last_match {
                if l + 1 == i {
                    s += 8;
                } else {
                    s -= i32::try_from((i - l - 1).min(10)).unwrap_or(10);
                }
            }
            first.get_or_insert(i);
            total += s;
            last_match = Some(i);
            qi += 1;
        }
        prev = Some(c);
    }
    if qi < query.len() {
        return None;
    }
    let len = i32::try_from(cand.chars().count()).unwrap_or(i32::MAX);
    let start = i32::try_from(first.unwrap_or(0).min(20)).unwrap_or(20);
    Some(total - len / 8 - start / 2)
}

/// Score for a path: a match inside the file name wins over one spread
/// across directories.
pub(crate) fn score_path(query: &[char], path: &str) -> Option<i32> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if let Some(s) = score(query, name) {
        let exact_stem = name.split('.').next().is_some_and(|stem| {
            stem.chars()
                .flat_map(char::to_lowercase)
                .eq(query.iter().copied())
        });
        return Some(s + 1000 + if exact_stem { 500 } else { 0 });
    }
    score(query, path)
}

/// A name with wildcards: `*` stands for any letters or none, `?` for one.
/// It is found anywhere in the name, whatever the case; what fills the name
/// to its start or end is better.
pub(crate) struct Wild {
    parts: Vec<Vec<char>>,
    open_start: bool,
    open_end: bool,
}

impl Wild {
    /// `None` when the query has no wildcard.
    pub(crate) fn new(query: &str) -> Option<Self> {
        let q = query.trim();
        if !q.contains(['*', '?']) {
            return None;
        }
        Some(Self {
            parts: q
                .split('*')
                .map(prepare)
                .filter(|p| !p.is_empty())
                .collect(),
            open_start: q.starts_with('*'),
            open_end: q.ends_with('*'),
        })
    }

    pub(crate) fn score(&self, cand: &str) -> Option<i32> {
        let mut folded = String::with_capacity(cand.len());
        // One letter for one letter, so that places stay the same.
        folded.extend(cand.chars().map(|c| c.to_lowercase().next().unwrap_or(c)));
        let name: Vec<char> = folded.chars().collect();
        let fits = |part: &[char], at: usize| {
            name.get(at..at + part.len())
                .is_some_and(|n| n.iter().zip(part).all(|(n, p)| *p == '?' || n == p))
        };
        let mut from = 0;
        let mut first = None;
        for part in &self.parts {
            let at = (from..=name.len().checked_sub(part.len())?).find(|&i| fits(part, i))?;
            first.get_or_insert(at);
            from = at + part.len();
        }
        let ends = self
            .parts
            .last()
            .is_none_or(|p| name.len() >= p.len() && fits(p, name.len() - p.len()));
        let mut s = 200;
        if self.open_start || first == Some(0) {
            s += 60;
        }
        if self.open_end || ends {
            s += 60;
        }
        Some(s - i32::try_from(name.len().min(400)).unwrap_or(400) / 4)
    }

    /// As [`score_path`]: the name of the file, with or without its ending,
    /// wins over the folders. A pattern with `/` is one for the path.
    pub(crate) fn score_path(&self, path: &str) -> Option<i32> {
        if self.parts.iter().flatten().any(|c| *c == '/') {
            return self.score(path);
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        let best = self.score(name).max(self.score(stem));
        best.map(|s| s + 1000)
    }
}

/// Lower-cases a query into chars.
pub(crate) fn prepare(query: &str) -> Vec<char> {
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn wildcards() {
        let w = |q: &str| Wild::new(q).unwrap();
        assert!(Wild::new("Vet").is_none());
        let of = |q: &str, n: &str| w(q).score(n);
        assert!(of("*Controller", "VetController").is_some());
        assert!(of("vet*troller", "VetController").is_some());
        assert!(of("V?tCon*", "VetController").is_some());
        assert!(of("*Controller*Test", "VetController").is_none());
        assert!(of("Con*Vet", "VetController").is_none());
        assert!(of("*", "Any").is_some());
        assert!(of("a?????", "abc").is_none());
        // What ends as one wrote it stands before what goes on.
        assert!(of("*Controller", "VetController") > of("*Controller", "VetControllerTest"));
        assert!(of("Vet*", "VetResource") > of("Vet*", "MyVetResource"));
        let p = |q: &str, n: &str| w(q).score_path(n);
        assert!(
            p("*Controller", "a/VetController.java") > p("*Controller", "a/VetControllerTest.java")
        );
        assert!(p("*.kt", "a/b/Till.kt").is_some());
        assert!(p("*.kt", "a/b/Till.java").is_none());
        assert!(p("vets/*Resource", "vets/src/main/VetResource.java").is_some());
        assert!(p("vets*Resource", "vets/src/main/Resource.java").is_none());
    }

    #[test]
    fn ranks() {
        let q = prepare("PayRou");
        let a = score(&q, "PaymentRouter").unwrap_or_default();
        let b = score(&q, "PayloadRoutingTableUpdater").unwrap_or_default();
        assert!(a > b, "{a} vs {b}");
        assert!(score(&q, "Router").is_none());
        let q = prepare("prouter");
        let p1 = score_path(&q, "services/pay/src/main/java/com/acme/PaymentRouter.java");
        let p2 = score_path(&q, "pay/router/Other.java");
        assert!(p1.unwrap_or_default() > p2.unwrap_or_default());
        let q = prepare("router");
        assert!(
            score_path(&q, "a/Router.java").unwrap_or_default()
                > score_path(&q, "a/RouterFactory.java").unwrap_or_default()
        );
    }
}
