//! What stands around a place: the ranges a selection grows through, and the
//! expressions that end at a dot (for templates typed behind them).

use serde::Serialize;
use tree_sitter::{Node, Tree};

use crate::lines::{LineIndex, Pos, Range};

/// An expression that ends where something was typed behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ending {
    /// Where it stands.
    pub range: Range,
    /// It is the whole statement.
    pub whole: bool,
    /// Where the statement it is part of begins, when one can be put before it.
    pub statement: Option<Pos>,
}

/// `outer` without the blanks inside its brackets or quotes; `None` when it has none.
fn within(node: Node<'_>, text: &str) -> Option<(usize, usize)> {
    let s = text.get(node.byte_range())?;
    let (open, close) = ["\"\"\"", "\"", "'", "{", "(", "[", "<"]
        .iter()
        .zip(["\"\"\"", "\"", "'", "}", ")", "]", ">"])
        .find(|(a, b)| s.len() >= a.len() + b.len() && s.starts_with(*a) && s.ends_with(b))?;
    let inner = s.get(open.len()..s.len() - close.len())?;
    // Blanks belong to a text, not to code.
    let quoted = open.starts_with(['"', '\'']);
    let cut = if quoted { inner } else { inner.trim() };
    if cut.is_empty() {
        return None;
    }
    let lead = if quoted {
        0
    } else {
        inner.len() - inner.trim_start().len()
    };
    let from = node.start_byte() + open.len() + lead;
    Some((from, from + cut.len()))
}

/// The comment right above a declaration belongs to it.
fn with_comment(node: Node<'_>, text: &str) -> Option<(usize, usize)> {
    let mut from = node.start_byte();
    let mut at = node.prev_sibling();
    while let Some(c) = at.filter(|c| c.kind().contains("comment")) {
        let gap = text.get(c.end_byte()..from)?;
        // Not the one at the end of the line of what is above.
        let line = text.get(..c.start_byte())?.rsplit('\n').next()?;
        if gap.matches('\n').count() > 1 || !line.trim().is_empty() {
            break;
        }
        from = c.start_byte();
        at = c.prev_sibling();
    }
    (from < node.start_byte()).then(|| (from, node.end_byte()))
}

/// Every range that holds `from..to` and more, the closest first.
pub(crate) fn around(
    tree: &Tree,
    text: &str,
    lines: &LineIndex,
    from: usize,
    to: usize,
) -> Vec<Range> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut at = tree.root_node().descendant_for_byte_range(from, to);
    // Behind the last letter of a name one still means the name.
    if from == to && from > 0 {
        let before = tree.root_node().descendant_for_byte_range(from - 1, from);
        let named = |n: &Node<'_>| n.is_named() && n.child_count() == 0;
        if at.is_none_or(|n| !named(&n)) {
            at = before.filter(|n| named(n) && n.end_byte() == from).or(at);
        }
    }
    let mut add = |s: usize, e: usize| {
        let (ps, pe) = out.last().copied().unwrap_or((from, to));
        if s <= ps && e >= pe && (s < ps || e > pe) {
            out.push((s, e));
        }
    };
    while let Some(n) = at {
        if let Some((s, e)) = within(n, text) {
            add(s, e);
        }
        // What only is punctuation says nothing by itself.
        if n.is_named() {
            add(n.start_byte(), n.end_byte());
        }
        if let Some((s, e)) = with_comment(n, text) {
            add(s, e);
        }
        at = n.parent();
    }
    add(0, text.len());
    out.into_iter()
        .map(|(s, e)| Range {
            start: lines.pos(text, s),
            end: lines.pos(text, e),
        })
        .collect()
}

/// Kinds that stand for a value, in the grammars that are used.
fn is_value(kind: &str) -> bool {
    (kind.ends_with("_expression")
        && !matches!(
            kind,
            "assignment_expression"
                | "return_expression"
                | "throw_expression"
                | "lambda_expression"
        ))
        || kind.ends_with("_literal")
        || matches!(
            kind,
            "identifier"
                | "method_invocation"
                | "field_access"
                | "array_access"
                | "callable_reference"
                | "method_reference"
                | "this"
                | "true"
                | "false"
        )
}

/// Where the statement around a value begins, if another can go before it.
fn statement_of(value: Node<'_>, text: &str) -> Option<usize> {
    let mut n = value;
    while let Some(p) = n.parent() {
        match p.kind() {
            "block"
            | "constructor_body"
            | "switch_block_statement_group"
            | "lambda_literal"
            | "ERROR"
            | "program"
            | "source_file" => {
                let line = text.get(..n.start_byte())?.rsplit('\n').next()?;
                return line.trim().is_empty().then(|| n.start_byte());
            }
            // Before these it would run at another time, or once instead of each time.
            "lambda_expression" | "for_statement" | "while_statement" | "do_statement"
            | "do_while_statement" | "function_body" | "class_body" | "when_entry" => return None,
            _ => n = p,
        }
    }
    None
}

/// Values that end at `at`, the shortest first.
pub(crate) fn ending_at(tree: &Tree, text: &str, lines: &LineIndex, at: usize) -> Vec<Ending> {
    let mut out: Vec<Ending> = Vec::new();
    let Some(before) = at.checked_sub(1) else {
        return out;
    };
    let after = text.get(at..).unwrap_or("");
    let rest = after.split('\n').next().unwrap_or("").trim();
    let mut node = tree.root_node().descendant_for_byte_range(before, at);
    while let Some(n) = node.filter(|n| n.end_byte() == at) {
        node = n.parent();
        // The name of a member is no value without what is before its dot.
        let member = n.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                "field_access" | "method_invocation" | "navigation_expression"
            ) && p.start_byte() < n.start_byte()
        });
        if !is_value(n.kind()) || member {
            continue;
        }
        let start = lines.pos(text, n.start_byte());
        if let Some(last) = out.last_mut().filter(|l| l.range.start == start) {
            last.statement = last
                .statement
                .or_else(|| statement_of(n, text).map(|b| lines.pos(text, b)));
            continue;
        }
        let lead = text
            .get(..n.start_byte())
            .and_then(|t| t.rsplit('\n').next())
            .unwrap_or("");
        out.push(Ending {
            range: Range {
                start,
                end: lines.pos(text, at),
            },
            whole: lead.trim().is_empty() && matches!(rest, "" | ";" | "}"),
            statement: statement_of(n, text).map(|b| lines.pos(text, b)),
        });
    }
    out
}
