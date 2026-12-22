//! XML and YAML laid out again (`data.format`, ADR-0055).
//!
//! Only white space ever changes: both texts must have the same other
//! characters in the same order, and mean the same to a parser. If not, the
//! file stays as it is and the person is told why.

/// The text in one step of indentation, or why it stays as it is.
///
/// # Errors
/// When the text is not whole, or laying it out would change what it says.
pub fn xml(text: &str) -> Result<String, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let read = |t: &str| {
        roxmltree::Document::parse_with_options(t.trim_start_matches('\u{feff}'), options)
            .map(|d| meaning(d.root()))
            .map_err(|e| format!("this is not whole XML yet: {e}"))
    };
    let was = read(text)?;
    let out = Xml::new(text).run();
    if !same_ink(text, &out) || read(&out)? != was {
        return Err("its layout matters to what it says".to_owned());
    }
    Ok(out)
}

fn same_ink(a: &str, b: &str) -> bool {
    let ink = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    ink(a) == ink(b)
}

/// Elements, attributes and texts, without the white space between elements.
fn meaning(n: roxmltree::Node<'_, '_>) -> Vec<String> {
    let mut out = Vec::new();
    for d in n.descendants() {
        if d.is_element() {
            let attrs: Vec<String> = d
                .attributes()
                .map(|a| format!("{:?}{}={:?}", a.namespace(), a.name(), a.value()))
                .collect();
            let depth = d.ancestors().count();
            out.push(format!("{depth} {:?} {}", d.tag_name(), attrs.join(" ")));
        } else if d.is_text() {
            let t = d.text().unwrap_or_default();
            let between = t.trim().is_empty()
                && d.parent_element()
                    .is_some_and(|p| p.children().any(|c| c.is_element() || c.is_comment()));
            // An empty line inside an element without children says nothing either.
            if !between {
                out.push(t.to_owned());
            }
        }
    }
    out
}

/// The step most tags go in by: a tab, two spaces or four.
fn step(text: &str) -> &'static str {
    let mut found = [0usize; 3];
    let mut before = 0;
    for l in text.lines().filter(|l| l.trim_start().starts_with('<')) {
        if l.starts_with('\t') {
            found[0] += 1;
            continue;
        }
        let n = l.len() - l.trim_start_matches(' ').len();
        match n.saturating_sub(before) {
            2 => found[1] += 1,
            4 => found[2] += 1,
            _ => {}
        }
        before = n;
    }
    if found[0] > found[1] + found[2] {
        "\t"
    } else if found[1] > found[2] {
        "  "
    } else {
        "    "
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Open,
    Close,
    /// `<a/>`, a comment, an instruction or the document type.
    Whole,
    Text,
}

/// The pieces of the text, in order; together they are all of it.
fn pieces(text: &str) -> Vec<(Kind, &str)> {
    let mut out: Vec<(Kind, &str)> = Vec::new();
    let mut at = 0;
    while let Some(rest) = text.get(at..).filter(|r| !r.is_empty()) {
        let until = |end: &str, from: usize| {
            rest.get(from..)
                .and_then(|r| r.find(end))
                .map_or(rest.len(), |i| from + i + end.len())
        };
        let (kind, len) = if rest.starts_with("<!--") {
            (Kind::Whole, until("-->", 4))
        } else if rest.starts_with("<![CDATA[") {
            (Kind::Text, until("]]>", 9))
        } else if rest.starts_with("<?") {
            (Kind::Whole, until("?>", 2))
        } else if rest.starts_with("<!") {
            (Kind::Whole, doctype(rest))
        } else if rest.starts_with("</") {
            (Kind::Close, until(">", 2))
        } else if rest.starts_with('<') {
            let n = tag(rest);
            let whole = rest.get(..n).is_some_and(|t| t.ends_with("/>"));
            (if whole { Kind::Whole } else { Kind::Open }, n)
        } else {
            (Kind::Text, rest.find('<').unwrap_or(rest.len()))
        };
        out.push((kind, rest.get(..len).unwrap_or(rest)));
        at += len;
    }
    out
}

fn tag(rest: &str) -> usize {
    let mut quote = None;
    for (i, c) in rest.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return i + 1,
            _ => {}
        }
    }
    rest.len()
}

fn doctype(rest: &str) -> usize {
    let mut inside = 0;
    for (i, c) in rest.char_indices() {
        match c {
            '[' => inside += 1,
            ']' => inside -= 1,
            '>' if inside == 0 => return i + 1,
            _ => {}
        }
    }
    rest.len()
}

