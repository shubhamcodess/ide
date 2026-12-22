#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Moves, renames and copies planned on small projects.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use mod_moves::plan::{File, Plan, apply, package_in, plan, uses};

const SRC: &str = "/w/src/main/java/com/corp";

fn at(rel: &str) -> PathBuf {
    if rel.starts_with('/') {
        rel.into()
    } else {
        Path::new(SRC).join(rel)
    }
}
fn files(list: &[(&str, &str)]) -> Vec<File> {
    list.iter()
        .map(|(p, t)| File {
            path: at(p),
            text: (*t).to_owned(),
        })
        .collect()
}
fn run(f: &[File], moves: &[(&str, &str)], copy: bool) -> Plan {
    let mut moved = BTreeMap::new();
    let mut dirs = Vec::new();
    for (a, b) in moves {
        let (a, b) = (at(a), at(b));
        for x in f {
            if x.path == a {
                moved.insert(a.clone(), b.clone());
            } else if let Ok(rest) = x.path.strip_prefix(&a) {
                moved.insert(x.path.clone(), b.join(rest));
                if !dirs.contains(&(a.clone(), b.clone())) {
                    dirs.push((a.clone(), b.clone()));
                }
            }
        }
    }
    plan(f, &moved, &dirs, copy)
}
/// A file's text after the plan.
fn after(f: &[File], p: &Plan, rel: &str) -> String {
    let path = at(rel);
    let text = &f.iter().find(|x| x.path == path).unwrap().text;
    p.edits.get(&path).map_or(text.clone(), |e| apply(text, e))
}

#[test]
fn a_class_moves_with_everyone_who_uses_it() {
    let f = files(&[
        (
            "dto/Order.java",
            "package com.corp.dto;\n\nimport com.corp.model.Price;\n\npublic class Order {\n    Line line;\n    Price price;\n}\n",
        ),
        (
            "dto/Line.java",
            "package com.corp.dto;\n\npublic class Line {\n    Order order;\n}\n",
        ),
        (
            "model/Price.java",
            "package com.corp.model;\n\npublic record Price(long cents) {\n}\n",
        ),
        (
            "app/App.java",
            "package com.corp.app;\n\nimport static com.corp.dto.Order.of;\nimport com.corp.dto.Order;\nimport java.util.List;\n\nclass App {\n    List<Order> all; // see com.corp.dto.Order#line\n}\n",
        ),
        (
            "app/Stars.java",
            "package com.corp.app;\n\nimport com.corp.dto.*;\n\nclass Stars {\n    Order order;\n    Line line;\n}\n",
        ),
        (
            "app/Other.java",
            "package com.corp.app;\n\nimport com.other.Order;\n\nclass Other {\n    Order order;\n}\n",
        ),
        (
            "/w/src/main/resources/app.yml",
            "type: com.corp.dto.Order\nother: com.corp.dto.OrderLine\npackage: com.corp.dto\n",
        ),
    ]);
    let p = run(&f, &[("dto/Order.java", "model/Order.java")], false);
    assert_eq!(
        after(&f, &p, "dto/Order.java"),
        "package com.corp.model;\n\nimport com.corp.dto.Line;\n\npublic class Order {\n    Line line;\n    Price price;\n}\n"
    );
    assert_eq!(
        after(&f, &p, "dto/Line.java"),
        "package com.corp.dto;\n\nimport com.corp.model.Order;\n\npublic class Line {\n    Order order;\n}\n"
    );
    assert_eq!(
        after(&f, &p, "app/App.java"),
        "package com.corp.app;\n\nimport static com.corp.model.Order.of;\nimport com.corp.model.Order;\nimport java.util.List;\n\nclass App {\n    List<Order> all; // see com.corp.model.Order#line\n}\n"
    );
    assert_eq!(
        after(&f, &p, "app/Stars.java"),
        "package com.corp.app;\n\nimport com.corp.dto.*;\nimport com.corp.model.Order;\n\nclass Stars {\n    Order order;\n    Line line;\n}\n"
    );
    assert!(!p.edits.contains_key(&at("app/Other.java")));
    assert!(!p.edits.contains_key(&at("model/Price.java")));
    assert_eq!(
        after(&f, &p, "/w/src/main/resources/app.yml"),
        "type: com.corp.model.Order\nother: com.corp.dto.OrderLine\npackage: com.corp.dto\n"
    );
    assert!(p.notes.is_empty(), "{:?}", p.notes);
}

