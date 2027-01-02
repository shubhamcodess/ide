#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Notes against the code (D-456), with real repositories in Java and Kotlin:
//! what is gone is set aside, what is renamed is told with its new name, and a
//! good note is not lost by a branch, a slow index or a folder left out.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Setup",
            "-c",
            "user.email=setup@example.com",
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
fn commit(dir: &Path, what: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", what]);
}

const JAVA: &str = "src/main/java/shop/OrderService.java";
const KOTLIN: &str = "src/main/kotlin/bill/InvoiceRepository.kt";

fn class(lang: &str, name: &str) -> String {
    let body = "    private int tries = 3;\n    // keeps what came in\n    // and tells the others\n    // once it is written\n";
    if lang == "java" {
        format!("package shop;\n\npublic class {name} {{\n{body}    void store() {{}}\n}}\n")
    } else {
        format!(
            "package bill\n\nclass {name} {{\n    fun store() = 3\n    // keeps what came in\n    // and tells the others\n    // once it is written\n}}\n"
        )
    }
}

struct T {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    k: Kernel,
}

impl T {
    async fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        for (name, file, text) in [
            ("shop", JAVA, class("java", "OrderService")),
            ("bill", KOTLIN, class("kotlin", "InvoiceRepository")),
        ] {
            let dir = base.join(name);
            write(&dir, file, &text);
            write(&dir, "docs/start.md", "Start here\n");
            git(&dir, &["init", "-q"]);
            let url = format!("git@github.com:acme/{name}.git");
            git(&dir, &["remote", "add", "origin", &url]);
            commit(&dir, "begin");
        }
        let mut c = KernelConfig::new(core_settings::Paths::under(base.join("home")));
        c.secrets = Arc::new(core_secrets::MemoryStore::default());
        c.api_enabled = false;
        c.snapshot_every = 0;
        let (git, projectors) = mod_git::GitModule::bundle();
        c.modules = vec![
            git,
            mod_index::IndexModule::bundle(),
            mod_memory::MemoryModule::bundle(),
        ];
        c.projectors = projectors;
        Self {
            _tmp: tmp,
            base,
            k: Kernel::start(c).await.unwrap(),
        }
    }
    async fn call(&self, cmd: &str, p: Value) -> Value {
        let done = self.k.handle().plugins().invoke(cmd, p).await;
        done.unwrap_or_else(|e| panic!("{cmd}: {e}"))
    }
    async fn say(&self, at: &Path, text: &str) -> Value {
        let p = json!({ "roots": [at], "chat": "a", "text": text, "kind": "project",
                        "said": true, "placed": text });
        self.call("memory.note", p).await
    }
    async fn tell(&self, at: &Path, had: &[&str]) -> Value {
        let p =
            json!({ "roots": [at], "chat": "n", "text": "", "card": had.is_empty(), "had": had });
        self.call("memory.tell", p).await
    }
    /// The card, when it has or has not some words; the watcher needs a moment.
    async fn until(&self, at: &Path, what: &str, ok: impl Fn(&str) -> bool) -> String {
        let mut card = String::new();
        for _ in 0..100 {
            card = self.tell(at, &[]).await["card"]
                .as_str()
                .unwrap()
                .to_owned();
            if ok(&card) {
                return card;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {card}");
    }
    async fn listed(&self, id: &Value) -> Value {
        let l = self.call("memory.list", json!({})).await;
        let all = l["notes"].as_array().unwrap();
        all.iter().find(|n| n["id"] == *id).unwrap().clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_goes_and_comes_with_its_code() {
    let t = T::new().await;
    for (name, file, class_name, lang) in [
        ("shop", JAVA, "OrderService", "java"),
        ("bill", KOTLIN, "InvoiceRepository", "kotlin"),
    ] {
        let at = t.base.join(name);
        // As when the project is open.
        t.call("index.add", json!({ "path": at })).await;
        let text = format!("{class_name} writes before it tells others");
        let n = t.say(&at, &text).await;
        let id = n["id"].as_str().unwrap();
        let kept = t.base.join(format!("home/memory/notes/{id}.md"));
        let kept = std::fs::read_to_string(kept).unwrap();
        assert!(
            kept.contains(&format!("rests_on: [\"{class_name} in {file}\"]")),
            "{kept}"
        );
        t.until(&at, "there", |c| c.contains(&text)).await;

        // Another branch does not have it; the one it is from still does.
        let other = t.base.join(format!("{name}-other"));
        git(
            &at,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "other",
                other.to_str().unwrap(),
            ],
        );
        std::fs::remove_file(other.join(file)).unwrap();
        commit(&other, "not needed here");
        t.call("index.add", json!({ "path": other })).await;
        let card = t.tell(&other, &[]).await["card"].clone();
        assert!(!card.as_str().unwrap().contains(class_name), "{card}");
        t.until(&at, "still there", |c| c.contains(&text)).await;
        let l = t.listed(&n["id"]).await;
        assert_eq!(l["aside"], true);
        assert_eq!(l["gone"][0]["folder"], json!(other));
        assert_eq!(
            l["gone"][0]["names"],
            json!([{ "name": class_name, "now": null }])
        );
        // Nothing is deleted, and an agent that looks finds it with the reason.
        let p = json!({ "roots": [other], "text": class_name });
        let f = t.call("memory.find", p).await;
        assert!(
            f["notes"][0]["code"]
                .as_str()
                .unwrap()
                .contains("not in the code here any more"),
            "{f}"
        );
        // A session that had it learns that it does not hold.
        let v = t.tell(&other, &[id]).await;
        assert_eq!(v["gone"], json!([id]));
        assert!(v["notes"].as_str().unwrap().contains("does not hold now"));

        // It is back with its class, by itself.
        write(&other, file, &class(lang, class_name));
        t.until(&other, "back", |c| c.contains(&text)).await;
        assert_eq!(t.listed(&n["id"]).await["aside"], false);

        // A folder that searches leave out is not gone.
        let marks = json!([{ "path": at.join("src"), "as": "excluded" }]);
        t.call_setting("folders.marks", marks).await;
        t.until(&at, "left out", |c| c.contains(&text)).await;
        t.call_setting("folders.marks", json!([])).await;
    }
    t.k.shutdown().await.unwrap();
}

impl T {
    async fn call_setting(&self, key: &str, value: Value) {
        let text = match &value {
            Value::Array(a) if a.is_empty() => "[settings]\n".to_owned(),
            Value::Array(a) => format!(
                "[settings]\n{key} = [{{ path = {}, as = \"excluded\" }}]\n",
                a[0]["path"]
            ),
            _ => unreachable!(),
        };
        write(&self.base.join("home"), "settings/user.toml", &text);
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_class_with_a_new_name_is_still_there() {
    let t = T::new().await;
    for (name, file, was, now, lang) in [
        ("shop", JAVA, "OrderService", "PurchaseService", "java"),
        ("bill", KOTLIN, "InvoiceRepository", "BillStore", "kotlin"),
    ] {
        let at = t.base.join(name);
        t.call("index.add", json!({ "path": at })).await;
        let text = format!("{was} writes before it tells others");
        let n = t.say(&at, &text).await;
        let to = file.replace(was, now);
        // As the IDE renames: on the disk, not committed.
        std::fs::remove_file(at.join(file)).unwrap();
        write(&at, &to, &class(lang, now));
        let says = format!("`{was}` is `{now}` now");
        t.until(&at, "renamed on the disk", |c| c.contains(&says))
            .await;
        let l = t.listed(&n["id"]).await;
        assert_eq!(
            (&l["aside"], &l["gone"][0]["names"][0]["now"]),
            (&json!(false), &json!(now))
        );
        // Committed, and renamed once more with a commit.
        commit(&at, "a better name");
        let last = format!("{now}Two");
        let third = to.replace(now, &last);
        git(&at, &["mv", &to, &third]);
        write(&at, &third, &class(lang, &last));
        commit(&at, "an even better one");
        t.call("index.refresh", json!({ "path": at })).await;
        let says = format!("`{was}` is `{last}` now");
        t.until(&at, "renamed by commits", |c| c.contains(&says))
            .await;
        // The person takes the new name over: nothing is left to say.
        let words = text.replace(was, &last);
        t.call("memory.put", json!({ "id": n["id"], "text": words }))
            .await;
        let card = t.until(&at, "new words", |c| c.contains(&words)).await;
        assert!(!card.contains(" now)"), "{card}");
        assert_eq!(
            t.listed(&n["id"]).await["rests_on"][0]["file"],
            json!(third)
        );
    }
    t.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_gone_before_one_can_look() {
    let t = T::new().await;
    let at = t.base.join("shop");
    // Written by hand, with a class that is not there any more.
    let note = "---\nkind: project\nscope: project\nproject: github.com/acme/shop\nrests_on: [\"PriceList in src/main/java/shop/PriceList.java\"]\n---\nPriceList is read once a day\n";
    write(&t.base, "home/memory/notes/prices.md", note);
    // Nobody waits for the index: the note goes out, and the code is looked at.
    let v = t.tell(&at, &[]).await;
    assert!(v["card"].as_str().unwrap().contains("PriceList"), "{v}");
    t.until(&at, "set aside", |c| !c.contains("PriceList"))
        .await;
    // The person knows better.
    t.call("memory.put", json!({ "id": "prices", "holds": true }))
        .await;
    let c = t.until(&at, "it holds", |c| c.contains("PriceList")).await;
    assert!(!c.contains("any more"));
    // Only a folder of the project is open: nothing can be said to be gone.
    t.call("memory.put", json!({ "id": "prices", "holds": false }))
        .await;
    t.until(&at.join("docs"), "a part", |c| c.contains("PriceList"))
        .await;
    t.k.shutdown().await.unwrap();
}
