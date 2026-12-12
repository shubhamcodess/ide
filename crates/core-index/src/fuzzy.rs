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
    use super::*;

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
