//! Small glob matcher for include and exclude filters.
//!
//! - `*` matches within one path segment, `?` one character.
//! - `**` matches any number of segments.
//! - A pattern without `/` matches the file name anywhere (`*.java`).
//! - A pattern ending in `/` matches everything under that directory.

/// Compiled set of patterns.
#[derive(Debug, Clone, Default)]
pub struct Globs {
    pats: Vec<Vec<String>>,
}

impl Globs {
    /// Reads the patterns; empty ones are left out.
    #[must_use]
    pub fn new(patterns: &[String]) -> Self {
        let pats = patterns
            .iter()
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .map(|p| {
                let p = p.trim_start_matches("./");
                let mut p = if p.contains('/') {
                    p.trim_start_matches('/').to_owned()
                } else {
                    format!("**/{p}")
                };
                if p.ends_with('/') {
                    p.push_str("**");
                }
                p.split('/').map(str::to_owned).collect()
            })
            .collect();
        Self { pats }
    }

    /// No pattern at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pats.is_empty()
    }

    /// Whether one of them takes `path`, whose parts are divided by `/`.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let segs: Vec<&str> = path.split('/').collect();
        self.pats.iter().any(|p| segments(p, &segs))
    }
}

fn segments(pat: &[String], path: &[&str]) -> bool {
    match pat.split_first() {
        None => path.is_empty(),
        Some((first, rest)) if first == "**" => {
            (0..=path.len()).any(|i| path.get(i..).is_some_and(|tail| segments(rest, tail)))
        }
        Some((first, rest)) => match path.split_first() {
            Some((seg, tail)) => segment(first.as_bytes(), seg.as_bytes()) && segments(rest, tail),
            None => false,
        },
    }
}

fn segment(p: &[u8], s: &[u8]) -> bool {
    // Iterative wildcard match with backtracking on the last `*`.
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        match p.get(pi) {
            Some(b'*') => {
                star = Some((pi, si));
                pi += 1;
            }
            Some(&c) if c == b'?' || c == s.get(si).copied().unwrap_or(0) => {
                pi += 1;
                si += 1;
            }
            _ => match star {
                Some((sp, ss)) => {
                    pi = sp + 1;
                    si = ss + 1;
                    star = Some((sp, ss + 1));
                }
                None => return false,
            },
        }
    }
    p.get(pi..).is_some_and(|r| r.iter().all(|c| *c == b'*'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(p: &[&str]) -> Globs {
        Globs::new(&p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn globs() {
        assert!(g(&["*.java"]).matches("a/b/C.java"));
        assert!(!g(&["*.java"]).matches("a/b/C.kt"));
        assert!(g(&["src/**/*.kt"]).matches("src/main/x/A.kt"));
        assert!(g(&["src/**/*.kt"]).matches("src/A.kt"));
        assert!(!g(&["src/**/*.kt"]).matches("lib/src/A.kt"));
        assert!(g(&["**/test/**"]).matches("svc/src/test/java/A.java"));
        assert!(g(&["build/"]).matches("build/x/y.txt"));
        assert!(g(&["Pay*Router.?ava"]).matches("x/PaymentRouter.java"));
        assert!(g(&[]).is_empty());
    }
}
