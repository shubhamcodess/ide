#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Files, documents, navigation, diffs and review notes through the real
//! kernel and plugin host.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use mod_editor::EditorModule;
use serde_json::{Value, json};

async fn start(root: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (module, projectors) = EditorModule::bundle();
    c.modules = vec![module];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}

async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

async fn err(k: &Kernel, cmd: &str, params: Value) -> String {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_err()
        .to_string()
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

const APP: &str = "package a;\n\npublic class App {\n    int total(int price, int qty) {\n        return price * qty;\n    }\n}\n";

fn repo(base: &Path) -> std::path::PathBuf {
    let repo = base.join("svc");
    std::fs::create_dir_all(repo.join("src/a")).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("src/a/App.java"), APP).unwrap();
    std::fs::write(repo.join("notes.txt"), "one\ntwo\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    repo
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_of_a_document_come_as_data() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let repo = repo(&base);
    std::fs::write(repo.join("a.PNG"), b"abc").unwrap();
    let k = start(&base).await;
    let root = repo.to_string_lossy().into_owned();
    let at = |path: &str| json!({ "root": root, "path": path });
    let got = call(&k, "file.picture", at("a.PNG")).await;
    assert_eq!(got["data"], "data:image/png;base64,YWJj");
    // Not a way to read other files.
    let here = call(
        &k,
        "file.here",
        json!({ "paths": [repo.join("a.PNG"), repo, repo.join("no.png"), "a.PNG"] }),
    )
    .await;
    assert!(here[0]["size"].as_u64() > Some(0) && here[0]["modified"].is_u64());
    assert_eq!(here[1]["dir"], true);
    assert!(here[2].is_null() && here[3].is_null(), "{here}");
    let text = call(&k, "file.picture", at("notes.txt")).await;
    assert!(text["data"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn files_with_versions_and_trash() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let repo = repo(&base);
    let k = start(&base).await;
    let root = repo.to_string_lossy().into_owned();

    let f = call(
        &k,
        "file.read",
        json!({ "root": root, "path": "notes.txt" }),
    )
    .await;
    assert_eq!(f["text"], "one\ntwo\n");
    let v1 = f["version"].as_str().unwrap().to_owned();

    // Write with the version we read; a second write with the old version
    // is a conflict.
    let w = call(
        &k,
        "file.write",
        json!({ "root": root, "path": "notes.txt", "text": "one\n", "expected_version": v1 }),
    )
    .await;
    assert_ne!(w["version"], v1);
    let e = err(
        &k,
        "file.write",
        json!({ "root": root, "path": "notes.txt", "text": "x", "expected_version": v1 }),
    )
    .await;
    assert!(e.contains("conflict"), "{e}");
    // `null` means "must not exist yet".
    let e = err(
        &k,
        "file.write",
        json!({ "root": root, "path": "notes.txt", "text": "x", "expected_version": null }),
    )
    .await;
    assert!(e.contains("conflict"), "{e}");

    // Paths cannot leave the worktree.
    let e = err(
        &k,
        "file.read",
        json!({ "root": root, "path": "../outside.txt" }),
    )
    .await;
    assert!(e.contains("invalid path"), "{e}");

    call(
        &k,
        "file.create",
        json!({ "root": root, "path": "src/b/New.java", "text": "class New {}\n" }),
    )
    .await;
    assert!(
        err(
            &k,
            "file.create",
            json!({ "root": root, "path": "src/b/New.java" })
        )
        .await
        .contains("exists")
    );
    call(
        &k,
        "file.rename",
        json!({ "root": root, "from": "src/b/New.java", "to": "src/c/Moved.java" }),
    )
    .await;
    assert!(repo.join("src/c/Moved.java").exists());
    let d = call(
        &k,
        "file.duplicate",
        json!({ "root": root, "path": "src/c/Moved.java" }),
    )
    .await;
    assert_eq!(d["path"], "src/c/Moved copy.java");

    let del = call(&k, "file.delete", json!({ "root": root, "path": "src/c" })).await;
    assert!(!repo.join("src/c").exists());
    let trash = call(&k, "file.trash", Value::Null).await;
    assert_eq!(trash["items"][0]["path"], "src/c");
    call(&k, "file.restore", json!({ "id": del["trash_id"] })).await;
    assert!(repo.join("src/c/Moved copy.java").exists());

    let l = call(&k, "file.list", json!({ "root": root })).await;
    let names: Vec<&str> = l["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["src", "notes.txt"],
        "directories first, .git hidden"
    );

    // What is on screen is followed: a folder by what is in it, a file by its text.
    let ask = |dir: Value, file: Value, wait: u64| json!({ "root": root, "paths": { "": dir, "notes.txt": file }, "wait_ms": wait });
    let first = call(&k, "file.changed", ask(l["stamp"].clone(), Value::Null, 0)).await;
    let note = first["changed"]["notes.txt"].clone();
    assert_eq!(first["changed"].as_object().unwrap().len(), 1, "{first}");
    let same = call(&k, "file.changed", ask(l["stamp"].clone(), note.clone(), 0)).await;
    assert_eq!(same["changed"], json!({}));
    let (seen, ()) = tokio::join!(
        call(
            &k,
            "file.changed",
            ask(l["stamp"].clone(), note.clone(), 20_000)
        ),
        async {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            std::fs::rename(repo.join("notes.txt"), repo.join("other.txt")).unwrap();
        }
    );
    assert_eq!(seen["changed"]["notes.txt"], Value::Null, "{seen}");
    assert_ne!(seen["changed"][""], l["stamp"], "{seen}");
    assert!(seen["changed"].get("").is_some(), "{seen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn documents_navigation_diffs_and_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let repo = repo(&base);
    let k = start(&base).await;
    let root = repo.to_string_lossy().into_owned();

    // Open, edit incrementally, read syntax data, save.
    let d = call(
        &k,
        "doc.open",
        json!({ "root": root, "path": "src/a/App.java" }),
    )
    .await;
    let id = d["id"].as_u64().unwrap();
    assert_eq!(d["language"], "java");
    assert_eq!(d["outline"][1]["name"], "App", "after the package");
    assert!(!d["tokens"].as_array().unwrap().is_empty());
    let edit = json!({ "id": id, "version": 1, "edits": [{ "range": { "start": { "line": 4, "col": 23 }, "end": { "line": 4, "col": 26 } }, "text": "quantity" }] });
    let e = call(&k, "doc.edit", edit.clone()).await;
    assert_eq!(e["version"], 2);
    assert!(err(&k, "doc.edit", edit).await.contains("stale"));
    let t = call(&k, "doc.tokens", json!({ "id": id, "first": 4, "last": 4 })).await;
    assert!(!t["tokens"].as_array().unwrap().is_empty());
    let issues = call(&k, "doc.issues", json!({ "id": id })).await;
    assert_eq!(issues["issues"].as_array().unwrap().len(), 0);

    // Unsaved text against HEAD.
    let unsaved = APP.replace("price * qty", "price * quantity");
    let diff = call(
        &k,
        "diff.file",
        json!({ "root": root, "path": "src/a/App.java", "text": unsaved }),
    )
    .await;
    assert_eq!(diff["status"], "modified");
    assert_eq!(
        (diff["added"].as_u64(), diff["removed"].as_u64()),
        (Some(1), Some(1))
    );

    call(&k, "doc.save", json!({ "id": id })).await;
    assert_eq!(
        std::fs::read_to_string(repo.join("src/a/App.java")).unwrap(),
        unsaved
    );
    // Changed on disk behind our back: saving again is a conflict.
    std::fs::write(repo.join("src/a/App.java"), "changed elsewhere\n").unwrap();
    assert!(
        err(&k, "doc.save", json!({ "id": id }))
            .await
            .contains("conflict")
    );
    call(&k, "doc.close", json!({ "id": id })).await;

    // Branch changes: one modified, one untracked.
    std::fs::write(repo.join("Extra.java"), "class Extra {}\n").unwrap();
    let ch = call(&k, "diff.changes", json!({ "root": root })).await;
    let files: Vec<(String, String)> = ch["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["status"].as_str().unwrap().to_owned(),
                f["path"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        files,
        [
            ("A".to_owned(), "Extra.java".to_owned()),
            ("M".to_owned(), "src/a/App.java".to_owned())
        ]
    );
    let added = call(
        &k,
        "diff.file",
        json!({ "root": root, "path": "Extra.java" }),
    )
    .await;
    assert_eq!(added["status"], "added");

    // Navigation history.
    for (p, line) in [
        ("src/a/App.java", 1),
        ("notes.txt", 0),
        ("src/a/App.java", 40),
    ] {
        call(
            &k,
            "nav.push",
            json!({ "root": root, "path": p, "line": line }),
        )
        .await;
    }
    let b = call(&k, "nav.back", Value::Null).await;
    assert_eq!(b["place"]["path"], "notes.txt");
    let h = call(&k, "nav.history", Value::Null).await;
    assert_eq!(h["can_forward"], true);
    assert_eq!(h["recent"][0]["path"], "src/a/App.java");

    // Review notes follow moved lines.
    std::fs::write(repo.join("src/a/App.java"), APP).unwrap();
    let n = call(
        &k,
        "review.note.add",
        json!({ "root": root, "path": "src/a/App.java", "line": 4, "body": "Use a Money type" }),
    )
    .await;
    let note = n["id"].as_str().unwrap().to_owned();
    std::fs::write(
        repo.join("src/a/App.java"),
        format!("// header\n// more\n{APP}"),
    )
    .unwrap();
    let l = call(&k, "review.note.list", json!({ "root": root })).await;
    assert_eq!(l["notes"][0]["branch"], "main");
    assert_eq!(l["notes"][0]["line"], 4);
    assert_eq!(l["notes"][0]["current_line"], 6);
    call(&k, "review.note.resolve", json!({ "id": note })).await;
    let l = call(&k, "review.note.list", json!({ "root": root })).await;
    assert!(l["notes"].as_array().unwrap().is_empty());
    let l = call(
        &k,
        "review.note.list",
        json!({ "root": root, "include_resolved": true }),
    )
    .await;
    assert_eq!(l["notes"][0]["resolved"], true);
    assert!(
        err(&k, "review.note.delete", json!({ "id": "nope" }))
            .await
            .contains("no note")
    );
}

/// Configuration files and scripts: colours, problems and outline come from their own readers.
#[tokio::test(flavor = "multi_thread")]
async fn configuration_files_are_read() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let root = base.join("w");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("app.yml"), "a:\n  b: 1\n").unwrap();
    std::fs::write(root.join("Dockerfile"), "FROM alpine\n").unwrap();
    std::fs::write(root.join("notes.txt"), "a: b: c\n").unwrap();
    let k = start(&base).await;
    let d = call(&k, "doc.open", json!({ "root": root, "path": "app.yml" })).await;
    assert_eq!(d["language"], "yaml");
    assert_eq!(d["issues"], json!([]));
    let at = json!({ "line": 2, "col": 0 });
    let edit = json!({ "id": d["id"], "version": d["version"],
        "edits": [{ "range": { "start": at, "end": at }, "text": "a: 2\n" }] });
    assert_eq!(call(&k, "doc.edit", edit).await["issues"], 1);
    let e = call(&k, "doc.issues", json!({ "id": d["id"] })).await;
    assert_eq!(
        e["issues"][0]["message"],
        "`a` is there already in this block"
    );
    assert_eq!(e["issues"][0]["range"]["start"]["line"], 2);
    let o = call(&k, "doc.outline", json!({ "id": d["id"] })).await;
    assert!(o.to_string().contains("\"b\""), "{o}");
    let docker = json!({ "root": root, "path": "Dockerfile" });
    assert_eq!(call(&k, "doc.open", docker).await["language"], "dockerfile");
    let words = json!({ "root": root, "path": "notes.txt" });
    let words = call(&k, "doc.open", words).await;
    assert_eq!(words["language"], "text");
    assert_eq!(words["issues"], json!([]));
    std::fs::write(root.join("notes.unknown"), "a: b: c\n").unwrap();
    let plain = json!({ "root": root, "path": "notes.unknown" });
    assert_eq!(call(&k, "doc.open", plain).await["language"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn line_ends_stay_and_can_be_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let root = base.join("w");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.txt"), "one\r\ntwo\r\n").unwrap();
    std::fs::write(root.join("b.sh"), "echo\n").unwrap();
    let k = start(&base).await;
    let file = root.join("a.txt");
    let disk = || std::fs::read_to_string(&file).unwrap();
    let at = json!({ "root": root, "path": "a.txt" });
    let d = call(&k, "doc.open", at.clone()).await;
    assert_eq!(d["eol"], "crlf");
    let end = json!({ "line": 0, "col": 3 });
    let edit = json!({ "id": d["id"], "version": d["version"],
        "edits": [{ "range": { "start": end, "end": end }, "text": "\nmore" }] });
    call(&k, "doc.edit", edit).await;
    call(&k, "doc.save", json!({ "id": d["id"] })).await;
    assert_eq!(disk(), "one\r\nmore\r\ntwo\r\n");
    let w = json!({ "root": root, "path": "a.txt", "text": "x\ny\n", "keep_eol": true });
    let r = call(&k, "file.write", w).await;
    assert_eq!(disk(), "x\r\ny\r\n");
    assert_eq!(
        r["version"],
        call(&k, "file.read", at.clone()).await["version"]
    );
    let mut set = at.clone();
    set["eol"] = json!("lf");
    assert_eq!(call(&k, "file.set", set).await["eol"], "lf");
    assert_eq!(disk(), "x\ny\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let sh = json!({ "root": root, "path": "b.sh" });
        assert_eq!(call(&k, "file.info", sh.clone()).await["executable"], false);
        let mut on = sh;
        on["executable"] = json!(true);
        assert_eq!(call(&k, "file.set", on).await["executable"], true);
        let mode = std::fs::metadata(root.join("b.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, (mode & 0o444) >> 2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_and_packages_in_one_row() {
    let t = tempfile::tempdir().unwrap();
    let k = start(&t.path().join("home")).await;
    let root = t.path().join("w");
    let deep = root.join("src/main/java/com/corp/shop");
    std::fs::create_dir_all(deep.join("dto")).unwrap();
    std::fs::write(deep.join("App.java"), "class App {}").unwrap();
    std::fs::write(root.join("src/main/java/.DS_Store"), "").unwrap();
    std::fs::write(root.join("src/main/java/com/.DS_Store"), "").unwrap();

    let ask = |chains: bool| json!({ "root": root, "path": "src/main/java", "chains": chains });
    let l = call(&k, "file.list", ask(true)).await;
    assert_eq!(l["entries"][0]["name"], "com");
    assert_eq!(l["entries"][0]["only"], "corp/shop");
    let l = call(&k, "file.list", ask(false)).await;
    assert!(l["entries"][0].get("only").is_none());

    let out = t.path().join("elsewhere");
    std::fs::create_dir_all(out.join("sub")).unwrap();
    std::fs::write(out.join("sub/a.txt"), "a").unwrap();
    let copy = |from: &str, to: &str| json!({ "root": root, "from": from, "to": to });
    let from = out.to_string_lossy().into_owned();
    let c = call(&k, "file.copy", copy(&from, "docs/new")).await;
    assert_eq!(c["dir"], true);
    assert_eq!(
        std::fs::read_to_string(root.join("docs/new/sub/a.txt")).unwrap(),
        "a"
    );
    call(&k, "file.copy", copy("docs/new/sub/a.txt", "docs/b.txt")).await;
    assert!(root.join("docs/b.txt").exists() && root.join("docs/new/sub/a.txt").exists());
    for (a, b, why) in [
        ("docs/b.txt", "docs/new/sub/a.txt", "already exists"),
        ("docs", "docs/new/docs", "cannot go into itself"),
        ("docs/none", "x", "does not exist"),
        ("docs/b.txt", "../b.txt", ""),
    ] {
        let e = err(&k, "file.copy", copy(a, b)).await;
        assert!(e.contains(why), "{e}");
    }
    assert!(!t.path().join("b.txt").exists());
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_keeps_its_encoding() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let root = base.join("w");
    std::fs::create_dir_all(&root).unwrap();
    let on_disk = |f: &str| std::fs::read(root.join(f)).unwrap();
    std::fs::write(root.join("a.txt"), b"caf\xe9\r\n").unwrap();
    let k = start(&base).await;
    let a = json!({ "root": root, "path": "a.txt" });
    assert_eq!(call(&k, "file.read", a.clone()).await["text"], "café\r\n");
    let d = call(&k, "doc.open", a.clone()).await;
    assert_eq!(d["encoding"]["name"], "ISO-8859-1");
    let edit = |d: &Value, text: &str| {
        let at = json!({ "line": 0, "col": 0 });
        json!({ "id": d["id"], "version": d["version"],
            "edits": [{ "range": { "start": at, "end": at }, "text": text }] })
    };
    call(&k, "doc.edit", edit(&d, "ñ")).await;
    call(&k, "doc.save", json!({ "id": d["id"] })).await;
    assert_eq!(on_disk("a.txt"), b"\xf1caf\xe9\r\n");

    // A character that it does not have is said, and nothing is written.
    let d = call(&k, "doc.open", a.clone()).await;
    call(&k, "doc.edit", edit(&d, "€")).await;
    let e = err(&k, "doc.save", json!({ "id": d["id"] })).await;
    assert!(e.contains("`€` does not exist in ISO-8859-1"), "{e}");
    assert_eq!(on_disk("a.txt"), b"\xf1caf\xe9\r\n");
    // So does another writer, such as a rename across files.
    let w = json!({ "root": root, "path": "a.txt", "text": "é\n", "keep_eol": true });
    call(&k, "file.write", w).await;
    assert_eq!(on_disk("a.txt"), b"\xe9\r\n");

    // Converted, with its mark, and line ends changed in it.
    let set = |more: Value| {
        let mut p = json!({ "root": root, "path": "a.txt" });
        p.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        p
    };
    let i = call(&k, "file.set", set(json!({ "encoding": "UTF-16LE" }))).await;
    assert_eq!(i["encoding"], json!({ "name": "UTF-16LE", "bom": true }));
    call(&k, "file.set", set(json!({ "eol": "lf" }))).await;
    assert_eq!(on_disk("a.txt"), b"\xff\xfe\xe9\0\n\0");
    call(&k, "file.set", set(json!({ "encoding": "UTF-8" }))).await;
    assert_eq!(on_disk("a.txt"), "é\n".as_bytes());

    // Read with another, over a rename, and found again.
    std::fs::write(root.join("a.txt"), b"\xcf\xf0").unwrap();
    call(&k, "file.set", set(json!({ "read_as": "windows-1251" }))).await;
    assert_eq!(call(&k, "file.read", a).await["text"], "Пр");
    call(
        &k,
        "file.rename",
        json!({ "root": root, "from": "a.txt", "to": "b.txt" }),
    )
    .await;
    let b = json!({ "root": root, "path": "b.txt" });
    assert_eq!(call(&k, "file.read", b.clone()).await["text"], "Пр");
    // Text that is not in the chosen encoding is never written back.
    call(
        &k,
        "file.set",
        json!({ "root": root, "path": "b.txt", "read_as": "UTF-8" }),
    )
    .await;
    let w = json!({ "root": root, "path": "b.txt", "text": "x" });
    let e = err(&k, "file.write", w).await;
    assert!(e.contains("not all UTF-8"), "{e}");
    call(
        &k,
        "file.set",
        json!({ "root": root, "path": "b.txt", "read_as": "" }),
    )
    .await;
    assert_eq!(call(&k, "file.read", b).await["text"], "Ïð");
}

/// Compose files and Dockerfiles: what may be typed, counted as the editor counts.
#[tokio::test(flavor = "multi_thread")]
async fn known_keys_are_offered() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let k = start(&base).await;
    let text = "# \u{1f680}\nservices:\n  web:\n    ima";
    let at = text.encode_utf16().count();
    let r = call(
        &k,
        "doc.complete",
        json!({ "path": "a/compose.yaml", "text": text, "at": at }),
    )
    .await;
    assert_eq!(
        (r["from"].as_u64(), r["to"].as_u64()),
        (Some(at as u64 - 3), Some(at as u64))
    );
    assert_eq!(r["choices"][0]["insert"], "image: |");
    assert!(r["choices"][0]["doc"].as_str().unwrap().contains("image"));
    let r = call(
        &k,
        "doc.complete",
        json!({ "path": "a.txt", "text": "ima", "at": 3 }),
    )
    .await;
    assert_eq!(r["choices"], json!([]));
    let root = base.join("w");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("compose.yaml"), "services:\n  a:\n    imag: b\n").unwrap();
    let d = call(
        &k,
        "doc.open",
        json!({ "root": root, "path": "compose.yaml" }),
    )
    .await;
    assert_eq!(d["language"], "compose");
    let said = d["issues"].to_string();
    assert!(said.contains("did you mean `image`"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_selection_grows_and_the_value_before_a_dot_is_told() {
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let repo = repo(&base);
    let k = start(&base).await;
    let d = call(
        &k,
        "doc.open",
        json!({ "root": repo, "path": "src/a/App.java", "text": APP }),
    )
    .await;
    let at = |line: u32, col: u32| json!({ "line": line, "col": col });
    let r = call(
        &k,
        "doc.around",
        json!({ "id": d["id"], "ranges": [
            { "start": at(4, 16), "end": at(4, 16) },
            { "start": at(3, 9), "end": at(3, 9) },
        ] }),
    )
    .await;
    assert_eq!(
        r["around"][0][0],
        json!({ "start": at(4, 15), "end": at(4, 20) })
    );
    assert_eq!(
        r["around"][0][1],
        json!({ "start": at(4, 15), "end": at(4, 26) })
    );
    assert_eq!(
        r["around"][1][0],
        json!({ "start": at(3, 8), "end": at(3, 13) })
    );

    // A file without a grammar has nothing to grow through: the editor's own steps do.
    let n = call(
        &k,
        "doc.open",
        json!({ "root": repo, "path": "notes.txt", "text": "one\n" }),
    )
    .await;
    let r = call(
        &k,
        "doc.around",
        json!({ "id": n["id"], "ranges": [{ "start": at(0, 1), "end": at(0, 1) }] }),
    )
    .await;
    assert_eq!(r["around"], json!([]));

    let text = "class A {\n  void f() {\n    users.all()\n  }\n}\n";
    let r = call(
        &k,
        "doc.ending",
        json!({ "path": "A.java", "text": text, "at": at(2, 15) }),
    )
    .await;
    assert_eq!(
        r["values"],
        json!([{
            "range": { "start": at(2, 4), "end": at(2, 15) },
            "whole": true,
            "statement": at(2, 4),
        }])
    );
    let r = call(
        &k,
        "doc.ending",
        json!({ "path": "a.txt", "text": "x", "at": at(0, 1) }),
    )
    .await;
    assert_eq!(r["values"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_read_as_chosen_and_left_out_when_hidden() {
    use serde_json::Value;
    let types = json!({ "*.tpl": "yaml", "own/*.java": "text", "*.odd": 3 });
    let as_ = |p: &str| mod_editor::read_as(Some(&types), p);
    assert_eq!(as_("deep/a.tpl").as_deref(), Some("file.yaml"));
    assert_eq!(as_("own/A.java").as_deref(), Some("file.text"));
    assert_eq!(as_("src/A.java"), None);
    assert_eq!(as_("a.odd"), None);
    let tmp = tempfile::tempdir().unwrap();
    let base = core_index::canonical(tmp.path());
    let repo = repo(&base);
    std::fs::write(repo.join("x.iml"), "").unwrap();
    std::fs::write(repo.join("a.tpl"), "a: 1\n").unwrap();
    std::fs::create_dir_all(base.join("home/settings")).unwrap();
    std::fs::write(
        base.join("home/settings/user.toml"),
        "[files]\nhidden = [\"*.iml\"]\ntypes = { \"*.tpl\" = \"yaml\" }\n",
    )
    .unwrap();
    let k = start(&base).await;
    let root = repo.to_string_lossy().into_owned();
    let l = call(&k, "file.list", json!({ "root": root })).await;
    let names: Vec<&str> = l["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert!(
        names.contains(&"a.tpl") && !names.contains(&"x.iml"),
        "{names:?}"
    );
    let d: Value = call(&k, "doc.open", json!({ "root": root, "path": "a.tpl" })).await;
    assert_eq!(d["language"], "yaml", "{d}");
}