struct Xml<'a> {
    parts: Vec<(Kind, &'a str)>,
    step: &'static str,
    out: String,
}

impl<'a> Xml<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            parts: pieces(text),
            step: step(text),
            out: String::with_capacity(text.len()),
        }
    }

    /// The index after the element that opens at `i`.
    fn end(&self, i: usize) -> usize {
        let mut depth = 0;
        for (j, (k, _)) in self.parts.iter().enumerate().skip(i) {
            match k {
                Kind::Open => depth += 1,
                Kind::Close => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return j + 1;
            }
        }
        self.parts.len()
    }

    /// Whether the element's own content has words, so its spaces may matter.
    fn has_words(&self, i: usize, end: usize) -> bool {
        let mut depth = 0;
        self.parts
            .get(i..end)
            .unwrap_or_default()
            .iter()
            .any(|(k, t)| {
                match k {
                    Kind::Open => depth += 1,
                    Kind::Close => depth -= 1,
                    Kind::Text => return depth == 1 && !t.trim().is_empty(),
                    Kind::Whole => {}
                }
                false
            })
    }

    fn line(&mut self, depth: usize, blank: bool) {
        if !self.out.is_empty() {
            self.out.push('\n');
            if blank {
                self.out.push('\n');
            }
        }
        for _ in 0..depth {
            self.out.push_str(self.step);
        }
    }

    /// A tag as written; one over several lines keeps them, two steps in.
    fn tag(&mut self, text: &str, depth: usize) {
        let mut quote = None;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match quote {
                Some(q) if q == c => quote = None,
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c == '\n' => {
                    while self.out.ends_with([' ', '\t', '\r']) {
                        self.out.pop();
                    }
                    while chars.next_if(|c| c.is_whitespace()).is_some() {}
                    let closing = matches!(chars.peek(), Some('>' | '/'));
                    self.line(if closing { depth } else { depth + 2 }, false);
                    continue;
                }
                _ => {}
            }
            self.out.push(c);
        }
    }

    fn run(mut self) -> String {
        let mut depth = 0usize;
        let mut blank = false;
        let mut i = 0;
        while let Some(&(kind, text)) = self.parts.get(i) {
            i += 1;
            match kind {
                Kind::Text => {
                    blank = text.matches('\n').count() > 1;
                    if !text.trim().is_empty() {
                        self.out.push_str(text);
                    }
                    continue;
                }
                Kind::Whole => {
                    self.line(depth, blank);
                    if text.starts_with("<!") || text.starts_with("<?") {
                        self.out.push_str(text);
                    } else {
                        self.tag(text, depth);
                    }
                }
                Kind::Open => {
                    self.line(depth, blank);
                    self.tag(text, depth);
                    let end = self.end(i - 1);
                    let inner = self.parts.get(i..end.saturating_sub(1)).unwrap_or_default();
                    let empty = inner
                        .iter()
                        .all(|(k, t)| *k == Kind::Text && t.trim().is_empty());
                    if empty || text.contains("xml:space") || self.has_words(i - 1, end) {
                        // Its words stay exactly as they are.
                        let rest: String = self
                            .parts
                            .get(i..end)
                            .unwrap_or_default()
                            .iter()
                            .map(|(_, t)| *t)
                            .collect();
                        self.out.push_str(&rest);
                        i = end;
                    } else {
                        depth += 1;
                    }
                }
                Kind::Close => {
                    depth = depth.saturating_sub(1);
                    self.line(depth, false);
                    self.out.push_str(text);
                }
            }
            blank = false;
        }
        self.out.push('\n');
        self.out
    }
}

/// The text in steps of two spaces, or why it stays as it is.
///
/// # Errors
/// When the text is not YAML yet (a template, say), or laying it out would change its values.
pub fn yaml(text: &str) -> Result<String, String> {
    let read = |t: &str| {
        yaml_rust2::YamlLoader::load_from_str(t).map_err(|e| format!("this is not YAML yet: {e}"))
    };
    // Loose spaces after the last line end are nobody's text.
    let text = text.trim_end_matches([' ', '\t']);
    let was = read(text)?;
    let out = lay_yaml(text);
    if !same_ink(text, &out) || read(&out).as_ref() != Ok(&was) {
        return Err("its layout matters to what it says".to_owned());
    }
    Ok(out)
}

