#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Jobs of one name: the second waits for the first instead of being refused.

use std::path::PathBuf;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use plugin_sdk::{JobSpec, Manifest, Module, ModuleContext, PluginError, async_trait};
use serde_json::{Value, json};

struct Builder;

#[async_trait]
impl Module for Builder {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(
            r#"
            [plugin]
            id = "test.builder"
            version = "0.1.0"
            api = "^1.5"
            kind = "builtin"
            [permissions]
            process = true
            [contributes]
            commands = ["builder.build"]
            "#,
        )
        .unwrap()
    }

    async fn invoke(&self, ctx: &ModuleContext, _: &str, p: Value) -> Result<Value, PluginError> {
        let r = ctx
            .run_job(JobSpec {
                name: "build".to_owned(),
                program: PathBuf::from("/bin/sh"),
                args: vec![
                    "-c".to_owned(),
                    "echo in >> log; sleep 0.4; echo out >> log; echo told $WHO".to_owned(),
                ],
                cwd: p["dir"].as_str().map(PathBuf::from),
                env: [("WHO".to_owned(), p["who"].to_string())].into(),
                timeout_ms: 20_000,
                memory_bytes: None,
                tail_lines: 5,
            })
            .await?;
        Ok(json!({ "code": r.exit_code, "output": r.output }))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_job_of_a_name_waits_for_the_first() {
    let t = tempfile::tempdir().unwrap();
    let mut c = KernelConfig::new(Paths::under(t.path().join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.modules = vec![Arc::new(Builder)];
    let k = Kernel::start(c).await.unwrap();
    let build = |who: u32| {
        let h = k.handle();
        let dir = t.path().to_path_buf();
        async move {
            h.plugins()
                .invoke("builder.build", json!({ "dir": dir, "who": who }))
                .await
        }
    };
    let (a, b, c) = tokio::join!(build(1), build(2), build(3));
    for (r, who) in [a, b, c].into_iter().zip(1..) {
        assert_eq!(
            r.unwrap(),
            json!({ "code": 0, "output": [format!("told {who}")] }),
            "each has its own output"
        );
    }
    let log = std::fs::read_to_string(t.path().join("log")).unwrap();
    assert_eq!(log, "in\nout\n".repeat(3), "one after the other");
}
