//! Turns a regular expression into a trigram query (after Russ Cox's
//! "Regular Expression Matching with a Trigram Index"), simplified: we track
//! for each sub-expression a small set of exact strings it can match when
//! that set is known, and otherwise a query over trigrams that every match
//! must contain. Everything is ASCII case-folded, like the index.

use regex_syntax::hir::{Class, Hir, HirKind};

/// A trigram query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    /// No constraint.
    All,
    /// Documents containing this trigram.
    Tri(u32),
    /// All of these.
    And(Vec<Plan>),
    /// Any of these.
    Or(Vec<Plan>),
}

const MAX_SET: usize = 16;
const MAX_CLASS: usize = 8;

/// Exact strings, or unknown.
type Exact = Option<Vec<Vec<u8>>>;

struct Info {
    exact: Exact,
    plan: Plan,
}

fn fold(v: &mut Vec<Vec<u8>>) {
    for s in v.iter_mut() {
        s.make_ascii_lowercase();
    }
    v.sort();
    v.dedup();
}

fn and(a: Plan, b: Plan) -> Plan {
    match (a, b) {
        (Plan::All, x) | (x, Plan::All) => x,
        (Plan::And(mut x), Plan::And(y)) => {
            x.extend(y);
            Plan::And(x)
        }
        (Plan::And(mut x), y) | (y, Plan::And(mut x)) => {
            x.push(y);
            Plan::And(x)
        }
        (x, y) => Plan::And(vec![x, y]),
    }
}

fn or(parts: Vec<Plan>) -> Plan {
    if parts.contains(&Plan::All) || parts.is_empty() {
        return Plan::All;
    }
    if parts.len() == 1 {
        return parts.into_iter().next().unwrap_or(Plan::All);
    }
    Plan::Or(parts)
}

/// The trigram query that a string implies.
fn of_string(s: &[u8]) -> Plan {
    let mut tris: Vec<u32> = s
        .windows(3)
        .filter(|w| !w.iter().any(|b| *b == b'\n' || *b == b'\r'))
        .map(|w| (u32::from(w[0]) << 16) | (u32::from(w[1]) << 8) | u32::from(w[2]))
        .collect();
    tris.sort_unstable();
    tris.dedup();
    match tris.len() {
        0 => Plan::All,
        1 => Plan::Tri(tris[0]),
        _ => Plan::And(tris.into_iter().map(Plan::Tri).collect()),
    }
}

fn of_set(set: &[Vec<u8>]) -> Plan {
    or(set.iter().map(|s| of_string(s)).collect())
}

/// Collapses an info's exact set into its plan.
fn settle(info: Info) -> Plan {
    match info.exact {
        Some(set) => and(info.plan, of_set(&set)),
        None => info.plan,
    }
}

fn class_strings(class: &Class) -> Exact {
    let mut out = Vec::new();
    match class {
        Class::Unicode(c) => {
            for r in c.iter() {
                let (s, e) = (u32::from(r.start()), u32::from(r.end()));
                if (e - s) as usize + out.len() >= MAX_CLASS {
                    return None;
                }
                for cp in s..=e {
                    let ch = char::from_u32(cp)?;
                    let mut buf = [0u8; 4];
                    out.push(ch.encode_utf8(&mut buf).as_bytes().to_vec());
                }
            }
        }
        Class::Bytes(c) => {
            for r in c.iter() {
                if usize::from(r.end() - r.start()) + out.len() >= MAX_CLASS {
                    return None;
                }
                for b in r.start()..=r.end() {
                    out.push(vec![b]);
                }
            }
        }
    }
    fold(&mut out);
    // A class that folds to more than a few strings tells us little.
    (out.len() <= 4).then_some(out)
}

fn cross(a: &[Vec<u8>], b: &[Vec<u8>]) -> Exact {
    if a.len() * b.len() > MAX_SET {
        return None;
    }
    let mut out = Vec::with_capacity(a.len() * b.len());
    for x in a {
        for y in b {
            let mut s = x.clone();
            s.extend_from_slice(y);
            out.push(s);
        }
    }
    fold(&mut out);
    Some(out)
}

