//! Code of other languages, coloured by its words: scripts and pages of a
//! service, its schemas, and samples inside documents. Nothing is checked:
//! that takes the language itself.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

pub(crate) struct Rules {
    keywords: &'static str,
    constants: &'static str,
    /// Words before the name of something declared, and what that is.
    declares: &'static [(&'static str, SymbolKind)],
    /// `//` and `/* */`.
    slashes: bool,
    /// `#` to the end of the line.
    hash: bool,
    /// Texts in three quotes.
    triple: bool,
    /// Backticks hold a text over several lines, with `${}` in it.
    backtick: bool,
    /// `/x/` may be a pattern.
    pattern: bool,
    /// A word before `:` or `=` at the start of a line is a name of a setting.
    fields: bool,
}

const PLAIN: Rules = Rules {
    keywords: "",
    constants: " true false null ",
    declares: &[],
    slashes: true,
    hash: false,
    triple: false,
    backtick: false,
    pattern: false,
    fields: false,
};
const TYPES: &[(&str, SymbolKind)] = &[
    ("class", SymbolKind::Class),
    ("interface", SymbolKind::Interface),
    ("enum", SymbolKind::Enum),
    ("record", SymbolKind::Record),
    ("trait", SymbolKind::Interface),
    ("object", SymbolKind::Object),
    ("fun", SymbolKind::Function),
    ("def", SymbolKind::Function),
];
const SCRIPT: Rules = Rules {
    keywords: " abstract as async await break case catch class const continue debugger declare default delete do else enum export extends finally for from function get if implements import in infer instanceof interface is keyof let namespace new of override private protected public readonly return satisfies set static super switch this throw try type typeof var void while with yield any boolean number string never unknown object symbol ",
    constants: " true false null undefined NaN Infinity ",
    declares: &[
        ("class", SymbolKind::Class),
        ("interface", SymbolKind::Interface),
        ("enum", SymbolKind::Enum),
        ("function", SymbolKind::Function),
        ("type", SymbolKind::TypeAlias),
        ("namespace", SymbolKind::Package),
    ],
    backtick: true,
    pattern: true,
    ..PLAIN
};
const GROOVY: Rules = Rules {
    keywords: " abstract as assert boolean break byte case catch char class continue def default do double else enum extends final finally float for goto if implements import in instanceof int interface long native new package private protected public return short static super switch synchronized this throw throws trait transient try var void volatile while ",
    declares: TYPES,
    triple: true,
    ..PLAIN
};
const JAVA: Rules = Rules {
    keywords: " abstract assert boolean break byte case catch char class const continue default do double else enum extends final finally float for if implements import instanceof int interface long native new non-sealed package permits private protected public record return sealed short static strictfp super switch synchronized this throw throws transient try var void volatile when while yield ",
    declares: TYPES,
    triple: true,
    ..PLAIN
};
const KOTLIN: Rules = Rules {
    keywords: " abstract actual annotation as break by catch class companion const constructor continue crossinline data do else enum expect external final finally for fun get if import in infix init inline inner interface internal is it lateinit noinline object open operator out override package private protected public reified return sealed set super suspend tailrec this throw try typealias val value var vararg when where while ",
    declares: TYPES,
    triple: true,
    ..PLAIN
};
const SCALA: Rules = Rules {
    keywords: " abstract case catch class def do else enum extends extension final finally for forSome given if implicit import inline lazy match new object override package private protected return sealed super then this throw trait try type using val var while with yield ",
    declares: TYPES,
    triple: true,
    ..PLAIN
};
const PYTHON: Rules = Rules {
    keywords: " and as assert async await break case class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return self try while with yield ",
    constants: " True False None ",
    declares: TYPES,
    slashes: false,
    hash: true,
    triple: true,
    ..PLAIN
};
const GO: Rules = Rules {
    keywords: " any bool break byte case chan const continue default defer else error fallthrough float32 float64 for func go goto if import int int32 int64 interface map package range return rune select string struct switch type uint uint32 uint64 var ",
    constants: " true false nil iota ",
    declares: &[
        ("func", SymbolKind::Function),
        ("type", SymbolKind::TypeAlias),
    ],
    backtick: true,
    ..PLAIN
};
const PROTO: Rules = Rules {
    keywords: " bool bytes double edition enum extend extensions fixed32 fixed64 float group import int32 int64 map max message oneof option optional package public repeated required reserved returns rpc service sfixed32 sfixed64 sint32 sint64 stream string syntax to uint32 uint64 weak ",
    declares: &[
        ("message", SymbolKind::Record),
        ("service", SymbolKind::Interface),
        ("enum", SymbolKind::Enum),
        ("rpc", SymbolKind::Method),
    ],
    ..PLAIN
};
const GRAPHQL: Rules = Rules {
    keywords: " directive enum extend fragment implements input interface mutation on query repeatable scalar schema subscription type union Boolean Float ID Int String ",
    declares: &[
        ("type", SymbolKind::Class),
        ("input", SymbolKind::Record),
        ("interface", SymbolKind::Interface),
        ("enum", SymbolKind::Enum),
        ("union", SymbolKind::TypeAlias),
        ("scalar", SymbolKind::TypeAlias),
    ],
    slashes: false,
    hash: true,
    triple: true,
    fields: true,
    ..PLAIN
};
const CONF: Rules = Rules {
    keywords: " include resource variable module provider output data locals terraform upstream server location ",
    constants: " true false null on off yes no ",
    hash: true,
    slashes: false,
    fields: true,
    ..PLAIN
};

