//! Shell scripts: words by where they stand, and which block, quote or input is left open.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

/// Deeper nesting is not read further: scripts have none.
const DEEPEST: usize = 60;

const BUILTINS: &[&str] = &[
    "alias", "break", "cd", "continue", "declare", "echo", "eval", "exec", "exit", "export",
    "getopts", "let", "local", "printf", "pwd", "read", "readonly", "return", "set", "shift",
    "source", "test", "trap", "type", "typeset", "ulimit", "umask", "unset", "wait",
];

pub(crate) fn read(text: &str) -> Reading {
    run(text)
}

pub(crate) fn colours(text: &str) -> Reading {
    let mut r = run(text);
    r.notes.clear();
    r
}

fn run(text: &str) -> Reading {
    let mut s = Shell {
        s: Scan::new(text),
        inputs: Vec::new(),
        depth: 0,
    };
    s.commands(false);
    s.s.out
}

/// A block that is open.
struct Block {
    word: &'static str,
    at: usize,
    /// A `case` that waits for a pattern.
    pattern: bool,
    part: Option<usize>,
}

struct Shell<'t> {
    s: Scan<'t>,
    /// `<<EOF` whose lines come after this one: the word, whether tabs may stand before
    /// it, whether `$name` counts, and where it was asked for.
    inputs: Vec<(String, bool, bool, usize)>,
    depth: usize,
}

fn closes(open: &str) -> &'static str {
    match open {
        "if" => "fi",
        "case" => "esac",
        "{" => "}",
        "(" => ")",
        _ => "done",
    }
}

