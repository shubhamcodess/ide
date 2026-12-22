#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Sample JSON through the real kernel, with types across files and repositories.

use std::path::Path;
use std::sync::Arc;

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

const ORDER: &str = r#"package com.shop.api;

import com.fasterxml.jackson.annotation.*;
import com.shop.model.*;
import java.time.*;
import java.util.*;
import lombok.Data;

@Data
@JsonIgnoreProperties({"audit"})
public class Order extends Base<Long> {
    private static final Logger log = null;
    public static final int MAX = 3;
    @JsonProperty("order_no")
    private String number;
    private int page = 20;
    private String currency = "EUR";
    private BigDecimal total;
    private Status status;
    private List<Item> items;
    private Map<String, Item> byCode;
    private Map<Status, Integer> counts;
    private Address address;
    @JsonUnwrapped
    private Money money;
    private Optional<LocalDate> due;
    private Instant at;
    private byte[] raw;
    private String[] tags;
    private int[][] grid;
    private Order parent;
    private List<Order> children;
    private String audit;
    @JsonIgnore private String secret;
    @JsonProperty(value = "pin", access = JsonProperty.Access.WRITE_ONLY) private String pin;
    private transient int cache;
    private com.other.Unknown thing;

    enum Status { @JsonProperty("new") NEW, DONE }

    record Item(@JsonProperty("item_id") long id, UUID ref, Boolean gift) {}

    interface View { String getName(); boolean isOpen(); List<Item> getItems(); void run(); default int getX() { return 1; } }
}
"#;

