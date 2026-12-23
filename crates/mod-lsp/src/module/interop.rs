//! Java and Kotlin in one repository (ADR-0063). The Java server is given the
//! classes of the repository's Kotlin (`crate::compile`); places in those
//! classes lead to the Kotlin source; usages and rename cover both languages,
//! whichever file they start in.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use core_lsp::path_to_uri;
use plugin_sdk::{JobSpec, ModuleContext, PluginError};
use serde_json::{Value, json};

use super::across::{class_of_jdt_uri, package_of, word_at};
use super::{Inner, Key, Language, Server, fail, files, locations, lock};
use crate::compile::{self, FOLDER};

/// Saves close to each other are compiled once.
const SETTLE: Duration = Duration::from_millis(700);
const COMPILE_MS: u64 = 5 * 60 * 1000;
const COMPILE_HEAP_MB: u32 = 768;
const COMPILE_MEMORY: u64 = 1536 * 1024 * 1024;
/// Names in Kotlin files looked at to find one that means the Java asked for.
const MAX_LOOKS: usize = 300;
/// How long a question waits for a server just started to know the Kotlin.
const FIRST_KOTLIN: Duration = Duration::from_secs(20);
/// How long the Java server may take to read classes made for it.
const TAKEN_IN: Duration = Duration::from_secs(4);
/// Problems are shown after this even when the Kotlin still compiles.
const LONGEST_HOLD: Duration = Duration::from_secs(60);

/// How the Kotlin of a repository fares, for `lsp.status`.
#[derive(Debug, Default, Clone)]
pub(super) struct Made {
    /// The repository has both languages.
    pub(super) mixed: bool,
    /// Why Java sees none of it, or not the latest of it.
    pub(super) trouble: Option<String>,
}

/// Compiles the Kotlin beside this Java server until the server ends.
pub(super) fn start(
    server: &Arc<Server>,
    ctx: ModuleContext,
    java: Option<PathBuf>,
    news: files::News,
) {
    if server.key.lang != Language::Java || server.layout.is_none() {
        return;
    }
    server.held.store(true, Ordering::Release);
    tokio::spawn({
        let (weak, news) = (Arc::downgrade(server), news.clone());
        async move {
            tokio::time::sleep(LONGEST_HOLD).await;
            if let Some(s) = weak.upgrade() {
                s.let_go(&news);
            }
        }
    });
    let weak = Arc::downgrade(server);
    let mut changed = server.kotlin_changed.subscribe();
    changed.mark_changed();
    tokio::spawn(async move {
        let mut failed = HashMap::new();
        // Ends with the server, which holds the other side.
        while changed.changed().await.is_ok() {
            while matches!(
                tokio::time::timeout(SETTLE, changed.changed()).await,
                Ok(Ok(()))
            ) {}
            if !round(&weak, &ctx, java.as_deref(), &mut failed).await {
                return;
            }
            let Some(s) = weak.upgrade() else { return };
            s.kotlin_seen.store(true, Ordering::Release);
            if s.held() {
                let mixed = lock(&s.made).mixed;
                drop(s);
                if mixed {
                    taken_in(&weak, Instant::now()).await;
                }
                if let Some(s) = weak.upgrade() {
                    s.let_go(&news);
                }
            }
            news.send_modify(|_| {});
        }
    });
}

/// Waits until the server has said something new about each open file since it
/// got the classes. A file without news in that time had nothing to correct.
async fn taken_in(weak: &Weak<Server>, since: Instant) {
    while since.elapsed() < TAKEN_IN {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let Some(s) = weak.upgrade() else { return };
        let open: Vec<String> = lock(&s.docs).keys().cloned().collect();
        let pushed = lock(&s.pushed);
        if open
            .iter()
            .all(|uri| pushed.diagnostics.get(uri).is_some_and(|d| d.at > since))
        {
            return;
        }
    }
}

/// Units that did not compile: the state they were in, and the first error.
type Failed = HashMap<String, (String, String)>;

struct Plan {
    units: Vec<compile::Unit>,
    compiler: Option<compile::Compiler>,
    plugins: BTreeSet<crate::kotlin::Plugin>,
}

