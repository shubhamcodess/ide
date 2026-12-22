//! Dockerfiles: instructions, stages, variables, and what a build would refuse.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::{Scan, nearest, short};

const INSTRUCTIONS: &[&str] = &[
    "ADD",
    "ARG",
    "CMD",
    "COPY",
    "ENTRYPOINT",
    "ENV",
    "EXPOSE",
    "FROM",
    "HEALTHCHECK",
    "LABEL",
    "MAINTAINER",
    "ONBUILD",
    "RUN",
    "SHELL",
    "STOPSIGNAL",
    "USER",
    "VOLUME",
    "WORKDIR",
];

struct Docker<'t> {
    s: Scan<'t>,
    /// The stage that is open: its entry, where it starts.
    stage: Option<(Option<usize>, usize)>,
    stages: Vec<String>,
    count: usize,
    last: usize,
    /// The first instruction before any `FROM` that is not `ARG`.
    early: bool,
}

pub(crate) fn read(text: &str) -> Reading {
    let mut d = Docker {
        s: Scan::new(text),
        stage: None,
        stages: Vec::new(),
        count: 0,
        last: 0,
        early: false,
    };
    let mut any = false;
    while !d.s.done() {
        d.s.while_(|b| b.is_ascii_whitespace());
        if d.s.done() {
            break;
        }
        if d.s.here() == b'#' {
            d.s.comment();
            continue;
        }
        any = true;
        d.instruction();
    }
    d.end_stage();
    if any && d.count == 0 && !d.early {
        let end = d.s.line_end(0);
        d.s.say(0, end, "A build needs `FROM`: the image to start from");
    }
    d.s.out
}

impl<'t> Docker<'t> {
    fn end_stage(&mut self) {
        if let Some((part, start)) = self.stage.take() {
            self.s.end_part(part, self.last);
            self.s.out.folds.push((start, self.last, FoldKind::Region));
        }
    }

    /// Where the instruction from `at` ends: after its last line that goes on.
    fn end_of(&mut self, at: usize) -> usize {
        let mut end = self.s.line_end(at);
        loop {
            let from = self.s.slice(at, end).rfind('\n').map_or(at, |n| at + n + 1);
            let line = self.s.slice(from, end).trim();
            let comment = from > at && line.starts_with('#');
            if comment {
                let a = from + self.s.slice(from, end).len()
                    - self.s.slice(from, end).trim_start().len();
                self.s.paint(a, end, TokenKind::Comment);
            }
            // Comments and empty lines between lines that go on do not end it.
            let goes_on = line.ends_with('\\') || (from > at && (comment || line.is_empty()));
            if !goes_on || end >= self.s.text.len() {
                break;
            }
            end = self.s.line_end(end + 1);
        }
        end
    }

    fn instruction(&mut self) {
        let at = self.s.while_(|b| !b.is_ascii_whitespace());
        let word_end = self.s.at;
        let word = self.s.slice(at, word_end);
        let name = word.to_uppercase();
        let mut end = self.end_of(at);
        if !INSTRUCTIONS.contains(&name.as_str()) {
            let hint = nearest(&name, INSTRUCTIONS)
                .map_or_else(String::new, |k| format!("; did you mean `{k}`?"));
            self.s
                .say(at, word_end, format!("`{word}` is no instruction{hint}"));
            self.s.at = end;
            self.last = end;
            return;
        }
        self.s.paint(at, word_end, TokenKind::Keyword);
        let from = word_end;
        // `<<EOF`: the lines below are its input.
        let line = self.s.slice(from, end);
        if matches!(name.as_str(), "RUN" | "COPY" | "ADD")
            && let Some(n) = line.find("<<")
        {
            let tag: String = line
                .get(n + 2..)
                .unwrap_or_default()
                .trim_start_matches('-')
                .trim_start_matches(['"', '\''])
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !tag.is_empty() {
                end = self.heredoc(end, &tag, from + n);
            }
        }
        let args = self.s.slice(from, end);
        self.arguments(&name, from, end);
        if name == "FROM" {
            self.from_image(at, word_end, end);
        } else {
            if self.count == 0 && name != "ARG" && !self.early {
                self.early = true;
                self.s.say(
                    at,
                    word_end,
                    "`FROM` must come first: only `ARG` may stand before it",
                );
            }
            let depth = usize::from(self.stage.is_some());
            let part = self
                .s
                .part(depth, SymbolKind::Property, &name, (at, word_end), end);
            self.s.detail(part, args);
            self.s.out.folds.push((at, end, FoldKind::Region));
            let needs = match name.as_str() {
                "COPY" | "ADD" => 2,
                _ => 1,
            };
            let given = args
                .split_whitespace()
                .filter(|w| !w.starts_with("--") && *w != "\\")
                .count();
            if given < needs && !args.trim_start().starts_with('[') {
                let what = if needs == 2 {
                    format!("`{name}` needs what to copy and where to")
                } else {
                    format!("`{name}` needs a value")
                };
                self.s.say(at, word_end, what);
            }
            if name == "MAINTAINER" {
                self.s.warn(
                    at,
                    word_end,
                    "`MAINTAINER` is old: use `LABEL maintainer=…`",
                );
            }
        }
        self.last = end;
        self.s.at = end;
    }

