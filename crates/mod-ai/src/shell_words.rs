//! Reads a command line as far as a guard needs it (ADR-0133): its commands
//! with their words, where each runs, and what `$(…)`, `sh -c` and text blocks
//! hold. It is no shell: it is for steps taken by mistake, not for one that
//! hides what it does.

use std::sync::LazyLock;

use regex::Regex;

/// Around the number of a text block that was taken out.
const MARK: char = '\u{1}';
const DEEPEST: usize = 4;

/// One command of a line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Part {
    pub(crate) env: Vec<(String, String)>,
    /// Without what only starts it, such as `sudo`; the program by its bare name.
    pub(crate) words: Vec<String>,
    /// Where a `cd` before it went.
    pub(crate) dir: Option<String>,
}

impl Part {
    pub(crate) fn program(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    pub(crate) fn args(&self) -> &[String] {
        self.words.get(1..).unwrap_or_default()
    }

    /// The value of an option, as `--name value` or `--name=value`.
    pub(crate) fn option(&self, names: &[&str]) -> Option<&str> {
        let args = self.args();
        args.iter().enumerate().find_map(|(i, a)| {
            names.iter().find_map(|n| {
                if a == n {
                    args.get(i + 1).map(String::as_str)
                } else {
                    a.strip_prefix(n)?.strip_prefix('=')
                }
            })
        })
    }
}

/// A call of Git: where, which command, and what it is given.
pub(crate) struct Git<'a> {
    pub(crate) dir: Option<String>,
    pub(crate) sub: &'a str,
    pub(crate) args: &'a [String],
}

pub(crate) fn git(p: &Part) -> Option<Git<'_>> {
    if p.program() != "git" {
        return None;
    }
    let mut dir = p.dir.clone();
    let args = p.args();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        match a.as_str() {
            "-C" => {
                let to = args.get(i + 1)?;
                dir = Some(join(dir.as_deref(), to));
                i += 2;
            }
            "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path" => i += 2,
            a if a.starts_with('-') => i += 1,
            sub => {
                return Some(Git {
                    dir,
                    sub,
                    args: &args[i + 1..],
                });
            }
        }
    }
    None
}

fn join(at: Option<&str>, to: &str) -> String {
    at.map_or_else(
        || to.to_owned(),
        |a| {
            std::path::Path::new(a)
                .join(to)
                .to_string_lossy()
                .into_owned()
        },
    )
}

/// The commands of a line in their order, and the text blocks in it.
pub(crate) struct Line {
    pub(crate) parts: Vec<Part>,
    blocks: Vec<String>,
}

impl Line {
    pub(crate) fn of(line: &str) -> Self {
        let mut blocks = Vec::new();
        let text = without_blocks(line, &mut blocks);
        let mut parts = Vec::new();
        read(&text, 0, &mut parts);
        let mut dir: Option<String> = None;
        for p in &mut parts {
            p.dir.clone_from(&dir);
            if matches!(p.program(), "cd" | "pushd")
                && let Some(to) = p.args().iter().find(|a| !a.starts_with('-'))
            {
                dir = Some(join(dir.as_deref(), to));
            }
        }
        Self { parts, blocks }
    }

    /// The text block a word stands for, as in `"$(cat <<EOF … EOF)"`.
    pub(crate) fn block(&self, word: &str) -> Option<&str> {
        let n = word.split(MARK).nth(1)?;
        self.blocks
            .get(n.parse::<usize>().ok()?)
            .map(String::as_str)
    }
}

/// Takes text blocks (`<<EOF`) out and leaves their number.
fn without_blocks(text: &str, blocks: &mut Vec<String>) -> String {
    static BEGINS: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"<<-?\s*(?:'(\w+)'|"(\w+)"|\\?(\w+))"#).ok());
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        let word = BEGINS.as_ref().and_then(|r| {
            let c = r.captures(line)?;
            let word = c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3))?;
            Some((c.get(0)?.range(), word.as_str().to_owned()))
        });
        let ends = |w: &str| lines.clone().position(|l| l.trim() == w);
        if let Some((at, word)) = word
            && let Some(n) = ends(&word)
        {
            let body: Vec<&str> = lines.by_ref().take(n).collect();
            lines.next();
            out.push_str(&line[..at.start]);
            out.push_str(&format!(" {MARK}{}{MARK} ", blocks.len()));
            out.push_str(&line[at.end..]);
            blocks.push(body.join("\n"));
        } else {
            out.push_str(line);
        }
        if lines.peek().is_some() {
            out.push('\n');
        }
    }
    out
}

/// What stands between a bracket and its end, which is taken too.
fn inside(
    it: &mut std::iter::Peekable<std::str::Chars<'_>>,
    open: Option<char>,
    close: char,
) -> String {
    let mut out = String::new();
    let (mut deep, mut quote) = (0_usize, None);
    while let Some(c) = it.next() {
        if c == '\\' {
            out.push(c);
            out.extend(it.next());
            continue;
        }
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == close && deep == 0 => break,
            None if c == close => deep -= 1,
            None if Some(c) == open => deep += 1,
            None => {}
        }
        out.push(c);
    }
    out
}

/// The words of the command that is being read.
#[derive(Default)]
struct Words {
    all: Vec<String>,
    now: String,
    /// There is one, even if it is empty between its quotes.
    has: bool,
    /// It says where input or output goes, and is no word of the command.
    leads: bool,
    /// The next one only names that place.
    skip: bool,
}