#[test]
fn a_package_folder_gets_another_name() {
    let f = files(&[
        (
            "dto/Order.java",
            "package com.corp.dto;\n\nimport com.corp.dto.v1.Line;\n\npublic class Order {\n    Line line;\n    Status status;\n}\n",
        ),
        (
            "dto/Status.java",
            "package com.corp.dto;\n\npublic enum Status {\n}\n",
        ),
        (
            "dto/v1/Line.java",
            "package com.corp.dto.v1;\n\npublic class Line {\n}\n",
        ),
        (
            "dto/package-info.java",
            "/** Data of {@link com.corp.dto.Order}. */\npackage com.corp.dto;\n",
        ),
        (
            "App.java",
            "package com.corp;\n\nimport com.corp.dto.*;\nimport com.corp.dto.v1.*;\n\n@ComponentScan(\"com.corp.dto\")\nclass App {\n    Order o;\n    com.corp.dto.v1.Line l;\n}\n",
        ),
        (
            "/w/src/main/resources/a.properties",
            "logging.level.com.corp.dto=DEBUG\nscan=com.corp.dto.v1,com.corp.dtos\npoint=com.corp.dto..*\n",
        ),
        (
            "/w/pom.xml",
            "<groupId>com.corp.dto</groupId>\n<mainClass>com.corp.dto.Order</mainClass>\n",
        ),
    ]);
    let p = run(&f, &[("dto", "api")], false);
    assert_eq!(
        after(&f, &p, "dto/Order.java"),
        "package com.corp.api;\n\nimport com.corp.api.v1.Line;\n\npublic class Order {\n    Line line;\n    Status status;\n}\n"
    );
    assert_eq!(
        after(&f, &p, "dto/package-info.java"),
        "/** Data of {@link com.corp.api.Order}. */\npackage com.corp.api;\n"
    );
    assert_eq!(
        after(&f, &p, "App.java"),
        "package com.corp;\n\nimport com.corp.api.*;\nimport com.corp.api.v1.*;\n\n@ComponentScan(\"com.corp.api\")\nclass App {\n    Order o;\n    com.corp.api.v1.Line l;\n}\n"
    );
    assert_eq!(
        after(&f, &p, "/w/src/main/resources/a.properties"),
        "logging.level.com.corp.api=DEBUG\nscan=com.corp.api.v1,com.corp.dtos\npoint=com.corp.api..*\n"
    );
    assert_eq!(
        after(&f, &p, "/w/pom.xml"),
        "<groupId>com.corp.dto</groupId>\n<mainClass>com.corp.api.Order</mainClass>\n"
    );
}

#[test]
fn a_package_that_partly_stays_keeps_its_name_elsewhere() {
    let test = "/w/src/test/java/com/corp/dto/OrderTest.java";
    let f = files(&[
        (
            "dto/Order.java",
            "package com.corp.dto;\n\npublic class Order {\n}\n",
        ),
        (
            test,
            "package com.corp.dto;\n\nclass OrderTest {\n    Order order;\n}\n",
        ),
        (
            "App.java",
            "package com.corp;\n\nclass App {\n    String scan = \"com.corp.dto\";\n}\n",
        ),
    ]);
    let p = run(&f, &[("dto", "api")], false);
    assert_eq!(
        after(&f, &p, test),
        "package com.corp.dto;\n\nimport com.corp.api.Order;\n\nclass OrderTest {\n    Order order;\n}\n"
    );
    assert!(!p.edits.contains_key(&at("App.java")));
    // With its tests it moves as a whole.
    let p = run(
        &f,
        &[
            ("dto", "api"),
            (
                "/w/src/test/java/com/corp/dto",
                "/w/src/test/java/com/corp/api",
            ),
        ],
        false,
    );
    assert_eq!(
        after(&f, &p, test),
        "package com.corp.api;\n\nclass OrderTest {\n    Order order;\n}\n"
    );
    assert!(after(&f, &p, "App.java").contains("\"com.corp.api\""));
}

