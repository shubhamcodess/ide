//! Keeping a language server true to the files: what is made, moved, changed
//! or deleted in the app or outside it, and what the server then says about
//! the files that are open (ADR-0047).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core_lsp::path_to_uri;
use plugin_sdk::{ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{BUILD_FILES, Inner, Key, Server, fail, file, find_root, lock};
use crate::servers::Language;
use crate::{edit, java, watch};

/// The longest one `lsp.watch` waits before it answers with nothing new.
const LONGEST_WATCH: Duration = Duration::from_secs(60);

/// `lsp.files_changed`: files the editor wrote, made or deleted on disk.
#[derive(Debug, Deserialize)]
pub(super) struct FilesChanged {
    changes: Vec<FileChange>,
}

#[derive(Debug, Deserialize)]
struct FileChange {
    path: PathBuf,
    /// `created`, `changed` or `deleted`.
    kind: String,
}

/// `lsp.watch`: what the servers said about these open files after `since`.
#[derive(Debug, Deserialize)]
pub(super) struct WatchParams {
    paths: Vec<PathBuf>,
    #[serde(default)]
    since: u64,
    #[serde(default)]
    wait_ms: u64,
}

/// `lsp.will_rename`: a file about to get another name.
#[derive(Debug, Deserialize)]
pub(super) struct WillRename {
    from: PathBuf,
    to: PathBuf,
}

/// `lsp.build_state` and `lsp.load_build`: the build a file belongs to.
#[derive(Debug, Deserialize)]
pub(super) struct BuildOf {
    path: PathBuf,
}

/// How the generated Java project was made, to make it again when source
/// folders come or go while the server runs.
pub(super) struct Layout {
    pub(super) dir: PathBuf,
    pub(super) classpath: PathBuf,
    pub(super) java_major: Option<u32>,
    pub(super) formatter: Vec<(String, String)>,
    /// The source folders the server knows.
    pub(super) sources: Mutex<Vec<PathBuf>>,
    /// The build files as they were when the libraries were last resolved.
    pub(super) fingerprint: Mutex<String>,
}

/// A path that need not exist yet, by the real path of what does.
fn real(path: &Path) -> PathBuf {
    if let Ok(p) = file(path) {
        return p;
    }
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) if dir != path => real(dir).join(name),
        _ => path.to_path_buf(),
    }
}

impl Server {
    /// Tells the server about files on disk, then has it check the open files
    /// again: they may use what changed.
    fn announce(&self, changes: &[Value]) {
        if changes.is_empty() {
            return;
        }
        let _ = self.client.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": changes }),
        );
        if self.key.lang == Language::Java {
            self.recheck();
        }
    }

    /// An edit that changes nothing makes the server check a file again.
    fn recheck(&self) {
        let mut docs = lock(&self.docs);
        for (uri, doc) in docs.iter_mut() {
            doc.version += 1;
            let nothing = json!({
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                "text": "",
            });
            let _ = self.client.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": doc.version },
                    "contentChanges": [nothing],
                }),
            );
        }
    }

    /// Deleted files are closed by the server; forget them (and all inside a
    /// deleted folder) so that they are opened again when they come back.
    fn forget(&self, uri: &str) {
        let inside = format!("{}/", uri.trim_end_matches('/'));
        let mut docs = lock(&self.docs);
        docs.retain(|u, _| {
            let gone = u == uri || u.starts_with(&inside);
            if gone {
                let _ = self.client.notify(
                    "textDocument/didClose",
                    json!({ "textDocument": { "uri": u } }),
                );
            }
            !gone
        });
    }

    /// Whether a Java file lies in a source folder the server does not know.
    fn unknown_source(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "java")
            && self
                .layout
                .as_ref()
                .is_some_and(|l| !lock(&l.sources).iter().any(|s| path.starts_with(s)))
    }

    /// Reads the repository's source folders again; true when they changed
    /// (the server then loads its project anew by itself).
    pub(super) fn relink(&self) -> bool {
        let Some(l) = &self.layout else { return false };
        let project = match mod_build::read(&self.key.root) {
            Ok(p) => p.unwrap_or_else(|| super::bare_project(&self.key.root)),
            Err(e) => {
                // A build file half written: the next change reads it again.
                tracing::debug!(error = %e, "source folders not read again");
                return false;
            }
        };
        let cp = mod_build::classpath::load(&l.classpath);
        let made = java::write_shadow(&l.dir, &project, cp.as_ref(), l.java_major, &l.formatter);
        match made {
            Ok(s) => {
                *lock(&l.sources) = s.folders;
                if s.changed {
                    let changes: Vec<Value> = [".project", ".classpath"]
                        .iter()
                        .map(|f| json!({ "uri": path_to_uri(&l.dir.join(f)), "type": 2 }))
                        .collect();
                    self.announce(&changes);
                }
                s.changed
            }
            Err(e) => {
                tracing::warn!(error = %e, "cannot write the Java project files");
                false
            }
        }
    }

    /// Before a file is opened: its source folder may be new.
    pub(super) fn learn(&self, path: &Path) {
        if self.unknown_source(path) {
            self.relink();
        }
    }

    /// A batch from the folder's watch.
    pub(super) fn outside(&self, ctx: &ModuleContext, paths: &[PathBuf]) {
        let list = watch::changes(&self.key.root, paths);
        if list.is_empty() {
            return;
        }
        for c in list.iter().filter(|c| c["type"] == 3) {
            self.forget(c["uri"].as_str().unwrap_or_default());
        }
        let build = paths.iter().any(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| BUILD_FILES.contains(&n))
        });
        let gone = self
            .layout
            .as_ref()
            .is_some_and(|l| lock(&l.sources).iter().any(|s| !s.is_dir()));
        if build || gone || paths.iter().any(|p| p.is_file() && self.unknown_source(p)) {
            self.relink();
        }
        if build {
            self.build_changed(ctx);
        }
        self.announce(&list);
    }

    /// The build files changed: the libraries may be others now. Said once
    /// for each state of the files; the person decides when to load them.
    fn build_changed(&self, ctx: &ModuleContext) {
        let Some(l) = &self.layout else { return };
        let Ok(Some(now)) = mod_build::read(&self.key.root) else {
            return;
        };
        let mut known = lock(&l.fingerprint);
        if *known == now.fingerprint {
            return;
        }
        *known = now.fingerprint;
        drop(known);
        let _ = ctx.emit(
            "lsp.build_changed",
            json!({ "root": self.key.root, "service": self.service }),
        );
    }
}