impl Shell<'_> {
    /// Reads commands to the end, or to the `)` of a `$(`; whether that was found.
    fn commands(&mut self, inner: bool) -> bool {
        self.depth += 1;
        let mut open: Vec<Block> = Vec::new();
        // The next word is a command.
        let mut command = true;
        // A function's name was read: its body comes.
        let mut function: Option<Option<usize>> = None;
        let mut closed = false;
        while !self.s.done() {
            let at = self.s.at;
            let next = self.s.byte(at + 1);
            let in_pattern = open.last().is_some_and(|b| b.pattern);
            match self.s.here() {
                b'\n' => {
                    self.s.at += 1;
                    if !self.inputs.is_empty() {
                        self.input_lines();
                    }
                    command = true;
                }
                b' ' | b'\t' | b'\r' => self.s.at += 1,
                b'\\' => {
                    self.s.at = (at + 2).min(self.s.text.len());
                    self.settle();
                    if next != b'\n' {
                        command = false;
                    }
                }
                b'#' if at == 0
                    || self.s.before().is_ascii_whitespace()
                    || self.s.before() == b';' =>
                {
                    self.s.comment();
                }
                b';' => {
                    if next == b';' || next == b'&' {
                        self.s.at += 2;
                        if self.s.here() == b'&' {
                            self.s.at += 1;
                        }
                        if let Some(b) = open.last_mut().filter(|b| b.word == "case") {
                            b.pattern = true;
                        }
                    } else {
                        self.s.at += 1;
                    }
                    command = true;
                }
                b'&' | b'|' => {
                    // `&>` and `>&` send output elsewhere.
                    let sends = self.s.here() == b'&'
                        && (next == b'>' || matches!(self.s.before(), b'>' | b'<'));
                    self.s.at += 1;
                    command = !sends && !in_pattern;
                }
                b'(' if in_pattern => self.s.at += 1,
                b'(' if next == b'(' && command => {
                    self.arithmetic(at, at + 2);
                    command = false;
                }
                b'(' => {
                    // `a=(...)` is a list of words.
                    let list = self.s.before() == b'=';
                    self.s.at += 1;
                    if list {
                        self.list(at);
                        command = false;
                    } else {
                        open.push(Block {
                            word: "(",
                            at,
                            pattern: false,
                            part: function.take().flatten(),
                        });
                        command = true;
                    }
                }
                b')' if in_pattern => {
                    self.s.at += 1;
                    if let Some(b) = open.last_mut() {
                        b.pattern = false;
                    }
                    command = true;
                }
                b')' => {
                    self.s.at += 1;
                    if open.iter().any(|b| b.word == "(") {
                        self.end_block(&mut open, "(", at);
                    } else if inner {
                        closed = true;
                        break;
                    } else {
                        self.s.say(at, at + 1, "This `)` closes nothing");
                    }
                    command = false;
                }
                b'<' | b'>' => {
                    if self.s.rest().starts_with("<<<") {
                        self.s.at += 3;
                    } else if self.s.rest().starts_with("<<") {
                        self.input();
                    } else if next == b'(' {
                        self.s.at += 2;
                        self.nested(at, "`<(`");
                    } else {
                        self.s.at += 1;
                    }
                    command = false;
                }
                _ => {
                    command = self.word(&mut open, command, in_pattern, &mut function);
                }
            }
        }
        for b in open {
            let end = closes(b.word);
            let len = b.word.len();
            self.s.say(
                b.at,
                b.at + len,
                format!("This `{}` is not closed: `{end}` is missing", b.word),
            );
        }
        self.depth -= 1;
        closed
    }

    /// On the border of a character.
    fn settle(&mut self) {
        while !self.s.text.is_char_boundary(self.s.at) {
            self.s.at += 1;
        }
    }

    fn end_block(&mut self, open: &mut Vec<Block>, word: &str, at: usize) {
        // What is open inside it was forgotten.
        while let Some(b) = open.pop() {
            if b.word == word {
                let end = self.s.at;
                self.s.end_part(b.part, end);
                self.s.out.folds.push((b.at, end, FoldKind::Region));
                return;
            }
            self.s.say(
                b.at,
                b.at + b.word.len(),
                format!(
                    "This `{}` is not closed: `{}` is missing",
                    b.word,
                    closes(b.word)
                ),
            );
        }
        let _ = at;
    }

    /// One word with the quotes and variables in it. Returns whether a command comes next.
    fn word(
        &mut self,
        open: &mut Vec<Block>,
        command: bool,
        in_pattern: bool,
        function: &mut Option<Option<usize>>,
    ) -> bool {
        let at = self.s.at;
        let mut bare = true;
        while !self.s.done() {
            let b = self.s.here();
            match b {
                b'"' => {
                    bare = false;
                    self.double();
                }
                b'\'' => {
                    bare = false;
                    self.single();
                }
                b'$' => {
                    bare = false;
                    self.dollar();
                }
                b'`' => {
                    bare = false;
                    self.back();
                }
                b'\\' => {
                    bare = false;
                    self.s.at = (self.s.at + 2).min(self.s.text.len());
                    self.settle();
                }
                _ if b.is_ascii_whitespace()
                    || matches!(b, b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')') =>
                {
                    break;
                }
                _ => self.s.at += 1,
            }
        }
        let end = self.s.at;
        if end == at {
            self.s.at += 1;
            return false;
        }
        let w = self.s.slice(at, end);
        if in_pattern && w != "esac" {
            return false;
        }
        // `name()` makes a function.
        if command && bare && self.s.rest().trim_start_matches(' ').starts_with("()") {
            self.s.paint(at, end, TokenKind::Function);
            let part = self.s.part(0, SymbolKind::Function, w, (at, end), end);
            *function = Some(part);
            self.s.at += self.s.rest().find(')').map_or(0, |n| n + 1);
            return true;
        }
        if !command {
            if bare
                && w == "in"
                && open
                    .last()
                    .is_some_and(|b| matches!(b.word, "case" | "for" | "select"))
            {
                self.s.paint(at, end, TokenKind::Keyword);
                if let Some(b) = open.last_mut().filter(|b| b.word == "case") {
                    b.pattern = true;
                }
            } else if bare && w.starts_with('-') {
                self.s.paint(at, end, TokenKind::Annotation);
            }
            return false;
        }
        // `NAME=value` before a command, or alone.
        if let Some(n) = w.find('=')
            && n > 0
            && self
                .s
                .slice(at, at + n)
                .trim_end_matches('+')
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'[' | b']' | b'$' | b'"'))
        {
            self.s.paint(at, at + n, TokenKind::Property);
            return self.s.here() != b'(';
        }
        if !bare {
            return false;
        }
        self.keyword(open, w.to_owned().as_str(), at, end, function)
    }

    fn keyword(
        &mut self,
        open: &mut Vec<Block>,
        w: &str,
        at: usize,
        end: usize,
        function: &mut Option<Option<usize>>,
    ) -> bool {
        let block = |word: &'static str, part: Option<usize>| Block {
            word,
            at,
            pattern: false,
            part,
        };
        let mut kind = TokenKind::Keyword;
        let next = match w {
            "if" => {
                open.push(block("if", None));
                true
            }
            "while" => {
                open.push(block("while", None));
                true
            }
            "until" => {
                open.push(block("until", None));
                true
            }
            "for" => {
                open.push(block("for", None));
                self.s.while_(|b| b == b' ');
                if self.s.rest().starts_with("((") {
                    let from = self.s.at;
                    self.arithmetic(from, from + 2);
                }
                false
            }
            "select" => {
                open.push(block("select", None));
                false
            }
            "case" => {
                open.push(block("case", None));
                false
            }
            "{" => {
                open.push(block("{", function.take().flatten()));
                true
            }
            "then" | "elif" | "else" | "do" | "!" | "time" => {
                let needs = match w {
                    "then" | "elif" | "else" => "if",
                    _ => "",
                };
                if !needs.is_empty() && !open.iter().any(|b| b.word == needs) {
                    self.s
                        .say(at, end, format!("This `{w}` has no `{needs}` before it"));
                }
                true
            }
            "fi" | "done" | "esac" | "}" => {
                let of: &[&str] = match w {
                    "fi" => &["if"],
                    "esac" => &["case"],
                    "}" => &["{"],
                    _ => &["while", "until", "for", "select"],
                };
                match open.iter().rev().find(|b| of.contains(&b.word)) {
                    Some(b) => {
                        let word = b.word;
                        self.end_block(open, word, at);
                    }
                    None => self.s.say(
                        at,
                        end,
                        format!(
                            "This `{w}` has no `{}` before it",
                            of.first().unwrap_or(&"")
                        ),
                    ),
                }
                false
            }
            "function" => {
                self.s.while_(|b| b == b' ');
                let from = self
                    .s
                    .while_(|b| !b.is_ascii_whitespace() && !matches!(b, b'(' | b'{' | b';'));
                let to = self.s.at;
                let name = self.s.slice(from, to).to_owned();
                self.s.paint(from, to, TokenKind::Function);
                *function = Some(self.s.part(0, SymbolKind::Function, &name, (from, to), to));
                if self.s.rest().trim_start().starts_with("()") {
                    self.s.at += self.s.rest().find(')').map_or(0, |n| n + 1);
                }
                true
            }
            "[[" => {
                self.condition(at);
                false
            }
            _ => {
                kind = if BUILTINS.contains(&w) || w == "[" {
                    TokenKind::Keyword
                } else {
                    TokenKind::Function
                };
                false
            }
        };
        self.s.paint(at, end, kind);
        next
    }

    /// `[[ ... ]]`: its `&&`, `<` and `(` are no commands.
    fn condition(&mut self, at: usize) {
        while !self.s.done() {
            match self.s.here() {
                b'"' => self.double(),
                b'\'' => self.single(),
                b'$' => self.dollar(),
                b'\\' => {
                    self.s.at = (self.s.at + 2).min(self.s.text.len());
                    self.settle();
                }
                b']' if self.s.byte(self.s.at + 1) == b']'
                    && self.s.before().is_ascii_whitespace() =>
                {
                    self.s.paint(self.s.at, self.s.at + 2, TokenKind::Keyword);
                    self.s.at += 2;
                    return;
                }
                _ => self.s.at += 1,
            }
        }
        self.s
            .say(at, at + 2, "This `[[` is not closed: `]]` is missing");
    }

    /// `((...))`, from after its opening.
    fn arithmetic(&mut self, at: usize, from: usize) {
        self.s.at = from;
        let mut deep = 2_usize;
        while !self.s.done() && deep > 0 {
            match self.s.here() {
                b'(' => deep += 1,
                b')' => deep -= 1,
                _ => {}
            }
            self.s.at += 1;
        }
        if deep > 0 {
            self.s
                .say(at, from, "This `((` is not closed: `))` is missing");
        }
        self.s.paint(at, self.s.at, TokenKind::Number);
    }

    fn list(&mut self, at: usize) {
        while !self.s.done() {
            match self.s.here() {
                b')' => {
                    self.s.at += 1;
                    self.s.out.folds.push((at, self.s.at, FoldKind::Region));
                    return;
                }
                b'"' => self.double(),
                b'\'' => self.single(),
                b'$' => self.dollar(),
                b'#' if self.s.before().is_ascii_whitespace() => self.s.comment(),
                b'\\' => {
                    self.s.at = (self.s.at + 2).min(self.s.text.len());
                    self.settle();
                }
                _ => self.s.at += 1,
            }
        }
        self.s
            .say(at, at + 1, "This list is not closed: `)` is missing");
    }

    fn single(&mut self) {
        let at = self.s.at;
        // `$'it\'s'` knows escapes.
        let escapes = self.s.before() == b'$';
        let mut i = at + 1;
        while i < self.s.text.len() && self.s.byte(i) != b'\'' {
            i += if escapes && self.s.byte(i) == b'\\' {
                2
            } else {
                1
            };
        }
        if i >= self.s.text.len() {
            let end = self.s.line_end(at);
            self.s.say(
                at,
                end,
                "This text is not closed: its last quote is missing",
            );
            self.s.at = self.s.text.len();
        } else {
            self.s.at = i + 1;
        }
        self.s.paint(at, self.s.at, TokenKind::String);
    }

    fn double(&mut self) {
        let at = self.s.at;
        self.s.at += 1;
        let mut from = at;
        while !self.s.done() {
            match self.s.here() {
                b'"' => {
                    self.s.at += 1;
                    self.s.paint(from, self.s.at, TokenKind::String);
                    return;
                }
                b'\\' => {
                    self.s.at = (self.s.at + 2).min(self.s.text.len());
                    self.settle();
                }
                b'`' => {
                    self.s.paint(from, self.s.at, TokenKind::String);
                    self.back();
                    from = self.s.at;
                }
                b'$' => {
                    self.s.paint(from, self.s.at, TokenKind::String);
                    let was = self.s.at;
                    self.dollar();
                    from = self.s.at;
                    if self.s.at == was + 1 {
                        from = was;
                    }
                }
                _ => self.s.at += 1,
            }
        }
        let end = self.s.line_end(at);
        self.s.say(
            at,
            end,
            "This text is not closed: its last quote is missing",
        );
        self.s.paint(from, self.s.text.len(), TokenKind::String);
    }

    /// A command in backquotes; the ones inside it have a backslash.
    fn back(&mut self) {
        let from = self.s.at;
        let mut i = from + 1;
        while i < self.s.text.len() && self.s.byte(i) != b'`' {
            i += if self.s.byte(i) == b'\\' { 2 } else { 1 };
        }
        if i >= self.s.text.len() {
            self.s.say(from, from + 1, "This backquote is not closed");
        }
        self.s.at = (i + 1).min(self.s.text.len());
        self.settle();
        self.s.paint(from, self.s.at, TokenKind::Escape);
    }

    /// `$name`, `${...}`, `$(...)`, `$((...))` or a `$` alone.
    fn dollar(&mut self) {
        let at = self.s.at;
        let rest = self.s.rest();
        if rest.starts_with("$((") {
            self.arithmetic(at, at + 3);
        } else if rest.starts_with("$(") {
            self.s.paint(at, at + 2, TokenKind::Escape);
            self.s.at += 2;
            self.nested(at, "`$(`");
            if self.s.before() == b')' {
                self.s.paint(self.s.at - 1, self.s.at, TokenKind::Escape);
            }
        } else if rest.starts_with("${") {
            let mut deep = 0_usize;
            while !self.s.done() {
                match self.s.here() {
                    b'{' => deep += 1,
                    b'}' => {
                        deep -= 1;
                        if deep == 0 {
                            self.s.at += 1;
                            self.s.paint(at, self.s.at, TokenKind::Constant);
                            return;
                        }
                    }
                    b'\\' => self.s.at += 1,
                    b'\n' if deep == 1 && self.s.slice(at, self.s.at).len() > 400 => break,
                    _ => {}
                }
                self.s.at += 1;
            }
            self.s.at = self.s.at.min(self.s.text.len());
            self.settle();
            self.s
                .say(at, at + 2, "This `${` is not closed: `}` is missing");
        } else {
            self.s.at += 1;
            if matches!(
                self.s.here(),
                b'?' | b'#' | b'@' | b'*' | b'!' | b'-' | b'$'
            ) || self.s.here().is_ascii_digit()
            {
                self.s.at += 1;
            } else {
                self.s.while_(|b| b.is_ascii_alphanumeric() || b == b'_');
            }
            if self.s.at > at + 1 {
                self.s.paint(at, self.s.at, TokenKind::Constant);
            }
        }
    }

    fn nested(&mut self, at: usize, what: &str) {
        if self.depth >= DEEPEST {
            self.s.at = self.s.text.len();
            return;
        }
        // Inputs asked for inside belong to its own lines.
        let outer = std::mem::take(&mut self.inputs);
        if !self.commands(true) {
            self.s.say(
                at,
                at + 2,
                format!("This {what} is not closed: `)` is missing"),
            );
        }
        let mut inner = std::mem::replace(&mut self.inputs, outer);
        self.inputs.append(&mut inner);
    }

    fn input(&mut self) {
        let at = self.s.at;
        self.s.at += 2;
        let tabs = self.s.here() == b'-';
        if tabs {
            self.s.at += 1;
        }
        self.s.while_(|b| b == b' ');
        let from = self.s.while_(|b| {
            !b.is_ascii_whitespace() && !matches!(b, b';' | b'&' | b'|' | b'<' | b'>' | b')')
        });
        let word = self.s.slice(from, self.s.at);
        self.s.paint(from, self.s.at, TokenKind::Label);
        let plain = word.contains(['"', '\'', '\\']);
        let name = word.replace(['"', '\'', '\\'], "");
        if !name.is_empty() {
            self.inputs.push((name, tabs, !plain, at));
        }
    }

    /// The lines of what `<<` asked for, from the start of a line.
    fn input_lines(&mut self) {
        for (name, tabs, variables, at) in std::mem::take(&mut self.inputs) {
            let from = self.s.at;
            let mut i = from;
            let found = loop {
                if i >= self.s.text.len() {
                    break false;
                }
                let end = self.s.line_end(i);
                let line = self.s.slice(i, end).trim_end_matches('\r');
                let line = if tabs {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if line == name {
                    self.s.paint(from, i, TokenKind::String);
                    if variables {
                        self.s.variables(from, i, true);
                    }
                    self.s.paint(i, end, TokenKind::Label);
                    self.s
                        .out
                        .folds
                        .push((from.saturating_sub(1), end, FoldKind::Region));
                    self.s.at = end;
                    break true;
                }
                i = end + 1;
            };
            if !found {
                self.s.paint(from, self.s.text.len(), TokenKind::String);
                self.s.at = self.s.text.len();
                self.s.say(
                    at,
                    at + 2,
                    format!("This input is not closed: a line `{name}` is missing"),
                );
                return;
            }
        }
    }
}