/// Brings the classes up to date once; `false` when the server is gone.
async fn round(
    weak: &Weak<Server>,
    ctx: &ModuleContext,
    java: Option<&Path>,
    failed: &mut Failed,
) -> bool {
    let Some(server) = weak.upgrade() else {
        return false;
    };
    if server.client.is_closed() {
        return false;
    }
    let Some(l) = &server.layout else {
        return false;
    };
    if !super::trusted(ctx.setting("trust.folders").as_ref(), &server.key.root) {
        return true;
    }
    let (root, cp, marks) = (
        server.key.root.clone(),
        l.classpath.clone(),
        lock(&l.marks).clone(),
    );
    let plan = tokio::task::spawn_blocking(move || {
        let mut project = mod_build::read(&root).ok()??;
        files::mark(&mut project, &marks);
        let cp = mod_build::classpath::load(&cp)?;
        Some(Plan {
            units: compile::units(&project, &cp),
            compiler: compile::compiler(&cp),
            plugins: crate::kotlin::plugins(&project),
        })
    })
    .await;
    // No build or no libraries yet: what there is stays.
    let Ok(Some(plan)) = plan else { return true };
    let classes = l.dir.join(FOLDER);
    let mut made = Made {
        mixed: !plan.units.is_empty(),
        trouble: None,
    };
    lock(&server.made).mixed = made.mixed;
    let mut changed = drop_old(&classes, &plan.units);
    if made.mixed {
        match (&plan.compiler, java) {
            (Some(c), Some(java)) => {
                for unit in &plan.units {
                    match one(&server, ctx, java, c, &plan.plugins, unit, failed).await {
                        Ok(new) => changed |= new,
                        Err(e) => {
                            tracing::debug!(unit = %unit.name, error = %e, "Kotlin not compiled for Java");
                            made.trouble.get_or_insert(e);
                        }
                    }
                }
            }
            _ => {
                made.trouble = Some(
                    "Java cannot see the Kotlin of this repository: its Kotlin compiler is not on this disk. Build the project once.".to_owned(),
                );
            }
        }
    }
    let before = std::mem::replace(&mut *lock(&server.made), made.clone());
    if before.trouble != made.trouble {
        // Without the reason's text: it may quote the code.
        let _ = ctx.emit(
            "lsp.kotlin_unseen",
            json!({
                "root": server.key.root,
                "unseen": made.trouble.is_some(),
                "no_compiler": made.trouble.is_some() && plan.compiler.is_none(),
            }),
        );
    }
    if changed {
        // The folder: the server looks for what is new in it by itself. Before
        // the class path, which may name a folder it has not seen.
        server.announce(&[json!({ "uri": path_to_uri(&classes), "type": 2 })]);
    }
    server.relink();
    true
}

/// Removes the classes of modules that are gone.
fn drop_old(classes: &Path, units: &[compile::Unit]) -> bool {
    let mut gone = false;
    for e in std::fs::read_dir(classes).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && !units.iter().any(|u| u.name == name) {
            let _ = std::fs::remove_dir_all(e.path());
            let _ = std::fs::remove_file(classes.join(format!(".{name}.mark")));
            gone = true;
        }
    }
    gone
}

