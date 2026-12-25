#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Through the kernel, with a real JVM and the H2 driver that Maven or
//! Gradle has downloaded. Without a JDK or the driver these tests say so and
//! pass. `DATABASE_TEST_URL` (with `DATABASE_TEST_USER`) names a PostgreSQL
//! to try as well; a table of its own is made and dropped there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

async fn start(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(home.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (db, mut projectors) = mod_db::DbModule::bundle();
    let (run, run_proj) = mod_run::RunModule::bundle();
    projectors.extend(run_proj);
    c.modules = vec![db, run, mod_build::BuildSystemModule::bundle()];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}

async fn ask(k: &Kernel, cmd: &str, p: Value) -> Result<Value, String> {
    k.handle()
        .plugins()
        .invoke(cmd, p)
        .await
        .map_err(|e| e.to_string())
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    ask(k, cmd, p)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// The text of the files below `dir` that speak of `word`.
fn everything(dir: &Path, word: &str) -> String {
    let mut out = String::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.push_str(&everything(&e.path(), word));
        } else if let Ok(t) = std::fs::read_to_string(e.path())
            && t.contains(word)
        {
            out.push_str(&t);
        }
    }
    out
}

fn trust(k: &Kernel, root: &Path) {
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("trust.folders", json!([root]))
        .unwrap();
}

/// A JDK that compiles and an H2 driver are here.
fn ready() -> bool {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let h2 = [
        ".m2/repository/com/h2database/h2",
        ".gradle/caches/modules-2/files-2.1/com.h2database/h2",
    ]
    .iter()
    .any(|p| home.join(p).is_dir());
    let jdk = mod_toolchains::detect(&mod_toolchains::Probe::from_env())
        .iter()
        .any(|j| !j.jre_only && j.major >= 11);
    if !(h2 && jdk) {
        eprintln!("skipped: needs a JDK 11 or newer and a downloaded H2 driver");
    }
    h2 && jdk
}

/// The jars below `dir`.
fn jars(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(jars(&e.path()));
        } else if e.path().extension().is_some_and(|x| x == "jar") {
            out.push(e.path());
        }
    }
    out
}

