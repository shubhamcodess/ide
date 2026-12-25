//! Dockerfiles: instructions, stages, variables, and what a build would refuse.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::{Scan, nearest, short};
use crate::suggest::{Choice, Suggestions, choice};

/// The instructions with what one writes first and what each does.
const KNOWN: &[(&str, &str, &str)] = &[
    ("FROM", "|", "The image a stage starts from"),
    ("RUN", "|", "Runs a command while the image is built"),
    (
        "COPY",
        "|",
        "Copies files into the image: what, then where to",
    ),
    ("WORKDIR", "/|", "The folder the next instructions work in"),
    (
        "ENV",
        "|",
        "A variable that stays in the image, `NAME=value`",
    ),
    ("ARG", "|", "A value the build can be given, `NAME=default`"),
    (
        "EXPOSE",
        "|",
        "The port the application listens on, for readers and tools",
    ),
    (
        "ENTRYPOINT",
        "[\"|\"]",
        "The program that a container of the image is",
    ),
    (
        "CMD",
        "[\"|\"]",
        "What runs when nothing else is said, or the arguments of the entry point",
    ),
    (
        "USER",
        "|",
        "User that the next instructions and the container run as",
    ),
    (
        "HEALTHCHECK",
        "|",
        "How it is known that a container is well",
    ),
    ("LABEL", "|", "Says something about the image, `name=value`"),
    (
        "VOLUME",
        "|",
        "A folder whose data is kept outside the container",
    ),
    (
        "ADD",
        "|",
        "Copies files, also from an address, and unpacks archives",
    ),
    (
        "SHELL",
        "[\"|\"]",
        "The shell that commands written as text run in",
    ),
    ("STOPSIGNAL", "|", "The signal that asks a container to end"),
    (
        "ONBUILD",
        "|",
        "An instruction for images that start from this one",
    ),
];