/// Compiles one unit when it is out of date; whether its classes changed.
async fn one(
    server: &Server,
    ctx: &ModuleContext,
    java: &Path,
    compiler: &compile::Compiler,
    plugins: &BTreeSet<crate::kotlin::Plugin>,
    unit: &compile::Unit,
    failed: &mut Failed,
) -> Result<bool, String> {
    let Some(l) = &server.layout else {
        return Ok(false);
    };
    let classes = l.dir.join(FOLDER);
    let mark_file = |n: &str| classes.join(format!(".{n}.mark"));
    let tmp = classes.join(".new");
    let jdk = server.detail["jdk"].as_str().map(PathBuf::from);
    let args = compiler.arguments(
        unit,
        &classes,
        &tmp,
        jdk.as_deref(),
        &compiler.target(l.java_major),
        plugins,
    );
    let needs: Vec<String> = unit
        .needs
        .iter()
        .map(|n| std::fs::read_to_string(mark_file(n)).unwrap_or_default())
        .collect();
    // The Java too only for what did not compile: that is many more files.
    let mark = async |java: bool| {
        let (unit, args, needs) = (unit.clone(), args.clone(), needs.clone());
        tokio::task::spawn_blocking(move || compile::mark(&unit, &args, &needs, java))
            .await
            .map_err(|e| e.to_string())
    };
    let now = mark(false).await?;
    if std::fs::read_to_string(mark_file(&unit.name)).is_ok_and(|m| m == now) {
        failed.remove(&unit.name);
        return Ok(false);
    }
    let trouble = |why: &str| {
        format!(
            "Java sees an older state of the Kotlin in {}, which does not compile: {why}",
            shown(server, unit)
        )
    };
    if let Some((then, why)) = failed.get(&unit.name)
        && *then == mark(true).await?
    {
        return Err(trouble(why));
    }
    // Before the compiler reads them: a change meanwhile is compiled again.
    let with_java = mark(true).await?;
    let io = |e: std::io::Error| e.to_string();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(io)?;
    let list = classes.join(".arguments");
    std::fs::write(&list, compile::argument_file(&args)).map_err(io)?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    let jars: Vec<String> = compiler
        .jars
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let done = ctx
        .run_job(JobSpec {
            name: format!("{}-classes", server.service),
            program: java
                .join("bin")
                .join(if cfg!(windows) { "java.exe" } else { "java" }),
            args: vec![
                format!("-Xmx{COMPILE_HEAP_MB}m"),
                "-XX:TieredStopAtLevel=1".to_owned(),
                "-XX:+UseSerialGC".to_owned(),
                "-Djava.awt.headless=true".to_owned(),
                "-Dkotlin.colors.enabled=false".to_owned(),
                "-cp".to_owned(),
                jars.join(sep),
                "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler".to_owned(),
                format!("@{}", list.display()),
            ],
            cwd: Some(classes.clone()),
            env: BTreeMap::new(),
            timeout_ms: COMPILE_MS,
            memory_bytes: Some(COMPILE_MEMORY),
            tail_lines: 200,
        })
        .await
        .map_err(|e| e.to_string())?;
    tracing::debug!(unit = %unit.name, ms = done.elapsed_ms, ok = done.success(), "Kotlin compiled for Java");
    if !done.success() {
        tracing::debug!(output = ?done.output, code = ?done.exit_code, "Kotlin compiler");
        let why = first_error(&done.output, &server.key.root);
        let said = trouble(&why);
        failed.insert(unit.name.clone(), (with_java, why));
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(said);
    }
    failed.remove(&unit.name);
    let to = classes.join(&unit.name);
    let changed = take_over(&tmp, &to).map_err(io)?;
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::write(mark_file(&unit.name), &now).map_err(io)?;
    Ok(changed)
}

/// The first error the compiler gave, with its file as the person knows it.
fn first_error(output: &[String], root: &Path) -> String {
    output
        .iter()
        .find(|l| l.contains("error: ") || l.starts_with("exception: "))
        .or(output.last())
        .map_or_else(
            || "the compiler stopped".to_owned(),
            |l| {
                l.replace(&format!("{}/", root.display()), "")
                    .replace("file://", "")
            },
        )
}

/// The folder a unit's Kotlin is in, as the person knows it.
fn shown(server: &Server, unit: &compile::Unit) -> String {
    unit.kotlin.first().map_or_else(String::new, |d| {
        d.strip_prefix(&server.key.root)
            .unwrap_or(d)
            .to_string_lossy()
            .into_owned()
    })
}

/// Makes `to` the same as `from`, touching only what differs, so the server
/// reads again only the classes that changed.
fn take_over(from: &Path, to: &Path) -> std::io::Result<bool> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeSet<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, base, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                out.insert(rel.to_path_buf());
            }
        }
    }
    let (mut new, mut old) = (BTreeSet::new(), BTreeSet::new());
    walk(from, from, &mut new);
    walk(to, to, &mut old);
    let mut changed = !to.is_dir();
    for rel in old.difference(&new) {
        std::fs::remove_file(to.join(rel))?;
        changed = true;
    }
    for rel in &new {
        let (a, b) = (from.join(rel), to.join(rel));
        if old.contains(rel) && std::fs::read(&a)? == std::fs::read(&b)? {
            continue;
        }
        if let Some(d) = b.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::rename(&a, &b)?;
        changed = true;
    }
    // Made even when empty, so that it is on the class path.
    std::fs::create_dir_all(to)?;
    Ok(changed)
}

impl Server {
    /// The Kotlin file a class of ours was made from, with the class's name.
    fn kotlin_source(&self, uri: &str) -> Option<(PathBuf, String)> {
        let l = self.layout.as_ref()?;
        let top = class_of_jdt_uri(uri)?;
        let file = uri.split('?').next()?.rsplit('/').next()?;
        let class = file.strip_suffix(".class")?.replace("%24", "$");
        let package = top.rsplit_once('.').map_or("", |(p, _)| p);
        let rel = package.replace('.', "/");
        let bytes = std::fs::read_dir(l.dir.join(FOLDER))
            .ok()?
            .flatten()
            .find_map(|e| std::fs::read(e.path().join(&rel).join(format!("{class}.class"))).ok())?;
        let name = compile::source_file(&bytes)?;
        let sources = lock(&l.sources).clone();
        let found = sources
            .iter()
            .flat_map(|d| compile::named(d, &name))
            .find(|p| std::fs::read_to_string(p).is_ok_and(|t| package_of(&t) == package))?;
        // `Order$Companion` is declared inside `Order`; so is what it holds.
        let within = class
            .split('$')
            .rfind(|c| *c != "Companion" && !c.starts_with(|x: char| x.is_ascii_digit()))
            .unwrap_or(&class);
        Some((found, within.to_owned()))
    }