    fn heredoc(&mut self, end: usize, tag: &str, at: usize) -> usize {
        let mut i = end;
        while i < self.s.text.len() {
            let next = self.s.line_end(i + 1);
            if self.s.slice(i + 1, next).trim() == tag {
                self.s.paint(end, next, TokenKind::String);
                return next;
            }
            i = next.max(i + 1);
        }
        self.s.say(
            at,
            end,
            format!("This input is not closed: a line `{tag}` is missing"),
        );
        self.s.text.len()
    }

    fn from_image(&mut self, at: usize, word_end: usize, end: usize) {
        self.end_stage();
        self.count += 1;
        let line = self.s.slice(word_end, end);
        let mut words: Vec<(usize, &'t str)> = Vec::new();
        for w in line.split_whitespace() {
            // Pointers into the same text: the offset is exact, also for a word seen twice.
            let off = w.as_ptr() as usize - line.as_ptr() as usize;
            if !w.starts_with("--") && w != "\\" {
                words.push((word_end + off, w));
            }
        }
        let Some(&(image_at, image)) = words.first() else {
            self.s.say(at, word_end, "`FROM` needs an image");
            return;
        };
        self.s
            .paint(image_at, image_at + image.len(), TokenKind::Type);
        self.s.variables(image_at, image_at + image.len(), true);
        let mut name = short(image);
        let mut pick = (image_at, image_at + image.len());
        match (words.get(1), words.get(2)) {
            (Some(&(a, w)), Some(&(b, stage))) if w.eq_ignore_ascii_case("as") => {
                self.s.paint(a, a + w.len(), TokenKind::Keyword);
                self.s.paint(b, b + stage.len(), TokenKind::Label);
                if self.stages.iter().any(|s| s.eq_ignore_ascii_case(stage)) {
                    self.s.say(
                        b,
                        b + stage.len(),
                        format!("A stage `{stage}` is there already"),
                    );
                }
                self.stages.push(stage.to_owned());
                stage.clone_into(&mut name);
                pick = (b, b + stage.len());
            }
            (Some(&(a, w)), _) => {
                self.s
                    .say(a, a + w.len(), "After the image only `AS name` may come");
            }
            _ => {}
        }
        let part = self.s.part(0, SymbolKind::Object, &name, pick, end);
        if let Some(p) = part.and_then(|i| self.s.out.parts.get_mut(i)) {
            p.range.0 = at;
        }
        self.s.detail(part, image);
        self.stage = Some((part, at));
    }

    /// Flags, texts and variables of an instruction.
    fn arguments(&mut self, name: &str, from: usize, end: usize) {
        let mut i = from;
        let mut start = true;
        while i < end {
            let b = self.s.byte(i);
            match b {
                b'"' | b'\'' => {
                    let mut e = i + 1;
                    while e < end && self.s.byte(e) != b {
                        e += if self.s.byte(e) == b'\\' && b == b'"' {
                            2
                        } else {
                            1
                        };
                    }
                    let mut e = (e + 1).min(end);
                    while !self.s.text.is_char_boundary(e) {
                        e += 1;
                    }
                    self.s.paint(i, e, TokenKind::String);
                    if b == b'"' {
                        self.s.variables(i, e, true);
                    }
                    i = e;
                    start = false;
                    continue;
                }
                b'-' if start && self.s.byte(i + 1) == b'-' => {
                    let mut e = i;
                    while e < end && !matches!(self.s.byte(e), b'=' | b' ' | b'\n' | b'\t') {
                        e += 1;
                    }
                    self.s.paint(i, e, TokenKind::Annotation);
                    if self.s.slice(i, e) == "--from" {
                        self.from_flag(e + 1, end);
                    }
                    i = e;
                    continue;
                }
                b'=' if matches!(name, "ENV" | "ARG" | "LABEL") => {
                    let word = self.s.slice(from, i);
                    let a = from + word.rfind([' ', '\t', '\n']).map_or(0, |n| n + 1);
                    if !self.s.slice(a, i).contains('=') {
                        self.s.paint(a, i, TokenKind::Property);
                    }
                }
                b'$' => {
                    let mut e = i + 1;
                    if self.s.byte(e) == b'{' {
                        e = self.s.slice(i, end).find('}').map_or(end, |n| i + n + 1);
                    } else {
                        while self.s.byte(e).is_ascii_alphanumeric() || self.s.byte(e) == b'_' {
                            e += 1;
                        }
                    }
                    if e > i + 1 {
                        self.s.paint(i, e, TokenKind::Constant);
                    }
                    i = e;
                    start = false;
                    continue;
                }
                _ => {}
            }
            start = b.is_ascii_whitespace();
            i += 1;
        }
    }

    /// `--from=2`: a stage that is not there yet.
    fn from_flag(&mut self, at: usize, end: usize) {
        let mut e = at;
        while e < end && !self.s.byte(e).is_ascii_whitespace() {
            e += 1;
        }
        let stage = self.s.slice(at, e);
        self.s.paint(at, e, TokenKind::Label);
        if let Ok(n) = stage.parse::<usize>()
            && n + 1 >= self.count.max(1)
        {
            self.s
                .say(at, e, format!("There is no stage {n} above this one"));
        }
    }
}
