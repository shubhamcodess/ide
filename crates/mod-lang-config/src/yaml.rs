//! YAML: Spring and compose files, Kubernetes, pipelines. The parser we have says whether
//! it is right; its words are put plainly. Templates (`{{ }}`) are only coloured.

use std::collections::HashMap;

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};
use yaml_rust2::YamlLoader;

use crate::scan::Scan;

/// An entry whose children may come: how deep it stands, twice its column, a dash half
/// a step deeper, as a list may start under its name.
struct Open {
    level: usize,
    part: Option<usize>,
    start: usize,
    names: HashMap<String, ()>,
    items: usize,
}

struct Yaml<'t> {
    s: Scan<'t>,
    open: Vec<Open>,
    /// Open `{` and `[`.
    flow: usize,
    /// Where the last thing that is no comment ended.
    last: usize,
}

pub(crate) fn read(text: &str) -> Reading {
    let mut y = Yaml {
        s: Scan::new(text),
        open: vec![root()],
        flow: 0,
        last: 0,
    };
    y.run();
    // `${{ … }}` of a workflow is a text; `{{ … }}` alone is put in before it is YAML.
    let template = text.replace("${{", "").contains("{{") || text.contains("{%");
    let said = y.s.out.notes.iter().any(|n| !n.warning);
    if !template
        && !said
        && let Err(e) = YamlLoader::load_from_str(text)
    {
        // The loader counts characters, not bytes.
        let at = text
            .char_indices()
            .nth(e.marker().index())
            .map_or(text.len(), |(i, _)| i);
        let line = text
            .get(..at)
            .and_then(|t| t.rfind('\n'))
            .map_or(0, |i| i + 1);
        let end = y.s.line_end(at);
        // What it stumbles over is often the end of the line before.
        let (from, to) = if text.get(at..end).is_none_or(|t| t.trim().is_empty()) {
            let shown = text.get(line..end).unwrap_or_default();
            (line + shown.len() - shown.trim_start().len(), end)
        } else {
            (at, end)
        };
        let message = plainly(e.info());
        if !message.is_empty() {
            y.s.say(from, to, message);
        }
    }
    let mut out = y.s.out;
    if !template {
        crate::known::check(text, &mut out);
    }
    out
}

fn root() -> Open {
    Open {
        level: 0,
        part: None,
        start: 0,
        names: HashMap::new(),
        items: 0,
    }
}

/// The parser's words, as one would say them.
fn plainly(info: &str) -> String {
    let i = info.to_lowercase();
    let say = |s: &str| s.to_owned();
    if i.contains("duplicated key") {
        // Said by us, on the name.
        String::new()
    } else if i.contains("mapping values are not allowed") {
        say(
            "A `: ` is not allowed here: put the text in quotes, or check how far the line is indented",
        )
    } else if i.contains("simple key") || i.contains("could not find expected ':'") {
        say("A `:` is missing after this name, or a text before it is not closed")
    } else if i.contains("block entry") || i.contains("block sequence") {
        say("A list entry (`- `) is not allowed here: check how far it is indented")
    } else if i.contains("block mapping") || i.contains("block collection") {
        say("This does not belong to the entries above: check how far it is indented")
    } else if i.contains("unknown anchor") || i.contains("unknown alias") {
        say("This alias (`*name`) has no anchor (`&name`) above it")
    } else if i.contains("tab") {
        say("YAML is indented with spaces, not tabs")
    } else if i.contains("quoted scalar") {
        say("This text is not closed: its last quote is missing")
    } else if i.contains("flow") {
        say("This `{` or `[` is not closed, or a comma is missing")
    } else if i.contains("cannot start any token") {
        say("This character cannot start a value: put the text in quotes")
    } else {
        let mut c = info.chars();
        c.next()
            .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
    }
}