#[test]
fn kotlin_functions_aliases_and_a_left_out_prefix() {
    let k = "/w/src/main/kotlin";
    let (order, ext, app, same) = (
        format!("{k}/dto/Order.kt"),
        format!("{k}/dto/Sums.kt"),
        format!("{k}/app/App.kt"),
        format!("{k}/dto/Same.kt"),
    );
    let f = files(&[
        (
            &order,
            "package com.corp.dto\n\ndata class Order(val sum: Long)\n",
        ),
        (
            &ext,
            "package com.corp.dto\n\nfun Order.total() = sum\nfun empty() = Order(0)\n",
        ),
        (
            &app,
            "package com.corp.app\n\nimport com.corp.dto.Order as O\nimport com.corp.dto.empty\n\nfun main() {\n    val o: O = empty()\n    println(\"${com.corp.dto.empty()}\")\n}\n",
        ),
        (&same, "package com.corp.dto\n\nval t = Order(1).total()\n"),
    ]);
    let (o2, e2) = (format!("{k}/model/Order.kt"), format!("{k}/model/Sums.kt"));
    let p = run(&f, &[(&order, &o2), (&ext, &e2)], false);
    assert!(after(&f, &p, &order).starts_with("package com.corp.model\n"));
    assert_eq!(
        after(&f, &p, &app),
        "package com.corp.app\n\nimport com.corp.model.Order as O\nimport com.corp.model.empty\n\nfun main() {\n    val o: O = empty()\n    println(\"${com.corp.model.empty()}\")\n}\n"
    );
    assert_eq!(
        after(&f, &p, &same),
        "package com.corp.dto\n\nimport com.corp.model.Order\nimport com.corp.model.total\n\nval t = Order(1).total()\n"
    );
}

#[test]
fn a_file_with_another_name_takes_its_class_along() {
    let f = files(&[
        (
            "dto/Order.java",
            "package com.corp.dto;\n\npublic class Order {\n    Order() {}\n    static Order of() { return new Order(); }\n}\n",
        ),
        (
            "dto/Line.java",
            "package com.corp.dto;\n\nclass Line {\n    Order order = Order.of();\n    int Orders;\n}\n",
        ),
        (
            "app/App.java",
            "package com.corp.app;\n\nimport com.corp.dto.Order;\n\nclass App {\n    Order order;\n}\n",
        ),
    ]);
    let p = run(&f, &[("dto/Order.java", "dto/Purchase.java")], false);
    assert_eq!(
        after(&f, &p, "dto/Order.java"),
        "package com.corp.dto;\n\npublic class Purchase {\n    Purchase() {}\n    static Purchase of() { return new Purchase(); }\n}\n"
    );
    assert_eq!(
        after(&f, &p, "dto/Line.java"),
        "package com.corp.dto;\n\nclass Line {\n    Purchase order = Purchase.of();\n    int Orders;\n}\n"
    );
    assert_eq!(
        after(&f, &p, "app/App.java"),
        "package com.corp.app;\n\nimport com.corp.dto.Purchase;\n\nclass App {\n    Purchase order;\n}\n"
    );
}