/// What a service does at its first start: H2 makes its file.
fn h2_file(url: &str, password: &str) {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let jar = [
        ".m2/repository/com/h2database/h2",
        ".gradle/caches/modules-2/files-2.1/com.h2database/h2",
    ]
    .iter()
    .flat_map(|p| jars(&home.join(p)))
    .filter(|j| !j.to_string_lossy().ends_with("sources.jar"))
    .max_by_key(|j| j.file_name().map(std::ffi::OsStr::to_os_string))
    .unwrap();
    let jdk = mod_toolchains::detect(&mod_toolchains::Probe::from_env())
        .into_iter()
        .find(|j| !j.jre_only && j.major >= 11)
        .unwrap();
    let done = std::process::Command::new(jdk.home.join("bin/java"))
        .arg("-cp")
        .arg(jar)
        .args(["org.h2.tools.Shell", "-url", url, "-user", "sa"])
        .args(["-password", password, "-sql", "select 1"])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

fn project(dir: &Path, url: &str) {
    let res = dir.join("src/main/resources");
    std::fs::create_dir_all(&res).unwrap();
    std::fs::write(dir.join("pom.xml"), "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>shop</artifactId><version>1</version></project>").unwrap();
    std::fs::write(
        res.join("application.properties"),
        format!("spring.datasource.url={url}\nspring.datasource.username=sa\nspring.datasource.password=${{DB_PASSWORD}}\n"),
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn from_the_settings_of_a_service_to_its_rows() {
    if !ready() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap().join("shop");
    project(
        &root,
        &format!("jdbc:h2:file:{}", root.join("data/shop").display()),
    );
    h2_file(
        &format!("jdbc:h2:file:{}", root.join("data/shop").display()),
        "s3cret",
    );
    let k = start(t.path()).await;

    // Found in the file, but nobody says there what the password is.
    let l = call(&k, "db.list", json!({ "roots": [root] })).await;
    let c = &l["connections"][0];
    assert_eq!(
        (c["from"].as_str(), c["name"].as_str(), c["engine"].as_str()),
        (Some("file"), Some("shop"), Some("h2"))
    );
    assert_eq!(c["missing"], json!(["DB_PASSWORD"]));
    assert_eq!(
        (&c["writes"], &c["local"], &l["helper"]),
        (&json!(false), &json!(true), &Value::Null)
    );
    let from_file = c["id"].as_str().unwrap().to_owned();
    let e = ask(&k, "db.open", json!({ "id": from_file }))
        .await
        .unwrap_err();
    assert!(e.contains("not trusted"), "{e}");
    trust(&k, &root);
    let e = ask(&k, "db.open", json!({ "id": from_file }))
        .await
        .unwrap_err();
    assert!(e.contains("DB_PASSWORD"), "{e}");

    // The run setting has it, in the keychain.
    call(
        &k,
        "run.profile.save",
        json!({ "ws": "w", "profile": {
            "name": "shop", "root": root, "kind": "main", "main": "a.B",
            "secret_env": { "DB_PASSWORD": "run/w/shop/db_password" },
        }}),
    )
    .await;
    call(
        &k,
        "run.secret.set",
        json!({ "key": "run/w/shop/db_password", "value": "s3cret" }),
    )
    .await;
    let l = call(&k, "db.list", json!({ "roots": [root] })).await;
    assert_eq!(l["connections"].as_array().unwrap().len(), 1, "{l}");
    let c = &l["connections"][0];
    assert_eq!(
        (c["from"].as_str(), c["of"].as_str(), &c["password"]),
        (Some("run"), Some("shop"), &json!(true))
    );
    assert_eq!(c["missing"], json!([]));
    assert!(!l.to_string().contains("s3cret"));
    let id = c["id"].as_str().unwrap().to_owned();

    let o = call(&k, "db.open", json!({ "id": id })).await;
    assert_eq!(o["product"], "H2");

    // Read only until it is allowed.
    let make = json!({ "id": id, "statements": [
        "create table kinds (name varchar(20) primary key)",
        "create table items (id bigint primary key, name varchar(100) not null, kind varchar(20) references kinds(name), data clob)",
        "insert into kinds values ('toy')",
        "insert into items select x, 'item ' || x, 'toy', repeat('x', 5000) from system_range(1, 1200)",
    ]});
    let e = ask(&k, "db.write", make.clone()).await.unwrap_err();
    assert!(e.contains("read only"), "{e}");
    call(
        &k,
        "db.save",
        json!({ "connection": { "id": id, "name": "shop", "writes": true } }),
    )
    .await;
    call(&k, "db.write", make).await;

    let t1 = call(&k, "db.tables", json!({ "id": id, "schema": "PUBLIC" })).await;
    let names: Vec<_> = t1["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ITEMS", "KINDS"]);
    let d = call(
        &k,
        "db.table",
        json!({ "id": id, "schema": "PUBLIC", "table": "ITEMS" }),
    )
    .await;
    assert_eq!(d["key"], json!(["ID"]));
    assert_eq!(
        (
            d["refers"][0]["table"].as_str(),
            d["columns"].as_array().unwrap().len()
        ),
        (Some("KINDS"), 4)
    );
    assert!(
        d["create"].as_str().unwrap().contains("primary key (ID)"),
        "{d}"
    );

    // In pages, long text cut.
    let q = json!({ "id": id, "query": "q1", "sql": "select id, data from items where kind = :k order by id", "values": { "k": "toy" }, "limit": 500 });
    let a = call(&k, "db.query", q).await;
    assert_eq!(
        (a["rows"].as_array().unwrap().len(), &a["more"]),
        (500, &json!(true))
    );
    assert_eq!(
        (&a["rows"][0][0], &a["rows"][0][1]["length"]),
        (&json!("1"), &json!(5000))
    );
    let more = |n| json!({ "id": id, "query": "q1", "limit": n });
    let whole = call(&k, "db.query", json!({ "id": id, "query": "p", "sql": "select data from items where id = 7", "peek": true })).await;
    assert_eq!(whole["value"].as_str().unwrap().len(), 5000);
    assert_eq!(call(&k, "db.more", more(500)).await["rows"][0][0], "501");
    let last = call(&k, "db.more", more(500)).await;
    assert_eq!(
        (last["rows"].as_array().unwrap().len(), &last["more"]),
        (200, &json!(false))
    );
    assert!(
        ask(&k, "db.more", more(1))
            .await
            .unwrap_err()
            .contains("run the query again")
    );

    // A query cannot change anything, and a change is all or nothing.
    for bad in [
        "delete from items",
        "commit; delete from items",
        "drop table items",
    ] {
        assert!(
            ask(
                &k,
                "db.query",
                json!({ "id": id, "query": "b", "sql": bad })
            )
            .await
            .is_err(),
            "{bad}"
        );
    }
    let w = |s: Value| json!({ "id": id, "statements": s, "rows": 1 });
    let e = ask(
        &k,
        "db.write",
        w(json!([
            "update items set name = 'a' where id = 1",
            "update items set name = 'b' where id < 9"
        ])),
    )
    .await
    .unwrap_err();
    assert!(e.contains("would change 8 rows"), "{e}");
    assert!(
        ask(&k, "db.write", w(json!(["delete from items"])))
            .await
            .unwrap_err()
            .contains("every row")
    );
    let r = call(
        &k,
        "db.write",
        w(json!([
            "update items set name = 'secret name' where id = 1"
        ])),
    )
    .await;
    assert_eq!(r["changed"], json!([1]));
    let one = call(&k, "db.query", json!({ "id": id, "query": "c", "sql": "select name from items where id in (1, 2) order by id" })).await;
    assert_eq!(one["rows"], json!([["secret name"], ["item 2"]]));

    // In the ledger that it was, not what.
    k.shutdown().await.unwrap();
    let text = everything(&t.path().join("home"), "db.written");
    let written: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["type"] == "db.written")
        .collect();
    assert_eq!(written.len(), 2);
    let last = &written[1]["data"];
    assert_eq!(
        (&last["rows"], &last["statements"]["update"]),
        (&json!(1), &json!(1))
    );
    assert!(!text.contains("secret name") && !text.contains("s3cret"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sqlite_file_beside_its_service() {
    use core_state::rusqlite::Connection;
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let driver = [
        ".m2/repository/org/xerial/sqlite-jdbc",
        ".gradle/caches/modules-2/files-2.1/org.xerial/sqlite-jdbc",
    ]
    .iter()
    .any(|p| home.join(p).is_dir());
    if !ready() || !driver {
        eprintln!("skipped: needs a downloaded SQLite driver");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap().join("shop");
    project(&root, "jdbc:sqlite:shop.db");
    std::fs::write(
        root.join("src/main/resources/application.properties"),
        "spring.datasource.url=jdbc:sqlite:shop.db?busy_timeout=15000&journal_mode=WAL&open_mode=6\n",
    )
    .unwrap();
    let k = start(t.path()).await;
    trust(&k, &root);
    let l = call(&k, "db.list", json!({ "roots": [root] })).await;
    let id = l["connections"][0]["id"].as_str().unwrap().to_owned();

    // Nothing is made where there was nothing.
    let e = ask(&k, "db.open", json!({ "id": id })).await.unwrap_err();
    assert!(e.contains("no database file"), "{e}");
    let file = root.join("shop.db");
    assert!(!file.exists());

    for wal in [false, true] {
        let _ = std::fs::remove_file(&file);
        let service = Connection::open(&file).unwrap();
        if wal {
            service
                .query_row("pragma journal_mode = wal", [], |_| Ok(()))
                .unwrap();
        }
        service
            .execute_batch(
                "create table kinds (id text primary key);
                 insert into kinds values ('toy');
                 create table items (id integer primary key, name text not null, kind text references kinds(id), data blob);
                 with recursive n(i) as (select 1 union all select i + 1 from n where i < 1200)
                 insert into items select i, 'item ' || i, 'toy', x'0102' from n;",
            )
            .unwrap();
        call(&k, "db.open", json!({ "id": id })).await;
        let all = call(&k, "db.tables", json!({ "id": id })).await;
        assert_eq!(all["tables"].as_array().unwrap().len(), 2, "{all}");
        let d = call(
            &k,
            "db.table",
            json!({ "id": id, "schema": "", "table": "items" }),
        )
        .await;
        assert_eq!(d["key"], json!(["id"]), "{d}");
        assert_eq!(d["refers"][0]["table"], "kinds", "{d}");

        // Between two pages the service can write.
        let r = call(&k, "db.query", json!({ "id": id, "query": "q", "sql": "select * from items order by id", "limit": 500 })).await;
        assert_eq!(
            (r["rows"][0].clone(), &r["more"]),
            (json!(["1", "item 1", "toy", "0x0102"]), &json!(true))
        );
        service
            .execute("update items set name = 'new' where id = 501", [])
            .unwrap();
        let r = call(
            &k,
            "db.more",
            json!({ "id": id, "query": "q", "limit": 500 }),
        )
        .await;
        assert_eq!(r["rows"][0][1], "new");
        let r = call(
            &k,
            "db.more",
            json!({ "id": id, "query": "q", "limit": 500 }),
        )
        .await;
        assert_eq!(
            (r["rows"].as_array().unwrap().len(), &r["more"]),
            (200, &json!(false))
        );

        let copy = root.join("copy.db");
        for bad in [
            "delete from items".to_owned(),
            format!("vacuum into '{}'", copy.display()),
            "with x as (select 1) delete from items".to_owned(),
        ] {
            assert!(
                ask(
                    &k,
                    "db.query",
                    json!({ "id": id, "query": "b", "sql": bad })
                )
                .await
                .is_err(),
                "{bad}"
            );
        }
        assert!(!copy.exists());

        call(
            &k,
            "db.save",
            json!({ "connection": { "id": id, "name": "shop", "writes": true } }),
        )
        .await;
        let write = |s: &str| json!({ "id": id, "statements": [s], "rows": 1 });
        // A row that others belong to stays.
        assert!(
            ask(&k, "db.write", write("delete from kinds where id = 'toy'"))
                .await
                .is_err()
        );
        call(
            &k,
            "db.write",
            write("update items set name = 'mine' where id = 1"),
        )
        .await;
        let name: String = service
            .query_row("select name from items where id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "mine");
        // The file stays in the mode the service gave it.
        let mode: String = service
            .query_row("pragma journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, if wal { "wal" } else { "delete" });
        call(&k, "db.close", json!({ "id": id })).await;
        drop(service);
    }
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_opened_says_why() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap().join("shop");
    project(&root, "jdbc:h2:mem:shop");
    std::fs::write(
        root.join("src/main/resources/application-prod.properties"),
        "spring.datasource.url=jdbc:postgresql://db.example.org/shop\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main/resources/application.properties"),
        "spring.datasource.url=jdbc:h2:mem:shop\n",
    )
    .unwrap();
    let k = start(t.path()).await;
    trust(&k, &root);
    let l = call(&k, "db.list", json!({ "roots": [root] })).await;
    let c = l["connections"].as_array().unwrap();
    assert_eq!(
        (&c[0]["in_memory"], &c[0]["production"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(
        (&c[1]["profile"], &c[1]["production"], &c[1]["local"]),
        (&json!("prod"), &json!(true), &json!(false))
    );
    // Production is not written to without its name, before anything is opened.
    let id = c[1]["id"].as_str().unwrap();
    call(
        &k,
        "db.save",
        json!({ "connection": { "id": id, "name": "shop prod", "writes": true } }),
    )
    .await;
    let w = |c: Value| json!({ "id": id, "statements": ["update a set b = 1 where c = 2"], "confirm": c });
    for c in [json!(true), json!("shop"), Value::Null] {
        assert!(
            ask(&k, "db.write", w(c))
                .await
                .unwrap_err()
                .contains("is production")
        );
    }
    // The setting of the organisation is above all.
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("db.remote_writes", json!(false))
        .unwrap();
    assert!(
        ask(&k, "db.write", w(json!("shop prod")))
            .await
            .unwrap_err()
            .contains("turned off")
    );
    // The address changed: the leave is gone with it.
    std::fs::write(
        root.join("src/main/resources/application-prod.properties"),
        "spring.datasource.url=jdbc:postgresql://other.example.org/shop\n",
    )
    .unwrap();
    let l = call(&k, "db.list", json!({ "roots": [root] })).await;
    assert_eq!(l["connections"][1]["writes"], json!(false));

    let own = json!({ "id": "own|a", "name": "a", "url": "jdbc:mysql://h/a?password=x" });
    assert!(
        ask(&k, "db.save", json!({ "connection": own }))
            .await
            .unwrap_err()
            .contains("password")
    );
    if ready() {
        let id = c[0]["id"].as_str().unwrap();
        assert!(
            ask(&k, "db.open", json!({ "id": id }))
                .await
                .unwrap_err()
                .contains("memory of the service")
        );
    }
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn postgresql_holds_by_itself() {
    let Ok(url) = std::env::var("DATABASE_TEST_URL") else {
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let k = start(t.path()).await;
    let id = "own|pg";
    call(&k, "db.save", json!({ "connection": { "id": id, "name": "pg", "url": url, "user": std::env::var("DATABASE_TEST_USER").unwrap_or_default(), "writes": true } })).await;
    call(&k, "db.write", json!({ "id": id, "statements": ["drop table if exists held", "create table held (id int primary key)", "insert into held values (1)"] })).await;
    let q = |s: &str| json!({ "id": id, "query": "q", "sql": s });
    // Past our own check: a function that writes.
    let e = ask(
        &k,
        "db.query",
        q("with x as (delete from held returning 1) select * from x"),
    )
    .await
    .unwrap_err();
    assert!(e.contains("read-only"), "{e}");
    assert_eq!(
        call(&k, "db.query", q("select count(*) from held")).await["rows"],
        json!([["1"]])
    );
    // Stopped from outside while it runs.
    let slow = ask(&k, "db.query", q("select pg_sleep(20)"));
    let stop = async {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        call(&k, "db.stop", json!({ "id": id, "query": "q" })).await
    };
    let (slow, _) = tokio::join!(slow, stop);
    assert!(slow.unwrap_err().contains("stopped"));
    // Narrow rows by the million do not come at once, wide ones not together,
    // and the open result lives beside a look at a table.
    let more = json!({ "id": id, "query": "q", "limit": 500 });
    let many = "select i, repeat('x', 60) from generate_series(1, 1000000) i";
    assert_eq!(call(&k, "db.query", q(many)).await["more"], true);
    call(&k, "db.tables", json!({ "id": id })).await;
    let held = json!({ "id": id, "schema": "public", "table": "held" });
    assert_eq!(call(&k, "db.table", held).await["key"], json!(["id"]));
    for n in 1..4 {
        let r = call(&k, "db.more", more.clone()).await;
        assert_eq!(r["rows"][0][0], json!((n * 500 + 1).to_string()));
    }
    let whole = json!({ "id": id, "query": "p", "sql": "select repeat('y', 9000)", "peek": true });
    let v = call(&k, "db.query", whole).await;
    assert_eq!(v["value"].as_str().map(str::len), Some(9000));
    assert_eq!(call(&k, "db.more", more).await["rows"][0][0], "2001");
    let wide = "select i, repeat('x', 300000) from generate_series(1, 500) i";
    let r = call(&k, "db.query", q(wide)).await;
    assert_eq!(r["rows"].as_array().unwrap().len(), 500);
    // The database throws us out; the next query just connects again.
    call(
        &k,
        "db.write",
        json!({ "id": id, "statements": ["drop table held"] }),
    )
    .await;
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_is_tried_before_it_is_kept() {
    if !ready() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().canonicalize().unwrap();
    let url = format!("jdbc:h2:file:{}/shop", dir.display());
    h2_file(&url, "right");
    let k = start(t.path()).await;
    let with = |id: &str, password: Value| {
        json!({
            "connection": { "id": id, "url": url, "user": "sa" },
            "password": password,
        })
    };
    let v = call(&k, "db.test", with("", json!("right"))).await;
    assert_eq!(v["product"], "H2");
    assert!(v["ms"].is_u64());
    let list = json!({ "roots": [] });
    assert_eq!(
        call(&k, "db.list", list.clone()).await["connections"],
        json!([])
    );
    for wrong in [json!("wrong"), Value::Null] {
        let e = ask(&k, "db.test", with("", wrong)).await.unwrap_err();
        assert!(e.contains("Wrong user name or password"), "{e}");
    }
    // A saved one takes the password of the keychain, unless another is typed.
    let id = "own|new";
    call(
        &k,
        "db.save",
        json!({ "connection": { "id": id, "name": "new", "url": url, "user": "sa" } }),
    )
    .await;
    call(&k, "db.secret.set", json!({ "id": id, "value": "right" })).await;
    call(&k, "db.open", json!({ "id": id })).await;
    call(&k, "db.test", with(id, Value::Null)).await;
    assert!(ask(&k, "db.test", with(id, json!("wrong"))).await.is_err());
    // One that is not saved never does, also when its name is the same.
    assert!(ask(&k, "db.test", with("", Value::Null)).await.is_err());
    // What was open is still open.
    let l = call(&k, "db.list", list).await;
    assert_eq!(l["connections"][0]["open"], true);
    k.shutdown().await.unwrap();
}