/// What a line leaves open for the lines after it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum After {
    Nothing,
    /// A block of text (`|`, `>`), deeper than this.
    Block(usize),
    Quote(char),
    /// Brackets that are not closed.
    Flow(i32),
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

/// Reads one line of values; `was` is what the line before left open.
/// Answers what stays open and where a comment starts.
fn scan(l: &str, was: After) -> (After, Option<usize>) {
    let (mut quote, mut flow) = match was {
        After::Quote(q) => (Some(q), 0),
        After::Flow(n) => (None, n),
        _ => (None, 0),
    };
    let b: Vec<(usize, char)> = l.char_indices().collect();
    let mut i = 0;
    let mut fresh = true;
    while let Some(&(at, c)) = b.get(i) {
        let next = b.get(i + 1).map(|x| x.1);
        if let Some(q) = quote {
            if (q == '"' && c == '\\') || (q == '\'' && c == '\'' && next == Some('\'')) {
                i += 1;
            } else if c == q {
                quote = None;
                fresh = false;
            }
        } else {
            let before = i.checked_sub(1).and_then(|p| b.get(p)).map(|x| x.1);
            match c {
                '#' if before.is_none_or(char::is_whitespace) => {
                    return (open(quote, flow), Some(at));
                }
                // Only a value that starts with a quote is quoted.
                '"' | '\'' if fresh => quote = Some(c),
                '[' | '{' if fresh || flow > 0 => flow += 1,
                ']' | '}' if flow > 0 => flow -= 1,
                _ => {}
            }
            let starts = matches!(c, ':' | '-' | '?') && next.is_none_or(char::is_whitespace);
            if starts || (flow > 0 && matches!(c, ',' | '[' | '{' | ':')) {
                fresh = true;
            } else if !c.is_whitespace() && quote.is_none() {
                fresh = false;
            }
        }
        i += 1;
    }
    (open(quote, flow), None)
}

fn open(quote: Option<char>, flow: i32) -> After {
    match quote {
        Some(q) => After::Quote(q),
        None if flow > 0 => After::Flow(flow),
        None => After::Nothing,
    }
}

/// Whether a line, without its comment, ends in the header of a block of text.
fn block(l: &str) -> bool {
    let word = l.trim_end().rsplit([' ', '\t']).next().unwrap_or_default();
    let mut c = word.chars();
    matches!(c.next(), Some('|' | '>')) && c.all(|c| matches!(c, '+' | '-' | '1'..='9'))
}

/// The byte after `key:` when a line starts with one.
fn after_key(l: &str) -> Option<usize> {
    let quoted = l.chars().next().filter(|c| matches!(c, '"' | '\''));
    let from = match quoted {
        Some(q) => l.get(1..)?.find(q)? + 2,
        None => 0,
    };
    let rest = l.get(from..)?;
    let i = rest
        .char_indices()
        .find(|(i, c)| {
            *c == ':'
                && rest
                    .get(i + 1..)
                    .is_none_or(|r| r.is_empty() || r.starts_with(' '))
        })?
        .0;
    (quoted.is_none() || rest.get(..i)?.trim().is_empty()).then_some(from + i + 1)
}