impl Inner {
    /// Whether the libraries of a file's build are the ones its files ask for:
    /// `fresh`, `stale`, `none` (never resolved) or `unreadable`.
    pub(super) async fn build_state(&self, q: BuildOf) -> Result<Value, PluginError> {
        let root = find_root(&real(&q.path));
        let (tool, status) = match mod_build::read(&root) {
            Ok(None) => return Ok(json!({ "root": root, "tool": null, "status": "none" })),
            Err(e) => {
                // Half written, or broken: its own problems say where.
                tracing::debug!(error = %e, "build files not read");
                let maven = root.join("pom.xml").is_file();
                (
                    json!(if maven { "maven" } else { "gradle" }),
                    json!("unreadable"),
                )
            }
            Ok(Some(p)) => {
                let known = self
                    .ctx()?
                    .invoke("build.classpath", json!({ "path": root }))
                    .await?;
                (json!(p.tool), known["status"].clone())
            }
        };
        Ok(json!({ "root": root, "tool": tool, "status": status }))
    }

    /// Runs the build tool for its libraries and hands them to the running
    /// server, which goes on with its open files: no restart.
    pub(super) async fn load_build(&self, q: BuildOf) -> Result<Value, PluginError> {
        let ctx = self.ctx()?;
        let root = find_root(&real(&q.path));
        if !super::trusted(ctx.setting("trust.folders").as_ref(), &root) {
            return Ok(json!({ "root": root, "status": "untrusted", "reason": super::UNTRUSTED }));
        }
        // Not while the same repository's server resolves them to start.
        let gate = self.service_gate(&format!("start-{}", root.display()));
        let _loading = gate.lock().await;
        let r = ctx
            .invoke(
                "build.classpath",
                json!({ "path": root, "resolve": true, "force": true }),
            )
            .await?;
        if r["status"] == "failed" {
            return Ok(json!({ "root": root, "status": "failed", "reason": r["reason"] }));
        }
        let key = Key {
            lang: Language::Java,
            root: root.clone(),
        };
        let mut restart = false;
        if let Some(s) = self.live(&key).await
            && let Some(l) = &s.layout
        {
            if let Some(f) = r["fingerprint"].as_str() {
                f.clone_into(&mut lock(&l.fingerprint));
            }
            // Another Java version is another JDK: only a new start takes it.
            let wanted = mod_toolchains::requirements(&root).first().map(|r| r.major);
            restart = wanted.is_some() && wanted != l.java_major;
            if !restart {
                s.relink();
                self.news.send_modify(|_| {});
            }
        }
        let jars: std::collections::BTreeSet<PathBuf> =
            serde_json::from_value::<mod_build::classpath::Classpath>(r["classpath"].clone())
                .map(|c| {
                    c.modules
                        .into_values()
                        .flat_map(std::collections::BTreeMap::into_values)
                        .flat_map(|s| s.compile.into_iter().chain(s.runtime))
                        .filter(|p| p.extension().is_some_and(|e| e == "jar"))
                        .collect()
                })
                .unwrap_or_default();
        Ok(json!({ "root": root, "status": "loaded", "libraries": jars.len(), "restart": restart }))
    }