pub(crate) fn script(text: &str) -> Reading {
    read(text, &SCRIPT)
}
pub(crate) fn groovy(text: &str) -> Reading {
    read(text, &GROOVY)
}
pub(crate) fn java(text: &str) -> Reading {
    read(text, &JAVA)
}
pub(crate) fn kotlin(text: &str) -> Reading {
    read(text, &KOTLIN)
}
pub(crate) fn scala(text: &str) -> Reading {
    read(text, &SCALA)
}
pub(crate) fn python(text: &str) -> Reading {
    read(text, &PYTHON)
}
pub(crate) fn go(text: &str) -> Reading {
    read(text, &GO)
}
pub(crate) fn proto(text: &str) -> Reading {
    read(text, &PROTO)
}
pub(crate) fn graphql(text: &str) -> Reading {
    read(text, &GRAPHQL)
}
pub(crate) fn conf(text: &str) -> Reading {
    read(text, &CONF)
}

const fn starts_word(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b >= 0x80
}
const fn in_word(b: u8) -> bool {
    starts_word(b) || b.is_ascii_digit()
}

fn read(text: &str, r: &Rules) -> Reading {
    let mut s = Scan::new(text);
    // Where each `{` stands, and what it is the body of.
    let mut open: Vec<(usize, Option<usize>)> = Vec::new();
    // Something declared whose body may come.
    let mut waiting: Option<usize> = None;
    let mut declares: Option<SymbolKind> = None;
    // The last byte that was not white space: tells a pattern from a division.
    let mut last = b'\n';
    while !s.done() {
        let at = s.at;
        let b = s.here();
        let next = s.byte(at + 1);
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => {
                s.at += 1;
                continue;
            }
            b'/' if r.slashes && next == b'/' => {
                s.comment();
                continue;
            }
            b'#' if r.hash => {
                s.comment();
                continue;
            }
            b'/' if r.slashes && next == b'*' => {
                let end = s
                    .slice(at + 2, text.len())
                    .find("*/")
                    .map_or(text.len(), |n| at + n + 4);
                s.paint(at, end, TokenKind::Comment);
                s.out.folds.push((at, end, FoldKind::Comment));
                s.at = end;
                continue;
            }
            b'/' if r.pattern && b"(,=:[!&|?{};\n>".contains(&last) => pattern(&mut s),
            b'"' | b'\'' => quoted(&mut s, r.triple),
            b'`' if r.backtick => long(&mut s, "`"),
            b'@' if starts_word(next) => {
                s.at += 1;
                s.while_(|b| in_word(b) || b == b'.');
                s.paint(at, s.at, TokenKind::Annotation);
            }
            b'{' => {
                open.push((at, waiting.take()));
                s.at += 1;
            }
            b'}' => {
                if let Some((from, part)) = open.pop() {
                    s.out.folds.push((from, at, FoldKind::Region));
                    s.end_part(part, at + 1);
                }
                s.at += 1;
            }
            _ if b.is_ascii_digit() => {
                s.while_(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'));
                s.paint(at, s.at, TokenKind::Number);
            }
            _ if starts_word(b) => {
                s.while_(in_word);
                word(&mut s, at, last, r, &mut declares, &mut waiting, open.len());
            }
            _ => {
                if b == b';' {
                    waiting = None;
                }
                s.at += 1;
            }
        }
        last = s.before();
    }
    s.out
}

