#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The commands through the kernel over a small application in Java and
//! Kotlin, with configuration metadata in a jar made here.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

async fn kernel(dir: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(dir.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![mod_spring::SpringModule::bundle()];
    Kernel::start(c).await.unwrap()
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    k.handle().plugins().invoke(cmd, p).await.unwrap()
}

const SRC: &str = "src/main/java/com/shop";
const POM: &str = "<project><modelVersion>4.0.0</modelVersion><groupId>com.shop</groupId><artifactId>shop</artifactId><version>1</version><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId><version>3.5.11</version></dependency></dependencies></project>";

const API: &str = r#"package com.shop;

import org.springframework.web.bind.annotation.*;

@RestController
@RequestMapping("/orders")
public class OrderApi {
    private final OrderStore store;
    private final Missing missing;
    private final Mailer mailer;

    public OrderApi(OrderStore store, Missing missing, Mailer mailer) {
        this.store = store;
        this.missing = missing;
        this.mailer = mailer;
    }

    @GetMapping("/{id}")
    public Order get(@PathVariable Long id, @PathVariable String nope) {
        store.
        return null;
    }

    @Value("${shop.limit}") private int limit;
    @Value("${shop.none}") private int none;
}
"#;

fn shop(root: &Path) {
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(root, "pom.xml", POM);
    write(
        root,
        &format!("{SRC}/App.java"),
        "package com.shop;\n@SpringBootApplication\npublic class App { }\n",
    );
    write(root, &format!("{SRC}/OrderApi.java"), API);
    write(
        root,
        &format!("{SRC}/Order.java"),
        "package com.shop;\n@Entity\npublic class Order { @Id private Long id; private String name; private Customer customer; }\nclass Customer { private String city; }\n",
    );
    write(
        root,
        &format!("{SRC}/Missing.java"),
        "package com.shop;\npublic interface Missing { }\n",
    );
    write(
        root,
        &format!("{SRC}/Mailer.java"),
        "package com.shop;\npublic interface Mailer { }\n@Component\nclass Smtp implements Mailer { }\n@Component\nclass Fake implements Mailer { }\n",
    );
    write(
        root,
        "src/main/kotlin/com/shop/OrderStore.kt",
        "package com.shop\n\ninterface OrderStore : JpaRepository<Order, Long> {\n    fun findByCustomerCity(city: String): List<Order>\n    fun findByColour(c: String): List<Order>\n}\n\n@Service\nclass Jobs(private val store: OrderStore) {\n    @Scheduled(cron = \"0 0 * * *\")\n    fun run() { inner() }\n    @Async\n    open fun inner() { }\n}\n\n@Service\nclass A(private val b: B)\n@Service\nclass B(private val a: A)\n",
    );
    write(
        root,
        "src/main/java/com/shop/ShopProperties.java",
        "package com.shop;\n@ConfigurationProperties(prefix = \"shop\")\npublic class ShopProperties {\n    /** Most orders at once. */\n    private int limit;\n    private Mode mode;\n    enum Mode { FAST_ONE, SLOW }\n}\n",
    );
    write(
        root,
        "src/main/java/com/other/Far.java",
        "package com.other;\n@Component\npublic class Far { }\n",
    );
    write(
        root,
        "src/main/resources/application.yml",
        "server:\n  servlet:\n    context-path: /api\n  port: 80x\nspring:\n  datasorce:\n    url: jdbc\nshop:\n  limit: 5\n  mode: fast\n",
    );
    write(
        root,
        "src/main/resources/application-dev.properties",
        "shop.limit=7\nshop.db-password=abc\nold.key=1\n",
    );
}

/// The metadata of a library, where the build says its classpath is.
fn library(home: &Path, root: &Path) -> PathBuf {
    let jar = home.join("spring-boot-3.5.11.jar");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    let o: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    z.start_file("META-INF/spring-configuration-metadata.json", o)
        .unwrap();
    z.write_all(
        json!({ "properties": [
            { "name": "server.port", "type": "java.lang.Integer", "description": "Server HTTP port.", "defaultValue": 8080 },
            { "name": "server.servlet.context-path", "type": "java.lang.String" },
            { "name": "spring.datasource.url", "type": "java.lang.String" },
            { "name": "spring.jpa.show-sql", "type": "java.lang.Boolean", "defaultValue": false },
            { "name": "old.key", "type": "java.lang.String", "deprecation": { "replacement": "new.key" } }
        ] })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    z.finish().unwrap();
    let set = mod_build::SetClasspath {
        compile: vec![jar.clone()],
        runtime: vec![],
    };
    let cp = mod_build::Classpath {
        tool: mod_build::Tool::Maven,
        fingerprint: mod_build::read(root).unwrap().unwrap().fingerprint,
        java_home: None,
        resolved_at_ms: 0,
        elapsed_ms: 0,
        modules: BTreeMap::from([(
            "shop".to_owned(),
            BTreeMap::from([("main".to_owned(), set)]),
        )]),
    };
    let cache = core_settings::Paths::under(home.join("home")).cache;
    let file = mod_build::classpath_file(&cache, root);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    mod_build::classpath::save(&file, &cp).unwrap();
    jar
}

fn messages(v: &Value) -> Vec<String> {
    v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["message"].as_str().unwrap().to_owned())
        .collect()
}

fn labels(v: &Value) -> Vec<String> {
    v["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["label"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_application_is_read_checked_and_completed() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().canonicalize().unwrap();
    let root = dir.join("shop");
    shop(&root);
    library(&dir, &root);
    let k = kernel(&dir).await;
    let f = |path: &str| json!({ "root": root, "path": path });

    let m = call(&k, "spring.model", json!({ "root": root })).await;
    let p = &m["projects"][0];
    assert_eq!(p["boot"], "3.5.11");
    assert_eq!(p["profiles"], json!(["dev"]));
    let get = &p["endpoints"][0];
    assert_eq!(
        (get["method"].as_str(), get["path"].as_str()),
        (Some("GET"), Some("/api/orders/{id}"))
    );
    assert!(
        p["beans"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["name"] == "orderStore" && b["uses"] == 2)
    );

    let api = format!("{SRC}/OrderApi.java");
    let found = messages(&call(&k, "spring.check", f(&api)).await);
    println!("{found:#?}");
    assert!(
        found
            .iter()
            .any(|m| m.contains("No bean of type `Missing`"))
    );
    assert!(found.iter().any(|m| m.starts_with("2 beans fit `Mailer`")));
    assert!(found.iter().any(|m| m.contains("has no `{nope}`")));
    assert!(found.iter().any(|m| m.contains("`shop.none`")));
    assert_eq!(found.len(), 4);
    let found = messages(
        &call(
            &k,
            "spring.check",
            f("src/main/kotlin/com/shop/OrderStore.kt"),
        )
        .await,
    );
    println!("{found:#?}");
    assert!(found.iter().any(|m| m.contains("`Order` has no `colour`")));
    assert!(found.iter().any(|m| m.contains("6 parts")));
    assert!(found.iter().any(|m| m.contains("@Async does nothing here")));
    assert_eq!(
        found
            .iter()
            .filter(|m| m.contains("need each other"))
            .count(),
        2
    );
    assert_eq!(found.len(), 5);
    let found = messages(&call(&k, "spring.check", f("src/main/java/com/other/Far.java")).await);
    assert!(found[0].starts_with("Not found when the application starts"));
    let found = messages(&call(&k, "spring.check", f(&format!("{SRC}/ShopProperties.java"))).await);
    assert!(found[0].starts_with("Not registered"));

    let v = call(&k, "spring.values", json!({ "root": root })).await;
    let yml_values = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "src/main/resources/application.yml")
        .unwrap();
    let mut limit = yml_values["entries"].as_array().unwrap().iter();
    let limit = limit.find(|e| e["key"] == "shop.limit").unwrap();
    assert_eq!((&limit["value"], &limit["line"]), (&json!("5"), &json!(8)));
    // A password is said to be there, and nothing more.
    assert!(!v.to_string().contains("abc"), "{v}");
    assert!(v.to_string().contains("shop.db-password"), "{v}");

    let v = call(&k, "spring.check", f("src/main/resources/application.yml")).await;
    let found = messages(&v);
    println!("{found:#?}");
    assert!(found[0].contains("`server.port` takes a whole number"));
    assert!(found[1].contains("Is it `spring.datasource.url`?"));
    assert!(found[2].contains("takes one of: fast-one, slow"));
    assert_eq!(found.len(), 3);
    let v = call(
        &k,
        "spring.check",
        f("src/main/resources/application-dev.properties"),
    )
    .await;
    assert_eq!(v["problems"][1]["fix"]["insert"], "new.key", "{v}");

    // Unsaved text, a section that is there already and one that is not.
    let yml = "src/main/resources/application.yml";
    let text = "spring:\n  datasource:\n    url: x\n  show\n";
    let ask = |path: &str, text: &str, at: usize| json!({ "root": root, "path": path, "text": text, "at": at });
    let v = call(&k, "spring.complete", ask(yml, text, text.len() - 1)).await;
    assert_eq!(v["choices"][0]["label"], "spring.jpa.show-sql");
    assert_eq!(v["choices"][0]["insert"], "jpa:\n    show-sql: |");
    let text = "spring:\n  datasource:\n    url: x\nshow";
    let v = call(&k, "spring.complete", ask(yml, text, text.len())).await;
    assert_eq!(v["choices"][0]["insert"], "spring.jpa.show-sql: |");
    let text = "shop:\n  mode: ";
    let v = call(&k, "spring.complete", ask(yml, text, text.len())).await;
    assert_eq!(labels(&v), ["fast-one", "slow"]);
    let at = text.find("mode").unwrap() + 1;
    let v = call(&k, "spring.target", ask(yml, text, at)).await;
    assert_eq!(
        v["places"][0]["path"],
        "src/main/java/com/shop/ShopProperties.java"
    );

    // In code: a key, what it means, a query, and a bean that is not there yet.
    let text = API.replace("${shop.none}", "${shop.li");
    let at = text.rfind("${shop.li").unwrap() + 9;
    let v = call(&k, "spring.complete", ask(&api, &text, at)).await;
    assert_eq!(v["choices"][0]["insert"], "shop.limit}|");
    let at = API.find("shop.limit").unwrap() + 2;
    let about = call(&k, "spring.about", ask(&api, API, at)).await;
    let about = about["markdown"].as_str().unwrap();
    assert!(
        about.contains("Most orders at once") && about.contains("`7` · dev"),
        "{about}"
    );
    let kt = "src/main/kotlin/com/shop/OrderStore.kt";
    let text = "package com.shop\ninterface OrderStore : JpaRepository<Order, Long> {\n    fun findByNa\n}\n";
    let v = call(
        &k,
        "spring.complete",
        ask(kt, text, text.find("Na").unwrap() + 2),
    )
    .await;
    assert_eq!(labels(&v), ["findByName"]);
    let text = API.replace("store.\n", "job\n");
    let v = call(
        &k,
        "spring.complete",
        ask(&api, &text, text.find("job\n").unwrap() + 3),
    )
    .await;
    assert_eq!(labels(&v), ["jobs"]);
    let mut done = text.clone();
    for e in v["choices"][0]["edits"].as_array().unwrap().iter().rev() {
        let n = |k: &str| usize::try_from(e[k].as_u64().unwrap()).unwrap();
        done.replace_range(n("from")..n("to"), e["insert"].as_str().unwrap());
    }
    assert!(done.contains("private final Jobs jobs;"));
    assert!(done.contains("Mailer mailer, Jobs jobs) {"), "{done}");
    assert!(
        done.contains("this.mailer = mailer;\n        this.jobs = jobs;\n    }"),
        "{done}"
    );

    let v = call(&k, "spring.marks", f(&api)).await;
    let kinds: Vec<&str> = v["marks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["bean", "inject", "inject", "endpoint"]);

    // A secret is never shown.
    let v = call(
        &k,
        "spring.about",
        json!({ "root": root, "path": "src/main/resources/application-dev.properties", "at": 15 }),
    )
    .await;
    assert!(!v.to_string().contains("abc"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_followed_into_another_repository() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().canonicalize().unwrap();
    let (shop_dir, web) = (dir.join("shop"), dir.join("web"));
    shop(&shop_dir);
    write(
        &web,
        "pom.xml",
        &POM.replace("<artifactId>shop<", "<artifactId>web<"),
    );
    write(
        &web,
        "src/main/java/com/web/Client.java",
        "package com.web;\n@FeignClient(name = \"shop\", path = \"/api\")\ninterface Client {\n    @GetMapping(\"/orders/{orderId}\") Order get(@PathVariable Long orderId);\n}\nclass Other { void a() { web.get().uri(\"http://shop/api/orders/{id}\").retrieve(); web.delete().uri(\"/orders/{id}\").retrieve(); } }\n",
    );
    let plain = dir.join("plain");
    write(
        &plain,
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>a</groupId><artifactId>b</artifactId><version>1</version></project>",
    );
    write(&plain, "src/main/java/A.java", "class A { }");
    let k = kernel(&dir).await;
    let v = call(
        &k,
        "spring.across",
        json!({ "roots": [shop_dir, web, plain],
        "endpoint": { "method": "GET", "path": "/api/orders/{id}", "kind": "server" } }),
    )
    .await;
    let found: Vec<&str> = v["places"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["detail"].as_str().unwrap())
        .collect();
    assert_eq!(found, ["Client.get", "Other.a"]);
    let v = call(
        &k,
        "spring.across",
        json!({ "roots": [shop_dir, web],
        "endpoint": { "method": "GET", "path": "/orders/{orderId}", "kind": "client" } }),
    )
    .await;
    assert_eq!(v["places"][0]["detail"], "OrderApi.get");
    // Without Spring nothing is said.
    let v = call(
        &k,
        "spring.marks",
        json!({ "root": plain, "path": "src/main/java/A.java" }),
    )
    .await;
    assert_eq!(v["spring"], false);
}
