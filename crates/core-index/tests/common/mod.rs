//! Multi-repository fixture: a `common` library repository, a `pay`
//! service repository and a second worktree of `pay` with changes.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use core_index::{IndexConfig, Indexer};
use core_syntax::{Pos, Registry};

pub fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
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
        .output()
        .unwrap_or_else(|e| unreachable!("git: {e}"));
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn write(root: &Path, rel: &str, text: &str) {
    let p = rel.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap_or_else(|e| unreachable!("{e}"));
    }
    std::fs::write(p, text).unwrap_or_else(|e| unreachable!("{e}"));
}

pub fn read(root: &Path, rel: &str) -> String {
    let p = rel.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
    std::fs::read_to_string(p).unwrap_or_else(|e| unreachable!("{e}"))
}

fn repo(dir: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| unreachable!("{e}"));
    git(dir, &["init", "-q"]);
    for (rel, text) in files {
        write(dir, rel, text);
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

pub const MONEY: &str = "package com.acme.common;\n\npublic class Money {\n    public static Money of(long cents) { return new Money(); }\n\n    public static class Currency {}\n}\n";
pub const COMMON_EVENT: &str = "package com.acme.common;\n\npublic class Event {}\n";
pub const EVENTS_EVENT: &str = "package com.acme.events;\n\npublic class Event {}\n";
pub const RETRY: &str = "package com.acme.common.util\n\nfun retry(times: Int, block: () -> Unit) {\n    block()\n}\n\nclass Backoff(val ms: Long)\n";

pub const ROUTER: &str = "package com.acme.pay;

import com.acme.common.Money;
import com.acme.common.*;
import com.acme.events.*;
import org.slf4j.Logger;

public class PaymentRouter {
    private final Ledger ledger = new Ledger();
    private Logger log;

    public Money route(Money amount) {
        String s = \"routing payments\";
        Money.Currency c = null;
        Event e = null;
        ledger.post(amount);
        return Money.of(1);
    }
}
";
pub const LEDGER: &str =
    "package com.acme.pay;\n\npublic class Ledger {\n    public void post(Object o) {}\n}\n";
pub const NOTIFIER: &str = "package com.acme.pay

import com.acme.common.util.retry
import com.acme.common.util.Backoff as Wait
import com.acme.common.Money

class Notifier {
    fun send(m: Money) {
        retry(3) { }
        val w = Wait(10)
        val r = PaymentRouter()
        println(m)
    }
}
";

#[derive(Debug)]
pub struct World {
    pub _tmp: tempfile::TempDir,
    pub common: PathBuf,
    pub pay: PathBuf,
    pub pay_wt: PathBuf,
    pub cache: PathBuf,
}

pub fn world() -> World {
    let tmp = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let base = std::fs::canonicalize(tmp.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let common = base.join("common");
    repo(
        &common,
        &[
            ("src/main/java/com/acme/common/Money.java", MONEY),
            ("src/main/java/com/acme/common/Event.java", COMMON_EVENT),
            ("src/main/java/com/acme/events/Event.java", EVENTS_EVENT),
            ("src/main/kotlin/com/acme/common/util/Retry.kt", RETRY),
        ],
    );
    let pay = base.join("pay");
    repo(
        &pay,
        &[
            ("src/main/java/com/acme/pay/PaymentRouter.java", ROUTER),
            ("src/main/java/com/acme/pay/Ledger.java", LEDGER),
            ("src/main/kotlin/com/acme/pay/Notifier.kt", NOTIFIER),
            (
                "README.md",
                "# Pay\n\nRouting payments between providers.\n",
            ),
            (".gitignore", "build/\n"),
        ],
    );
    std::fs::write(pay.join("logo.bin"), b"PNG\0\0routing\0")
        .unwrap_or_else(|e| unreachable!("{e}"));
    git(&pay, &["add", "logo.bin"]);
    git(&pay, &["commit", "-q", "-m", "logo"]);
    let pay_wt = base.join("pay-wt");
    git(
        &pay,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            pay_wt.to_string_lossy().as_ref(),
        ],
    );
    // A change and a new file only in the second worktree.
    write(
        &pay_wt,
        "src/main/java/com/acme/pay/Ledger.java",
        "package com.acme.pay;\n\npublic class Ledger {\n    public void post(Object o) {}\n    public void reverse(Object o) {}\n}\n",
    );
    write(
        &pay_wt,
        "src/main/java/com/acme/pay/Refund.java",
        "package com.acme.pay;\n\npublic class Refund {}\n",
    );
    write(
        &pay_wt,
        "build/Generated.java",
        "class Generated { int routingTable; }\n",
    );
    World {
        cache: base.join("cache"),
        _tmp: tmp,
        common,
        pay,
        pay_wt,
    }
}

pub fn registry() -> Registry {
    Registry::new()
        .with(&mod_lang_java::spec())
        .and_then(|r| r.with(&mod_lang_kotlin::spec()))
        .unwrap_or_else(|e| unreachable!("{e}"))
}

pub fn indexer(cache: &Path) -> Indexer {
    let mut cfg = IndexConfig::new(cache.to_path_buf());
    cfg.threads = 2;
    Indexer::new(cfg, registry())
}

/// Position of `needle`'s `offset`-th character (ASCII text).
pub fn pos_of(text: &str, needle: &str, offset: usize) -> Pos {
    let at = text
        .find(needle)
        .unwrap_or_else(|| unreachable!("{needle} not in text"))
        + offset;
    let before = &text[..at];
    let line = before.matches('\n').count();
    let col = at - before.rfind('\n').map_or(0, |i| i + 1);
    Pos {
        line: u32::try_from(line).unwrap_or(0),
        col: u32::try_from(col).unwrap_or(0),
    }
}
