//! What the IDE brings for agents (ADR-0133): guards, checks after a change and
//! instructions read from the build, in Java and in Kotlin.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::*;
use core_kernel::Kernel;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde_json::{Value, json};

async fn chat_in(k: &Kernel, repo: &Path) -> String {
    let c = call(k, "ai.chat.start", json!({ "agent": "test", "root": repo })).await;
    c["chat"].as_str().unwrap().to_owned()
}

/// What the guards say to a command.
async fn says(k: &Kernel, chat: &str, command: &str) -> (String, String) {
    let q = json!({ "session": chat, "command": command, "tool": "Bash" });
    let v = call(k, "ai.hook", q).await;
    let of = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    (of("says"), of("why"))
}

fn prompts(log: &Path) -> Vec<String> {
    received(log)
        .iter()
        .filter(|m| m["method"] == "session/prompt")
        .map(|m| m["params"]["prompt"].to_string())
        .collect()
}

/// Something that looks like a password and is none.
fn made_up() -> String {
    ["4real", "word"].concat()
}

#[tokio::test(flavor = "multi_thread")]
async fn guards_stop_what_cannot_be_taken_back() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    git(&repo, &["checkout", "-q", "-B", "feature/SHOP-12-x"]);
    let config = base.join("kube.yml");
    std::fs::write(&config, "current-context: shop-prod\n").unwrap();
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;

    let (v, why) = says(&k, &chat, "git push --force origin main").await;
    assert!(
        v == "refuse" && why.contains("`main` is shared"),
        "{v} {why}"
    );
    assert_eq!(says(&k, &chat, "git push -f").await.0, "refuse");
    // One's own branch, known from the repository.
    let (v, why) = says(&k, &chat, "cd . && git push --force-with-lease").await;
    assert!(v == "ask" && why.contains("feature/SHOP-12-x"), "{v} {why}");
    assert_eq!(says(&k, &chat, "git push -u origin HEAD").await.0, "");

    let kube = format!("KUBECONFIG={} kubectl", config.display());
    let (v, why) = says(&k, &chat, &format!("{kube} delete pod x")).await;
    assert!(v == "ask" && why.contains("shop-prod"), "{v} {why}");
    assert_eq!(says(&k, &chat, &format!("{kube} get pods")).await.0, "");
    let test = format!("{kube} --context shop-test delete pod x");
    assert_eq!(says(&k, &chat, &test).await.0, "");
    assert_eq!(
        says(&k, &chat, "psql -h db.prod.example shop").await.0,
        "ask"
    );
    assert_eq!(says(&k, &chat, "psql -h localhost shop").await.0, "");

    // What a commit would take, staged or added by the same line.
    write(&repo, "src/A.java", "class A { int a; }\n");
    write(&repo, "src/B.kt", "class B\n");
    git(&repo, &["add", "-A"]);
    assert_eq!(says(&k, &chat, "git commit -m x").await.0, "");
    write(
        &repo,
        "src/B.kt",
        &format!("val password = \"{}\"\n", made_up()),
    );
    assert_eq!(says(&k, &chat, "git commit -m x").await.0, "", "not staged");
    let (v, why) = says(&k, &chat, "git add -A && git commit -m x").await;
    assert!(v == "ask" && why.contains("src/B.kt:1"), "{v} {why}");
    assert!(!why.contains(&made_up()), "{why}");
    let token = format!("ghp_{}", "a1".repeat(20));
    write(
        &repo,
        "src/A.java",
        &format!("class A {{ String t = \"{token}\"; }}\n"),
    );
    git(&repo, &["add", "-A"]);
    let (v, why) = says(&k, &chat, "git commit -m x").await;
    assert!(v == "refuse" && !why.contains(&token), "{v} {why}");
    let l = call(&k, "ai.hooks.list", json!({})).await;
    assert_eq!(l["runs"][0]["name"], "No secrets in files and commits");
    assert_eq!(l["runs"][0]["result"], "refused");
    let results = l["runs"].as_array().unwrap();
    assert!(results.iter().all(|r| r["result"] != "ok"), "{results:?}");

    // For whom, and off: nothing is left of it.
    set(
        &k,
        "ai.ready.hooks",
        json!({ "branches": { "agents": ["kind:codex"] } }),
    );
    assert_eq!(says(&k, &chat, "git push -f").await.0, "");
    set(
        &k,
        "ai.ready.hooks",
        json!({ "branches": true, "secrets": false, "production": false }),
    );
    assert_eq!(says(&k, &chat, "git push -f").await.0, "refuse");
    assert_eq!(says(&k, &chat, "git commit -m x").await.0, "");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_keeps_to_the_rules_of_the_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        "[settings.git.commit_rules]\nmax_title_length = 20\nenforce = true\n\n[settings.ai.ready.hooks]\ncommit-rules = true",
    );
    let repo = repo(&base, "svc");
    write(&repo, "a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;
    let rules = call(
        &k,
        "git.commit_validate",
        json!({ "root": repo, "message": "Things that are said at far too much length" }),
    )
    .await;
    let (v, why) = says(
        &k,
        &chat,
        "git commit -m 'Things that are said at far too much length'",
    )
    .await;
    assert_eq!(v == "refuse", rules["ok"] == false, "{rules} {why}");
    assert_eq!(rules["ok"], false, "{rules}");
    let block = "git commit -F - <<'EOF'\nfix: things\nEOF";
    assert_eq!(says(&k, &chat, block).await.0, "");
    k.shutdown().await.unwrap();
}