fn analyze(hir: &Hir) -> Info {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Info {
            exact: Some(vec![Vec::new()]),
            plan: Plan::All,
        },
        HirKind::Literal(lit) => {
            let mut v = vec![lit.0.to_vec()];
            fold(&mut v);
            Info {
                exact: Some(v),
                plan: Plan::All,
            }
        }
        HirKind::Class(c) => Info {
            exact: class_strings(c),
            plan: Plan::All,
        },
        HirKind::Capture(c) => analyze(&c.sub),
        HirKind::Repetition(rep) => {
            if rep.min == 0 {
                Info {
                    exact: None,
                    plan: Plan::All,
                }
            } else {
                let sub = analyze(&rep.sub);
                if rep.min == 1 && rep.max == Some(1) {
                    sub
                } else {
                    Info {
                        exact: None,
                        plan: settle(sub),
                    }
                }
            }
        }
        HirKind::Concat(parts) => {
            let mut plan = Plan::All;
            let mut exact: Vec<Vec<u8>> = vec![Vec::new()];
            for p in parts {
                let info = analyze(p);
                match info.exact.as_ref().and_then(|e| cross(&exact, e)) {
                    Some(next) => {
                        plan = and(plan, info.plan);
                        exact = next;
                    }
                    None => {
                        plan = and(plan, of_set(&exact));
                        exact = vec![Vec::new()];
                        match info.exact {
                            // Too many combinations: restart from this part.
                            Some(e) => {
                                plan = and(plan, info.plan);
                                exact = e;
                            }
                            None => plan = and(plan, info.plan),
                        }
                    }
                }
            }
            Info {
                exact: Some(exact),
                plan,
            }
        }
        HirKind::Alternation(alts) => {
            let infos: Vec<Info> = alts.iter().map(analyze).collect();
            let total: usize = infos
                .iter()
                .map(|i| i.exact.as_ref().map_or(usize::MAX / 2, Vec::len))
                .sum();
            if total <= MAX_SET && infos.iter().all(|i| i.plan == Plan::All) {
                let mut set: Vec<Vec<u8>> = infos
                    .into_iter()
                    .filter_map(|i| i.exact)
                    .flatten()
                    .collect();
                fold(&mut set);
                Info {
                    exact: Some(set),
                    plan: Plan::All,
                }
            } else {
                Info {
                    exact: None,
                    plan: or(infos.into_iter().map(settle).collect()),
                }
            }
        }
    }
}

/// The trigram plan for a parsed regex.
pub(crate) fn plan(hir: &Hir) -> Plan {
    simplify(settle(analyze(hir)))
}

fn simplify(p: Plan) -> Plan {
    match p {
        Plan::And(parts) => {
            let mut v: Vec<Plan> = parts
                .into_iter()
                .map(simplify)
                .filter(|p| *p != Plan::All)
                .collect();
            v.sort_by_key(|p| match p {
                Plan::Tri(t) => *t,
                _ => u32::MAX,
            });
            v.dedup();
            match v.len() {
                0 => Plan::All,
                1 => v.into_iter().next().unwrap_or(Plan::All),
                _ => Plan::And(v),
            }
        }
        Plan::Or(parts) => or(parts.into_iter().map(simplify).collect()),
        p => p,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(re: &str) -> Plan {
        let hir = regex_syntax::ParserBuilder::new()
            .build()
            .parse(re)
            .unwrap_or_else(|e| unreachable!("{e}"));
        plan(&hir)
    }

    fn t(s: &str) -> Plan {
        let b = s.as_bytes();
        Plan::Tri((u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]))
    }

    #[test]
    fn plans() {
        assert_eq!(p("abcd"), Plan::And(vec![t("abc"), t("bcd")]));
        assert_eq!(p("ABC"), t("abc"));
        assert_eq!(p("(?i)abc"), t("abc"));
        assert_eq!(p("ab"), Plan::All);
        assert_eq!(p("a.*b"), Plan::All);
        assert_eq!(p("abc.*xyz"), Plan::And(vec![t("abc"), t("xyz")]));
        assert_eq!(p("abc|xyz"), Plan::Or(vec![t("abc"), t("xyz")]));
        assert_eq!(
            p("fo[ox]bar"),
            Plan::Or(vec![
                Plan::And(vec![t("bar"), t("foo"), t("oba"), t("oob")]),
                Plan::And(vec![t("bar"), t("fox"), t("oxb"), t("xba")]),
            ])
        );
        assert_eq!(p("(abc)+"), t("abc"));
        assert_eq!(p("(abc)?def"), t("def"));
        assert_eq!(
            p(r"\w+Router"),
            Plan::And(vec![t("out"), t("rou"), t("ter"), t("ute")])
        );
        assert_eq!(
            p(r"^import\s"),
            Plan::And(vec![t("imp"), t("mpo"), t("ort"), t("por")])
        );
    }
}
