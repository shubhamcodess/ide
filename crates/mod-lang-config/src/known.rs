//! Files known by what is in them, not by their name: Kubernetes manifests,
//! GitHub workflows and OpenAPI descriptions (ADR-0090). Their keys are built
//! in; nothing is fetched.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::LazyLock;

use core_syntax::Reading;

use crate::compose::{Check, Node, Val, trees};
use crate::keys::{Kind, group};

/// The document around a byte, between its `---`.
pub(crate) fn document(text: &str, at: usize) -> Range<usize> {
    let mut from = 0;
    let mut start = 0;
    for l in text.split_inclusive('\n') {
        let end = start + l.len();
        if l.trim_end() == "---" {
            if start >= at {
                return from..start;
            }
            from = end;
        }
        start = end;
    }
    // On the line of the dashes itself there is no document yet.
    from.min(text.len())..text.len()
}

/// The text of a name at the very left, as far as it is written.
fn top<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    text.lines().find_map(|l| {
        let l = l.strip_prefix(name)?.strip_prefix(':')?;
        Some(l.split(" #").next()?.trim().trim_matches(['"', '\'']))
    })
}

fn is_workflow(file: &str) -> bool {
    let file = file.replace('\\', "/");
    file.contains(".github/workflows/")
}

/// Whether the version belongs to Kubernetes itself, not to something added.
fn built_in(version: &str) -> bool {
    version.split_once('/').is_none_or(|(of, _)| {
        matches!(
            of,
            "apps" | "batch" | "autoscaling" | "policy" | "extensions"
        ) || of.ends_with(".k8s.io") && !of.contains("x-k8s") && !of.starts_with("gateway.")
    })
}

/// Its group, when it is a kind that is known.
fn manifest(kind: &str) -> Option<&'static Kind> {
    static KINDS: LazyLock<HashMap<&'static str, Kind>> = LazyLock::new(|| {
        let kinds = group("k/some").and_then(|g| g.key("kind"));
        let names = kinds.into_iter().flat_map(|k| &k.ty).flat_map(|k| match k {
            Kind::Mostly(w) => w.as_slice(),
            _ => &[],
        });
        names
            .filter_map(|n| Some((*n, Kind::Block(crate::keys::name_of(&format!("k/{n}"))?))))
            .collect()
    });
    KINDS.get(kind)
}

/// What a document that is being written is.
pub(crate) fn root(file: &str, text: &str) -> Option<&'static Kind> {
    static WORKFLOW: Kind = Kind::Block("w/file");
    static OPENAPI: Kind = Kind::Block("o/file");
    static SOME: Kind = Kind::Block("k/some");
    if is_workflow(file) {
        return Some(&WORKFLOW);
    }
    if top(text, "openapi").is_some() {
        return Some(&OPENAPI);
    }
    let version = top(text, "apiVersion");
    let kind = top(text, "kind");
    if version.is_some_and(|v| !v.is_empty() && !built_in(v)) {
        return None;
    }
    match kind {
        Some(k) if !k.is_empty() => manifest(k).or(version.map(|_| &SOME)),
        _ => (version.is_some() || kind.is_some()).then_some(&SOME),
    }
}

/// Says what is wrong with a file of a known sort that can be read.
pub(crate) fn check(text: &str, out: &mut Reading) {
    let json = text.trim_start().starts_with('{');
    let has =
        |name: &str| top(text, name).is_some() || json && text.contains(&format!("\"{name}\""));
    let openapi = has("openapi");
    let workflow = has("jobs") && (has("on") || top(text, "\"on\"").is_some());
    let kube = has("apiVersion") && has("kind");
    if !(openapi || workflow || kube) || out.notes.iter().any(|n| !n.warning) {
        return;
    }
    let Some(docs) = trees(text) else { return };
    let mut said = Vec::new();
    for doc in &docs {
        let found = if openapi {
            openapi_doc(text, doc)
        } else if kube {
            manifest_doc(text, doc)
        } else {
            workflow_doc(text, doc)
        };
        said.extend(found);
    }
    out.notes.append(&mut said);
    out.notes.sort_by_key(|n| n.start);
}

type Notes = Vec<core_syntax::Note>;

/// Every node below, with those named by `*` left out.
fn walk<'n>(n: &'n Node, out: &mut Vec<&'n Node>) {
    out.push(n);
    match &n.val {
        Val::List(l) => l.iter().for_each(|x| walk(x, out)),
        Val::Map(m) => m.iter().for_each(|(_, v)| walk(v, out)),
        _ => {}
    }
}

fn list(n: Option<&Node>) -> &[Rc<Node>] {
    match n.map(|n| &n.real().val) {
        Some(Val::List(l)) => l,
        _ => &[],
    }
}