/// A language server and a test runner that find what they are told to.
#[derive(Default)]
struct Code {
    calls: Mutex<Vec<(String, Value)>>,
    root: Mutex<PathBuf>,
}

impl Code {
    fn asked(&self, command: &str) -> Vec<Value> {
        let l = self.calls.lock().unwrap();
        l.iter()
            .filter(|c| c.0 == command)
            .map(|c| c.1.clone())
            .collect()
    }
}

#[async_trait]
impl Module for Code {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(
            r#"
            [plugin]
            id = "test.code"
            version = "0.1.0"
            api = "^1.5"
            kind = "builtin"
            [contributes]
            commands = ["lsp.diagnostics", "lsp.format", "lsp.apply_edit", "test.discover", "test.run", "test.status", "test.stop"]
            "#,
        )
        .unwrap()
    }

    async fn invoke(
        &self,
        _: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        self.calls
            .lock()
            .unwrap()
            .push((command.to_owned(), p.clone()));
        let path = p["path"].as_str().unwrap_or_default().to_owned();
        Ok(match command {
            "lsp.diagnostics" => {
                // Mended by the second round.
                let text = std::fs::read_to_string(&path).unwrap();
                let bad = text.contains("old");
                json!({ "current": true, "diagnostics": if bad { json!([
                    { "severity": 1, "message": "cannot find old", "range": { "start": { "line": 1 } } },
                    { "severity": 2, "message": "unused", "range": { "start": { "line": 0 } } },
                ]) } else { json!([]) } })
            }
            "lsp.format" => json!({ "edit": path }),
            "lsp.apply_edit" => {
                let path = p["edit"].as_str().unwrap();
                let text = std::fs::read_to_string(path).unwrap().replace("  =", " =");
                json!({ "files": [{ "path": path, "text": text }] })
            }
            "test.discover" => json!({ "modules": [{ "module": "app", "classes": [
                { "id": "shop.PriceTest", "name": "PriceTest", "file": "src/test/PriceTest.java", "methods": [] },
                { "id": "shop.RoundingSpec", "name": "RoundingSpec", "file": "src/test/RoundingSpec.kt", "methods": [] },
                { "id": "shop.OtherTest", "name": "OtherTest", "file": "src/test/OtherTest.kt", "methods": [] },
            ] }] }),
            "test.run" => json!({ "id": 7 }),
            "test.status" => json!({ "state": "failed", "results": [
                { "class": "shop.PriceTest", "name": "rounds", "outcome": "failed", "message": "expected 3" },
                { "class": "shop.RoundingSpec", "name": "up", "outcome": "passed" },
            ] }),
            _ => json!({}),
        })
    }
}