fn lay_yaml(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    // Open levels: the column a level had, and the one it gets.
    let mut levels: Vec<(usize, usize)> = Vec::new();
    // Comments wait for the line they belong to.
    let mut waiting: Vec<(usize, String)> = Vec::new();
    let mut after = After::Nothing;
    // How far the lines of an open value move, and the column they must pass.
    let (mut shift, mut floor) = (0isize, 0usize);
    let mut first_of_block = false;
    // The column of a block's first line: only spaces past it are text.
    let mut content = usize::MAX;
    for raw in text.lines() {
        let l = raw.trim_end();
        let col = indent(l);
        if let After::Block(deeper) = after {
            if l.is_empty() || col >= deeper {
                if first_of_block && !l.is_empty() {
                    shift = floor.cast_signed() - col.cast_signed();
                    first_of_block = false;
                    content = col;
                }
                // Spaces at the end are part of such a text, also on a line of their own.
                let spaces = indent(raw);
                out.push(if l.is_empty() {
                    let kept = usize::try_from(spaces.cast_signed() + shift).unwrap_or(0);
                    " ".repeat(if spaces > content { kept } else { 0 })
                } else {
                    moved(raw, col, shift)
                });
                continue;
            }
            after = After::Nothing;
            content = usize::MAX;
        }
        if l.is_empty() {
            if after == After::Nothing {
                waiting.push((0, String::new()));
            } else {
                out.push(String::new());
            }
            continue;
        }
        if after != After::Nothing {
            let to = (col.cast_signed() + shift).max(floor.cast_signed()) - col.cast_signed();
            out.push(moved(l, col, to));
            after = scan(l, after).0;
            continue;
        }
        let body = l.trim_start_matches(' ');
        if body.starts_with('#') {
            waiting.push((col, body.to_owned()));
            continue;
        }
        let start = body.starts_with("---") || body.starts_with("...") || body.starts_with('%');
        if col == 0 && start {
            levels.clear();
            flush(&mut waiting, &mut out, |_| 0);
            out.push(l.to_owned());
            after = if block(l) {
                After::Block(0)
            } else {
                scan(l, After::Nothing).0
            };
            (shift, floor, first_of_block) = (0, 0, true);
            continue;
        }
        let old = levels.clone();
        while levels.last().is_some_and(|t| t.0 > col) {
            levels.pop();
        }
        if levels.last().is_none_or(|t| t.0 < col) {
            let new = levels.last().map_or(0, |t| t.1 + 2);
            levels.push((col, new));
        }
        let new = levels.last().map_or(0, |t| t.1);
        flush(&mut waiting, &mut out, |c| {
            if c == col {
                new
            } else {
                old.iter().rev().find(|t| t.0 <= c).map_or(new, |t| t.1)
            }
        });
        // `- - key: value`: every dash opens a level of its own.
        let (mut line, mut rest, mut at, mut to) = (" ".repeat(new), body, col, new);
        while let Some(r) = rest.strip_prefix('-').filter(|r| r.starts_with(' ')) {
            let r2 = r.trim_start_matches(' ');
            if r2.starts_with('#') {
                break;
            }
            at += 1 + r.len() - r2.len();
            to += 2;
            levels.push((at, to));
            line.push_str("- ");
            rest = r2;
        }
        let (left, comment) = scan(rest, After::Nothing);
        let value = rest.get(..comment.unwrap_or(rest.len())).unwrap_or(rest);
        match after_key(value) {
            // One space after the colon.
            Some(k) if !value.get(k..).unwrap_or_default().trim().is_empty() => {
                line.push_str(value.get(..k).unwrap_or_default());
                line.push(' ');
                line.push_str(value.get(k..).unwrap_or_default().trim_start_matches(' '));
            }
            _ => line.push_str(value),
        }
        if let Some(c) = comment {
            let written = value.len() - value.trim_end().len();
            line.truncate(line.trim_end().len());
            // Comments that stand in a column stay there; one space becomes two.
            line.push_str(&" ".repeat(written.max(2)));
            line.push_str(rest.get(c..).unwrap_or_default());
        }
        out.push(line);
        if block(value) {
            // Its level is that of the key, or of the dash.
            let keyed = after_key(value).is_some();
            let parent = if keyed { (at, to) } else { (col, new) };
            let told = value.trim_end().ends_with(|c: char| c.is_ascii_digit())
                || value
                    .trim_end()
                    .chars()
                    .rev()
                    .nth(1)
                    .is_some_and(|c| c.is_ascii_digit() && block(value));
            after = After::Block(parent.0 + 1);
            shift = parent.1.cast_signed() - parent.0.cast_signed();
            floor = parent.1 + 2;
            first_of_block = !told;
        } else {
            after = left;
            shift = to.cast_signed() - at.cast_signed();
            floor = to + 1;
        }
    }
    flush(&mut waiting, &mut out, |c| {
        levels.iter().rev().find(|t| t.0 <= c).map_or(0, |t| t.1)
    });
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

fn moved(l: &str, col: usize, by: isize) -> String {
    if l.trim().is_empty() && l.len() <= col {
        return String::new();
    }
    let to = usize::try_from(col.cast_signed() + by).unwrap_or(0);
    format!("{}{}", " ".repeat(to), l.get(col..).unwrap_or_default())
}

/// Writes the waiting comments, with one empty line at most between them.
fn flush(
    waiting: &mut Vec<(usize, String)>,
    out: &mut Vec<String>,
    place: impl Fn(usize) -> usize,
) {
    for (col, c) in waiting.drain(..) {
        if c.is_empty() {
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(String::new());
            }
        } else {
            out.push(format!("{}{c}", " ".repeat(place(col))));
        }
    }
}
