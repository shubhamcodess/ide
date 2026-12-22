//! SQL as databases write it: the words most of them share, and what is left open.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

const KEYWORDS: &str = " add after all alter always analyze and any as asc authorization before begin between by cascade case cast check collate column comment commit concurrently conflict constraint create cross current current_date current_time current_timestamp current_user cursor data database declare default deferrable deferred delete delimiter desc distinct do drop each else elsif end engine escape except exception execute exists explain extension fetch first for foreign from full function generated grant group having identity if ignore ilike in index inherits initially inner insert instead intersect interval into is isnull join key language lateral left level like limit local lock loop materialized merge minus natural new next no not nothing notnull null nulls of offset old on only or order out outer over owner partition perform policy primary procedure raise range recursive references refresh rename replace restrict return returning returns revoke right role rollback row rows schema security select sequence set share similar some start storage table tablespace temp temporary then to transaction trigger truncate type union unique unlogged until update use user using values view volatile when where while window with within without work ";
const TYPES: &str = " array bigint bigserial binary bit blob bool boolean box bytea char character cidr clob date datetime dec decimal double enum float float4 float8 geometry inet int int2 int4 int8 integer json jsonb long longblob longtext mediumint mediumtext money nchar nclob number numeric nvarchar nvarchar2 oid precision raw real rowid serial smallint smallserial text time timestamp timestamptz timetz tinyint tinytext tsquery tsvector uuid varbinary varchar varchar2 varying xml year zone ";

fn listed(list: &str, word: &str) -> bool {
    list.contains(&format!(" {word} "))
}

struct Statement {
    start: usize,
    /// The first words, for the outline: small letters, and where they are.
    words: Vec<(String, usize, usize)>,
}

struct Sql<'t> {
    s: Scan<'t>,
    /// MySQL writes `\'` inside a text.
    backslash: bool,
    parens: Vec<usize>,
    statement: Option<Statement>,
    /// The `$tag$` a function's body is in.
    dollar: Option<(String, usize)>,
    /// `delimiter //`: what ends a statement in MySQL scripts.
    delimiter: String,
    last: usize,
}

pub(crate) fn read(text: &str) -> Reading {
    let first = pass(text, false);
    // An odd quote may only be one with a backslash before it.
    if text.contains("\\'") && first.notes.iter().any(|n| n.message.contains("last quote")) {
        let second = pass(text, true);
        if second.notes.len() < first.notes.len() {
            return second;
        }
    }
    first
}

fn pass(text: &str, backslash: bool) -> Reading {
    let mut q = Sql {
        s: Scan::new(text),
        backslash,
        parens: Vec::new(),
        statement: None,
        dollar: None,
        delimiter: ";".to_owned(),
        last: 0,
    };
    q.run();
    q.s.out
}