async fn edits(lang: &str, hook: &str, more: &str) -> (Vec<String>, String, Arc<Code>) {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(
        &base,
        0,
        &format!("[settings.ai.ready.hooks]\n{hook} = true"),
    );
    let repo = repo(&base, "svc");
    let file = format!("src/main/Price.{lang}");
    write(
        &repo,
        &file,
        &format!("class Price {{\n  a  = 1\n  old  = 2 {more}\n  old\n}}\n"),
    );
    write(
        &repo,
        "src/test/RoundingSpec.kt",
        "class RoundingSpec { val p = Price() }\n",
    );
    write(
        &repo,
        "src/test/OtherTest.kt",
        "class OtherTest { val p = PriceList() }\n",
    );
    let code = Arc::new(Code::default());
    code.root.lock().unwrap().clone_from(&repo);
    let k = start_with(&base, vec![code.clone()]).await;
    let chat = chat_in(&k, &repo).await;
    let text = format!("edit {}", repo.join(&file).display());
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": text })).await;
    let now = std::fs::read_to_string(repo.join(&file)).unwrap();
    k.shutdown().await.unwrap();
    (prompts(&log), now, code)
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_and_failed_tests_go_back_to_the_agent() {
    let (java, kotlin) = tokio::join!(edits("java", "problems", ""), edits("kt", "problems", ""));
    for (lang, (sent, _, _)) in [("java", java), ("kt", kotlin)] {
        let back = sent.get(1).unwrap_or_else(|| panic!("{sent:?}"));
        assert!(
            back.contains(&format!("src/main/Price.{lang}:2: cannot find old"))
                && !back.contains("unused"),
            "{back}"
        );
    }
    let (java, kotlin) = tokio::join!(edits("java", "tests", ""), edits("kt", "tests", ""));
    for (sent, _, code) in [java, kotlin] {
        assert!(
            sent[1].contains("shop.PriceTest#rounds: expected 3"),
            "{sent:?}"
        );
        // Named after it, or speaks of it; `PriceList` is another.
        let run = &code.asked("test.run")[0]["tests"];
        let classes: Vec<&str> = run
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["class"].as_str().unwrap())
            .collect();
        assert_eq!(classes, ["shop.PriceTest", "shop.RoundingSpec"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_changed_lines_are_formatted_and_a_secret_goes_back() {
    let (java, kotlin) = tokio::join!(edits("java", "format", ""), edits("kt", "format", ""));
    for (sent, now, code) in [java, kotlin] {
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(now.contains("new = 2"), "{now}");
        let q = &code.asked("lsp.format")[0];
        assert_eq!((&q["line"], &q["end_line"]), (&json!(2), &json!(2)));
    }
    let secret = format!("; password = \"{}\"", made_up());
    let (java, kotlin) = tokio::join!(
        edits("java", "branches", &secret),
        edits("kt", "branches", &secret)
    );
    for (sent, _, _) in [java, kotlin] {
        assert!(
            sent[1].contains(":3: what looks like a password"),
            "{sent:?}"
        );
        assert!(!sent[1].contains(&made_up()), "{sent:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn instructions_say_what_the_build_says() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let orders = repo(&base, "orders");
    write(
        &orders,
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>orders</artifactId><version>1</version>\
         <properties><java.version>21</java.version></properties><dependencies>\
         <dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId><version>3.4.1</version></dependency>\
         <dependency><groupId>org.projectlombok</groupId><artifactId>lombok</artifactId><version>1.18.36</version><scope>provided</scope></dependency>\
         <dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency>\
         </dependencies></project>",
    );
    write(
        &orders,
        "src/main/java/shop/Prices.java",
        "package shop;\nimport org.springframework.cloud.openfeign.FeignClient;\nimport org.springframework.web.bind.annotation.*;\n\
         @FeignClient(\"prices\")\ninterface Prices { @GetMapping(\"/prices/{id}\") String one(@PathVariable String id); }\n",
    );
    let prices = repo(&base, "prices");
    write(
        &prices,
        "build.gradle.kts",
        "plugins { kotlin(\"jvm\") version \"2.1.0\" }\nkotlin { jvmToolchain(17) }\ndependencies {\n\
         implementation(\"org.springframework.boot:spring-boot-starter-web:3.4.1\")\ntestImplementation(\"io.kotest:kotest-runner-junit5:5.9.1\")\n}\n",
    );
    write(
        &prices,
        "src/main/kotlin/shop/PriceApi.kt",
        "package shop\nimport org.springframework.web.bind.annotation.*\n@RestController\nclass PriceApi {\n\
         @GetMapping(\"/prices/{priceId}\")\nfun one(@PathVariable priceId: String) = priceId\n}\n",
    );
    let more = vec![
        mod_build::BuildSystemModule::bundle(),
        mod_spring::SpringModule::bundle(),
    ];
    let k = start_with(&base, more).await;
    let told = async |agent: &str| {
        let q = json!({ "agent": agent, "repo": orders, "also": [prices] });
        call(&k, "ai.instructions", q).await["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // Only the starred one is there by itself.
    let text = told("test").await;
    assert!(
        text.contains("## Tools of the IDE") && !text.contains("Java 21"),
        "{text}"
    );

    set(
        &k,
        "ai.ready.instructions",
        json!({
            "tools": false, "java": true, "spring": { "on": true, "agents": ["test"] }, "services": true,
        }),
    );
    let text = told("test").await;
    for say in [
        "**orders**\n- Build: maven, with `mvn`.\n- Languages: Java 21.",
        "Lombok is used",
        "junit-jupiter 5.11.4",
        "**prices**\n- Build: gradle, with `gradle`.\n- Languages: Kotlin 2.1.0 for Java 17.",
        "kotest-runner-junit5 5.9.1",
        "by their constructor",
        "- orders → prices: HTTP",
    ] {
        assert!(text.contains(say), "{say}\n--\n{text}");
    }
    assert!(!text.contains("Tools of the IDE"), "{text}");
    assert!(!told("nobody").await.contains("by their constructor"));

    // One of the person's own with the same title takes its place.
    let rule = json!({ "title": "Java and Kotlin here", "text": "Java 8 only." });
    call(&k, "ai.rules.save", json!({ "rule": rule })).await;
    let text = told("test").await;
    assert!(
        text.contains("Java 8 only.") && !text.contains("Java 21"),
        "{text}"
    );
    let l = call(
        &k,
        "ai.rules.list",
        json!({ "roots": [orders], "texts": true }),
    )
    .await;
    let short = l["ready"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "short")
        .unwrap();
    assert!(short["on"] == false && short["text"].as_str().unwrap().contains("in short"));
    k.shutdown().await.unwrap();
}
