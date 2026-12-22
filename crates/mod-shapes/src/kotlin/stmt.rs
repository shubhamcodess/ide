//! Statements.

use std::collections::HashMap;

use tree_sitter::Node;

use super::expr::{bare_condition, infix};
use super::names::{primitive, word};
use super::{Around, Conv, Leaves, Var, braces, deeper, field, gives_null, kid, kids, walk};

fn jumps(kind: &str) -> bool {
    matches!(
        kind,
        "return_statement"
            | "throw_statement"
            | "break_statement"
            | "continue_statement"
            | "yield_statement"
    )
}

/// Whether a body of its own starts here: another method, class or lambda.
fn apart(kind: &str) -> bool {
    matches!(
        kind,
        "lambda_expression"
            | "class_body"
            | "class_declaration"
            | "enum_declaration"
            | "record_declaration"
            | "interface_declaration"
    )
}

impl Conv<'_> {
    pub(super) fn scoped<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.scopes.push(HashMap::new());
        let out = f(self);
        self.scopes.pop();
        out
    }

    /// The statements of a block, without its braces.
    pub(super) fn inside(&mut self, b: Node<'_>) -> String {
        let all = Self::all(b);
        self.scoped(|c| c.list(&all, Self::statement))
    }

    /// Whether a name gets a value anywhere in the method or lambda around `n`, but for its declaration.
    pub(super) fn assigned(&self, n: Node<'_>, name: &str) -> bool {
        let mut top = n;
        while let Some(p) = top.parent() {
            top = p;
            if matches!(
                p.kind(),
                "method_declaration"
                    | "constructor_declaration"
                    | "class_body"
                    | "compact_constructor_declaration"
                    | "program"
            ) {
                break;
            }
        }
        self.assigned_in(top, name)
    }

    pub(super) fn assigned_in(&self, top: Node<'_>, name: &str) -> bool {
        let mut found = false;
        walk(top, &mut |k| {
            let to = match k.kind() {
                "assignment_expression" => field(k, "left"),
                "update_expression" => kids(k).first().copied(),
                _ => None,
            };
            found |= to.is_some_and(|t| t.kind() == "identifier" && self.t(t) == name);
            !found
        });
        found
    }

    pub(super) fn statement(&mut self, n: Node<'_>) -> Option<String> {
        Some(match n.kind() {
            "expression_statement" => kids(n).first().map(|e| self.effect(*e))?,
            "local_variable_declaration" => self.local(n),
            "return_statement" => self.leave(n),
            "if_statement" => self.branch(n),
            "while_statement" => {
                let c = self.condition(n);
                let b = self.looped(n, "");
                format!("while ({c}) {b}")
            }
            "do_statement" => {
                let b = self.looped(n, "");
                let c = self.condition(n);
                format!("do {b} while ({c})")
            }
            "for_statement" => self.for_loop(n),
            "enhanced_for_statement" => {
                let v = self.f(n, "value");
                let name = self.name(n).to_owned();
                let ty = field(n, "type").map(|t| self.simple(t)).unwrap_or_default();
                self.scoped(|c| {
                    c.declare(
                        &name,
                        Var {
                            ty,
                            ..Var::default()
                        },
                    );
                    let changed = field(n, "body").is_some_and(|b| c.assigned_in(b, &name));
                    let mut b = c.looped(n, "");
                    if changed {
                        b = b.replacen("{\n", &format!("{{\n    var {0} = {0}\n", word(&name)), 1);
                    }
                    format!("for ({} in {v}) {b}", word(&name))
                })
            }
            "switch_expression" => self.when(n, false),
            "block" => format!("run {}", braces(&self.inside(n))),
            "throw_statement" => format!(
                "throw {}",
                kids(n).first().map(|e| self.expr(*e)).unwrap_or_default()
            ),
            "break_statement" => match kids(n).first() {
                Some(l) => format!("break@{}", self.t(*l)),
                None if self.around.last() == Some(&Around::Switch) => "return@run".to_owned(),
                None => "break".to_owned(),
            },
            "continue_statement" => {
                let update = self.around.iter().rev().find_map(|a| match a {
                    Around::Loop(u) => Some(u.clone()),
                    Around::Switch => None,
                });
                match kids(n).first() {
                    Some(l) => {
                        if self
                            .around
                            .iter()
                            .any(|a| matches!(a, Around::Loop(u) if !u.is_empty()))
                        {
                            self.note(
                                n,
                                "check that the loop still counts on before this `continue`",
                            );
                        }
                        format!("continue@{}", self.t(*l))
                    }
                    None => match update {
                        Some(u) if !u.is_empty() => format!("{u}\ncontinue"),
                        _ => "continue".to_owned(),
                    },
                }
            }
            "yield_statement" => {
                self.note(
                    n,
                    "a value in the middle of a `when` branch: make it the branch's last line",
                );
                kids(n).first().map(|e| self.expr(*e))?
            }
            "labeled_statement" => {
                let k = kids(n);
                let label = k.first().map_or("", |l| self.t(*l)).to_owned();
                let s = k
                    .get(1)
                    .and_then(|s| self.statement(*s))
                    .unwrap_or_default();
                format!("{label}@ {s}")
            }
            "synchronized_statement" => {
                let on = kid(n, "parenthesized_expression")
                    .map(|p| self.expr(p))
                    .unwrap_or_default();
                let b = field(n, "body").map(|b| self.inside(b)).unwrap_or_default();
                format!("synchronized{on} {}", braces(&b))
            }
            "assert_statement" => {
                let k = kids(n);
                let c = k.first().map(|c| self.expr(*c)).unwrap_or_default();
                match k.get(1) {
                    Some(m) => {
                        let m = self.expr(*m);
                        format!("assert({c}) {{ {m} }}")
                    }
                    None => format!("assert({c})"),
                }
            }
            "try_statement" | "try_with_resources_statement" => self.attempt(n),
            "explicit_constructor_invocation" | ";" => return None,
            _ => return self.declaration(n),
        })
    }

    fn condition(&mut self, n: Node<'_>) -> String {
        bare_condition(&self.f(n, "condition"))
    }

    /// A body in braces, whatever it was.
    fn body(&mut self, n: Option<Node<'_>>) -> String {
        let Some(b) = n else { return braces("") };
        let inner = if b.kind() == "block" {
            self.inside(b)
        } else {
            self.scoped(|c| c.list(&[b], Self::statement))
        };
        braces(&inner)
    }

    fn looped(&mut self, n: Node<'_>, update: &str) -> String {
        self.around.push(Around::Loop(update.to_owned()));
        let b = self.body(field(n, "body"));
        self.around.pop();
        b
    }

    fn branch(&mut self, n: Node<'_>) -> String {
        let c = self.condition(n);
        let then = field(n, "consequence");
        let other = field(n, "alternative");
        if let (Some(t), None) = (then, other)
            && jumps(t.kind())
            && let Some(s) = self.statement(t)
            && !s.contains('\n')
        {
            return format!("if ({c}) {s}");
        }
        let t = self.body(then);
        match other {
            None => format!("if ({c}) {t}"),
            Some(e) if e.kind() == "if_statement" => {
                format!("if ({c}) {t} else {}", self.branch(e))
            }
            Some(e) => format!("if ({c}) {t} else {}", self.body(Some(e))),
        }
    }

    /// An expression for what it does, not for its value.
    pub(super) fn effect(&mut self, n: Node<'_>) -> String {
        if n.kind() == "parenthesized_expression"
            && let Some(k) = kids(n).first()
        {
            return self.effect(*k);
        }
        if n.kind() != "assignment_expression" {
            return self.expr(n);
        }
        let (Some(l), Some(r)) = (field(n, "left"), field(n, "right")) else {
            return self.expr(n);
        };
        let op = field(n, "operator").map_or("=", |o| self.t(o));
        let left = self.expr(l);
        // `a = b = c` is two steps.
        if r.kind() == "assignment_expression" && op == "=" {
            let first = self.effect(r);
            let from = self.f(r, "left");
            return format!("{first}\n{left} = {from}");
        }
        let ty = self.type_of(l);
        if let Some(w) = infix(op.trim_end_matches('=')).filter(|_| op.len() > 1) {
            let right = self.expr(r);
            let right = if r.kind() == "binary_expression" {
                format!("({right})")
            } else {
                right
            };
            return format!("{left} = {left} {w} {right}");
        }
        let right = if op == "=" {
            self.value(r, &ty, &self.kotlin_type(l))
        } else {
            self.expr(r)
        };
        format!("{left} {op} {right}")
    }

    fn kotlin_type(&self, n: Node<'_>) -> String {
        let name = self.t(n).trim_start_matches("this.");
        self.var(name).map(|v| v.kotlin.clone()).unwrap_or_default()
    }

    /// A value for a place of a known type: a lambda says which interface it is.
    pub(super) fn value(&mut self, n: Node<'_>, java: &str, kotlin: &str) -> String {
        if n.kind() == "lambda_expression" && !java.is_empty() {
            let l = self.lambda(n, java, false);
            return format!(
                "{} {l}",
                kotlin
                    .trim_end_matches('?')
                    .replace("in ", "")
                    .replace("out ", "")
            );
        }
        if n.kind() == "method_reference" && !java.is_empty() {
            let r = self.expr(n);
            let sam = kotlin
                .trim_end_matches('?')
                .replace("in ", "")
                .replace("out ", "");
            return if r.starts_with('{') {
                format!("{sam} {r}")
            } else {
                format!("{sam}({r})")
            };
        }
        self.fit(n, java)
    }

    fn leave(&mut self, n: Node<'_>) -> String {
        let v = kids(n).first().copied();
        let to = self.leaves.last().cloned();
        match (to, v) {
            (Some(Leaves::Lambda(l)), None) => format!("return@{l}"),
            (Some(Leaves::Lambda(l)), Some(v)) => format!("return@{l} {}", self.expr(v)),
            (Some(Leaves::Method(ty)), Some(v)) => {
                let (java, kotlin) = ty.split_once('\n').unwrap_or((&ty, ""));
                format!("return {}", self.value(v, java, kotlin))
            }
            (_, None) => "return".to_owned(),
            (None, Some(v)) => format!("return {}", self.expr(v)),
        }
    }

    fn local(&mut self, n: Node<'_>) -> String {
        let Some(ty) = field(n, "type") else {
            return String::new();
        };
        let mut out = Vec::new();
        let mut w = n.walk();
        let all: Vec<Node<'_>> = n.children_by_field_name("declarator", &mut w).collect();
        for d in all {
            let name = self.name(d).to_owned();
            let init = field(d, "value");
            let dims = field(d, "dimensions").map_or(0, |x| self.t(x).matches('[').count());
            let mut java = self.simple(ty);
            let mut kotlin = self.ty(ty);
            for i in 0..dims {
                kotlin = if i == 0 && primitive(&java).is_some() {
                    format!("{kotlin}Array")
                } else {
                    format!("Array<{kotlin}>")
                };
            }
            java.push_str(&"[]".repeat(dims));
            let inferred = java == "var";
            let basic = primitive(&java).is_some();
            let null =
                !basic && !inferred && (self.null_name(d, &name) || init.is_some_and(gives_null));
            if null {
                kotlin.push('?');
            }
            let changes = self.assigned(n, &name);
            let bang = null && self.inline.contains(&(self.home(d, &name), name.clone()));
            let value = init.map(|v| match v.kind() {
                "array_initializer" => {
                    let base = java.trim_end_matches("[]");
                    let of = if base == java {
                        String::new()
                    } else {
                        self.bare(base)
                    };
                    self.array_values(v, primitive(base), java.matches('[').count(), &of)
                }
                _ => {
                    let sure = !null && !basic && self.maybe(v) && !gives_null(v);
                    let s = self.value(v, if inferred { "" } else { &java }, &kotlin);
                    if sure { format!("{s}!!") } else { s }
                }
            });
            let said = init.is_some_and(|v| self.says_type(v, &java, &kotlin));
            let keyword = if changes { "var" } else { "val" };
            let shown = if inferred || said {
                String::new()
            } else {
                format!(": {kotlin}")
            };
            self.declare(
                &name,
                Var {
                    ty: if inferred {
                        init.map(|v| self.type_of(v)).unwrap_or_default()
                    } else {
                        java
                    },
                    kotlin,
                    bang,
                    now: None,
                },
            );
            out.push(match value {
                Some(v) => format!("{keyword} {}{shown} = {v}", word(&name)),
                None => format!("{keyword} {}{shown}", word(&name)),
            });
        }
        out.join("\n")
    }

    /// Whether a value shows its type itself, so it need not be written.
    pub(super) fn says_type(&self, v: Node<'_>, java: &str, kotlin: &str) -> bool {
        if kotlin.ends_with('?') {
            return false;
        }
        match v.kind() {
            "string_literal"
            | "true"
            | "false"
            | "character_literal"
            | "decimal_integer_literal"
            | "decimal_floating_point_literal" => {
                let own = self.type_of(v);
                own == java || (java == "double" && own == "int")
            }
            "object_creation_expression" => {
                let diamond = field(v, "type")
                    .and_then(|t| kid(t, "type_arguments"))
                    .is_some_and(|a| kids(a).is_empty());
                !diamond && kid(v, "class_body").is_none() && self.type_of(v) == java
            }
            "lambda_expression" | "method_reference" => true,
            "cast_expression" => field(v, "type").is_some_and(|t| self.ty(t) == kotlin),
            "array_creation_expression" | "array_initializer" => {
                primitive(java.trim_end_matches("[]")).is_some()
            }
            _ => false,
        }
    }

    fn for_loop(&mut self, n: Node<'_>) -> String {
        self.scoped(|c| c.counted(n).unwrap_or_else(|| c.by_hand(n)))
    }

    /// `for (int i = a; i < b; i++)` as a range.
    fn counted(&mut self, n: Node<'_>) -> Option<String> {
        let init = field(n, "init").filter(|i| i.kind() == "local_variable_declaration")?;
        let mut w = n.walk();
        let updates: Vec<Node<'_>> = n.children_by_field_name("update", &mut w).collect();
        let mut w = init.walk();
        let vars: Vec<Node<'_>> = init.children_by_field_name("declarator", &mut w).collect();
        let ([var], [update]) = (vars.as_slice(), updates.as_slice()) else {
            return None;
        };
        let ty = field(init, "type").map(|t| self.t(t))?;
        let name = self.name(*var);
        let cond = field(n, "condition").filter(|k| k.kind() == "binary_expression")?;
        let body = field(n, "body")?;
        let (l, r) = (field(cond, "left")?, field(cond, "right")?);
        if !matches!(ty, "int" | "long") || self.t(l) != name || self.assigned_in(body, name) {
            return None;
        }
        // The end is worked out once in Kotlin: it must not move.
        let mut moves = false;
        walk(r, &mut |k| {
            match k.kind() {
                "method_invocation" => {
                    let o = field(k, "object").map_or("", |o| self.t(o));
                    let b = self.t(body);
                    moves |= !matches!(self.name(k), "size" | "length" | "min" | "max" | "get")
                        || super::CHANGES.iter().any(|m| {
                            !matches!(*m, "set" | "sort") && b.contains(&format!("{o}.{m}("))
                        });
                }
                "identifier" => moves |= self.assigned_in(body, self.t(k)),
                _ => {}
            }
            true
        });
        if moves {
            return None;
        }
        let op = field(cond, "operator").map(|o| self.t(o))?;
        let u = self.t(*update).replace(' ', "");
        let up = u.contains('+');
        let step =
            if u.ends_with("++") || u.ends_with("--") || u.starts_with("++") || u.starts_with("--")
            {
                String::new()
            } else {
                let by = field(*update, "right").filter(|_| {
                    u.starts_with(&format!("{name}+=")) || u.starts_with(&format!("{name}-="))
                })?;
                if by.kind() != "decimal_integer_literal" {
                    return None;
                }
                format!(" step {}", self.t(by))
            };
        let from = field(*var, "value").map(|v| self.fit(v, ty))?;
        let to = self.side_of_range(r);
        let range = match (op, up) {
            ("<", true) => format!("{from} until {to}"),
            ("<=", true) => format!("{from}..{to}"),
            (">=", false) => format!("{from} downTo {to}"),
            (">", false) => {
                if let Ok(v) = to.parse::<i64>() {
                    format!("{from} downTo {}", v + 1)
                } else {
                    format!("{from} downTo {to} + 1")
                }
            }
            _ => return None,
        };
        self.declare(
            name,
            Var {
                ty: ty.to_owned(),
                ..Var::default()
            },
        );
        let b = self.looped(n, "");
        Some(format!("for ({} in {range}{step}) {b}", word(name)))
    }

    fn side_of_range(&mut self, n: Node<'_>) -> String {
        let s = self.expr(n);
        if n.kind() == "ternary_expression" {
            format!("({s})")
        } else {
            s
        }
    }

    fn by_hand(&mut self, n: Node<'_>) -> String {
        let mut w = n.walk();
        let inits: Vec<Node<'_>> = n.children_by_field_name("init", &mut w).collect();
        let mut w = n.walk();
        let updates: Vec<Node<'_>> = n.children_by_field_name("update", &mut w).collect();
        let mut names = Vec::new();
        let mut lines = Vec::new();
        for i in inits {
            if i.kind() == "local_variable_declaration" {
                let mut w = i.walk();
                names.extend(
                    i.children_by_field_name("declarator", &mut w)
                        .map(|d| self.name(d).to_owned()),
                );
                lines.push(self.local(i));
            } else {
                lines.push(self.effect(i));
            }
        }
        let c = field(n, "condition")
            .map_or_else(|| "true".to_owned(), |c| bare_condition(&self.expr(c)));
        let update: Vec<String> = updates.into_iter().map(|u| self.effect(u)).collect();
        let update = update.join("\n");
        let b = self.looped(n, &update);
        let ends =
            field(n, "body").is_some_and(|b| kids(b).last().is_some_and(|l| jumps(l.kind())));
        let inner = b
            .strip_prefix("{\n")
            .and_then(|b| b.strip_suffix("\n}").or_else(|| b.strip_suffix('}')))
            .unwrap_or_default()
            .to_owned();
        let more = if update.is_empty() || ends {
            String::new()
        } else {
            deeper(&update)
        };
        let inside: Vec<String> = [inner, more]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect();
        let whole = format!("while ({c}) {{\n{}\n}}", inside.join("\n"));
        lines.push(whole);
        let out = lines.join("\n");
        if names.is_empty() {
            out
        } else if self.declared_twice(n, &names) {
            format!("run {}", braces(&out))
        } else {
            out
        }
    }

    /// Whether the method has another variable of one of these names.
    fn declared_twice(&self, n: Node<'_>, names: &[String]) -> bool {
        let mut top = n;
        while let Some(p) = top.parent() {
            top = p;
            if matches!(
                p.kind(),
                "method_declaration" | "constructor_declaration" | "lambda_expression"
            ) {
                break;
            }
        }
        let mut seen = 0;
        walk(top, &mut |k| {
            if matches!(
                k.kind(),
                "variable_declarator" | "enhanced_for_statement" | "resource"
            ) && names.iter().any(|x| x == self.name(k))
            {
                seen += 1;
            }
            true
        });
        seen > names.len()
    }

    /// A `switch`, for its value or for what it does.
    pub(super) fn when(&mut self, n: Node<'_>, value: bool) -> String {
        let Some(on) = field(n, "condition") else {
            return String::new();
        };
        let inner = kids(on).first().copied();
        let what = bare_condition(&self.expr(on));
        let ty = inner.map(|i| self.type_of(i)).unwrap_or_default();
        let body = field(n, "body").map(Self::all).unwrap_or_default();
        let own_break = !value && body.iter().any(|b| self.breaks_inside(*b));
        self.around.push(Around::Switch);
        let mut entries: Vec<(String, String)> = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        for (i, part) in body.iter().enumerate() {
            if super::is_comment(*part) {
                continue;
            }
            self.scopes.push(HashMap::new());
            let parts = Self::all(*part);
            for l in parts.iter().filter(|p| p.kind() == "switch_label") {
                labels.extend(self.label(*l, &ty, &what));
            }
            let mut code: Vec<Node<'_>> = parts
                .into_iter()
                .filter(|p| p.kind() != "switch_label")
                .collect();
            let empty = code.iter().all(|c| super::is_comment(*c));
            let group = part.kind() == "switch_block_statement_group";
            if group && empty && i + 1 < body.len() {
                self.scopes.pop();
                continue;
            }
            if group {
                self.fall_through(&body, i, &mut code);
            }
            let text = self.when_body(&code, value);
            self.scopes.pop();
            let all = std::mem::take(&mut labels);
            let label = if all.iter().any(|l| l == "else") {
                "else".to_owned()
            } else {
                all.join(", ")
            };
            entries.push((label, text));
        }
        self.around.pop();
        // `else` is the last one in Kotlin.
        entries.sort_by_key(|e| e.0 == "else");
        if !value && entries.last().is_none_or(|e| e.0 != "else") {
            entries.push(("else".to_owned(), "{}".to_owned()));
        }
        let lines: Vec<String> = entries
            .into_iter()
            .map(|(l, t)| format!("{l} -> {t}"))
            .collect();
        let when = format!("when ({what}) {}", braces(&lines.join("\n")));
        if own_break {
            format!("run {}", braces(&when))
        } else {
            when
        }
    }

    /// A branch that does not end goes on with the next ones: they are written again.
    fn fall_through<'t>(&mut self, body: &[Node<'t>], i: usize, code: &mut Vec<Node<'t>>) {
        let ends = |code: &[Node<'_>]| {
            code.iter()
                .rfind(|c| !super::is_comment(**c))
                .is_some_and(|l| self.never_ends(*l))
        };
        let mut next = i + 1;
        let falls = !ends(code) && next < body.len();
        let mut more = code.clone();
        while !ends(&more) && next < body.len() {
            more.extend(
                Self::all(body[next])
                    .into_iter()
                    .filter(|p| p.kind() != "switch_label" && !super::is_comment(*p)),
            );
            next += 1;
        }
        *code = more;
        if falls {
            self.note(
                body[i],
                "this `case` went on into the next one: its code is written in both",
            );
        }
    }

    fn never_ends(&self, n: Node<'_>) -> bool {
        match n.kind() {
            "block" => kids(n).last().is_some_and(|l| self.never_ends(*l)),
            "if_statement" => {
                field(n, "consequence").is_some_and(|c| self.never_ends(c))
                    && field(n, "alternative").is_some_and(|c| self.never_ends(c))
            }
            "while_statement" => field(n, "condition").is_some_and(|c| self.t(c) == "(true)"),
            k => jumps(k),
        }
    }

    fn when_body(&mut self, code: &[Node<'_>], value: bool) -> String {
        let mut code = code.to_vec();
        // `{ … break; }` of one branch.
        if let [b] = code.as_slice()
            && b.kind() == "block"
        {
            code = Self::all(*b);
        }
        if code
            .iter()
            .rfind(|c| !super::is_comment(**c))
            .is_some_and(|l| l.kind() == "break_statement" && kids(*l).is_empty())
        {
            let at = code.iter().rposition(|c| c.kind() == "break_statement");
            if let Some(at) = at {
                code.remove(at);
            }
        }
        let last = code.iter().rfind(|c| !super::is_comment(**c)).copied();
        let s = self.list(&code, |c, k| match k.kind() {
            "yield_statement" if Some(k) == last => kids(k).first().map(|v| c.expr(*v)),
            "expression_statement" if value => kids(k).first().map(|v| c.expr(*v)),
            _ => c.statement(k),
        });
        let one = code.len() == 1
            && !code
                .iter()
                .any(|c| c.kind() == "local_variable_declaration");
        if s.is_empty() {
            "{}".to_owned()
        } else if one && !code.iter().any(|c| super::is_comment(*c)) {
            s
        } else {
            braces(&s)
        }
    }

    /// A `break` that leaves this switch from inside another statement.
    fn breaks_inside(&self, part: Node<'_>) -> bool {
        let code: Vec<Node<'_>> = kids(part)
            .into_iter()
            .filter(|p| p.kind() != "switch_label")
            .collect();
        let mut code = code;
        if let [b] = code.as_slice()
            && b.kind() == "block"
        {
            code = kids(*b);
        }
        let last = code.last().copied();
        code.iter().any(|c| {
            let mut found = false;
            walk(*c, &mut |k| {
                if k.kind() == "break_statement" && kids(k).is_empty() && Some(k) != last {
                    found = true;
                }
                !(apart(k.kind())
                    || k.kind() == "switch_expression"
                    || k.kind().ends_with("for_statement")
                    || matches!(k.kind(), "while_statement" | "do_statement"))
            });
            found
        })
    }

    fn label(&mut self, n: Node<'_>, ty: &str, on: &str) -> Vec<String> {
        if self.t(n).starts_with("default") {
            return vec!["else".to_owned()];
        }
        let mut out = Vec::new();
        for k in kids(n) {
            match k.kind() {
                "pattern" => {
                    let Some(p) = kids(k).first().copied() else {
                        continue;
                    };
                    if p.kind() == "record_pattern" {
                        self.note(
                            p,
                            "take the record's parts by name: Kotlin has no patterns for them here",
                        );
                    }
                    let parts = kids(p);
                    let t = parts.first().map(|t| self.ty(*t)).unwrap_or_default();
                    if let (Some(name), "type_pattern") = (parts.get(1), p.kind()) {
                        let plain = on.chars().all(|c| c.is_alphanumeric() || c == '_');
                        let now = if plain {
                            on.to_owned()
                        } else {
                            format!("({on} as {t})")
                        };
                        let java = parts.first().map(|t| self.simple(*t)).unwrap_or_default();
                        self.declare(
                            self.t(*name),
                            Var {
                                ty: java,
                                kotlin: t.clone(),
                                bang: false,
                                now: Some(now),
                            },
                        );
                    }
                    out.push(format!("is {t}"));
                }
                "guard" => {
                    let g = kids(k).first().map(|g| self.expr(*g)).unwrap_or_default();
                    self.note(k, "a condition in a branch needs Kotlin 2.2");
                    if let Some(l) = out.last_mut() {
                        l.push_str(&format!(" if {g}"));
                    }
                }
                "identifier" => out.push(self.constant(k, ty)),
                _ if self.t(k) == "default" => out.push("else".to_owned()),
                _ => {
                    let s = self.fit(k, ty);
                    out.push(s);
                }
            }
        }
        out
    }

    /// All plain names after `case` in the `switch` around a label.
    fn labels_of(&self, n: Node<'_>) -> Vec<String> {
        let mut at = n;
        while let Some(p) = at.parent() {
            at = p;
            if at.kind() == "switch_block" {
                break;
            }
        }
        kids(at)
            .into_iter()
            .flat_map(kids)
            .filter(|l| l.kind() == "switch_label")
            .flat_map(kids)
            .filter(|k| k.kind() == "identifier")
            .map(|k| self.t(k).to_owned())
            .collect()
    }

    /// The name in `case NEW:`; Kotlin wants the enum before it.
    fn constant(&mut self, n: Node<'_>, ty: &str) -> String {
        let name = self.t(n);
        if self.var(name).is_some() {
            return word(name);
        }
        if self.enums.get(ty).is_some_and(|e| e.contains(name)) {
            return format!("{ty}.{name}");
        }
        let mut of: Vec<&String> = self
            .enums
            .iter()
            .filter(|(_, c)| c.contains(name))
            .map(|(e, _)| e)
            .collect();
        if let (Some(e), None) = (of.pop(), of.pop()) {
            return format!("{e}.{name}");
        }
        if ty.is_empty()
            || primitive(ty).is_some()
            || matches!(ty, "String" | "Integer" | "Character")
        {
            if ty.is_empty() {
                let mut names = self.labels_of(n);
                names.sort();
                if let Some(e) = self.known.iter().find(|e| e.names == names) {
                    self.more_imports.push(e.import.clone());
                    return format!("{}.{name}", e.show);
                }
                self.unknown.push(names);
                self.note(
                    n,
                    format!("write the enum's name before `{name}`, unless it is a constant"),
                );
            }
            return word(name);
        }
        format!("{ty}.{name}")
    }

    fn attempt(&mut self, n: Node<'_>) -> String {
        let catches: Vec<Node<'_>> = kids(n)
            .into_iter()
            .filter(|k| k.kind() == "catch_clause")
            .collect();
        let last = kid(n, "finally_clause");
        self.scopes.push(HashMap::new());
        let resources = field(n, "resources").map(kids).unwrap_or_default();
        let mut heads = Vec::new();
        for r in &resources {
            match field(*r, "value") {
                Some(v) => {
                    let name = self.name(*r).to_owned();
                    let of = self.expr(v);
                    let ty = field(*r, "type")
                        .map(|t| self.simple(t))
                        .unwrap_or_default();
                    self.declare(
                        &name,
                        Var {
                            ty: if ty == "var" { String::new() } else { ty },
                            ..Var::default()
                        },
                    );
                    let of = if v.kind() == "ternary_expression" || v.kind() == "cast_expression" {
                        format!("({of})")
                    } else {
                        of
                    };
                    heads.push(format!("{of}.use {{ {} ->", word(&name)));
                }
                None => {
                    let of = kids(*r).first().map(|k| self.expr(*k)).unwrap_or_default();
                    heads.push(format!("{of}.use {{"));
                }
            }
        }
        let mut body = field(n, "body").map(|b| self.inside(b)).unwrap_or_default();
        self.scopes.pop();
        for h in heads.iter().rev() {
            body = format!("{h}\n{}\n}}", deeper(&body));
        }
        if !resources.is_empty() && catches.is_empty() && last.is_none() {
            return body;
        }
        let mut out = format!("try {}", braces(&body));
        for c in catches {
            let Some(p) = kid(c, "catch_formal_parameter") else {
                continue;
            };
            let name = match self.name(p) {
                "" => "e",
                x => x,
            };
            let types = kid(p, "catch_type").map(kids).unwrap_or_default();
            // Kotlin catches one type at a time.
            for t in types {
                let ty = self.ty(t);
                let java = self.simple(t);
                let b = self.scoped(|s| {
                    s.declare(
                        name,
                        Var {
                            ty: java,
                            ..Var::default()
                        },
                    );
                    field(c, "body").map(|b| s.inside(b)).unwrap_or_default()
                });
                out.push_str(&format!(" catch ({}: {ty}) {}", word(name), braces(&b)));
            }
        }
        if let Some(b) = last.and_then(|l| kid(l, "block")) {
            out.push_str(&format!(" finally {}", braces(&self.inside(b))));
        }
        out
    }
}