impl Sql<'_> {
    fn run(&mut self) {
        while !self.s.done() {
            self.s.while_(|b| b.is_ascii_whitespace());
            if self.s.done() {
                break;
            }
            let at = self.s.at;
            let next = self.s.byte(at + 1);
            let b = self.s.here();
            let line_start = self
                .s
                .slice(0, at)
                .rfind('\n')
                .is_none_or(|n| self.s.slice(n, at).trim().is_empty());
            if b == b'-' && next == b'-' {
                self.s.comment();
                continue;
            }
            if b == b'#' && line_start && self.statement.is_none() {
                self.s.comment();
                continue;
            }
            if b == b'/' && next == b'*' {
                self.block_comment();
                continue;
            }
            // `\d` of psql and its like.
            if b == b'\\' && line_start {
                let end = self.s.line_end(at);
                self.s.paint(at, end, TokenKind::Annotation);
                self.s.at = end;
                continue;
            }
            if self.dollar.is_none() && self.s.rest().starts_with(self.delimiter.as_str()) {
                self.s.at += self.delimiter.len();
                self.end_statement(at);
                continue;
            }
            if self.statement.is_none() {
                self.statement = Some(Statement {
                    start: at,
                    words: Vec::new(),
                });
            }
            match b {
                b'\'' => self.quoted(b'\'', TokenKind::String),
                b'"' => self.quoted(b'"', TokenKind::Property),
                b'`' => self.quoted(b'`', TokenKind::Property),
                b'(' => {
                    self.parens.push(at);
                    self.s.at += 1;
                }
                b')' => {
                    self.s.at += 1;
                    match self.parens.pop() {
                        Some(open) => self.s.out.folds.push((open, at + 1, FoldKind::Region)),
                        None => self.s.say(at, at + 1, "This `)` closes nothing"),
                    }
                }
                b'$' if next == b'{' => {
                    let end = self.s.line_end(at);
                    let stop = self.s.slice(at, end).find('}').map_or(end, |n| at + n + 1);
                    self.s.paint(at, stop, TokenKind::Constant);
                    self.s.at = stop;
                }
                b'$' => self.dollars(),
                // `:name` and `@name`; `::` is a cast.
                b':' if next == b':' => self.s.at += 2,
                b':' | b'@' if next.is_ascii_alphabetic() || next == b'_' || next == b'@' => {
                    self.s.at += 1;
                    self.s
                        .while_(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'@'));
                    self.s.paint(at, self.s.at, TokenKind::Parameter);
                }
                b'?' => {
                    self.s.at += 1;
                    self.s.paint(at, at + 1, TokenKind::Parameter);
                }
                _ if b.is_ascii_digit() => {
                    self.s
                        .while_(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'));
                    self.s.paint(at, self.s.at, TokenKind::Number);
                }
                _ if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 => self.word(),
                _ => self.s.at += 1,
            }
            self.last = self.s.at;
        }
        if let Some((tag, at)) = self.dollar.take() {
            self.s
                .say(at, at + tag.len(), format!("This `{tag}` is not closed"));
        }
        let end = self.last;
        self.end_statement(end);
    }

    fn block_comment(&mut self) {
        let at = self.s.at;
        let end = if let Some(n) = self.s.rest().find("*/") {
            at + n + 2
        } else {
            self.s
                .say(at, at + 2, "This comment is not closed: `*/` is missing");
            self.s.text.len()
        };
        self.s.paint(at, end, TokenKind::Comment);
        self.s.out.folds.push((at, end, FoldKind::Comment));
        self.s.at = end;
    }

    fn quoted(&mut self, quote: u8, kind: TokenKind) {
        let at = self.s.at;
        let mut i = at + 1;
        while i < self.s.text.len() {
            let b = self.s.byte(i);
            if b == b'\\' && self.backslash {
                i += 2;
            } else if b == quote && self.s.byte(i + 1) == quote {
                i += 2;
            } else if b == quote {
                self.s.at = i + 1;
                self.s.paint(at, self.s.at, kind);
                if kind == TokenKind::String {
                    self.s.variables(at, self.s.at, false);
                } else {
                    self.name(at, self.s.at);
                }
                return;
            } else {
                i += 1;
            }
        }
        let end = self.s.line_end(at);
        self.s.say(
            at,
            end,
            "This text is not closed: its last quote is missing",
        );
        self.s.paint(at, end, kind);
        self.s.at = end;
    }

    /// `$$` or `$body$`: a function's body begins or ends.
    fn dollars(&mut self) {
        let at = self.s.at;
        self.s.at += 1;
        self.s.while_(|b| b.is_ascii_alphanumeric() || b == b'_');
        if self.s.here() != b'$' {
            self.s.paint(at, self.s.at, TokenKind::Parameter);
            return;
        }
        self.s.at += 1;
        let tag = self.s.slice(at, self.s.at).to_owned();
        self.s.paint(at, self.s.at, TokenKind::Escape);
        match &self.dollar {
            Some((open, _)) if *open == tag => self.dollar = None,
            Some(_) => {}
            None => self.dollar = Some((tag, at)),
        }
    }

    fn name(&mut self, from: usize, to: usize) {
        let w = self.s.slice(from, to).to_owned();
        if let Some(st) = &mut self.statement
            && st.words.len() < 12
        {
            st.words.push((w, from, to));
        }
    }

    fn word(&mut self) {
        let at = self
            .s
            .while_(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || b >= 0x80);
        let end = self.s.at;
        let word = self.s.slice(at, end).to_lowercase();
        let after_dot = at > 0 && self.s.byte(at - 1) == b'.';
        let dotted = self.s.here() == b'.';
        if word == "delimiter" && self.statement.as_ref().is_some_and(|s| s.words.is_empty()) {
            let stop = self.s.line_end(end);
            let d = self.s.slice(end, stop).trim();
            if !d.is_empty() {
                self.delimiter = d.to_owned();
            }
            self.s.paint(at, end, TokenKind::Keyword);
            self.s.at = stop;
            self.statement = None;
            return;
        }
        let kind = if after_dot || dotted {
            None
        } else if matches!(word.as_str(), "true" | "false" | "null") {
            Some(TokenKind::Constant)
        } else if listed(KEYWORDS, &word) {
            Some(TokenKind::Keyword)
        } else if listed(TYPES, &word) {
            Some(TokenKind::Type)
        } else if self.s.here() == b'(' {
            Some(TokenKind::Function)
        } else {
            None
        };
        if let Some(k) = kind {
            self.s.paint(at, end, k);
        }
        // `app.orders` is one name.
        if after_dot
            && let Some(w) = self.statement.as_mut().and_then(|s| s.words.last_mut())
            && w.2 + 1 == at
        {
            w.0.push('.');
            w.0.push_str(&word);
            w.2 = end;
            return;
        }
        self.name(at, end);
    }

    fn end_statement(&mut self, end: usize) {
        for open in std::mem::take(&mut self.parens) {
            self.s
                .say(open, open + 1, "This `(` is not closed: `)` is missing");
        }
        let Some(st) = self.statement.take() else {
            return;
        };
        let end = self.last.min(end).max(st.start + 1);
        self.s.out.folds.push((st.start, end, FoldKind::Region));
        let skip = |w: &str| {
            matches!(
                w,
                "or" | "replace"
                    | "temp"
                    | "temporary"
                    | "unlogged"
                    | "materialized"
                    | "unique"
                    | "if"
                    | "not"
                    | "exists"
                    | "only"
                    | "concurrently"
                    | "global"
                    | "local"
                    | "definer"
            )
        };
        let words: Vec<&(String, usize, usize)> = st
            .words
            .iter()
            .enumerate()
            .filter(|(i, w)| *i == 0 || !skip(&w.0.to_lowercase()))
            .map(|(_, w)| w)
            .collect();
        let word = |i: usize| words.get(i).map(|w| w.0.to_lowercase()).unwrap_or_default();
        let first = word(0);
        let at = match first.as_str() {
            "create" | "alter" | "drop" | "comment" => 2,
            "insert" | "delete" | "merge" => 2,
            "update" | "truncate" | "call" => 1,
            _ => return,
        };
        let Some((_, from, to)) = words.get(at) else {
            return;
        };
        let kind = match word(1).as_str() {
            "function" | "procedure" | "trigger" => SymbolKind::Function,
            _ if first == "create" => SymbolKind::Class,
            _ => SymbolKind::Property,
        };
        let name = self.s.slice(*from, *to).to_owned();
        let said = if at == 2 && !matches!(first.as_str(), "insert" | "delete" | "merge") {
            format!("{first} {}", word(1))
        } else {
            first
        };
        let part = self.s.part(0, kind, &name, (*from, *to), end);
        if let Some(p) = part.and_then(|i| self.s.out.parts.get_mut(i)) {
            p.range.0 = st.start;
        }
        self.s.detail(part, &said);
    }
}