/// The options of each instruction; those without `=` take no value.
const FLAGS: &[(&str, &[(&str, &str)])] = &[
    (
        "FROM",
        &[("--platform=", "The system and processor of the image")],
    ),
    (
        "COPY",
        &[
            ("--from=", "Copies from a stage above, or from an image"),
            ("--chown=", "Owner of the copies, `user:group`"),
            ("--chmod=", "Rights of the copies"),
            (
                "--link",
                "Copies into a layer of its own, which is used again more often",
            ),
            ("--parents", "Keeps the folders of what is copied"),
            ("--exclude=", "Leaves these out"),
        ],
    ),
    (
        "ADD",
        &[
            ("--chown=", "Owner of the copies, `user:group`"),
            ("--chmod=", "Rights of the copies"),
            ("--checksum=", "What the fetched file must be, `sha256:…`"),
            ("--keep-git-dir=", "Keeps `.git` of a fetched repository"),
            ("--link", "Copies into a layer of its own"),
            ("--unpack=", "Unpacks an archive or leaves it as it is"),
            ("--exclude=", "Leaves these out"),
        ],
    ),
    (
        "RUN",
        &[
            (
                "--mount=",
                "Gives the command a cache, a secret or files, `type=cache,target=…`",
            ),
            (
                "--network=",
                "The network of the command: `default`, `none` or `host`",
            ),
            ("--security=", "`insecure` or `sandbox`"),
            ("--device=", "A device the command can use"),
        ],
    ),
    (
        "HEALTHCHECK",
        &[
            ("--interval=", "How often it looks, `30s`"),
            ("--timeout=", "How long one look may take"),
            (
                "--start-period=",
                "Failures do not count for this long after the start",
            ),
            ("--start-interval=", "How often it looks during that time"),
            ("--retries=", "How many looks may fail in a row"),
        ],
    ),
];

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
    /// The last `CMD` and `ENTRYPOINT` of the open stage.
    ran: [Option<(usize, usize)>; 2],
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
        ran: [None, None],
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
            self.image(at, word_end, end);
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
            self.options(&name, from, end);
            if name == "EXPOSE" {
                self.ports(from, end);
            }
            if let Some(i) = ["CMD", "ENTRYPOINT"].iter().position(|n| *n == name)
                && let Some(slot) = self.ran.get_mut(i)
                && let Some((a, b)) = slot.replace((at, word_end))
            {
                self.s.warn(
                    a,
                    b,
                    format!("Only the last `{name}` of a stage counts: this one does nothing"),
                );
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

    fn image(&mut self, at: usize, word_end: usize, end: usize) {
        self.end_stage();
        self.count += 1;
        self.ran = [None, None];
        self.options("FROM", word_end, end);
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
                        self.stage_flag(e + 1, end);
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

    /// `--form=build`: an option the instruction does not have.
    fn options(&mut self, name: &str, from: usize, end: usize) {
        let known = FLAGS.iter().find(|(n, _)| *n == name).map(|(_, f)| *f);
        let args = self.s.slice(from, end);
        let mut at = from;
        for w in args.split_inclusive(char::is_whitespace) {
            let word = w.trim_end();
            // They stand before everything else.
            if !word.is_empty() && word != "\\" && !word.starts_with("--") {
                break;
            }
            if let (Some(known), true) = (known, word.starts_with("--")) {
                let flag = word.split('=').next().unwrap_or(word);
                let names: Vec<&str> = known.iter().map(|(f, _)| f.trim_end_matches('=')).collect();
                if !names.contains(&flag) {
                    let hint = nearest(flag, &names)
                        .map_or_else(String::new, |k| format!("; did you mean `{k}`?"));
                    self.s.say(
                        at,
                        at + flag.len(),
                        format!("`{name}` has no option `{flag}`{hint}"),
                    );
                }
            }
            at += w.len();
        }
    }

    fn ports(&mut self, from: usize, end: usize) {
        let args = self.s.slice(from, end);
        let mut at = from;
        for w in args.split_inclusive(char::is_whitespace) {
            let word = w.trim_end();
            if !word.is_empty() && word != "\\" && !word.contains(['$', '"', '#']) {
                let (port, protocol) = word.split_once('/').unwrap_or((word, "tcp"));
                let fits = port.splitn(2, '-').all(|p| p.parse::<u16>().is_ok());
                if !fits {
                    let m = format!("`{port}` is no port: a number up to 65535, as in `8080`");
                    self.s.say(at, at + word.len(), m);
                } else if !["tcp", "udp", "sctp"].contains(&protocol.to_lowercase().as_str()) {
                    let m = format!("`{protocol}` is no protocol: `tcp` or `udp`");
                    self.s.say(at, at + word.len(), m);
                }
            }
            at += w.len();
        }
    }

    /// `--from=2`: a stage that is not there yet.
    fn stage_flag(&mut self, at: usize, end: usize) {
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

// --------------------------------------------------------------- suggestions

/// The stages and the variables above a place.
fn above(before: &str) -> (Vec<String>, Vec<String>) {
    let (mut stages, mut vars) = (Vec::new(), Vec::new());
    for l in before.lines() {
        let mut w = l.split_whitespace();
        let name = w.next().unwrap_or_default().to_uppercase();
        let words: Vec<&str> = w.filter(|w| !w.starts_with("--")).collect();
        match (name.as_str(), &words[..]) {
            ("FROM", [_, a, stage, ..]) if a.eq_ignore_ascii_case("as") => {
                stages.push((*stage).to_owned());
            }
            ("ARG" | "ENV", all) => {
                for v in all {
                    // `ENV NAME value`, the old way, has one name only.
                    let Some(n) = v.split('=').next().filter(|_| v.contains('=')) else {
                        vars.extend(all.first().map(|v| (*v).to_owned()));
                        break;
                    };
                    vars.push(n.to_owned());
                }
            }
            _ => {}
        }
    }
    let mut seen = std::collections::HashSet::new();
    vars.retain(|v| seen.insert(v.clone()));
    (stages, vars)
}

pub(crate) fn suggest(text: &str, before: &str) -> Suggestions {
    // An instruction may go on over lines that end with a backslash.
    let mut start = before.rfind('\n').map_or(0, |i| i + 1);
    let first = start;
    while let Some(up) = before.get(..start.saturating_sub(1)).filter(|_| start > 0) {
        let from = up.rfind('\n').map_or(0, |i| i + 1);
        let l = up.get(from..).unwrap_or_default().trim_end();
        let comment = l.trim_start().starts_with('#');
        if !l.ends_with('\\') && !comment {
            break;
        }
        // A comment by itself does not make it go on.
        if comment && !up.get(..from).is_some_and(|t| t.trim_end().ends_with('\\')) {
            break;
        }
        start = from;
    }
    let own = before.get(start..).unwrap_or_default();
    let here = before.get(first..).unwrap_or_default();
    if here.trim_start().starts_with('#') {
        return Suggestions::default();
    }
    let word = own.rsplit(char::is_whitespace).next().unwrap_or_default();
    let at = before.len();
    let end = |stop: fn(char) -> bool| {
        let rest = text.get(at..).unwrap_or_default();
        at + rest.find(stop).unwrap_or(rest.len())
    };
    let space = end(char::is_whitespace);
    let new = |from: usize, to: usize, choices: Vec<Choice>| Suggestions { from, to, choices };
    let mut head = own.split_whitespace();
    let mut name = head.next().unwrap_or_default().to_uppercase();
    let instructions = |all: bool| {
        KNOWN
            .iter()
            .filter(|(n, _, _)| all || !matches!(*n, "FROM" | "ONBUILD"))
            .map(|(n, then, about)| choice(n, format!("{n} {then}"), "", "instruction", about))
            .collect::<Vec<_>>()
    };
    let on_name = own.trim_start() == word;
    if on_name {
        // Written small, it stays small.
        let small = !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase());
        let mut all = instructions(true);
        // Only `ARG` may stand before the first image.
        let begun = before.lines().any(|l| {
            l.split_whitespace()
                .next()
                .is_some_and(|w| w.eq_ignore_ascii_case("FROM"))
        });
        if !begun {
            all.retain(|c| matches!(c.label.as_str(), "FROM" | "ARG"));
        }
        if small {
            for c in &mut all {
                let lower = c.label.to_lowercase();
                c.insert = c.insert.replacen(&c.label, &lower, 1);
                c.label = lower;
            }
        }
        return new(at - word.len(), space, all);
    }
    if name == "ONBUILD" {
        if head.next().is_none_or(|w| w == word) {
            return new(at - word.len(), space, instructions(false));
        }
        name = own
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_uppercase();
    }
    let (stages, vars) = above(before.get(..start).unwrap_or_default());
    let stage = |stages: &[String]| -> Vec<Choice> {
        stages
            .iter()
            .map(|s| choice(s, format!("{s} |"), "stage", "stage", ""))
            .collect()
    };
    // `$NA`, `${NA`
    if let Some(i) = word.rfind('$') {
        let typed = word.get(i + 1..).unwrap_or_default();
        let braced = typed.starts_with('{');
        let typed = typed.trim_start_matches('{');
        if typed.chars().all(|c| c.is_alphanumeric() || c == '_') {
            let to = end(|c| !(c.is_alphanumeric() || c == '_'));
            let closed = text.get(to..).is_some_and(|t| t.starts_with('}'));
            let tail = if braced && !closed { "}" } else { "" };
            let all = vars
                .iter()
                .map(|v| choice(v, format!("{v}{tail}|"), "", "variable", ""))
                .collect();
            return new(at - typed.len(), to, all);
        }
    }
    if let Some(typed) = word.strip_prefix("--from=") {
        return new(at - typed.len(), space, stage(&stages));
    }
    if word.starts_with('-') {
        let flags = FLAGS
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(&[][..], |(_, f)| *f);
        // They stand before everything else.
        let first = own
            .split_whitespace()
            .skip(1)
            .all(|w| w.starts_with('-') || w == "\\");
        let all = flags
            .iter()
            .filter(|(f, _)| first && !own.contains(&format!(" {f}")))
            .map(|(f, about)| {
                let gap = if f.ends_with('=') { "" } else { " " };
                choice(f, format!("{f}{gap}|"), "", "flag", about)
            })
            .collect();
        return new(at - word.len(), space, all);
    }
    let given: Vec<&str> = own
        .split_whitespace()
        .skip(1)
        .filter(|w| !w.starts_with("--"))
        .collect();
    let done = given.len() - usize::from(!word.is_empty() && !given.is_empty());
    let all = match (name.as_str(), done) {
        ("FROM", 0) => stage(&stages),
        ("FROM", 1) => vec![choice(
            "AS",
            "AS |".to_owned(),
            "",
            "value",
            "Gives the stage a name",
        )],
        ("HEALTHCHECK", 0) => vec![
            choice(
                "CMD",
                "CMD |".to_owned(),
                "",
                "value",
                "The command that looks",
            ),
            choice(
                "NONE",
                "NONE|".to_owned(),
                "",
                "value",
                "Turns off the check of the image",
            ),
        ],
        ("STOPSIGNAL", 0) => ["SIGTERM", "SIGINT", "SIGQUIT", "SIGKILL"]
            .iter()
            .map(|s| choice(s, format!("{s}|"), "", "value", ""))
            .collect(),
        _ => Vec::new(),
    };
    new(at - word.len(), space, all)
}
