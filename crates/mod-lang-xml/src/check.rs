//! What is wrong with an XML text, in words and at its place. One wrong tag
//! gives one message: what is after it is still read.

use core_syntax::Found;

struct Open<'t> {
    name: &'t str,
    start: usize,
    end: usize,
    /// Already said to be unfinished.
    said: bool,
}

const NAMED: &[&str] = &["amp", "lt", "gt", "quot", "apos"];

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.')
}

struct Check<'t> {
    text: &'t str,
    found: Vec<Found>,
    open: Vec<Open<'t>>,
    roots: usize,
    /// A DOCTYPE may define entities of its own.
    doctype: bool,
}

impl<'t> Check<'t> {
    fn from(&self, at: usize) -> &'t str {
        self.text.get(at..).unwrap_or_default()
    }

    fn say(&mut self, start: usize, end: usize, message: impl Into<String>) {
        self.found.push(Found {
            start,
            end,
            message: message.into(),
        });
    }

    /// The name at `at`, and where it ends.
    fn name(&self, at: usize) -> (&'t str, usize) {
        let rest = self.from(at);
        let n = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
        (rest.get(..n).unwrap_or_default(), at + n)
    }

    /// After `mark`, or the end with a message about what was opened.
    fn past(&mut self, start: usize, opened: usize, mark: &str, what: &str) -> usize {
        if let Some(i) = self.from(start + opened).find(mark) {
            return start + opened + i + mark.len();
        }
        self.say(
            start,
            start + opened,
            format!("This {what} is not closed: `{mark}` is missing"),
        );
        // The rest of the file is in it.
        self.open.clear();
        self.text.len()
    }

    /// `&` starts an entity; alone it must be written `&amp;`.
    fn entities(&mut self, start: usize, end: usize) {
        let part = self.text.get(start..end).unwrap_or_default();
        for (i, _) in part.match_indices('&') {
            let at = start + i;
            let rest = part.get(i + 1..).unwrap_or_default();
            let word = rest
                .find(|c: char| !(is_name(c) || c == '#'))
                .map_or(rest, |n| rest.get(..n).unwrap_or_default());
            let closed = rest.as_bytes().get(word.len()) == Some(&b';');
            if word.is_empty() || !closed {
                self.say(at, at + 1, "`&` must be written `&amp;` here");
            } else if !(word.starts_with('#') || NAMED.contains(&word) || self.doctype) {
                self.say(
                    at,
                    at + word.len() + 2,
                    format!("Unknown entity `&{word};`"),
                );
            }
        }
    }

    fn blank(&self, at: usize) -> usize {
        let rest = self.from(at);
        at + (rest.len() - rest.trim_start().len())
    }

    /// Attributes from `at`; where the tag ends, and whether it closes itself.
    fn attributes(&mut self, name: &str, tag: usize, mut at: usize) -> (usize, bool) {
        let mut seen: Vec<&str> = Vec::new();
        loop {
            let gap = self.blank(at);
            let rest = self.from(gap);
            if rest.starts_with("/>") {
                return (gap + 2, true);
            }
            if rest.starts_with('>') {
                return (gap + 1, false);
            }
            if rest.is_empty() || rest.starts_with('<') {
                self.say(
                    tag,
                    tag + 1 + name.len(),
                    format!("The tag `<{name}` is not finished: `>` is missing"),
                );
                return (gap, false);
            }
            let (attr, end) = self.name(gap);
            if attr.is_empty() {
                let n = rest.chars().next().map_or(1, char::len_utf8);
                self.say(gap, gap + n, format!("Unexpected text in `<{name}`"));
                at = gap + n;
                continue;
            }
            if gap == at {
                self.say(gap, end, format!("A space is missing before `{attr}`"));
            }
            if seen.contains(&attr) {
                self.say(gap, end, format!("`{attr}` is given twice"));
            }
            seen.push(attr);
            let eq = self.blank(end);
            if !self.from(eq).starts_with('=') {
                self.say(gap, end, format!("`{attr}` has no value"));
                at = end;
                continue;
            }
            let value = self.blank(eq + 1);
            let quote = self.from(value).chars().next();
            let Some(q) = quote.filter(|c| matches!(c, '"' | '\'')) else {
                self.say(gap, end, format!("The value of `{attr}` must be in quotes"));
                let rest = self.from(value);
                let n = rest
                    .find(|c: char| c.is_whitespace() || matches!(c, '>' | '<' | '/'))
                    .unwrap_or(rest.len());
                at = value + n;
                continue;
            };
            // `<` cannot be in a value: the quote is missing before it.
            let body = self.from(value + 1);
            match body.find([q, '<']) {
                Some(n) if body.get(n..).is_some_and(|b| b.starts_with(q)) => {
                    self.entities(value + 1, value + 1 + n);
                    at = value + 1 + n + 1;
                }
                other => {
                    self.say(
                        value,
                        value + 1,
                        format!("The value of `{attr}` is not closed"),
                    );
                    return (value + 1 + other.unwrap_or(body.len()), false);
                }
            }
        }
    }

    fn close(&mut self, start: usize, at: usize) -> usize {
        let (name, end) = self.name(at);
        let gap = self.blank(end);
        let after = if self.from(gap).starts_with('>') {
            gap + 1
        } else {
            self.say(
                start,
                end,
                format!("`</{name}` is not finished: `>` is missing"),
            );
            end
        };
        match self.open.iter().rposition(|o| o.name == name) {
            Some(i) => {
                // Those opened in it and never closed.
                for o in self
                    .open
                    .split_off(i)
                    .into_iter()
                    .skip(1)
                    .filter(|o| !o.said)
                {
                    self.say(
                        o.start,
                        o.end,
                        format!("`<{0}>` is not closed: `</{0}>` is missing", o.name),
                    );
                }
            }
            None => {
                let message = self.open.last().map_or_else(
                    || format!("`</{name}>` closes nothing"),
                    |o| {
                        format!(
                            "`</{name}>` closes nothing: `</{}>` is expected here",
                            o.name
                        )
                    },
                );
                // Most often its name is misspelt: then it is said here, not twice.
                if let Some(o) = self.open.last_mut() {
                    o.said = true;
                }
                self.say(start, after, message);
            }
        }
        after
    }

    fn run(&mut self) {
        let mut at = 0;
        while at < self.text.len() {
            let next = self.from(at).find('<').map_or(self.text.len(), |i| at + i);
            if next > at {
                self.entities(at, next);
                let part = self.text.get(at..next).unwrap_or_default();
                let words = part.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
                if self.open.is_empty() && !words.is_empty() {
                    let start = at + part.find(words).unwrap_or(0);
                    self.say(
                        start,
                        start + words.len(),
                        "Text outside of the root element",
                    );
                }
                at = next;
                continue;
            }
            let rest = self.from(at);
            if rest.starts_with("<!--") {
                at = self.past(at, 4, "-->", "comment");
            } else if rest.starts_with("<![CDATA[") {
                at = self.past(at, 9, "]]>", "CDATA section");
            } else if rest.starts_with("<?") {
                if rest.starts_with("<?xml ") && at > 0 && self.text.get(..at) != Some("\u{feff}") {
                    self.say(
                        at,
                        at + 5,
                        "`<?xml` must be the very first thing in the file",
                    );
                }
                at = self.past(at, 2, "?>", "instruction");
            } else if rest.starts_with("<!") {
                self.doctype = true;
                at = self.doctype_end(at);
            } else if rest.starts_with("</") {
                at = self.close(at, at + 2);
            } else {
                at = self.start_tag(at);
            }
        }
        for o in std::mem::take(&mut self.open)
            .into_iter()
            .filter(|o| !o.said)
        {
            self.say(
                o.start,
                o.end,
                format!("`<{0}>` is not closed: `</{0}>` is missing", o.name),
            );
        }
        if self.roots == 0 && !self.text.trim().is_empty() && self.found.is_empty() {
            self.say(0, 0, "The file has no root element");
        }
    }

    /// `<!DOCTYPE … [ … ]>`: its own declarations stand in brackets.
    fn doctype_end(&mut self, start: usize) -> usize {
        let mut deep = false;
        for (i, c) in self.from(start).char_indices() {
            match c {
                '[' => deep = true,
                ']' => deep = false,
                '>' if !deep => return start + i + 1,
                _ => {}
            }
        }
        self.say(
            start,
            start + 2,
            "This declaration is not closed: `>` is missing",
        );
        self.open.clear();
        self.text.len()
    }

    fn start_tag(&mut self, start: usize) -> usize {
        let (name, end) = self.name(start + 1);
        if name.is_empty() {
            self.say(
                start,
                start + 1,
                "A tag name is missing, or `<` must be written `&lt;`",
            );
            return start + 1;
        }
        if self.open.is_empty() {
            self.roots += 1;
            if self.roots == 2 {
                self.say(
                    start,
                    end,
                    format!("`<{name}>` is a second root element; a file has one"),
                );
            }
        }
        let (after, empty) = self.attributes(name, start, end);
        if !empty {
            let said = !self.text.get(..after).is_some_and(|t| t.ends_with('>'));
            self.open.push(Open {
                name,
                start,
                end,
                said,
            });
        }
        after
    }
}

