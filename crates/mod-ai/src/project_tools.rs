//! Projects for agents (ADR-0143): goals and tasks of Maven and Gradle run where
//! the person sees them, how a project is set up, and its run settings.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::does::{Do, R, name_of, rows, s};

/// Longest wait for a build.
const BUILD_AT_MOST: Duration = Duration::from_secs(3_600);
/// Most lines of a failed build that are told.
const LINES: usize = 60;

/// Whether goals put something where others get it.
pub(crate) fn publishes(goals: &[&str]) -> bool {
    goals.iter().filter(|g| !g.starts_with('-')).any(|g| {
        let last = g.rsplit(':').next().unwrap_or(g).to_lowercase();
        let own = g.to_lowercase();
        (last.starts_with("deploy")
            || last.starts_with("publish") && !last.ends_with("local")
            || last.starts_with("release")
            || last == "uploadarchives"
            || last.contains("push")
            || last == "jib"
            || own.contains("jib") && last == "build"
            || own.starts_with("release:")
            || own.contains("nexus-staging"))
            && !last.ends_with("tomavenlocal")
    })
}

/// Whether a name says that its value is a secret.
fn secret(name: &str) -> bool {
    let n = name.to_lowercase();
    ["password", "passwd", "secret", "token", "credential"]
        .iter()
        .any(|w| n.contains(w))
        || n.ends_with("key")
            && (n.contains("api") || n.contains("private") || n.contains("access"))
}

/// The lines of a build that say why it failed, then how it ended.
fn why(lines: &[&str]) -> String {
    let telling = |l: &str| {
        let t = l.trim_start();
        t.starts_with("[ERROR]")
            || t.starts_with("e: ")
            || t.contains("error:")
            || t.contains(" FAILED")
            || t.starts_with("* What went wrong")
            || t.starts_with("> ") && !t.starts_with("> Task")
    };
    let mut kept: Vec<&str> = Vec::new();
    for l in lines.iter().filter(|l| telling(l)) {
        if !kept.contains(l) {
            kept.push(l);
        }
    }
    kept.truncate(LINES);
    let from = lines
        .len()
        .saturating_sub(if kept.is_empty() { LINES } else { 12 });
    let mut out = kept.join("\n");
    out.push_str("\n…\n");
    out.push_str(&lines[from..].join("\n"));
    out
}

fn level(m: &Value) -> Value {
    let l = &m["level"];
    if l.is_null() {
        return Value::Null;
    }
    json!({ "java": l["release"], "said_in": format!("{}:{}", s(l, "file"), l["line"]), "by": l["by"] })
}