fn word(
    s: &mut Scan<'_>,
    at: usize,
    last: u8,
    r: &Rules,
    declares: &mut Option<SymbolKind>,
    waiting: &mut Option<usize>,
    depth: usize,
) {
    let end = s.at;
    let word = s.slice(at, end);
    let listed = |list: &str| list.contains(&format!(" {word} "));
    let mut after = end;
    while s.byte(after) == b' ' {
        after += 1;
    }
    if let Some(kind) = declares.take() {
        let function = matches!(kind, SymbolKind::Function | SymbolKind::Method);
        let paint = if function {
            TokenKind::Function
        } else {
            TokenKind::Type
        };
        let name = word.to_owned();
        s.paint(at, end, paint);
        *waiting = s.part(depth, kind, &name, (at, end), s.line_end(end));
        return;
    }
    let kind = if last == b'.' && s.byte(after) != b'(' {
        TokenKind::Property
    } else if last != b'.' && listed(r.constants) {
        TokenKind::Constant
    } else if last != b'.' && listed(r.keywords) {
        // `type: x` and `get(…)` use such words as names.
        if s.byte(after) != b':' {
            *declares = r
                .declares
                .iter()
                .find(|(w, _)| *w == word)
                .map(|(_, k)| *k)
                .filter(|_| starts_word(s.byte(after)));
        }
        TokenKind::Keyword
    } else if s.byte(after) == b'(' {
        TokenKind::Function
    } else if r.fields && last == b'\n' || r.fields && matches!(s.byte(after), b':' | b'=') {
        TokenKind::Property
    } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
        if word.len() > 1 && !word.contains(|c: char| c.is_ascii_lowercase()) {
            TokenKind::Constant
        } else {
            TokenKind::Type
        }
    } else {
        return;
    };
    s.paint(at, end, kind);
}

fn quoted(s: &mut Scan<'_>, triple: bool) {
    let q = s.here();
    let three = if q == b'"' { "\"\"\"" } else { "'''" };
    if triple && s.rest().starts_with(three) {
        long(s, three);
        return;
    }
    let from = s.at;
    let end = s.line_end(from);
    s.at += 1;
    while s.at < end && s.here() != q {
        s.at += if s.here() == b'\\' { 2 } else { 1 };
    }
    s.at = (s.at + 1).min(end);
    s.paint(from, s.at, TokenKind::String);
    s.variables(from, s.at, false);
}

/// A text over several lines, to `close`.
fn long(s: &mut Scan<'_>, close: &str) {
    let from = s.at;
    let mut i = from + close.len();
    let end = loop {
        let Some(n) = s.slice(i, s.text.len()).find(close) else {
            break s.text.len();
        };
        if s.byte(i + n - 1) != b'\\' || n == 0 {
            break i + n + close.len();
        }
        i += n + close.len();
    };
    s.paint(from, end, TokenKind::String);
    s.variables(from, end, false);
    s.at = end;
}

/// `/x/g`, or only a slash when nothing closes it on the line.
fn pattern(s: &mut Scan<'_>) {
    let from = s.at;
    let end = s.line_end(from);
    let mut class = false;
    let mut i = from + 1;
    while i < end {
        match s.byte(i) {
            b'\\' => i += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => {
                s.at = i + 1;
                s.while_(|b| b.is_ascii_lowercase());
                s.paint(from, s.at, TokenKind::Escape);
                return;
            }
            _ => {}
        }
        i += 1;
    }
    s.at = from + 1;
}