impl Yaml<'_> {
    fn run(&mut self) {
        while !self.s.done() {
            let line = self.s.at;
            self.s.while_(|b| b == b' ');
            let col = self.s.at - line;
            match self.s.here() {
                b'\t' if self.flow == 0 => {
                    let at = self.s.while_(|b| matches!(b, b' ' | b'\t'));
                    if !matches!(self.s.here(), b'\n' | b'\r' | b'#' | 0) {
                        self.s
                            .say(at, self.s.at, "YAML is indented with spaces, not tabs");
                    }
                }
                b'%' if col == 0 => {
                    let end = self.s.line_end(line);
                    self.s.paint(line, end, TokenKind::Annotation);
                    self.s.at = end;
                }
                b'-' | b'.' if col == 0 && self.document() => {
                    self.close(0);
                    self.open = vec![root()];
                    self.s.paint(line, line + 3, TokenKind::Keyword);
                    self.s.at = line + 3;
                }
                _ => {}
            }
            self.entries(line);
            if self.s.here() == b'\n' {
                self.s.at += 1;
            }
        }
        self.close(0);
    }

    fn document(&self) -> bool {
        let r = self.s.rest();
        (r.starts_with("---") || r.starts_with("..."))
            && matches!(self.s.byte(self.s.at + 3), 0 | b' ' | b'\n' | b'\r')
    }

    /// Ends the entries that stand at `level` or deeper.
    fn close(&mut self, level: usize) {
        while self.open.len() > 1 && self.open.last().is_some_and(|o| o.level >= level) {
            if let Some(o) = self.open.pop() {
                self.s.end_part(o.part, self.last);
                self.s
                    .out
                    .folds
                    .push((o.start, self.last, FoldKind::Region));
            }
        }
    }

    /// What is on one line, from its first character; quotes may take it further.
    fn entries(&mut self, line: usize) {
        loop {
            self.s.while_(|b| matches!(b, b' ' | b'\t' | b'\r'));
            let at = self.s.at;
            let next = self.s.byte(at + 1);
            let blank = matches!(next, 0 | b' ' | b'\n' | b'\r' | b'\t');
            match self.s.here() {
                0 if self.s.done() => return,
                b'\n' => return,
                b'#' if at == line || matches!(self.s.before(), b' ' | b'\t') => {
                    self.s.comment();
                    return;
                }
                b'-' if blank && self.flow == 0 => {
                    let level = (at - line) * 2 + 3;
                    self.close(level);
                    self.s.paint(at, at + 1, TokenKind::Keyword);
                    self.s.at += 1;
                    self.last = self.s.at;
                    // An entry that holds names is shown by its place.
                    let n = self.open.last_mut().map_or(0, |o| {
                        o.items += 1;
                        o.items - 1
                    });
                    let depth = self.open.len() - 1;
                    if self.names_follow() {
                        let part = self.s.part(
                            depth,
                            SymbolKind::Object,
                            &format!("[{n}]"),
                            (at, at + 1),
                            at + 1,
                        );
                        self.push(level, part, at);
                    }
                }
                b'?' if blank && self.flow == 0 => self.s.at += 1,
                b'{' | b'[' => {
                    self.flow += 1;
                    self.s.at += 1;
                    self.last = self.s.at;
                }
                b'}' | b']' if self.flow > 0 => {
                    self.flow -= 1;
                    self.s.at += 1;
                    self.last = self.s.at;
                }
                b',' | b':' if self.flow > 0 || blank => {
                    self.s.at += 1;
                    self.last = self.s.at;
                }
                b'&' | b'*' if !blank => {
                    self.word_end();
                    self.s.paint(at, self.s.at, TokenKind::Label);
                    self.last = self.s.at;
                }
                b'!' => {
                    self.word_end();
                    self.s.paint(at, self.s.at, TokenKind::Annotation);
                    self.last = self.s.at;
                }
                b'|' | b'>' if self.flow == 0 => {
                    self.block(line);
                    return;
                }
                _ => self.scalar(line),
            }
        }
    }

    fn push(&mut self, level: usize, part: Option<usize>, start: usize) {
        self.open.push(Open {
            level,
            part,
            start,
            ..root()
        });
    }

    /// Whether the entry after a dash starts with a name.
    fn names_follow(&self) -> bool {
        let line = self.s.slice(self.s.at, self.s.line_end(self.s.at));
        // An anchor and a tag may stand before the first name.
        let mut t = line.trim_start();
        while t.starts_with(['&', '!']) {
            t = t.split_once(' ').map_or("", |(_, r)| r).trim_start();
        }
        !t.starts_with(['{', '[', '#'])
            && (t.contains(": ") || t.trim_end().ends_with(':') || t.trim().is_empty())
    }

    fn word_end(&mut self) {
        let flow = self.flow > 0;
        self.s.while_(|b| {
            !b.is_ascii_whitespace() && !(flow && matches!(b, b',' | b'}' | b']' | b'{' | b'['))
        });
    }

    /// Text of its own lines after `|` or `>`.
    fn block(&mut self, line: usize) {
        let at = self.s.at;
        let head = self.s.line_end(at);
        self.s.paint(at, at + 1, TokenKind::Keyword);
        if let Some(n) = self.s.slice(at, head).find(" #") {
            self.s.paint(at + n, head, TokenKind::Comment);
        }
        // It goes on while lines stand deeper than the entry it belongs to.
        let own = match self.open.last() {
            Some(o) if o.level > 0 => (o.level - 2) / 2,
            _ => self.s.slice(line, at).len() - self.s.slice(line, at).trim_start().len(),
        };
        let top = self.open.len() == 1;
        let mut i = head;
        let mut end = head;
        while i < self.s.text.len() {
            let next = i + 1;
            let stop = self.s.line_end(next);
            let l = self.s.slice(next, stop);
            if !l.trim().is_empty() {
                let col = l.len() - l.trim_start_matches(' ').len();
                if col <= own && !top {
                    break;
                }
                end = stop;
            }
            if stop <= i {
                break;
            }
            i = stop;
        }
        let end = end.min(self.s.text.len());
        self.s.paint(head, end, TokenKind::String);
        self.s.variables(head, end, false);
        self.last = end;
        self.s.at = end;
    }

    /// A text, quoted or not: a name when a `:` follows it.
    fn scalar(&mut self, line: usize) {
        let at = self.s.at;
        let quote = self.s.here();
        let quoted = matches!(quote, b'"' | b'\'');
        if quoted {
            self.quoted(quote);
        } else {
            self.plain();
        }
        let end = at + self.s.slice(at, self.s.at).trim_end().len();
        self.last = self.last.max(end);
        let mut i = end;
        while matches!(self.s.byte(i), b' ' | b'\t') {
            i += 1;
        }
        let colon = self.s.byte(i) == b':'
            && (matches!(self.s.byte(i + 1), 0 | b' ' | b'\t' | b'\n' | b'\r')
                || (self.flow > 0 && (quoted || matches!(self.s.byte(i + 1), b',' | b'}' | b']'))));
        let one_line = !self.s.slice(at, end).contains('\n');
        if !(colon && one_line) {
            self.value(at, end, quoted);
            return;
        }
        self.s.paint(at, end, TokenKind::Property);
        self.s.variables(at, end, false);
        self.s.at = i + 1;
        self.last = self.s.at;
        if self.flow > 0 {
            return;
        }
        let name = self.s.slice(at, end).trim_matches(['"', '\'']).to_owned();
        // Columns are of the first character, also behind a dash.
        let level = (at - line) * 2 + 2;
        self.close(level);
        let again = name != "<<"
            && self
                .open
                .last_mut()
                .is_some_and(|o| o.names.insert(name.clone(), ()).is_some());
        if again {
            self.s
                .say(at, end, format!("`{name}` is there already in this block"));
        }
        let depth = self.open.len() - 1;
        let part = self
            .s
            .part(depth, SymbolKind::Property, &name, (at, end), end + 1);
        self.push(level, part, at);
    }

    fn quoted(&mut self, quote: u8) {
        let at = self.s.at;
        let mut i = at + 1;
        while i < self.s.text.len() {
            let b = self.s.byte(i);
            let doubled = quote == b'\'' && b == quote && self.s.byte(i + 1) == quote;
            if doubled || (b == b'\\' && quote == b'"') {
                i += 2;
            } else if b == quote {
                self.s.at = i + 1;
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
        self.s.at = end;
    }

    /// Up to `: `, ` #` or the end of the line; inside brackets also to `,` and the bracket.
    fn plain(&mut self) {
        let from = self.s.at;
        while !self.s.done() {
            let b = self.s.here();
            let next = self.s.byte(self.s.at + 1);
            let stop = match b {
                b'\n' => true,
                b':' => {
                    matches!(next, 0 | b' ' | b'\t' | b'\n' | b'\r')
                        || (self.flow > 0 && matches!(next, b',' | b'}' | b']'))
                }
                b'#' => matches!(self.s.before(), b' ' | b'\t') && self.s.at > from,
                b',' | b'}' | b']' | b'[' | b'{' if self.flow > 0 => {
                    // `${a}` is one value.
                    if b == b'{' && matches!(self.s.before(), b'$' | b'{') {
                        let end = self.s.line_end(self.s.at);
                        match self.s.slice(self.s.at, end).find('}') {
                            Some(n) => {
                                self.s.at += n;
                                false
                            }
                            None => true,
                        }
                    } else {
                        true
                    }
                }
                _ => false,
            };
            if stop {
                break;
            }
            self.s.at += 1;
        }
        if self.s.at == from {
            self.s.at += 1;
            while !self.s.text.is_char_boundary(self.s.at) {
                self.s.at += 1;
            }
        }
    }

    fn value(&mut self, at: usize, end: usize, quoted: bool) {
        let v = self.s.slice(at, end);
        let kind = if quoted {
            TokenKind::String
        } else if matches!(
            v,
            "true"
                | "false"
                | "True"
                | "False"
                | "TRUE"
                | "FALSE"
                | "null"
                | "~"
                | "yes"
                | "no"
                | "on"
                | "off"
        ) {
            TokenKind::Constant
        } else if v.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'))
            && v.replace('_', "").parse::<f64>().is_ok()
        {
            TokenKind::Number
        } else {
            TokenKind::String
        };
        self.s.paint(at, end, kind);
        self.s.variables(at, end, false);
        let mut i = at;
        while let Some(n) = self.s.slice(i, end).find("{{") {
            let from = i + n;
            let Some(len) = self.s.slice(from, end).find("}}") else {
                break;
            };
            self.s.paint(from, from + len + 2, TokenKind::Constant);
            i = from + len + 2;
        }
        // A scalar on the line of its name is shown beside it.
        if let Some(part) = self.open.last().and_then(|o| o.part)
            && self.s.out.parts.len() == part + 1
            && self.s.out.parts.last().is_some_and(|p| p.detail.is_empty())
        {
            self.s.detail(Some(part), v.trim_matches(['"', '\'']));
        }
    }
}
