//! What is before the dot: the declared type of `order` in `order.`, read from
//! the file alone, for completion without a language server (Java).

use tree_sitter::{Node, Tree};

/// The type named before the dot at byte `at`, as written (type arguments
/// dropped). `this` gives the enclosing class; a capitalised name that is no
/// variable is taken as a type.
pub(crate) fn type_at(tree: &Tree, text: &str, at: usize) -> Option<String> {
    let head = text.get(..at)?;
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let head = head.trim_end_matches(ident).trim_end().strip_suffix('.')?;
    let head = head.trim_end();
    let name = &head[head.trim_end_matches(ident).len()..];
    // `a.b.` and `call().` need types we do not have here, except `this.b.`.
    let before = head[..head.len() - name.len()].trim_end();
    let of_this = before.strip_suffix('.').is_some_and(|b| {
        let b = b.trim_end();
        b.strip_suffix("this").is_some_and(|r| !r.ends_with(ident))
    });
    if name.is_empty() || (before.ends_with('.') && !of_this) {
        return None;
    }
    if name == "this" {
        return enclosing(tree, text, at).or_else(|| last_class(head));
    }
    declared(tree.root_node(), text, name, at, of_this).or_else(|| {
        name.starts_with(char::is_uppercase)
            .then(|| name.to_owned())
    })
}

/// The class whose Lombok builder is before the dot: `Order` in
/// `Order.builder().id(1).`, until `build()`.
pub(crate) fn builder_at(text: &str, at: usize) -> Option<String> {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut head = text.get(..at)?.trim_end_matches(ident).trim_end();
    head = head.strip_suffix('.')?.trim_end();
    loop {
        // One call: skip its arguments, then take its name.
        head = head.strip_suffix(')')?;
        let mut depth = 1u32;
        let open = head.char_indices().rev().find_map(|(i, c)| {
            match c {
                ')' => depth += 1,
                '(' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(i)
        })?;
        let before = head[..open].trim_end();
        let name = &before[before.trim_end_matches(ident).len()..];
        let owner = before[..before.len() - name.len()].trim_end();
        let owner = owner.strip_suffix('.')?.trim_end();
        if name == "build" {
            return None;
        }
        if name == "builder" {
            let class = &owner[owner.trim_end_matches(ident).len()..];
            return class
                .starts_with(char::is_uppercase)
                .then(|| class.to_owned());
        }
        head = owner;
    }
}

fn enclosing(tree: &Tree, text: &str, at: usize) -> Option<String> {
    let mut n = tree.root_node().descendant_for_byte_range(at, at)?;
    loop {
        if matches!(
            n.kind(),
            "class_declaration" | "enum_declaration" | "record_declaration"
        ) {
            let name = n.child_by_field_name("name")?;
            return Some(name.utf8_text(text.as_bytes()).ok()?.to_owned());
        }
        n = n.parent()?;
    }
}

/// The last class named before the cursor, for code too broken to have a tree.
fn last_class(head: &str) -> Option<String> {
    let words: Vec<&str> = head.split_whitespace().collect();
    let i = words
        .iter()
        .rposition(|w| matches!(*w, "class" | "enum" | "record"))?;
    let name = words.get(i + 1)?.split(['<', '(', '{']).next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// The type of the variable `name` in scope at `at`: the nearest declaration
/// before it in an enclosing scope, else a field.
fn declared(
    root: Node<'_>,
    text: &str,
    name: &str,
    at: usize,
    only_fields: bool,
) -> Option<String> {
    let src = text.as_bytes();
    let mut best: Option<(usize, String)> = None;
    let mut todo = vec![root];
    while let Some(n) = todo.pop() {
        let mut c = n.walk();
        todo.extend(n.children(&mut c));
        let field = n.kind() == "field_declaration";
        if only_fields && !field {
            continue;
        }
        if !field
            && !matches!(
                n.kind(),
                "local_variable_declaration"
                    | "formal_parameter"
                    | "enhanced_for_statement"
                    | "resource"
                    | "catch_formal_parameter"
            )
        {
            continue;
        }
        let named = |v: Node<'_>| {
            v.child_by_field_name("name")
                .and_then(|x| x.utf8_text(src).ok())
                == Some(name)
        };
        let mut c = n.walk();
        let var = if named(n) {
            Some(n)
        } else {
            n.children(&mut c)
                .find(|v| v.kind() == "variable_declarator" && named(*v))
        };
        let Some(var) = var else { continue };
        // In scope: a field, or the block, method or loop around it holds `at`.
        let mut scope = n;
        if n.kind() != "enhanced_for_statement" {
            scope = n.parent()?;
            while matches!(scope.kind(), "formal_parameters" | "resource_specification") {
                scope = scope.parent()?;
            }
        }
        let holds = scope.start_byte() <= at && at <= scope.end_byte();
        if !field && !(holds && n.start_byte() < at) {
            continue;
        }
        let Some(ty) = type_of(n, var, src) else {
            continue;
        };
        // A local hides a field; the later local is the nearer one.
        let rank = if field { 0 } else { n.start_byte() + 1 };
        if best.as_ref().is_none_or(|(r, _)| rank >= *r) {
            best = Some((rank, ty));
        }
    }
    best.map(|(_, t)| t)
}

fn type_of(decl: Node<'_>, var: Node<'_>, src: &[u8]) -> Option<String> {
    let ty = decl.child_by_field_name("type")?.utf8_text(src).ok()?;
    let ty = if matches!(ty, "var" | "val") {
        let v = var.child_by_field_name("value")?;
        if v.kind() != "object_creation_expression" {
            return None;
        }
        v.child_by_field_name("type")?.utf8_text(src).ok()?
    } else {
        ty
    };
    let plain = ty.split('<').next()?.trim();
    (!plain.is_empty() && !ty.ends_with(']')).then(|| plain.to_owned())
}

/// The superclass a type declaration names, if any.
pub(crate) fn superclass(tree: &Tree, text: &str, class: &str) -> Option<String> {
    let src = text.as_bytes();
    let mut todo = vec![tree.root_node()];
    while let Some(n) = todo.pop() {
        if n.kind() == "class_declaration"
            && n.child_by_field_name("name")
                .and_then(|x| x.utf8_text(src).ok())
                == Some(class)
        {
            let s = n.child_by_field_name("superclass")?.utf8_text(src).ok()?;
            let s = s.trim_start_matches("extends").trim();
            return Some(s.split('<').next()?.trim().to_owned());
        }
        let mut c = n.walk();
        todo.extend(n.children(&mut c));
    }
    None
}