    /// Places in classes made from Kotlin become places in the Kotlin.
    pub(super) fn in_sources(&self, list: Vec<Value>, name: Option<&str>) -> Vec<Value> {
        if self.key.lang != Language::Java {
            return list;
        }
        list.into_iter()
            .map(|v| {
                if v["path"].is_string() {
                    return v;
                }
                self.in_kotlin_source(&v, name).unwrap_or(v)
            })
            .collect()
    }

    /// Usages without those in classes made from Kotlin: the Kotlin server
    /// tells of them, in the source.
    pub(super) fn without_made(&self, mut list: Vec<Value>) -> Vec<Value> {
        if self.key.lang == Language::Java {
            list.retain(|v| {
                v["path"].is_string()
                    || v["uri"]
                        .as_str()
                        .is_none_or(|u| self.kotlin_source(u).is_none())
            });
        }
        list
    }

    fn in_kotlin_source(&self, v: &Value, name: Option<&str>) -> Option<Value> {
        let (path, within) = self.kotlin_source(v["uri"].as_str()?)?;
        let text = std::fs::read_to_string(&path).ok()?;
        let (line, from, to) =
            compile::declaration(&text, &within, name.unwrap_or(&within)).unwrap_or((0, 0, 0));
        Some(json!({
            "uri": path_to_uri(&path),
            "path": path,
            "range": {
                "start": { "line": line, "character": from },
                "end": { "line": line, "character": to },
            },
        }))
    }
}

/// The name at a place in a file on disk.
pub(super) fn name_at(path: &Path, line: u32, character: u32) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    word_at(text.lines().nth(line as usize)?, character)
}