impl Do<'_> {
    fn words(&self, k: &str) -> Vec<&str> {
        self.given(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    }

    /// Another program than the build tool is to run before a start: the person sees
    /// it, whatever is allowed, as with a command in the terminal.
    pub(crate) fn setting_runs_programs(&self) -> bool {
        self.words("before")
            .iter()
            .any(|l| l.split_whitespace().next() == Some("$"))
    }

    /// Whether what is to be built goes to others.
    pub(crate) fn build_publishes(&self) -> bool {
        publishes(&self.words("goals"))
    }

    pub(crate) async fn build_run(&self) -> R<String> {
        let root = self.root()?;
        let mut goals: Vec<String> = Vec::new();
        for g in self.words("goals") {
            goals.extend(g.split_whitespace().map(str::to_owned));
        }
        // `mvn clean install` as one types it.
        if goals.first().is_some_and(|g| {
            let g = g
                .trim_start_matches("./")
                .trim_end_matches(".cmd")
                .trim_end_matches(".bat");
            matches!(g, "mvn" | "mvnw" | "gradle" | "gradlew")
        }) {
            goals.remove(0);
        }
        if goals.is_empty() {
            return Err("say at least one goal or task, such as compile or build".to_owned());
        }
        let said: Vec<&str> = goals
            .iter()
            .filter(|g| !g.starts_with('-'))
            .map(String::as_str)
            .take(3)
            .collect();
        let name: String = format!("{} {} agent", name_of(&root), said.join(" "))
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim_start_matches(['.', '-'])
            .chars()
            .take(60)
            .collect();
        let profile = json!({
            "name": name, "root": root, "kind": "build", "goals": goals,
            "module": self.given("module"),
        });
        let began = Instant::now();
        let started = self
            .ask(
                "run.start",
                json!({ "name": name, "ws": "", "profile": profile, "wait": false }),
            )
            .await?;
        if started["already_running"] == true {
            return Err("this very build runs already; wait for it".to_owned());
        }
        let run = loop {
            let all = self.ask("run.list", json!({})).await?;
            let run = rows(&all, "runs")
                .iter()
                .find(|r| r["name"] == json!(name) && s(r, "ws").is_empty())
                .cloned()
                .unwrap_or_default();
            if !matches!(s(&run, "status"), "running" | "starting" | "stopping") {
                break run;
            }
            if began.elapsed() > BUILD_AT_MOST {
                let _ = self.ask("run.stop", json!({ "run": run["run"] })).await;
                return Err("the build took longer than an hour and was stopped".to_owned());
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        };
        let v = self
            .ask("run.logs", json!({ "run": run["run"], "limit": 4_000 }))
            .await?;
        let lines: Vec<&str> = rows(&v, "lines").iter().map(|l| s(l, "text")).collect();
        let seconds = began.elapsed().as_secs();
        let java = s(&started["java"], "version");
        let exit = run["exit"]
            .as_i64()
            .or_else(|| run["exit"]["code"].as_i64());
        if s(&run, "status") == "stopped" {
            return Err("the person stopped the build".to_owned());
        }
        if exit == Some(0) {
            let warnings = lines
                .iter()
                .filter(|l| l.contains("[WARN") || l.starts_with("w: "))
                .count();
            let last = lines
                .len()
                .saturating_sub(if self.yes("output") { 300 } else { 6 });
            return Ok(self.clean(crate::does::short(format!(
                "succeeded after {seconds} s with JDK {java}, {warnings} warnings\n{}",
                lines[last..].join("\n")
            ))));
        }
        Err(self.clean(crate::does::short(format!(
            "the build failed after {seconds} s with JDK {java}\n{}",
            why(&lines)
        ))))
    }

    /// How a project is set up: what the person sees in Project structure.
    pub(crate) async fn project_setup(&self) -> R<String> {
        let root = self.root()?;
        let (at, only) = (json!({ "path": root }), self.text("module"));
        match self.text("part") {
            "goals" => {
                let p = self.ask("build.panel", at).await?;
                if p["tool"] == "gradle" {
                    let v = self
                        .ask("build.ask", json!({ "path": root, "what": "tasks" }))
                        .await?;
                    return self.answer_of(&v);
                }
                return Ok(Self::told(p));
            }
            "dependencies" => {
                let v = self
                    .ask("build.ask", json!({ "path": root, "what": "tree" }))
                    .await?;
                if s(&v, "status") == "failed" {
                    return self.answer_of(&v);
                }
                return Ok(crate::does::short(tree(
                    &v["answer"],
                    only,
                    self.text("text"),
                )));
            }
            _ => {}
        }
        let (st, jdk, all) = tokio::join!(
            self.ask("build.structure", at.clone()),
            self.ask("jdk.for_repo", at),
            self.ask("jdk.list", json!({}))
        );
        let (st, jdk) = (st?, jdk?);
        let modules: Vec<Value> = rows(&st, "modules")
            .iter()
            .filter(|m| only.is_empty() || s(m, "name") == only || s(m, "dir") == only)
            .map(|m| {
                let sources: Vec<String> = rows(m, "sources")
                    .iter()
                    .map(|x| format!("{} ({})", s(x, "path"), s(x, "kind")))
                    .collect();
                json!({
                    "name": m["name"], "dir": m["dir"], "file": m["file"], "level": level(m),
                    "kotlin": m["kotlin"], "sources": sources, "output": m["output"],
                    "depends_on": m["depends_on"],
                })
            })
            .collect();
        let installed: Vec<String> = all
            .as_ref()
            .map(|a| rows(a, "jdks"))
            .unwrap_or_default()
            .iter()
            .map(|j| format!("{} {}", s(j, "version"), s(j, "home")))
            .collect();
        let libraries = st["libraries"].as_array().map(Vec::len);
        Ok(Self::told(json!({
            "tool": st["tool"], "wrapper": st["wrapper"],
            "jdk": { "used": jdk["jdk"]["home"], "version": jdk["jdk"]["version"],
                     "asked_for": jdk["requirement"], "chosen_by_person": jdk["chosen"],
                     "build_runs_with": jdk["build_jdk"]["home"] },
            "installed_jdks": installed, "modules": modules,
            "libraries": libraries, "libraries_state": st["status"],
            "last_failure": st["trouble"]["reason"], "notes": st["notes"],
        })))
    }

    fn answer_of(&self, v: &Value) -> R<String> {
        if s(v, "status") == "failed" {
            let output: Vec<&str> = rows(v, "output").iter().filter_map(Value::as_str).collect();
            return Err(self.clean(crate::does::short(format!(
                "{}\n{}",
                s(v, "reason"),
                why(&output)
            ))));
        }
        Ok(Self::told(v["answer"].clone()))
    }

    /// The module that `module` names; the root without it.
    async fn module_of(&self, root: &std::path::Path) -> R<Value> {
        let st = self.ask("build.structure", json!({ "path": root })).await?;
        let want = self.text("module");
        rows(&st, "modules")
            .iter()
            .find(|m| s(m, "name") == want || s(m, "dir") == want)
            .cloned()
            .ok_or_else(|| format!("there is no module `{want}`"))
    }

    /// Writes a build file as it is to be.
    async fn put(&self, root: &std::path::Path, r: &Value) -> R<()> {
        self.ask(
            "file.write",
            json!({ "root": root, "path": r["file"], "text": r["after"] }),
        )
        .await
        .map(|_| ())
    }

    /// Changes how a project is set up; answers what is so now.
    pub(crate) async fn project_change(&self) -> R<String> {
        let root = self.root()?;
        let mut done = String::new();
        if let Some(jdk) = self.given("jdk") {
            let v = self
                .ask("jdk.choose", json!({ "path": root, "jdk": jdk }))
                .await?;
            let _ = match v["jdk"]["home"].as_str() {
                Some(h) => writeln!(done, "JDK {} in {h}", s(&v["jdk"], "version")),
                None => writeln!(
                    done,
                    "the JDK that fits is taken, but there is none here yet"
                ),
            };
        }
        if let Some(release) = self.number("level") {
            let m = self.module_of(&root).await?;
            let r = self
                .ask(
                    "build.level",
                    json!({ "path": root, "dir": m["dir"], "release": release }),
                )
                .await?;
            self.put(&root, &r).await?;
            let _ = writeln!(done, "Java {release} is said in {}", s(&r, "file"));
        }
        if self.given("folder").is_some() {
            let m = self.module_of(&root).await?;
            let kind = match self.text("folder_kind") {
                "" => "main",
                k => k,
            };
            let r = self
                .ask(
                    "build.folder",
                    json!({ "path": root, "dir": m["dir"], "folder": self.text("folder"), "kind": kind }),
                )
                .await?;
            self.put(&root, &r).await?;
            let _ = writeln!(
                done,
                "{} is a folder of {kind} now, said in {}",
                self.text("folder"),
                s(&r, "file")
            );
        }
        if self.given("profiles").is_some() {
            let list = self.words("profiles");
            self.ask("build.profiles", json!({ "path": root, "profiles": list }))
                .await?;
            let _ = writeln!(
                done,
                "Maven profiles: {}",
                if list.is_empty() {
                    "none".to_owned()
                } else {
                    list.join(", ")
                }
            );
        }
        if self.yes("load") {
            let v = self.ask("lsp.load_build", json!({ "path": root })).await?;
            if s(&v, "status") != "loaded" {
                let _ = writeln!(
                    done,
                    "the libraries could not be loaded: {}",
                    s(&v, "reason")
                );
                return Err(self.clean(done));
            }
            done.push_str("the libraries are loaded\n");
        }
        if done.is_empty() {
            return Err("say what to change: jdk, level, folder, profiles or load".to_owned());
        }
        Ok(done)
    }

    /// The run setting as it is kept, without what is secret in it.
    pub(crate) async fn run_setting(&self) -> R<String> {
        if self.text("name").is_empty() {
            let v = self
                .ask("run.detect", json!({ "root": self.root()? }))
                .await?;
            return Ok(Self::told(json!({
                "can_be_started": v["candidates"], "spring_profiles": v["profiles"],
            })));
        }
        let p = self.profile(self.text("name")).await?;
        let v = self
            .ask("run.profile.get", json!({ "run": p["run"] }))
            .await?;
        let mut p = v["profile"].clone();
        if let Some(o) = p.as_object_mut() {
            for k in ["env", "props"] {
                for (name, v) in o
                    .get_mut(k)
                    .and_then(Value::as_object_mut)
                    .into_iter()
                    .flatten()
                {
                    if secret(name) {
                        *v = json!("(not shown)");
                    }
                }
            }
        }
        Ok(self.clean(Self::told(p)))
    }

    /// Makes or changes a run setting. What is not named stays as it was.
    pub(crate) async fn run_setting_write(&self) -> R<String> {
        let name = self.text("name");
        let known = self.profile(name).await.ok();
        if self.yes("remove") {
            let p = known.ok_or_else(|| format!("there is no run setting `{name}`"))?;
            self.ask("run.profile.remove", json!({ "run": p["run"] }))
                .await?;
            return Ok(format!("the run setting {name} is removed"));
        }
        let mut p: Map<String, Value> = match &known {
            Some(k) => self
                .ask("run.profile.get", json!({ "run": k["run"] }))
                .await?["profile"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
            None => Map::from_iter([
                ("name".to_owned(), json!(name)),
                ("root".to_owned(), json!(self.root()?)),
            ]),
        };
        for k in ["env", "props"] {
            let Some(new) = self.given(k).and_then(Value::as_object) else {
                continue;
            };
            if let Some(n) = new
                .iter()
                .find(|(n, v)| secret(n) && v.as_str() != Some(""))
            {
                return Err(format!(
                    "`{}` looks like a secret: the person enters it in the run setting, where it goes to the keychain",
                    n.0
                ));
            }
            let mut all = p
                .get(k)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            for (n, v) in new {
                if v.as_str() == Some("") {
                    all.remove(n);
                } else {
                    all.insert(n.clone(), v.clone());
                }
            }
            p.insert(k.to_owned(), Value::Object(all));
        }
        for k in [
            "kind",
            "main",
            "module",
            "args",
            "vm_args",
            "goals",
            "depends_on",
            "cwd",
            "folder",
        ] {
            if let Some(v) = self.given(k) {
                p.insert(k.to_owned(), v.clone());
            }
        }
        if let Some(j) = self.given("jdk") {
            p.insert("runtime".to_owned(), j.clone());
        }
        if self.given("before").is_some() {
            let steps: Vec<Vec<&str>> = self
                .words("before")
                .iter()
                .map(|l| l.split_whitespace().collect())
                .collect();
            p.insert("before".to_owned(), json!(steps));
        }
        let ws = known.as_ref().map_or(Value::Null, |k| k["ws"].clone());
        self.ask("run.profile.save", json!({ "profile": p, "ws": ws }))
            .await?;
        Ok(format!(
            "the run setting {name} is {}; `run_start` starts it",
            if known.is_some() { "changed" } else { "made" }
        ))
    }
}

/// A dependency tree as text; with `text`, only the ways to what has it in its name.
fn tree(all: &Value, module: &str, text: &str) -> String {
    fn go(out: &mut String, n: &Value, depth: usize, text: &str) -> bool {
        let mut below = String::new();
        let mut any = false;
        for c in rows(n, "children") {
            any |= go(&mut below, c, depth + 1, text);
        }
        let is = s(n, "name").to_lowercase().contains(text);
        if !(is || any) {
            return false;
        }
        let _ = write!(
            out,
            "{}{}:{}",
            "  ".repeat(depth),
            s(n, "name"),
            s(n, "version")
        );
        if !s(n, "scope").is_empty() {
            let _ = write!(out, " ({})", s(n, "scope"));
        }
        if !s(n, "lost_to").is_empty() {
            let _ = write!(out, " — {} is used in its place", s(n, "lost_to"));
        }
        out.push('\n');
        out.push_str(&below);
        true
    }
    let text = text.to_lowercase();
    let mut out = String::new();
    for (name, sets) in all.as_object().into_iter().flatten() {
        if !module.is_empty() && name != module {
            continue;
        }
        for set in sets.as_array().into_iter().flatten() {
            let mut part = String::new();
            for n in rows(set, "nodes") {
                go(&mut part, n, 1, &text);
            }
            if !part.is_empty() {
                let _ = writeln!(out, "# {name} {}\n{part}", s(set, "name"));
            }
        }
    }
    if out.is_empty() {
        "No dependency fits.".clone_into(&mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_to_others_is_known() {
        for g in [
            "deploy",
            "release:perform",
            "publish",
            "deploy:deploy-file",
            ":app:publishAllPublicationsToX",
            "jib:build",
            "dockerPush",
            "jib",
        ] {
            assert!(publishes(&["clean", g]), "{g}");
        }
        for g in [
            "install",
            "publishToMavenLocal",
            "build",
            "-Pdeploy",
            "-Drelease=1",
            "test",
        ] {
            assert!(!publishes(&[g]), "{g}");
        }
    }

    #[test]
    fn secrets_are_known_by_their_names() {
        assert!(secret("DB_PASSWORD") && secret("API_KEY") && secret("oauth.client-secret"));
        assert!(!secret("spring.profiles.active") && !secret("KEYBOARD") && !secret("sort.key"));
    }

    #[test]
    fn a_failure_is_told_by_its_own_lines() {
        let l = [
            "Downloading a",
            "[ERROR] /x/A.java:[3,5] cannot find symbol",
            "[INFO] x",
            "[ERROR] /x/A.java:[3,5] cannot find symbol",
            "[INFO] BUILD FAILURE",
        ];
        let t = why(&l);
        assert_eq!(
            t.split("\n…\n").next(),
            Some("[ERROR] /x/A.java:[3,5] cannot find symbol")
        );
        assert!(t.ends_with("BUILD FAILURE"));
    }

    #[test]
    fn a_tree_shows_the_ways_to_what_is_looked_for() {
        let t = json!({ "app": [{ "name": "compile", "nodes": [
            { "name": "a:web", "version": "1", "children": [{ "name": "b:log", "version": "2", "lost_to": "3" }] },
            { "name": "c:other", "version": "1" },
        ] }] });
        let text = tree(&t, "", "LOG");
        assert!(
            text.contains("  a:web:1\n    b:log:2 — 3 is used in its place"),
            "{text}"
        );
        assert!(!text.contains("other"));
    }
}