/// Everything that is wrong, by place.
pub(crate) fn check(text: &str) -> Vec<Found> {
    let mut c = Check {
        text,
        found: Vec::new(),
        open: Vec::new(),
        roots: 0,
        doctype: false,
    };
    c.run();
    c.found.sort_by_key(|f| (f.start, f.end));
    c.found
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::check;

    fn said(text: &str) -> Vec<(String, String)> {
        check(text)
            .into_iter()
            .map(|f| (text[f.start..f.end].to_owned(), f.message))
            .collect()
    }

    fn one(text: &str, at: &str, message: &str) {
        assert_eq!(said(text), [(at.to_owned(), message.to_owned())], "{text}");
    }

    #[test]
    fn good_files_have_no_problem() {
        for t in [
            "<a/>",
            "\u{feff}<?xml version=\"1.0\"?>\n<!-- <b> & -->\n<a x='1' y = \"&lt;&#10;\">é &amp; <b/><![CDATA[ <c> & ]]></a>\n",
            "<!DOCTYPE a [ <!ENTITY me \"x\"> ]><a>&me;</a>",
            "",
        ] {
            assert_eq!(said(t), [], "{t}");
            assert_eq!(
                roxmltree::Document::parse_with_options(
                    t,
                    roxmltree::ParsingOptions {
                        allow_dtd: true,
                        ..Default::default()
                    }
                )
                .is_ok(),
                !t.is_empty(),
                "{t}"
            );
        }
    }

    #[test]
    fn a_wrong_tag_is_said_once_and_where_it_is() {
        one("<a><b></a>", "<b", "`<b>` is not closed: `</b>` is missing");
        one(
            "<a></c></a>",
            "</c>",
            "`</c>` closes nothing: `</a>` is expected here",
        );
        one(
            "<a><b>x</b>",
            "<a",
            "`<a>` is not closed: `</a>` is missing",
        );
        one(
            "<a><b </a>",
            "<b",
            "The tag `<b` is not finished: `>` is missing",
        );
        one(
            "<a></a><b/>",
            "<b",
            "`<b>` is a second root element; a file has one",
        );
        one(
            "<r><dep>x</dpe></r>",
            "</dpe>",
            "`</dpe>` closes nothing: `</dep>` is expected here",
        );
        one("<a/>x", "x", "Text outside of the root element");
        one(
            "<a><!-- x</a>",
            "<!--",
            "This comment is not closed: `-->` is missing",
        );
    }

    #[test]
    fn attributes_and_entities() {
        one("<a x=1/>", "x", "The value of `x` must be in quotes");
        one("<a x/>", "x", "`x` has no value");
        one("<a x='1' x='2'/>", "x", "`x` is given twice");
        one("<a>b & c</a>", "&", "`&` must be written `&amp;` here");
        one("<a>&nope;</a>", "&nope;", "Unknown entity `&nope;`");
        one(
            "\n<?xml version='1.0'?><a/>",
            "<?xml",
            "`<?xml` must be the very first thing in the file",
        );
    }

    #[test]
    fn half_typed_text_never_breaks_it() {
        let whole = "<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY e 'é'>]><a é='1'>&amp;<!--ü--><![CDATA[ß]]><b/></a>";
        for (i, _) in whole.char_indices() {
            let _ = check(&whole[..i]);
            let _ = check(&whole[i..]);
        }
    }
}