/// The text a place covers in the file on disk.
fn covered(v: &Value) -> Option<String> {
    let text = std::fs::read_to_string(v["path"].as_str()?).ok()?;
    let (a, b) = (&v["range"]["start"], &v["range"]["end"]);
    if a["line"] != b["line"] {
        return None;
    }
    let line = text
        .lines()
        .nth(usize::try_from(a["line"].as_u64()?).ok()?)?;
    let at = |v: &Value| {
        v["character"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
    };
    let units: Vec<u16> = line.encode_utf16().collect();
    String::from_utf16(units.get(at(a)?..at(b)?)?).ok()
}

fn is_kotlin(v: &Value) -> bool {
    v["path"]
        .as_str()
        .is_some_and(|p| Path::new(p).extension().is_some_and(|e| e == "kt"))
}

fn at(v: &Value) -> Option<(PathBuf, u32, u32)> {
    let s = &v["range"]["start"];
    let n = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    Some((
        v["path"].as_str()?.into(),
        n(&s["line"])?,
        n(&s["character"])?,
    ))
}

fn place(v: &Value) -> (String, String) {
    (v["path"].to_string(), v["range"]["start"].to_string())
}

impl Server {
    pub(super) fn held(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

    /// Shows the problems that waited, as news.
    fn let_go(&self, news: &files::News) {
        if !self.held.swap(false, Ordering::AcqRel) {
            return;
        }
        news.send_modify(|seq| {
            *seq += 1;
            for d in lock(&self.pushed).diagnostics.values_mut() {
                d.seq = *seq;
            }
        });
    }
}

impl Inner {
    /// Each server of a repository reads the other language from disk: what
    /// the editor has open and saved is told now, not when the watch gets to it.
    fn tell_each_other(&self, root: &Path) {
        let here: Vec<_> = self
            .running()
            .into_iter()
            .filter(|s| s.key.root == root)
            .collect();
        for s in &here {
            let changes: Vec<Value> = here
                .iter()
                .filter(|o| o.key != s.key)
                .flat_map(|o| lock(&o.docs).keys().cloned().collect::<Vec<_>>())
                .map(|uri| json!({ "uri": uri, "type": 2 }))
                .collect();
            if !changes.is_empty() {
                let _ = s.client.notify(
                    "workspace/didChangeWatchedFiles",
                    json!({ "changes": changes }),
                );
            }
        }
    }

    /// The Kotlin server of a repository reads Java from disk, unless it is
    /// told what the editor holds. Brings it up to date with the Java files
    /// open there, unsaved text included.
    pub(super) fn lend_java(&self, root: &Path) {
        let of = |lang| {
            let root = root.to_path_buf();
            lock(&self.servers).get(&Key { lang, root }).cloned()
        };
        let Some(kotlin) = of(Language::Kotlin) else {
            return;
        };
        let open: HashMap<String, Arc<str>> = of(Language::Java)
            .map(|java| {
                lock(&java.docs)
                    .iter()
                    .map(|(uri, d)| (uri.clone(), Arc::clone(&d.text)))
                    .collect()
            })
            .unwrap_or_default();
        let mut lent = lock(&kotlin.lent);
        let mut told = Vec::new();
        lent.retain(|uri, _| {
            let stays = open.contains_key(uri);
            if !stays {
                told.push((
                    "textDocument/didClose",
                    json!({ "textDocument": { "uri": uri } }),
                ));
            }
            stays
        });
        for (uri, text) in open {
            match lent.get_mut(&uri) {
                Some((_, known)) if *known == text => {}
                Some((version, known)) => {
                    *version += 1;
                    told.push((
                        "textDocument/didChange",
                        json!({
                            "textDocument": { "uri": uri, "version": version },
                            "contentChanges": [{ "text": &*text }],
                        }),
                    ));
                    *known = text;
                }
                None => {
                    told.push((
                        "textDocument/didOpen",
                        json!({ "textDocument": {
                            "uri": uri, "languageId": "java", "version": 1, "text": &*text,
                        }}),
                    ));
                    lent.insert(uri, (1, text));
                }
            }
        }
        if told.is_empty() {
            return;
        }
        // Under the lock, so that two changes stay in their order.
        for (method, params) in told {
            let _ = kotlin.client.notify(method, params);
        }
        drop(lent);
        kotlin.poke.notify_one();
    }

    /// Whether this Java file's repository has Kotlin too.
    fn beside_kotlin(&self, server: &Server) -> bool {
        server.key.lang == Language::Java && lock(&server.made).mixed
    }

    /// The same for an answer that must not leave the Kotlin out: waits until
    /// a server just started has looked.
    async fn with_kotlin(&self, server: &Server) -> Result<bool, PluginError> {
        if server.key.lang != Language::Java || server.layout.is_none() {
            return Ok(false);
        }
        let asked = Instant::now();
        while !lock(&server.made).mixed && !server.kotlin_seen.load(Ordering::Acquire) {
            if asked.elapsed() > FIRST_KOTLIN || server.client.is_closed() {
                return Err(fail(
                    "the Kotlin of this repository is still being read; try again in a moment",
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(lock(&server.made).mixed)
    }

    pub(super) async fn definition(
        &self,
        path: &Path,
        line: u32,
        character: u32,
    ) -> Result<Vec<Value>, PluginError> {
        let (server, uri) = self.ensure_open(path).await?;
        let place = json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
        });
        let first = !server.kotlin_seen.load(Ordering::Acquire);
        let asked = Instant::now();
        let mut found = locations(
            &self
                .request(&server, "textDocument/definition", place.clone())
                .await?,
        );
        // A server just started does not know the Kotlin yet: "nothing" is
        // not believed until it was compiled and the server has read it.
        if first && found.is_empty() && self.with_kotlin(&server).await.unwrap_or(false) {
            let mut seen = None;
            while asked.elapsed() < FIRST_KOTLIN && !server.client.is_closed() {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if !server.kotlin_seen.load(Ordering::Acquire) {
                    continue;
                }
                found = locations(
                    &self
                        .request(&server, "textDocument/definition", place.clone())
                        .await?,
                );
                let since = *seen.get_or_insert_with(Instant::now);
                if !found.is_empty() || since.elapsed() > TAKEN_IN {
                    break;
                }
            }
        }
        Ok(server.in_sources(found, name_at(path, line, character).as_deref()))
    }

    /// Usages in this repository, in both languages, and why Kotlin could not
    /// be asked if so.
    pub(super) async fn references(
        &self,
        path: &Path,
        line: u32,
        character: u32,
        declaration: bool,
    ) -> Result<(Vec<Value>, Option<String>), PluginError> {
        let (server, uri) = self.ensure_open(path).await?;
        let (mixed, mut why) = match self.with_kotlin(&server).await {
            Ok(mixed) => (mixed, None),
            Err(e) => (false, Some(e.to_string())),
        };
        let declared = if mixed {
            self.definition(path, line, character)
                .await
                .unwrap_or_default()
                .into_iter()
                .next()
        } else {
            None
        };
        // Declared in Kotlin: that server knows the usages in both.
        if let Some(d) = declared.as_ref().filter(|d| is_kotlin(d))
            && let Some((path, line, character)) = at(d)
        {
            let (server, uri) = self.ensure_open(&path).await?;
            let r = self
                .request(
                    &server,
                    "textDocument/references",
                    question(&uri, line, character, declaration),
                )
                .await?;
            return Ok((locations(&r), None));
        }
        let r = self
            .request(
                &server,
                "textDocument/references",
                question(&uri, line, character, declaration),
            )
            .await?;
        let mut found = server.without_made(locations(&r));
        if let (true, Some(name)) = (mixed, name_at(path, line, character)) {
            match self.kotlin_usages(&server, &name, declared.as_ref()).await {
                Ok(more) => {
                    let known: BTreeSet<_> = found.iter().map(place).collect();
                    found.extend(more.into_iter().filter(|v| !known.contains(&place(v))));
                }
                Err(e) => why = Some(e.to_string()),
            }
        }
        Ok((found, why))
    }

    /// Usages in Kotlin files of what Java declares. The Kotlin server does
    /// not answer for places in Java files, so one place in Kotlin that means
    /// the same is found by its name, and asked about.
    pub(super) async fn kotlin_usages(
        &self,
        server: &Server,
        name: &str,
        declared: Option<&Value>,
    ) -> Result<Vec<Value>, PluginError> {
        let root = &server.key.root;
        let property = compile::property(name);
        // A field that Lombok makes accessors for is used under its own name.
        let names: Vec<&str> = [Some(name), property.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let mut looks = 0;
        for name in names {
            let hits = self
                .ctx()?
                .invoke(
                    "search.text",
                    json!({
                        "pattern": name,
                        "literal": true,
                        "case_sensitive": true,
                        "whole_word": true,
                        "include": ["**/*.kt"],
                        "max_results": MAX_LOOKS,
                        "roots": [root],
                    }),
                )
                .await?;
            for f in hits["files"].as_array().into_iter().flatten() {
                let (Some(base), Some(rel)) = (f["root"].as_str(), f["path"].as_str()) else {
                    continue;
                };
                let path = Path::new(base).join(rel);
                for m in f["matches"].as_array().into_iter().flatten() {
                    let n = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
                    let (Some(line), Some(col)) = (n(&m["line"]), n(&m["col"])) else {
                        continue;
                    };
                    looks += 1;
                    if looks >= MAX_LOOKS {
                        return Err(fail(format!(
                            "`{name}` is written in too many Kotlin places to check them all"
                        )));
                    }
                    let means = self.definition(&path, line, col).await.unwrap_or_default();
                    if !means.iter().any(|d| same(d, declared)) {
                        continue;
                    }
                    let (server, uri) = self.ensure_open(&path).await?;
                    let r = self
                        .request(
                            &server,
                            "textDocument/references",
                            question(&uri, line, col, false),
                        )
                        .await?;
                    return Ok(locations(&r).into_iter().filter(is_kotlin).collect());
                }
            }
        }
        Ok(Vec::new())
    }

    /// The Kotlin server of a repository, when it already runs.
    pub(super) async fn kotlin_runs(&self, root: &Path) -> bool {
        let key = Key {
            lang: Language::Kotlin,
            root: root.to_path_buf(),
        };
        match self.live(&key).await {
            Some(s) => lock(&s.pushed).ready,
            None => false,
        }
    }

    /// The usages of a Java declaration in Kotlin, for the counts beside it:
    /// nothing is started for them.
    pub(super) async fn kotlin_count(
        &self,
        server: &Server,
        path: &Path,
        line: u32,
        col: u32,
    ) -> usize {
        if !self.beside_kotlin(server) || !self.kotlin_runs(&server.key.root).await {
            return 0;
        }
        let Some(name) = name_at(path, line, col) else {
            return 0;
        };
        let here = json!({ "path": path, "range": { "start": { "line": line } } });
        self.kotlin_usages(server, &name, Some(&here))
            .await
            .map_or(0, |l| l.len())
    }

    /// Where a rename really is, when the other language declares the name.
    pub(super) async fn declared_elsewhere(
        &self,
        path: &Path,
        line: u32,
        character: u32,
    ) -> Option<(PathBuf, u32, u32)> {
        let (server, _) = self.ensure_open(path).await.ok()?;
        self.tell_each_other(&server.key.root);
        let kotlin = server.key.lang == Language::Kotlin;
        // Not known in time: the rename itself says so.
        if !kotlin && !self.with_kotlin(&server).await.unwrap_or(false) {
            return None;
        }
        let found = self.definition(path, line, character).await.ok()?;
        let place = found.iter().find_map(at)?;
        let other = if kotlin {
            Language::Java
        } else {
            Language::Kotlin
        };
        (Language::of(&place.0) == Some(other) && place.0.starts_with(&server.key.root))
            .then_some(place)
    }

    /// The places that override or implement a declaration, and their usages.
    async fn below(
        &self,
        server: &Server,
        place: (&str, u32, u32),
        old: &str,
        kotlin_only: bool,
    ) -> Result<Vec<Value>, PluginError> {
        let (uri, line, character) = place;
        let q = json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
        });
        let r = self
            .request(server, "textDocument/implementation", q)
            .await
            .unwrap_or_default();
        let mut out = Vec::new();
        for b in server.in_sources(locations(&r), Some(old)) {
            if covered(&b).as_deref() != Some(old) || (kotlin_only && !is_kotlin(&b)) {
                continue;
            }
            if let Some((path, l, c)) = at(&b) {
                let (server, uri) = self.ensure_open(&path).await?;
                let ask = question(&uri, l, c, true);
                let r = self
                    .request(&server, "textDocument/references", ask)
                    .await?;
                out.extend(
                    server
                        .without_made(locations(&r))
                        .into_iter()
                        .filter(|v| !kotlin_only || is_kotlin(v)),
                );
            }
            out.push(b);
        }
        Ok(out)
    }

    /// Renames what Kotlin declares, in both languages. `None` when no Java
    /// has to do with it: the Kotlin server's own rename does that better.
    /// `force`: that rename refused.
    pub(super) async fn rename_both(
        &self,
        path: &Path,
        line: u32,
        character: u32,
        new: &str,
        force: bool,
    ) -> Result<Option<Value>, PluginError> {
        let (server, uri) = self.ensure_open(path).await?;
        if server.key.lang != Language::Kotlin {
            return Ok(None);
        }
        let ask = question(&uri, line, character, true);
        let mut found = locations(
            &self
                .request(&server, "textDocument/references", ask)
                .await?,
        );
        let declared = self.definition(path, line, character).await?;
        let Some(home) = declared.first().filter(|d| is_kotlin(d)).cloned() else {
            return if force {
                Err(fail(
                    "this is not declared in the Kotlin of this repository",
                ))
            } else {
                Ok(None)
            };
        };
        let old = covered(&home).ok_or_else(|| fail("there is nothing to rename here"))?;
        let (file, row, col) = at(&home).ok_or_else(|| fail("there is nothing to rename here"))?;
        // What overrides it takes the new name too, with its usages.
        let home_uri = home["uri"].as_str().unwrap_or_default();
        found.extend(
            self.below(&server, (home_uri, row, col), &old, false)
                .await?,
        );
        if !force && found.iter().all(is_kotlin) {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&file).map_err(|e| fail(e.to_string()))?;
        let words = text.lines().nth(row as usize).unwrap_or_default();
        if words.split_whitespace().any(|w| w == "override") {
            return Err(fail(format!(
                "`{old}` overrides another declaration: rename it where it is first declared"
            )));
        }
        let mut all = vec![home];
        all.append(&mut found);
        let mut seen = BTreeSet::new();
        all.retain(|v| seen.insert(place(v)));
        let mut edit = respell(&all, &old, new)?;
        // A class that names its file takes the file along.
        if file.file_stem().is_some_and(|s| s == old.as_str())
            && ["class", "interface", "object"]
                .iter()
                .any(|w| words.contains(&format!("{w} {old}")))
            && let Some(list) = edit["changes"].as_array_mut()
        {
            let to = file.with_file_name(format!("{new}.kt"));
            if to.exists() {
                return Err(fail(format!("{} exists already", to.display())));
            }
            list.push(json!({ "kind": "rename", "from": file, "to": to, "options": {} }));
        }
        Ok(Some(edit))
    }

    /// Kotlin's part of a rename that the Java server did.
    pub(super) async fn rename_in_kotlin(
        &self,
        path: &Path,
        line: u32,
        character: u32,
        new: &str,
    ) -> Result<Option<Value>, PluginError> {
        let (server, _) = self.ensure_open(path).await?;
        if !self.with_kotlin(&server).await? {
            return Ok(None);
        }
        let Some(old) = name_at(path, line, character) else {
            return Ok(None);
        };
        let declared = self
            .definition(path, line, character)
            .await?
            .into_iter()
            .next();
        let mut found = self.kotlin_usages(&server, &old, declared.as_ref()).await?;
        if let Some((p, l, c)) = declared.as_ref().and_then(at) {
            let uri = path_to_uri(&p);
            found.extend(self.below(&server, (&uri, l, c), &old, true).await?);
        }
        let mut seen = BTreeSet::new();
        found.retain(|v| seen.insert(place(v)));
        if found.is_empty() {
            return Ok(None);
        }
        respell(&found, &old, new).map(Some)
    }
}

fn question(uri: &str, line: u32, character: u32, declaration: bool) -> Value {
    json!({
        "textDocument": { "uri": uri },
        "position": { "line": line, "character": character },
        "context": { "includeDeclaration": declaration },
    })
}

/// Whether a definition is the declaration looked for: the same line of the
/// same file.
fn same(found: &Value, declared: Option<&Value>) -> bool {
    let real = |v: &Value| {
        v["path"]
            .as_str()
            .and_then(|p| Path::new(p).canonicalize().ok())
    };
    declared.is_some_and(|d| {
        d["path"].is_string()
            && found["range"]["start"]["line"] == d["range"]["start"]["line"]
            && real(found) == real(d)
    })
}

/// The new spelling of each usage: a property is `total` in Kotlin and
/// `getTotal()` or `setTotal()` in Java. What is written otherwise (`it`, an
/// alias, an operator) stays.
fn spelling(written: &str, old: &str, new: &str) -> Option<String> {
    if written == old {
        return Some(new.to_owned());
    }
    // From a property to its accessors, or from an accessor to its property.
    if compile::property(written).as_deref() == Some(old) {
        return Some(compile::accessor(written, new));
    }
    if compile::property(old).as_deref() == Some(written) {
        return Some(compile::property(new).unwrap_or_else(|| new.to_owned()));
    }
    None
}

/// A new name given where the old one is written `here`, for the declaration
/// written `there`.
pub(super) fn spelled_there(here: &str, there: &str, new: &str) -> String {
    if here == there {
        new.to_owned()
    } else if compile::property(there).as_deref() == Some(here) {
        compile::accessor(there, new)
    } else {
        compile::property(new).unwrap_or_else(|| new.to_owned())
    }
}

/// The edits that give every usage its new spelling.
fn respell(places: &[Value], old: &str, new: &str) -> Result<Value, PluginError> {
    let mut list = Vec::with_capacity(places.len());
    for v in places {
        let written = covered(v)
            .ok_or_else(|| fail("a file changed while the usages were looked for; try again"))?;
        if let Some(n) = spelling(&written, old, new) {
            let mut v = v.clone();
            v["text"] = json!(n);
            list.push(v);
        }
    }
    Ok(crate::edit::merge(&[super::across::rename_changes(
        &list, new,
    )]))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_property_and_its_accessors_change_together() {
        let s = |w: &str, o: &str, n: &str| spelling(w, o, n);
        assert_eq!(s("cents", "cents", "total").as_deref(), Some("total"));
        assert_eq!(s("getCents", "cents", "total").as_deref(), Some("getTotal"));
        assert_eq!(s("setCents", "cents", "total").as_deref(), Some("setTotal"));
        assert_eq!(s("name", "getName", "getTitle").as_deref(), Some("title"));
        assert_eq!(s("it", "cents", "total"), None);
        assert_eq!(spelled_there("getCents", "cents", "getTotal"), "total");
        assert_eq!(spelled_there("name", "getName", "title"), "getTitle");
        assert_eq!(spelled_there("x", "x", "y"), "y");
    }

    #[test]
    fn only_changed_classes_are_written_again() {
        let t = tempfile::tempdir().unwrap();
        let (new, old) = (t.path().join("new"), t.path().join("old"));
        for (d, n, x) in [
            (&new, "a/Same", "1"),
            (&new, "a/Other", "2"),
            (&new, "Fresh", "3"),
            (&old, "a/Same", "1"),
            (&old, "a/Other", "x"),
            (&old, "Gone", "4"),
        ] {
            let p = d.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, x).unwrap();
        }
        let same = std::fs::metadata(old.join("a/Same"))
            .unwrap()
            .modified()
            .unwrap();
        assert!(take_over(&new, &old).unwrap());
        assert!(!old.join("Gone").exists() && old.join("Fresh").exists());
        let now = std::fs::metadata(old.join("a/Same"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(same, now, "left alone");
        assert_eq!(std::fs::read_to_string(old.join("a/Other")).unwrap(), "2");
    }
}