    pub(super) fn files_changed(&self, q: FilesChanged) -> Result<Value, PluginError> {
        let mut events = Vec::with_capacity(q.changes.len());
        for c in q.changes {
            let kind = match c.kind.as_str() {
                "created" => 1,
                "changed" => 2,
                "deleted" => 3,
                other => {
                    return Err(fail(format!(
                        "unknown change `{other}`: use created, changed or deleted"
                    )));
                }
            };
            events.push((real(&c.path), kind));
        }
        let mut told = 0;
        for s in self.running() {
            let mut mine = Vec::new();
            for (path, kind) in events.iter().filter(|(p, _)| p.starts_with(&s.key.root)) {
                let uri = path_to_uri(path);
                // A copy the server holds open would shadow the file on disk.
                s.forget(&uri);
                if path.is_dir() {
                    mine.extend(watch::inside(&s.key.root, path, *kind));
                }
                mine.push(json!({ "uri": uri, "type": kind }));
                s.learn(path);
            }
            if mine.is_empty() {
                continue;
            }
            s.announce(&mine);
            s.touch();
            told += 1;
        }
        Ok(json!({ "servers": told }))
    }

    /// Waits until a server says something new about one of the files. Also
    /// names files the server no longer holds open, to be opened again.
    pub(super) async fn watch(&self, q: WatchParams) -> Value {
        let deadline = Instant::now() + Duration::from_millis(q.wait_ms).min(LONGEST_WATCH);
        let mut news = self.news.subscribe();
        loop {
            let seq = *news.borrow_and_update();
            let (mut files, mut reopen) = (Vec::new(), Vec::new());
            for path in &q.paths {
                let Ok(canon) = file(path) else { continue };
                let Some(lang) = Language::of(&canon) else {
                    continue;
                };
                let key = Key {
                    lang,
                    root: find_root(&canon),
                };
                let Some(s) = lock(&self.servers).get(&key).cloned() else {
                    continue;
                };
                let uri = path_to_uri(&canon);
                let Some(changed_at) = lock(&s.docs).get(&uri).map(|d| d.changed_at) else {
                    reopen.push(path);
                    continue;
                };
                if let Some(d) = lock(&s.pushed).diagnostics.get(&uri)
                    && d.seq > q.since
                {
                    files.push(json!({
                        "path": path,
                        "diagnostics": d.list,
                        "current": d.at >= changed_at,
                    }));
                }
            }
            if !files.is_empty() || !reopen.is_empty() || Instant::now() >= deadline {
                return json!({ "seq": seq, "files": files, "reopen": reopen });
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = tokio::time::timeout(left, news.changed()).await;
        }
    }

    /// What must change in the code when a file gets another name: the class in
    /// it and everything that uses it. Nothing when no server runs for it.
    pub(super) async fn will_rename(&self, q: WillRename) -> Result<Value, PluginError> {
        let from = file(&q.from)?;
        let to = real(&q.to);
        let root = find_root(&from);
        let mut edits = Vec::new();
        for s in self.running().into_iter().filter(|s| s.key.root == root) {
            if s.caps
                .pointer("/workspace/fileOperations/willRename")
                .is_none()
            {
                continue;
            }
            let r = self
                .request(
                    &s,
                    "workspace/willRenameFiles",
                    json!({ "files": [{ "oldUri": path_to_uri(&from), "newUri": path_to_uri(&to) }] }),
                )
                .await?;
            if !r.is_null() {
                edits.push(edit::normalize(&r).map_err(|e| fail(e.to_string()))?);
            }
        }
        Ok(edit::merge(&edits))
    }
}

/// Shared by every server: counts what they said, and wakes who waits for it.
pub(super) type News = Arc<tokio::sync::watch::Sender<u64>>;