fn openapi_doc(text: &str, doc: &Node) -> Notes {
    let mut c = Check::new(text, "OpenAPI");
    if !doc
        .get("openapi")
        .and_then(Node::text)
        .is_some_and(|v| v.starts_with('3'))
    {
        return Vec::new();
    }
    c.block(doc, "o/file", (doc.at, doc.at));
    let mut all = Vec::new();
    walk(doc, &mut all);
    for n in all {
        let Some(to) = n.get("$ref") else { continue };
        let Some(way) = to.text().and_then(|t| t.strip_prefix("#/")) else {
            continue;
        };
        if way.contains('%') {
            continue;
        }
        let mut at = Some(doc);
        for part in way.split('/') {
            let part = part.replace("~1", "/").replace("~0", "~");
            at = at.and_then(|n| match part.parse::<usize>() {
                Ok(i) if matches!(n.real().val, Val::List(_)) => list(Some(n)).get(i).map(|n| &**n),
                _ => n.get(&part),
            });
        }
        if at.is_none() {
            let there = c.span(to);
            c.say(there, format!("There is no `{way}` in this file"));
        }
    }
    c.s.out.notes
}

fn workflow_doc(text: &str, doc: &Node) -> Notes {
    let mut c = Check::new(text, "GitHub");
    c.whole = true;
    let jobs = doc.get("jobs").map_or_else(Vec::new, Node::entries);
    let names = jobs.iter().filter_map(|(k, _)| k.text());
    c.names.insert("jobs", names.map(str::to_owned).collect());
    c.block(doc, "w/file", (doc.at, doc.at));
    for (k, job) in jobs {
        if !matches!(job.val, Val::Map(_)) {
            continue;
        }
        if job.get("uses").is_none() && job.get("runs-on").is_none() {
            let at = c.span(k);
            c.say(at, "A job needs `runs-on`: the machine it runs on");
        }
        for step in list(job.get("steps")) {
            let known = ["uses", "run", "wait", "wait-all", "cancel"];
            if matches!(step.val, Val::Map(_)) && !known.iter().any(|k| step.get(k).is_some()) {
                let at = c.span(step);
                c.say(at, "A step needs `uses` or `run`");
            }
        }
    }
    c.s.out.notes
}

fn manifest_doc(text: &str, doc: &Node) -> Notes {
    let mut c = Check::new(text, "Kubernetes");
    let word = |n: &str| doc.get(n).and_then(Node::text);
    let (Some(version), Some(kind)) = (word("apiVersion"), word("kind")) else {
        return Vec::new();
    };
    let Some(Kind::Block(of)) = manifest(kind).filter(|_| built_in(version)) else {
        return Vec::new();
    };
    c.block(doc, of, (doc.at, doc.at));
    // The pods it makes: a workload's, or those of the jobs of a schedule.
    let spec = doc.get("spec");
    let job = spec.and_then(|s| s.get("jobTemplate")?.get("spec"));
    let template = job.or(spec).and_then(|s| s.get("template"));
    if let (Some(want), Some(t)) = (
        spec.and_then(|s| s.get("selector")?.get("matchLabels")),
        template,
    ) {
        let labels = t.get("metadata").and_then(|m| m.get("labels"));
        for (k, v) in want.entries() {
            let (Some(name), Some(value)) = (k.text(), v.text()) else {
                continue;
            };
            let there = labels.and_then(|l| l.get(name)).and_then(Node::text);
            if there != Some(value) && !value.contains('$') {
                let at = c.span(k);
                c.say(
                    at,
                    format!("The pods below `template` have no label `{name}: {value}`: the selector must find them"),
                );
            }
        }
    }
    let pod = if kind == "Pod" {
        spec
    } else {
        template.and_then(|t| t.get("spec"))
    };
    if let Some(pod) = pod {
        mounts(&mut c, pod, spec);
    }
    c.s.out.notes
}

/// Each mount names a volume of the pod.
fn mounts(c: &mut Check<'_>, pod: &Node, spec: Option<&Node>) {
    let own = list(pod.get("volumes"))
        .iter()
        .filter_map(|v| v.get("name"));
    let claims = list(spec.and_then(|s| s.get("volumeClaimTemplates")));
    let claims = claims.iter().filter_map(|v| v.get("metadata")?.get("name"));
    let names: Vec<&str> = own.chain(claims).filter_map(Node::text).collect();
    // A patch names only what it changes: without any volumes nothing is said.
    if names.is_empty() && pod.get("volumes").is_none() {
        return;
    }
    for of in ["containers", "initContainers"] {
        for m in list(pod.get(of))
            .iter()
            .flat_map(|x| list(x.get("volumeMounts")))
        {
            let Some(n) = m.get("name") else { continue };
            if let Some(t) = n.text()
                && !names.contains(&t)
                && !t.contains('$')
            {
                let at = c.span(n);
                let near = crate::scan::nearest(t, &names);
                c.say(
                    at,
                    near.map_or_else(
                        || format!("The volume `{t}` is missing under `volumes:`"),
                        |n| format!("There is no volume `{t}`; did you mean `{n}`?"),
                    ),
                );
            }
        }
    }
}
