//! JSON, with or without comments, or one value per line.

use std::collections::HashSet;

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Strict,
    /// Comments, commas at the end, names and texts as in JavaScript.
    Loose,
    /// Many values.
    Lines,
}

pub(crate) fn strict(text: &str) -> Reading {
    let mut out = read(text, Style::Strict);
    crate::known::check(text, &mut out);
    out
}
pub(crate) fn with_comments(text: &str) -> Reading {
    read(text, Style::Loose)
}
pub(crate) fn lines(text: &str) -> Reading {
    read(text, Style::Lines)
}

#[derive(Clone, Copy, PartialEq)]
enum Want {
    Value,
    Key,
    Colon,
    /// A comma or the end.
    After,
}

struct Frame {
    object: bool,
    start: usize,
    names: HashSet<String>,
    items: usize,
    part: Option<usize>,
}

struct Json<'t> {
    s: Scan<'t>,
    style: Style,
    open: Vec<Frame>,
    want: Want,
    /// The last comma, while nothing came after it.
    comma: Option<usize>,
    /// The entry whose value comes now.
    entry: Option<usize>,
    /// Where the last value ended.
    ended: usize,
}

fn read(text: &str, style: Style) -> Reading {
    let mut j = Json {
        s: Scan::new(text),
        style,
        open: Vec::new(),
        want: Want::Value,
        comma: None,
        entry: None,
        ended: 0,
    };
    if text.starts_with('\u{feff}') {
        j.s.at = 3;
    }
    j.run();
    j.s.out
}

