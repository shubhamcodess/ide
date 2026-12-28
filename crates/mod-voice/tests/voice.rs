#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The voice through the real kernel. With `VOICE_TEST_HOME` (a folder with
//! the engines and models as this module keeps them, and sentences in
//! `said/*.wav`) and the helper's program in the environment, a sentence is
//! spoken and heard for real.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> Result<Value, String> {
    k.handle()
        .plugins()
        .invoke(cmd, p)
        .await
        .map_err(|e| e.to_string())
}

async fn kernel(base: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(base.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_index::IndexModule::bundle(),
        mod_voice::VoiceModule::bundle(),
    ];
    Kernel::start(c).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_there_before_it_is_fetched() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let k = kernel(&base).await;
    let s = call(&k, "voice.state", json!({})).await.unwrap();
    assert_eq!(s["on"], json!(true));
    assert_eq!(s["listen"]["ready"], json!(false));
    assert_eq!(s["getting"], Value::Null);
    let first = &s["packs"][0];
    assert_eq!(first["id"], s["listen"]["id"]);
    assert_eq!(first["from"], json!("huggingface.co"));
    assert!(first["missing"].as_u64() > first["bytes"].as_u64());

    let e = call(&k, "voice.open", json!({ "roots": [] })).await;
    assert!(e.unwrap_err().contains("not on this computer yet"));
    let e = call(&k, "voice.hear", json!({ "id": 1, "pcm": "" })).await;
    assert!(e.unwrap_err().contains("over"));
    let e = call(&k, "voice.say", json!({ "text": "Hello." })).await;
    assert!(e.unwrap_err().contains("not on this computer yet"));
    assert!(
        call(&k, "voice.get", json!({ "id": "no such" }))
            .await
            .is_err()
    );
    let r = call(
        &k,
        "voice.pieces",
        json!({ "text": "Done.\n\n```\nx\n```\n" }),
    )
    .await
    .unwrap();
    assert_eq!(r["pieces"], json!(["Done.", "The code is in the answer."]));
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_of_ones_own_and_an_organisation_that_wants_none() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    write(
        &base.join("home"),
        "settings/policy.toml",
        "[settings.voice]\non = false\n[settings.voice.listen]\nmodel = \"/no/such/model.gguf\"\n",
    );
    let k = kernel(&base).await;
    let s = call(&k, "voice.state", json!({})).await.unwrap();
    assert_eq!(
        (&s["on"], &s["listen"]["own"]),
        (&json!(false), &json!(true))
    );
    for (cmd, p) in [
        ("voice.open", json!({ "roots": [] })),
        ("voice.say", json!({ "text": "Hello." })),
        ("voice.get", json!({ "id": s["packs"][0]["id"] })),
    ] {
        let e = call(&k, cmd, p).await.unwrap_err();
        assert!(e.contains("switched off"), "{cmd}: {e}");
    }
    k.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_sentence_is_heard_as_it_was_meant() {
    let Some(from) = std::env::var_os("VOICE_TEST_HOME") else {
        eprintln!("VOICE_TEST_HOME is not set; skipped");
        return;
    };
    let from = Path::new(&from);
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join("home/toolchains")).unwrap();
    std::os::unix::fs::symlink(from.join("voice"), base.join("home/toolchains/voice")).unwrap();
    let repo = base.join("shop");
    write(
        &repo,
        "src/main/java/shop/OrderService.java",
        "package shop;\npublic class OrderService {\n  long getOrderTotal() { return 1; }\n}\n",
    );
    write(
        &repo,
        "src/main/kotlin/shop/InvoiceRepository.kt",
        "package shop\nclass InvoiceRepository {\n  fun findOpenInvoices() = 1\n}\n",
    );
    write(
        &repo,
        "src/main/java/shop/OrderController.java",
        "package shop;\npublic class OrderController {}\n",
    );
    write(&repo, "pom.xml", "<project/>\n");
    let k = kernel(&base).await;
    call(&k, "index.add", json!({ "path": repo }))
        .await
        .unwrap();
    for _ in 0..100 {
        let r = call(
            &k,
            "search.files",
            json!({ "query": "", "roots": [repo], "limit": 9 }),
        )
        .await;
        if r.is_ok_and(|r| r["files"].as_array().is_some_and(|f| f.len() == 4)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let mut list: Vec<_> = std::fs::read_dir(from.join("said"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "wav"))
        .collect();
    list.sort();
    assert!(!list.is_empty());
    for f in list {
        let wav = std::fs::read(&f).unwrap();
        let at = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
        let begun = Instant::now();
        let id = call(&k, "voice.open", json!({ "roots": [repo] }))
            .await
            .unwrap()["id"]
            .clone();
        let opened = begun.elapsed();
        let (mut most, mut all, mut n) = (Duration::ZERO, Duration::ZERO, 0u32);
        let mut first = None;
        // A quarter of a second at a time.
        for (i, c) in wav[at..].chunks(8000).enumerate() {
            let b = Instant::now();
            let r = call(
                &k,
                "voice.hear",
                json!({ "id": id, "pcm": BASE64.encode(c) }),
            )
            .await
            .unwrap();
            let took = b.elapsed();
            (most, all, n) = (most.max(took), all + took, n + 1);
            if first.is_none() && !r["text"].as_str().unwrap().is_empty() {
                first = Some((i + 1) * 250);
            }
        }
        let b = Instant::now();
        let r = call(&k, "voice.hear", json!({ "id": id, "end": true }))
            .await
            .unwrap();
        eprintln!(
            "{}: open {opened:?}, a step {:?}, at most {most:?}, end {:?}, first words after {first:?} ms\n   {}\n   {}{}",
            f.file_name().unwrap().to_string_lossy(),
            all / n.max(1),
            b.elapsed(),
            r["text"].as_str().unwrap(),
            r["files"],
            r["lines"],
        );
        assert!(!r["text"].as_str().unwrap().is_empty());
        assert!(most < Duration::from_secs(3), "{most:?}");
    }
    let b = Instant::now();
    let r = call(&k, "voice.say", json!({ "text": "The tests pass now." }))
        .await
        .unwrap();
    assert!(
        BASE64
            .decode(r["wav"].as_str().unwrap())
            .unwrap()
            .starts_with(b"RIFF")
    );
    eprintln!("read aloud in {:?}", b.elapsed());
    let b = Instant::now();
    k.shutdown().await.unwrap();
    // The helper that rests in a while does not hold up the end.
    assert!(b.elapsed() < Duration::from_secs(10), "{:?}", b.elapsed());
}
