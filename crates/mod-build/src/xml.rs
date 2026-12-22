//! The elements of an XML text that may be half written, with where each stands.

/// One element.
#[derive(Debug, Clone)]
pub(crate) struct El {
    pub(crate) name: String,
    pub(crate) parent: Option<usize>,
    /// From `<` to after the last `>`; an element nobody closed ends with its parent.
    pub(crate) from: usize,
    pub(crate) to: usize,
    /// What is between its tags.
    pub(crate) inner: (usize, usize),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Tree<'t> {
    pub(crate) text: &'t str,
    pub(crate) els: Vec<El>,
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':') || b >= 0x80
}

/// Reads what is there.
pub(crate) fn tree(text: &str) -> Tree<'_> {
    let b = text.as_bytes();
    let mut els: Vec<El> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut i = 0;
    let after = |from: usize, what: &str| {
        text.get(from..)
            .and_then(|t| t.find(what))
            .map_or(text.len(), |n| from + n + what.len())
    };
    while let Some(n) = text.get(i..).and_then(|t| t.find('<')) {
        let at = i + n;
        let rest = text.get(at..).unwrap_or_default();
        if rest.starts_with("<!--") {
            i = after(at, "-->");
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            i = after(at, "]]>");
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            i = after(at, ">");
            continue;
        }
        let close = rest.starts_with("</");
        let start = at + if close { 2 } else { 1 };
        let mut e = start;
        while b.get(e).copied().is_some_and(name_byte) {
            e += 1;
        }
        // To `>`, over quoted values; another `<` means this tag is still being typed.
        let mut quote = 0;
        let mut stop = e;
        let whole = loop {
            match b.get(stop).copied() {
                None => break false,
                Some(c) if quote != 0 => {
                    if c == quote {
                        quote = 0;
                    }
                }
                Some(c @ (b'"' | b'\'')) => quote = c,
                Some(b'>') => break true,
                Some(b'<') => break false,
                _ => {}
            }
            stop += 1;
        };
        if !whole {
            i = e.max(at + 1);
            continue;
        }
        let name = text.get(start..e).unwrap_or_default().to_owned();
        i = stop + 1;
        if close {
            if let Some(k) = open
                .iter()
                .rposition(|o| els.get(*o).is_some_and(|x| x.name == name))
            {
                for (d, o) in open.split_off(k).into_iter().enumerate() {
                    if let Some(x) = els.get_mut(o) {
                        x.inner.1 = at;
                        x.to = if d == 0 { i } else { at };
                    }
                }
            }
            continue;
        }
        let empty = b.get(stop.wrapping_sub(1)) == Some(&b'/');
        els.push(El {
            name,
            parent: open.last().copied(),
            from: at,
            to: i,
            inner: (i, i),
        });
        if !empty {
            open.push(els.len() - 1);
        }
    }
    for o in open {
        if let Some(x) = els.get_mut(o) {
            x.inner.1 = text.len();
            x.to = text.len();
        }
    }
    Tree { text, els }
}

impl<'t> Tree<'t> {
    pub(crate) fn el(&self, i: usize) -> Option<&El> {
        self.els.get(i)
    }

    pub(crate) fn children<'a>(&'a self, of: usize) -> impl Iterator<Item = usize> + 'a {
        (0..self.els.len()).filter(move |i| self.els.get(*i).is_some_and(|e| e.parent == Some(of)))
    }

    pub(crate) fn child(&self, of: usize, name: &str) -> Option<usize> {
        self.children(of)
            .find(|i| self.els.get(*i).is_some_and(|e| e.name == name))
    }

    /// A child of a child, and so on.
    pub(crate) fn path(&self, of: usize, names: &[&str]) -> Option<usize> {
        names.iter().try_fold(of, |at, n| self.child(at, n))
    }

    /// The text of an element, trimmed, and where it stands.
    pub(crate) fn value(&self, i: usize) -> (&'t str, usize, usize) {
        let Some(e) = self.els.get(i) else {
            return ("", 0, 0);
        };
        let raw = self.text.get(e.inner.0..e.inner.1).unwrap_or_default();
        let lead = raw.len() - raw.trim_start().len();
        let t = raw.trim();
        (t, e.inner.0 + lead, e.inner.0 + lead + t.len())
    }

    pub(crate) fn text_of(&self, of: usize, name: &str) -> Option<&'t str> {
        self.child(of, name)
            .map(|i| self.value(i).0)
            .filter(|t| !t.is_empty())
    }

    pub(crate) fn root(&self) -> Option<usize> {
        self.els.iter().position(|e| e.parent.is_none())
    }

    /// The innermost element whose content holds `at`.
    pub(crate) fn around(&self, at: usize) -> Option<usize> {
        self.els
            .iter()
            .rposition(|e| e.inner.0 <= at && at <= e.inner.1 && e.inner.0 != e.to)
    }

    /// The names of an element and those around it, the innermost first.
    pub(crate) fn names(&self, mut i: usize) -> Vec<&str> {
        let mut out = Vec::new();
        while let Some(e) = self.els.get(i) {
            out.push(e.name.as_str());
            match e.parent {
                Some(p) => i = p,
                None => break,
            }
        }
        out
    }
}