impl Json<'_> {
    fn run(&mut self) {
        loop {
            self.s.while_(|b| b.is_ascii_whitespace());
            if self.s.done() {
                break;
            }
            let at = self.s.at;
            match self.s.here() {
                b'/' if matches!(self.s.byte(at + 1), b'/' | b'*') => self.comment(),
                b'{' | b'[' => self.begin(at),
                b'}' | b']' => self.finish(at),
                b',' => {
                    self.s.at += 1;
                    if self.want == Want::After && !self.open.is_empty() {
                        self.comma = Some(at);
                        let object = self.open.last().is_some_and(|f| f.object);
                        self.want = if object { Want::Key } else { Want::Value };
                    } else {
                        self.s.say(at, at + 1, "This comma has nothing before it");
                    }
                }
                b':' => {
                    self.s.at += 1;
                    if self.want == Want::Colon {
                        self.want = Want::Value;
                    } else {
                        self.s.say(at, at + 1, "A `:` belongs after a name only");
                    }
                }
                b'"' => self.string(at, b'"'),
                b'\'' if self.style == Style::Loose => self.string(at, b'\''),
                _ => self.word(at),
            }
        }
        let open: Vec<(bool, usize)> = self.open.iter().map(|f| (f.object, f.start)).collect();
        for (object, start) in open {
            let (a, b) = if object { ("{", "}") } else { ("[", "]") };
            self.s.say(
                start,
                start + 1,
                format!("This `{a}` is not closed: `{b}` is missing"),
            );
        }
        if self.want == Want::Colon {
            let end = self.ended;
            self.s.say(
                end.saturating_sub(1),
                end,
                "A `:` and a value are missing after this name",
            );
        }
    }

    fn comment(&mut self) {
        let at = self.s.at;
        let end = if self.s.byte(at + 1) == b'*' {
            self.s
                .rest()
                .find("*/")
                .map_or(self.s.text.len(), |n| at + n + 2)
        } else {
            self.s.line_end(at)
        };
        self.s.paint(at, end, TokenKind::Comment);
        self.s.at = end;
        if self.style != Style::Loose {
            self.s
                .say(at, end.min(self.s.line_end(at)), "JSON has no comments");
        }
    }

    /// A value starts at `at`: says what is missing before it.
    fn value(&mut self, at: usize) {
        match self.want {
            Want::After if self.open.is_empty() => {
                if self.style != Style::Lines {
                    let end = self.s.line_end(at);
                    self.s
                        .say(at, end, "Nothing may come after the end of the value");
                }
            }
            Want::After => self.missing_comma(),
            Want::Colon => self.s.say(
                self.ended.saturating_sub(1),
                self.ended,
                "A `:` is missing after this name",
            ),
            Want::Key => self.s.say(at, at + 1, "A name in quotes is expected here"),
            Want::Value => {}
        }
        self.comma = None;
        if let Some(f) = self.open.last_mut() {
            f.items += 1;
        }
    }

    fn missing_comma(&mut self) {
        let e = self.ended;
        self.s
            .say(e.saturating_sub(1), e, "A comma is missing after this");
    }

    fn valued(&mut self) {
        self.want = Want::After;
        self.ended = self.s.at;
        let end = self.s.at;
        let entry = self.entry.take();
        self.s.end_part(entry, end);
    }

    fn begin(&mut self, at: usize) {
        let in_list = self.open.last().is_some_and(|f| !f.object);
        self.value(at);
        let mut part = self.entry.take();
        if part.is_none() && in_list {
            // An entry of a list that holds more is shown by its place.
            let n = self.open.last().map_or(0, |f| f.items.saturating_sub(1));
            let depth = self.open.len() - 1;
            part = self.s.part(
                depth,
                SymbolKind::Object,
                &format!("[{n}]"),
                (at, at + 1),
                at + 1,
            );
        } else if let Some(p) = part.and_then(|i| self.s.out.parts.get_mut(i)) {
            p.kind = SymbolKind::Object;
        }
        let object = self.s.here() == b'{';
        self.s.at += 1;
        self.open.push(Frame {
            object,
            start: at,
            names: HashSet::new(),
            items: 0,
            part,
        });
        self.want = if object { Want::Key } else { Want::Value };
    }

    fn finish(&mut self, at: usize) {
        let object = self.s.here() == b'}';
        let sign = if object { "}" } else { "]" };
        self.s.at += 1;
        let Some(top) = self.open.last() else {
            self.s
                .say(at, at + 1, format!("This `{sign}` closes nothing"));
            return;
        };
        if top.object != object {
            // It closes one further out: the ones inside were left open.
            if self.open.iter().any(|f| f.object == object) {
                while self.open.last().is_some_and(|f| f.object != object) {
                    if let Some(f) = self.open.pop() {
                        let (a, b) = if f.object { ("{", "}") } else { ("[", "]") };
                        self.s.say(
                            f.start,
                            f.start + 1,
                            format!("This `{a}` is not closed: `{b}` is missing"),
                        );
                        self.s.end_part(f.part, at);
                    }
                }
            } else {
                self.s
                    .say(at, at + 1, format!("This `{sign}` closes nothing"));
                return;
            }
        } else if let Some(c) = self.comma.take() {
            if self.style != Style::Loose {
                self.s
                    .say(c, c + 1, format!("No comma may come before `{sign}`"));
            }
        } else if self.want == Want::Colon {
            self.s.say(
                self.ended.saturating_sub(1),
                self.ended,
                "A `:` and a value are missing after this name",
            );
        } else if object && self.want == Want::Value {
            self.s.say(at, at + 1, "A value is missing before this `}`");
        }
        self.comma = None;
        if let Some(f) = self.open.pop() {
            self.s.out.folds.push((f.start, at + 1, FoldKind::Region));
            if !f.object && f.items > 0 {
                self.s.detail(f.part, &format!("{} items", f.items));
            }
            self.entry = f.part;
        }
        self.valued();
    }

    fn string(&mut self, at: usize, quote: u8) {
        let key = self.names();
        let mut i = at + 1;
        let mut escapes = Vec::new();
        let closed = loop {
            match self.s.byte(i) {
                0 if i >= self.s.text.len() => break false,
                b'\n' => break false,
                b if b == quote => break true,
                b'\\' => {
                    let n = match self.s.byte(i + 1) {
                        b'u' => {
                            let good = (i + 2..i + 6).all(|k| self.s.byte(k).is_ascii_hexdigit());
                            if good { 6 } else { 0 }
                        }
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => 2,
                        _ if self.style == Style::Loose => 2,
                        _ => 0,
                    };
                    if n == 0 {
                        self.s.say(
                            i,
                            i + 2,
                            "Not an escape JSON knows; write `\\\\` for a backslash",
                        );
                        i += 1;
                    } else {
                        escapes.push((i, i + n));
                        i += n;
                    }
                }
                _ => i += 1,
            }
        };
        let end = if closed { i + 1 } else { self.s.line_end(at) };
        if !closed {
            let shown = self.s.slice(at, end).trim_end().len();
            self.s.say(
                at,
                at + shown,
                "This text is not closed: its last quote is missing",
            );
        }
        self.s.at = end;
        let kind = if key {
            TokenKind::Property
        } else {
            TokenKind::String
        };
        self.s.paint(at, end, kind);
        for (a, b) in escapes {
            self.s.paint(a, b.min(end), TokenKind::Escape);
        }
        let inner = self.s.slice(at + 1, if closed { end - 1 } else { end });
        if key {
            self.key(inner, (at, end));
        } else {
            self.value(at);
            let entry = self.entry;
            self.s.detail(entry, inner);
            self.valued();
        }
    }

    /// Whether what comes is a name: wanted, or a comma was forgotten before it.
    fn names(&mut self) -> bool {
        if self.want == Want::After && self.open.last().is_some_and(|f| f.object) {
            self.missing_comma();
            self.want = Want::Key;
        }
        self.want == Want::Key
    }

    fn key(&mut self, name: &str, at: (usize, usize)) {
        self.comma = None;
        let depth = self.open.len().saturating_sub(1);
        let again = self
            .open
            .last_mut()
            .is_some_and(|f| !f.names.insert(name.to_owned()));
        if again {
            self.s.warn(
                at.0,
                at.1,
                format!("`{name}` is there already; most readers keep the last one"),
            );
        }
        self.entry = self.s.part(depth, SymbolKind::Property, name, at, at.1);
        self.want = Want::Colon;
        self.ended = at.1;
    }

    fn word(&mut self, at: usize) {
        self.s.while_(|b| {
            !b.is_ascii_whitespace()
                && !matches!(b, b',' | b':' | b'{' | b'}' | b'[' | b']' | b'"' | b'/')
        });
        if self.s.at == at {
            self.s.at += 1;
        }
        let end = self.s.at;
        let w = self.s.slice(at, end);
        if self.names() {
            if self.style != Style::Loose {
                self.s.say(at, end, "A name needs double quotes");
            }
            self.s.paint(at, end, TokenKind::Property);
            self.key(w, (at, end));
            return;
        }
        let loose = self.style == Style::Loose;
        if matches!(w, "true" | "false" | "null") {
            self.s.paint(at, end, TokenKind::Constant);
        } else if number(w) || (loose && loose_number(w)) {
            self.s.paint(at, end, TokenKind::Number);
        } else if w.starts_with('\'') {
            self.s
                .say(at, end, "Text needs double quotes in JSON, not single ones");
        } else if w.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) {
            self.s
                .say(at, end, format!("`{w}` is not a number JSON knows"));
        } else {
            let low = w.to_lowercase();
            let hint = if matches!(low.as_str(), "true" | "false" | "null") {
                format!("Write `{low}` in small letters")
            } else {
                format!("`{w}` is no value: text needs double quotes")
            };
            self.s.say(at, end, hint);
        }
        self.value(at);
        let entry = self.entry;
        self.s.detail(entry, w);
        self.valued();
    }
}

fn loose_number(w: &str) -> bool {
    let w = w.trim_start_matches(['+', '-']);
    matches!(w, "Infinity" | "NaN")
        || w.strip_prefix("0x")
            .is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()))
        || w.parse::<f64>().is_ok()
}

/// A number as JSON writes it: no `+`, no `01`, digits on both sides of a dot.
fn number(w: &str) -> bool {
    let w = w.strip_prefix('-').unwrap_or(w);
    let (mantissa, exp) = match w.find(['e', 'E']) {
        Some(i) => (w.get(..i).unwrap_or_default(), w.get(i + 1..)),
        None => (w, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (int, frac) = match mantissa.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (mantissa, None),
    };
    digits(int)
        && (int.len() == 1 || !int.starts_with('0'))
        && frac.is_none_or(digits)
        && exp.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
}
