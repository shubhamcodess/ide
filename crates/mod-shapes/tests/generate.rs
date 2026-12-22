#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Types made from JSON, compiled where a compiler is at hand.

use mod_shapes::generate::{Style, read, source};

const JSON: &str = r#"{
  "id": 7,
  "order_no": "A-1",
  "createdAt": "2026-01-31T10:15:30Z",
  "due": "2026-02-01",
  "paid": true,
  "total": 12.5,
  "big": 9999999999,
  "class": "gold",
  "2fa": null,
  "customer": { "name": "x", "address": { "street": "s" } },
  "items": [
    { "sku": "a", "qty": 1, "price": 1 },
    { "sku": null, "qty": 2, "price": 1.5, "note": "n", "address": { "city": "c" } }
  ],
  "categories": [{ "id": 1 }],
  "tags": ["a", "b"],
  "matrix": [[1, 2], [3]],
  "byDay": { "2026-01-01": 1, "2026-01-02": 2 },
  "empty": [],
  "mixed": [1, "a"],
  "list": { "a": 1 }
}"#;

fn make(style: Style) -> String {
    source(&read(JSON).unwrap(), "Order", "com.shop", style).unwrap()
}

#[test]
fn a_record() {
    assert_eq!(
        make(Style::Record),
        r#"package com.shop;

import com.fasterxml.jackson.annotation.JsonProperty;
import java.time.Instant;
import java.time.LocalDate;
import java.util.List;
import java.util.Map;

public record Order(
    long id,
    @JsonProperty("order_no") String orderNo,
    Instant createdAt,
    LocalDate due,
    boolean paid,
    double total,
    long big,
    @JsonProperty("class") String classValue,
    @JsonProperty("2fa") Object value2fa,
    Customer customer,
    List<Item> items,
    List<Category> categories,
    List<String> tags,
    List<List<Integer>> matrix,
    Map<String, Integer> byDay,
    List<Object> empty,
    List<Object> mixed,
    OrderList list
) {

    public record Customer(
        String name,
        Address address
    ) {
    }

    public record Address(
        String street
    ) {
    }

    public record Item(
        String sku,
        int qty,
        double price,
        String note,
        ItemAddress address
    ) {
    }

    public record ItemAddress(
        String city
    ) {
    }

    public record Category(
        long id
    ) {
    }

    public record OrderList(
        int a
    ) {
    }
}
"#
    );
}

#[test]
fn a_kotlin_data_class_says_what_may_be_missing() {
    let k = make(Style::Data);
    for part in [
        "package com.shop\n\nimport com.fasterxml",
        "data class Order(\n    val id: Long,\n    @JsonProperty(\"order_no\") val orderNo: String,\n",
        "    @JsonProperty(\"2fa\") val value2fa: Any? = null,\n",
        "        val sku: String? = null,\n        val qty: Int,\n",
        "        val address: ItemAddress? = null,\n    )\n",
    ] {
        assert!(k.contains(part), "{part}\n---\n{k}");
    }
    assert!(!k.contains("java.util.List"));
}

#[test]
fn lists_names_and_what_cannot_be() {
    let s = |j: &str| source(&read(j).unwrap(), "A", "", Style::Record);
    assert!(
        s(r#"[{"a":1},{"b":true}]"#)
            .unwrap()
            .contains("Integer a,\n    Boolean b")
    );
    assert!(s("[1, 2]").is_err());
    assert!(read("{ 'a': 1 }").unwrap_err().contains("line 1"));
    // The same shape twice is one type; its own name is not taken again.
    let t = s(r#"{"home":{"x":{"v":1}},"work":{"x":{"v":2}},"a":{"q":1}}"#).unwrap();
    assert_eq!(t.matches("record X(").count(), 1, "{t}");
    assert!(t.contains("AA a"), "{t}");
}

/// `javac` reads what is made, with stand-ins for the two libraries.
#[test]
fn it_compiles() {
    let t = tempfile::tempdir().unwrap();
    let w = |p: &str, s: &str| {
        let f = t.path().join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    };
    w(
        "com/fasterxml/jackson/annotation/JsonProperty.java",
        "package com.fasterxml.jackson.annotation; public @interface JsonProperty { String value(); }",
    );
    w(
        "lombok/Data.java",
        "package lombok; public @interface Data {}",
    );
    for (style, pkg) in [
        (Style::Record, "r"),
        (Style::Class, "c"),
        (Style::Lombok, "l"),
    ] {
        let text = source(&read(JSON).unwrap(), "Order", pkg, style).unwrap();
        w(&format!("{pkg}/Order.java"), &text);
        let Ok(o) = std::process::Command::new("javac")
            .args([
                "-d",
                "out",
                "-sourcepath",
                ".",
                &format!("{pkg}/Order.java"),
            ])
            .current_dir(t.path())
            .output()
        else {
            eprintln!("skipped: no javac");
            return;
        };
        assert!(
            o.status.success(),
            "{}\n{text}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}