#[test]
fn a_copy_changes_only_itself() {
    let f = files(&[
        (
            "dto/Order.java",
            "package com.corp.dto;\n\npublic class Order {\n    Line line;\n    Order next;\n}\n",
        ),
        (
            "dto/Line.java",
            "package com.corp.dto;\n\npublic class Line {\n    Order order;\n}\n",
        ),
    ]);
    let p = run(&f, &[("dto/Order.java", "model/Purchase.java")], true);
    assert_eq!(p.edits.len(), 1);
    assert_eq!(
        after(&f, &p, "dto/Order.java"),
        "package com.corp.model;\n\nimport com.corp.dto.Line;\n\npublic class Purchase {\n    Line line;\n    Purchase next;\n}\n"
    );
    // Copied together they use each other.
    let p = run(
        &f,
        &[
            ("dto/Order.java", "model/Order.java"),
            ("dto/Line.java", "model/Line.java"),
        ],
        true,
    );
    assert_eq!(
        after(&f, &p, "dto/Line.java"),
        "package com.corp.model;\n\npublic class Line {\n    Order order;\n}\n"
    );
}

#[test]
fn what_cannot_be_put_right_is_said() {
    let f = files(&[
        (
            "dto/Helper.java",
            "package com.corp.dto;\n\nclass Helper {\n}\n",
        ),
        (
            "dto/Order.java",
            "package com.corp.dto;\n\npublic class Order {\n    Helper h;\n}\n",
        ),
    ]);
    let p = run(&f, &[("dto/Order.java", "model/Order.java")], false);
    assert_eq!(
        p.notes.iter().collect::<Vec<_>>(),
        ["`Helper` is not public: `com.corp.model.Order` can no longer see it."]
    );
    let p = run(&f, &[("dto/Order.java", "my-notes/Order.java")], false);
    assert!(p.edits.is_empty());
    assert!(
        p.notes
            .iter()
            .next()
            .unwrap()
            .contains("`my-notes` is not a package")
    );
}

#[test]
fn uses_before_a_delete() {
    let f = files(&[
        (
            "dto/Order.java",
            "package com.corp.dto;\n\npublic class Order {\n}\n",
        ),
        (
            "dto/Line.java",
            "package com.corp.dto;\n\nclass Line {\n    Order order;\n}\n",
        ),
        (
            "app/App.java",
            "package com.corp.app;\n\nimport com.corp.dto.Order;\n\nclass App {\n}\n",
        ),
        (
            "app/Own.java",
            "package com.corp.app;\n\nclass Own {\n    class Order {}\n    Order o;\n}\n",
        ),
        ("/w/a.xml", "<bean class=\"com.corp.dto.Order\"/>\n"),
    ]);
    let gone: HashSet<PathBuf> = [at("dto/Order.java")].into();
    let u = uses(&f, &gone);
    let names: Vec<_> = u
        .iter()
        .map(|u| u.path.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(names, ["Line.java", "App.java", "a.xml"]);
    let gone: HashSet<PathBuf> = f.iter().map(|x| x.path.clone()).collect();
    assert!(uses(&f, &gone).is_empty());
}

#[test]
fn packages_follow_folders() {
    let p = |to: &str, from: &str, pkg: &str| package_in(Path::new(to), Path::new(from), pkg);
    let j = "/w/src/main/java";
    let of = |r: &str| format!("{j}/{r}");
    assert_eq!(
        p(&of("com/b"), &of("com/a"), "com.a").as_deref(),
        Some("com.b")
    );
    assert_eq!(p(j, &of("com/a"), "com.a").as_deref(), Some(""));
    assert_eq!(
        p("/w/src/test/java/com/a", &of("com/a"), "com.a").as_deref(),
        Some("com.a")
    );
    // A plain folder of sources.
    assert_eq!(p("/x/com/b", "/x/com/a", "com.a").as_deref(), Some("com.b"));
    // Out of any source folder.
    assert_eq!(p("/docs", &of("com/a"), "com.a"), None);
    // A package that never matched its folder.
    assert_eq!(p(&of("com/b"), &of("com/a"), "org.x"), None);
    // Kotlin without the common part.
    assert_eq!(
        p("/w/src/main/kotlin/b", "/w/src/main/kotlin/a", "com.corp.a").as_deref(),
        Some("com.corp.b")
    );
}