const EXPECTED: &str = r#"{
  "id": 0,
  "created": "2026-01-31T10:15:30Z",
  "order_no": "string",
  "page": 20,
  "currency": "EUR",
  "total": 0.0,
  "status": "new",
  "items": [
    {
      "item_id": 0,
      "ref": "3fa85f64-5717-4562-b3fc-2c963f66afa6",
      "gift": false
    }
  ],
  "byCode": {
    "key": {
      "item_id": 0,
      "ref": "3fa85f64-5717-4562-b3fc-2c963f66afa6",
      "gift": false
    }
  },
  "counts": {
    "new": 0
  },
  "address": {
    "street_name": "string",
    "zip": "string"
  },
  "amount": 0,
  "unit": "string",
  "due": "2026-01-31",
  "at": "2026-01-31T10:15:30Z",
  "raw": "",
  "tags": [
    "string"
  ],
  "grid": [
    [
      0
    ]
  ],
  "parent": null,
  "children": [],
  "thing": null
}"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_type_becomes_json_as_jackson_writes_it() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let repo = base.join("shop");
    let src = "src/main/java/com/shop";
    write(&repo, &format!("{src}/api/Order.java"), ORDER);
    write(
        &repo,
        &format!("{src}/model/Base.java"),
        "package com.shop.model;\nimport java.time.Instant;\npublic abstract class Base<ID> {\n  protected ID id;\n  protected Instant created;\n}\n",
    );
    write(
        &repo,
        &format!("{src}/model/Address.java"),
        "package com.shop.model;\n@JsonNaming(PropertyNamingStrategies.SnakeCaseStrategy.class)\npublic record Address(String streetName, String zip) {}\n",
    );
    write(
        &repo,
        &format!("{src}/model/Money.java"),
        "package com.shop.model;\npublic class Money { long amount; String unit; }\n",
    );
    write(
        &repo,
        &format!("{src}/api/OrderController.java"),
        "package com.shop.api;\npublic class OrderController {\n  Order find(String id) { return null; }\n}\n",
    );
    write(
        &repo,
        "src/main/kotlin/com/shop/Kt.kt",
        r#"package com.shop

import com.shop.api.Order
import com.shop.model.Address

@Serializable
data class Page<T>(
    val content: List<T>,
    val size: Int = 10,
    val next: String? = null,
    private val hidden: Int,
    @SerialName("total_count") val total: Long,
    notAProperty: Int,
) : Marker {
    var note = "hi"
    lateinit var address: Address
    @Transient var t = 1
    val pages: Int get() = 3

    companion object {
        const val MAX = 1
    }
}

enum class Level(val n: Int) {
    LOW(1),
    HIGH(2)
}

class Report {
    val page: Page<Address>? = null
    val levels: Map<Level, Array<Int>> = emptyMap()
}

interface Marker

interface Named {
    val name: String
}
"#,
    );
    let mut c = KernelConfig::new(core_settings::Paths::under(base.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_index::IndexModule::bundle(),
        mod_shapes::ShapesModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    let path = format!("{src}/api/Order.java");

    let r = call(&k, "code.sample", json!({ "root": repo, "path": path }))
        .await
        .unwrap();
    assert_eq!(r["json"].as_str().unwrap(), EXPECTED);
    assert_eq!(
        (&r["name"], &r["missing"], &r["cut"]),
        (&json!("Order"), &json!(["Unknown"]), &json!(false))
    );

    // The type around the cursor, in text that is not saved.
    let edited = ORDER.replace("Boolean gift", "Boolean gift, String note");
    let line = edited
        .lines()
        .position(|l| l.contains("record Item"))
        .unwrap();
    let r = call(
        &k,
        "code.sample",
        json!({ "root": repo, "path": path, "text": edited, "line": line, "col": 60 }),
    )
    .await
    .unwrap();
    assert_eq!(r["name"], "Item");
    assert!(r["json"].as_str().unwrap().contains("\"note\": \"string\""));
    // An interface by its getters.
    let line = ORDER
        .lines()
        .position(|l| l.contains("interface View"))
        .unwrap();
    let r = call(
        &k,
        "code.sample",
        json!({ "root": repo, "path": path, "line": line, "col": 6 }),
    )
    .await
    .unwrap();
    let v: Value = serde_json::from_str(r["json"].as_str().unwrap()).unwrap();
    assert_eq!(
        v.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["items", "name", "open"]
    );

    // The type named under the cursor, wherever it is declared.
    let r = call(
        &k,
        "code.sample",
        json!({ "root": repo, "path": format!("{src}/api/OrderController.java"), "line": 2, "col": 4 }),
    )
    .await
    .unwrap();
    assert_eq!(r["name"], "Order");

    // Kotlin, with a type parameter filled in where it is used.
    let kt = "src/main/kotlin/com/shop/Kt.kt";
    let text = std::fs::read_to_string(repo.join(kt)).unwrap();
    let line = text
        .lines()
        .position(|l| l.contains("class Report"))
        .unwrap();
    let r = call(
        &k,
        "code.sample",
        json!({ "root": repo, "path": kt, "line": line + 1, "col": 5 }),
    )
    .await
    .unwrap();
    let v: Value = serde_json::from_str(r["json"].as_str().unwrap()).unwrap();
    let a = json!({ "street_name": "string", "zip": "string" });
    assert_eq!(
        v,
        json!({
            "page": { "content": [a], "size": 10, "next": "string", "total_count": 0,
                      "note": "hi", "address": a, "pages": 0 },
            "levels": { "LOW": [0] }
        }),
        "{r}"
    );

    let e = call(
        &k,
        "code.sample",
        json!({ "root": repo, "path": format!("{src}/api/OrderController.java"), "line": 1, "col": 2 }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("OrderController has no fields"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn entities_that_all_point_at_each_other_end() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let repo = base.join("r");
    // Without a limit this is 14! objects.
    let n = 14;
    for i in 0..n {
        let fields: String = (0..n).map(|j| format!("  List<E{j}> l{j};\n")).collect();
        write(
            &repo,
            &format!("src/a/E{i}.java"),
            &format!("package a;\nimport java.util.List;\npublic class E{i} {{\n{fields}}}\n"),
        );
    }
    let mut c = KernelConfig::new(core_settings::Paths::under(base.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_index::IndexModule::bundle(),
        mod_shapes::ShapesModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    let begun = std::time::Instant::now();
    let r = call(
        &k,
        "code.sample",
        json!({ "root": repo, "path": "src/a/E0.java" }),
    )
    .await
    .unwrap();
    eprintln!(
        "cut after {:?}, {} bytes",
        begun.elapsed(),
        r["json"].as_str().unwrap().len()
    );
    assert_eq!(r["cut"], true);
}