impl Words {
    fn end(&mut self) {
        let word = std::mem::take(&mut self.now);
        if std::mem::take(&mut self.has) {
            if std::mem::take(&mut self.leads) {
                self.skip = word.ends_with(['>', '<', '&']);
            } else if !std::mem::take(&mut self.skip) {
                self.all.push(word);
            }
        }
    }

    fn add(&mut self, c: char) {
        self.now.push(c);
        self.has = true;
    }
}

fn read(text: &str, deep: usize, out: &mut Vec<Part>) {
    if deep > DEEPEST {
        return;
    }
    let mut w = Words::default();
    let mut quote = None;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if quote != Some('\'') {
            let inner = if c == '$' && it.peek() == Some(&'(') {
                it.next();
                Some(inside(&mut it, Some('('), ')'))
            } else if c == '`' {
                Some(inside(&mut it, None, '`'))
            } else {
                None
            };
            if let Some(inner) = inner {
                read(&inner, deep + 1, out);
                w.now.push_str(&format!("$({inner})"));
                w.has = true;
                continue;
            }
        }
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => (quote, w.has) = (Some(c), true),
            (Some('\''), c) => w.add(c),
            (_, '\\') => match it.next() {
                Some('\n') | None => {}
                // Between quotes it is itself but before a few signs; so it is in a path of Windows.
                Some(n) if quote.is_some() && !matches!(n, '"' | '\\' | '$' | '`') => {
                    w.add('\\');
                    w.add(n);
                }
                Some(n) => w.add(n),
            },
            (Some(_), c) => w.add(c),
            (None, '&') if w.now.ends_with(['>', '<']) => w.add(c),
            (None, '\n' | ';' | '|' | '&' | '(' | ')') => {
                w.end();
                put(std::mem::take(&mut w).all, deep, out);
            }
            (None, c) if c.is_whitespace() => w.end(),
            (None, c) => {
                w.leads |= matches!(c, '>' | '<');
                w.add(c);
            }
        }
    }
    w.end();
    put(w.all, deep, out);
}

fn assigned(word: &str) -> Option<(String, String)> {
    let (k, v) = word.split_once('=')?;
    let named = k.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    named.then(|| (k.to_owned(), v.to_owned()))
}

/// Without what only starts another command.
fn put(words: Vec<String>, deep: usize, out: &mut Vec<Part>) {
    let mut p = Part::default();
    let mut rest = words.into_iter().peekable();
    while let Some(w) = rest.peek() {
        if let Some(a) = assigned(w) {
            p.env.push(a);
        } else if matches!(
            w.as_str(),
            "sudo"
                | "env"
                | "command"
                | "exec"
                | "time"
                | "nohup"
                | "nice"
                | "xargs"
                | "timeout"
                | "then"
                | "do"
                | "else"
                | "if"
                | "while"
                | "!"
                | "{"
        ) {
            rest.next();
            // Its own options, and how long it may take.
            while rest
                .peek()
                .is_some_and(|w| w.starts_with('-') || w.starts_with(|c: char| c.is_ascii_digit()))
            {
                rest.next();
            }
            continue;
        } else {
            break;
        }
        rest.next();
    }
    p.words = rest.collect();
    let Some(first) = p.words.first_mut() else {
        return;
    };
    if let Some(name) = first.rsplit(['/', '\\']).next() {
        *first = name.trim_end_matches(".exe").to_owned();
    }
    let line = match p.program() {
        "sh" | "bash" | "zsh" | "dash" => p
            .words
            .iter()
            .position(|w| w.starts_with('-') && !w.starts_with("--") && w.ends_with('c'))
            .and_then(|i| p.words.get(i + 1).cloned()),
        "eval" => Some(p.args().join(" ")),
        _ => None,
    };
    if let Some(line) = line {
        read(&line, deep + 1, out);
    } else {
        out.push(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(line: &str) -> Vec<String> {
        Line::of(line)
            .parts
            .iter()
            .map(|p| p.words.join("|"))
            .collect()
    }

    #[test]
    fn a_line_is_taken_apart() {
        assert_eq!(
            all("git add -A && git commit -m 'a; b' 2>&1 | tail -3 > out.txt"),
            ["git|add|-A", "git|commit|-m|a; b", "tail|-3"]
        );
        assert_eq!(
            all("A=1 sudo -n /usr/bin/git push; timeout 5 bash -lc \"git push -f\""),
            ["git|push", "git|push|-f"]
        );
        assert_eq!(
            all("echo \"$(git push -f)\" `ls a`"),
            ["git|push|-f", "ls|a", "echo|$(git push -f)|$(ls a)"]
        );
        assert_eq!(all("if true; then git push; fi")[1], "git|push");
        assert_eq!(all("echo it\\'s \"\" 'x"), ["echo|it's||x"]);
    }

    #[test]
    fn text_blocks_are_words_and_no_commands() {
        let l = Line::of(
            "cd app && git commit -m \"$(cat <<'EOF'\nfix: don't (git push -f\n\nMore\nEOF\n)\" && git -C sub status",
        );
        let commit = l
            .parts
            .iter()
            .find(|p| p.args().first().is_some_and(|a| a == "commit"));
        let message = commit.and_then(|p| l.block(p.words.last()?));
        assert_eq!(message, Some("fix: don't (git push -f\n\nMore"));
        assert!(!l.parts.iter().any(|p| p.words.contains(&"push".to_owned())));
        let dirs: Vec<_> = l.parts.iter().filter_map(git).map(|g| g.dir).collect();
        assert_eq!(dirs, [Some("app".to_owned()), Some("app/sub".to_owned())]);
    }
}
