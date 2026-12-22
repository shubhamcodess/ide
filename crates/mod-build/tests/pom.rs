//! Help while a build file is edited: what parents and BOMs give, problems, completion,
//! where names lead, and adding libraries.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use mod_build::add::{Add, Insert, to_gradle, to_pom};
use mod_build::local::{Local, finished, newer};
use mod_build::{central, pom};

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    local: Local,
}

fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

fn coords(g: &str, a: &str, v: &str) -> String {
    format!("<groupId>{g}</groupId><artifactId>{a}</artifactId><version>{v}</version>")
}

/// A checkout with a parent and a module, and a repository with a boot parent, a BOM and libraries.
fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let m2 = base.join("m2");
    let publish = |g: &str, a: &str, v: &str, body: &str| {
        let p = m2
            .join(g.replace('.', "/"))
            .join(a)
            .join(v)
            .join(format!("{a}-{v}.pom"));
        write(&p, &format!("<project>{}{body}</project>", coords(g, a, v)));
    };
    publish(
        "org.boot",
        "boot-parent",
        "3.1",
        &format!(
            "<properties><web.version>6.0</web.version></properties><dependencyManagement><dependencies>\
         <dependency><groupId>org.web</groupId><artifactId>web</artifactId><version>${{web.version}}</version></dependency>\
         <dependency>{}<type>pom</type><scope>import</scope></dependency></dependencies></dependencyManagement>",
            coords("org.bom", "bom", "1")
        ),
    );
    publish(
        "org.bom",
        "bom",
        "1",
        &format!(
            "<dependencyManagement><dependencies><dependency>{}</dependency></dependencies></dependencyManagement>",
            coords("org.json", "json", "20")
        ),
    );
    for v in ["6.0", "6.1", "6.2-RC1"] {
        publish("org.web", "web", v, "");
    }
    publish("org.json", "json", "20", "");
    let root = base.join("app");
    write(
        &root.join("pom.xml"),
        &format!(
            "<project><parent>{}</parent><groupId>corp</groupId><artifactId>app</artifactId><version>1</version><properties><own>5</own></properties></project>",
            coords("org.boot", "boot-parent", "3.1")
        ),
    );
    write(
        &root.join("core/pom.xml"),
        "<project><artifactId>core</artifactId></project>",
    );
    let gradle = base.join("gradle");
    write(
        &gradle.join("caches/modules-2/files-2.1/org.cache/lru/2.0/abc/lru-2.0.pom"),
        "<project/>",
    );
    Home {
        _tmp: tmp,
        root,
        local: Local::new(Some(m2), Some(gradle)),
    }
}

fn module(body: &str) -> String {
    format!(
        "<project>\n    <parent>\n        <groupId>corp</groupId>\n        <artifactId>app</artifactId>\n        <version>1</version>\n    </parent>\n    <artifactId>core</artifactId>\n{body}</project>\n"
    )
}

fn dep(g: &str, a: &str, more: &str) -> String {
    format!(
        "        <dependency>\n            <groupId>{g}</groupId>\n            <artifactId>{a}</artifactId>\n{more}        </dependency>\n"
    )
}

fn said(h: &Home, text: &str) -> Vec<String> {
    pom::check(&h.root.join("core/pom.xml"), text, &h.local)
        .into_iter()
        .map(|p| {
            let line = text[..p.from].matches('\n').count() + 1;
            format!("{line} `{}` {}", &text[p.from..p.to], p.message)
        })
        .collect()
}

#[test]
fn versions_come_from_parents_and_boms() {
    let h = home();
    let good = module(&format!(
        "    <dependencies>\n{}{}{}    </dependencies>\n",
        dep("org.web", "web", ""),
        dep("org.json", "json", ""),
        dep("x", "y", "            <version>${own}</version>\n"),
    ));
    assert_eq!(said(&h, &good), Vec::<String>::new());
    let m = pom::managed(&h.root.join("core/pom.xml"), &good, &h.local, "org.web:web").unwrap();
    assert_eq!(
        (m.version.as_str(), m.by.as_str()),
        ("6.0", "boot-parent 3.1")
    );

    let bad = module(&format!(
        "    <dependencies>\n{}{}{}    </dependencies>\n    <modules>\n        <module>gone</module>\n    </modules>\n",
        dep("org.web", "wob", ""),
        dep("x", "y", "            <version>${nope}</version>\n"),
        dep("x", "y", "            <version>1</version>\n"),
    ));
    assert_eq!(
        said(&h, &bad),
        [
            "11 `wob` `org.web:wob` needs a version: no parent or BOM gives it one",
            "20 `y` `x:y` is there already, on line 13; the last one counts",
            "16 `${nope}` There is no property `nope` here or in the parents",
            "25 `gone` There is no module here: `gone` has no pom.xml",
        ]
    );
    // A parent that is not on this computer may give anything: nothing is said.
    let far = bad.replace(
        "<version>1</version>\n    </parent>",
        "<version>9</version>\n    </parent>",
    );
    assert!(
        !said(&h, &far)
            .iter()
            .any(|s| s.contains("needs a version") || s.contains("no property"))
    );
    // Half-written XML is told by its own check.
    assert!(said(&h, &bad[..bad.len() - 20]).is_empty());
}

fn typed(h: &Home, body: &str) -> Vec<String> {
    let text = module(body);
    let at = text.find('|').unwrap();
    let text = text.replacen('|', "", 1);
    let (from, to, c) = pom::complete(&h.root.join("core/pom.xml"), &text, at, &h.local);
    assert!(from <= at && at <= to);
    c.into_iter()
        .map(|c| format!("{} {}", c.label, c.detail).trim().to_owned())
        .collect()
}

#[test]
fn what_can_be_typed() {
    let h = home();
    let d = |s: &str| {
        format!(
            "    <dependencies>\n        <dependency>\n            {s}\n        </dependency>\n    </dependencies>\n"
        )
    };
    assert_eq!(
        typed(&h, "    <dep|\n"),
        ["dependencyManagement", "dependencies"]
    );
    assert_eq!(typed(&h, &d("<groupId>org.w|</groupId>")), ["org.web"]);
    assert_eq!(typed(&h, &d("<artifactId>js|</artifactId>")), ["json 20"]);
    assert_eq!(
        typed(
            &h,
            &d("<groupId>org.web</groupId>\n<artifactId>|</artifactId>")
        ),
        ["web 6.0"]
    );
    assert_eq!(
        typed(
            &h,
            &d("<groupId>org.web</groupId>\n<artifactId>web</artifactId>\n<version>|</version>")
        ),
        [
            "6.2-RC1 on this computer",
            "6.1 on this computer",
            "6.0 given by boot-parent 3.1"
        ]
    );
    assert_eq!(typed(&h, &d("<version>${ow|</version>")), ["${own} 5"]);
    assert_eq!(typed(&h, &d("<scope>te|</scope>")).len(), 6);
    assert_eq!(typed(&h, &d("<groupId>a</groupId>\n<sc|")), ["scope"]);
    assert!(typed(&h, "    <!-- x -->|\n").len() > 5);
    let text = module("    <dependencies>\n        <|\n    </dependencies>\n");
    let at = text.find('|').unwrap();
    let (from, _, c) = pom::complete(
        &h.root.join("core/pom.xml"),
        &text.replace('|', ""),
        at,
        &h.local,
    );
    assert_eq!(from, at - 1);
    assert!(
        c[0].insert
            .starts_with("<dependency>\n            <groupId>|</groupId>"),
        "{}",
        c[0].insert
    );
}

#[test]
fn where_names_lead() {
    let h = home();
    let text = module(&format!(
        "    <dependencies>\n{}{}    </dependencies>\n",
        dep("org.web", "web", ""),
        dep("x", "y", "            <version>${own}</version>\n"),
    ));
    let to = |what: &str| {
        let at = text.find(what).unwrap() + 2;
        pom::target(&h.root, &h.root.join("core/pom.xml"), &text, at, &h.local)
    };
    assert_eq!(to("corp").unwrap().file, h.root.join("pom.xml"));
    assert!(
        to("org.web")
            .unwrap()
            .file
            .ends_with("org/web/web/6.0/web-6.0.pom")
    );
    let own = to("${own}").unwrap();
    assert_eq!(own.file, h.root.join("pom.xml"));
    assert!(std::fs::read_to_string(&own.file).unwrap()[own.at..].starts_with("5</own>"));
    assert_eq!(to("core"), None);
}

#[test]
fn libraries_of_this_computer() {
    let h = home();
    assert_eq!(
        h.local.versions("org.web", "web"),
        ["6.2-RC1", "6.1", "6.0"]
    );
    assert_eq!(h.local.versions("org.cache", "lru"), ["2.0"]);
    assert!(h.local.pom("org.cache", "lru", "2.0").is_some());
    assert_eq!(h.local.pom("../x", "lru", "2.0"), None);
    let mut v = vec![
        "1.0",
        "1.0-SNAPSHOT",
        "1.10",
        "1.9.1",
        "2.0-rc1",
        "2.0.0.Final",
        "2.0-beta2",
        "33.0-jre",
    ];
    v.sort_by(|a, b| newer(a, b));
    assert_eq!(
        v,
        [
            "33.0-jre",
            "2.0.0.Final",
            "2.0-rc1",
            "2.0-beta2",
            "1.10",
            "1.9.1",
            "1.0",
            "1.0-SNAPSHOT"
        ]
    );
    assert!(
        finished("33.0-jre")
            && finished("2.0.0.Final")
            && !finished("2.0-rc1")
            && !finished("2.0.0-M3")
    );
}

fn put(text: &str, i: &Insert) -> String {
    format!("{}{}{}", &text[..i.at], i.text, &text[i.at..])
}

#[test]
fn adding_a_library() {
    let web = Add {
        group: "org.web".into(),
        artifact: "web".into(),
        version: Some("6.0".into()),
        scope: "test".into(),
    };
    let with = "<project>\n  <artifactId>a</artifactId>\n  <dependencies>\n    <dependency>\n      <groupId>x</groupId>\n      <artifactId>y</artifactId>\n    </dependency>\n  </dependencies>\n</project>\n";
    let made = put(with, &to_pom(with, &web).unwrap().unwrap());
    assert_eq!(made, with.replace("  </dependencies>", "    <dependency>\n      <groupId>org.web</groupId>\n      <artifactId>web</artifactId>\n      <version>6.0</version>\n      <scope>test</scope>\n    </dependency>\n  </dependencies>"));
    assert!(to_pom(&made, &web).unwrap_err().contains("already"));
    let bare = "<project>\n\t<artifactId>a</artifactId>\n\t<build/>\n</project>\n";
    let made = put(
        bare,
        &to_pom(
            bare,
            &Add {
                version: None,
                scope: "compile".into(),
                ..web.clone()
            },
        )
        .unwrap()
        .unwrap(),
    );
    assert!(made.contains("</artifactId>\n\n\t<dependencies>\n\t\t<dependency>\n\t\t\t<groupId>org.web</groupId>\n\t\t\t<artifactId>web</artifactId>\n\t\t</dependency>\n\t</dependencies>\n\t<build/>"), "{made}");
    roxmltree::Document::parse(&made).unwrap();

    let kts =
        "plugins { java }\n// dependencies {\ndependencies {\n    implementation(\"x:y:1\")\n}\n";
    assert_eq!(
        put(kts, &to_gradle(kts, true, &web).unwrap()),
        kts.replace(
            ":1\")\n",
            ":1\")\n    testImplementation(\"org.web:web:6.0\")\n"
        )
    );
    let groovy = "buildscript { dependencies { classpath 'a:b:1' } }\ndependencies {\n  implementation 'x:y:1'\n}\n";
    let lib = Add {
        scope: "compile".into(),
        ..web.clone()
    };
    let made = put(groovy, &to_gradle(groovy, false, &lib).unwrap());
    assert_eq!(
        made,
        groovy.replace("'x:y:1'\n", "'x:y:1'\n  implementation 'org.web:web:6.0'\n")
    );
    assert!(to_gradle(&made, false, &lib).is_err());
    let none = "plugins { id 'java' }\n";
    assert_eq!(
        put(none, &to_gradle(none, false, &lib).unwrap()),
        "plugins { id 'java' }\n\ndependencies {\n    implementation 'org.web:web:6.0'\n}\n"
    );
    let one = "dependencies { }";
    assert_eq!(
        put(one, &to_gradle(one, true, &lib).unwrap()),
        "dependencies {\n    implementation(\"org.web:web:6.0\")\n }"
    );
}

#[test]
fn central_is_asked_for_the_words_only_and_ranked() {
    assert_eq!(
        central::search_url(" a:b c&d "),
        "https://search.maven.org/solrsearch/select?q=a%20b%20c%26d&rows=60&wt=json"
    );
    let doc = |g: &str, a: &str, n: u64| serde_json::json!({ "g": g, "a": a, "latestVersion": "1", "versionCount": n });
    let v = serde_json::json!({ "response": { "docs": [
        doc("copy", "web", 99), doc("org.web", "web-all", 90), doc("org.apache.web", "web", 40), doc("ours", "web", 2)
    ] } });
    let names: Vec<String> = central::hits(&v, "org.web:web", &|g| g == "ours")
        .into_iter()
        .map(|h| format!("{}:{}", h.group, h.artifact))
        .collect();
    assert_eq!(
        names,
        [
            "org.apache.web:web",
            "ours:web",
            "copy:web",
            "org.web:web-all"
        ]
    );
    assert_eq!(central::versions_url("a/../b", "c"), None);
    let m = "<metadata><versioning><latest>2</latest><versions><version>1.0</version><version>2.0</version></versions></versioning></metadata>";
    assert_eq!(central::versions(m), ["2.0", "1.0"]);
}

/// Real poms of this computer: `POMS_DIR`. Published ones are right, so anything said is looked at.
#[test]
fn real_poms() {
    let Ok(dir) = std::env::var("POMS_DIR") else {
        return;
    };
    let local = Local::from_env();
    println!("{} libraries", local.libraries().len());
    let mut todo = vec![PathBuf::from(dir)];
    let mut n = 0;
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "pom") || p.ends_with("pom.xml") {
                n += 1;
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                for x in pom::check(&p, &text, &local)
                    .iter()
                    .filter(|x| !x.message.contains("no module"))
                {
                    println!("{} {}", p.file_name().unwrap().to_string_lossy(), x.message);
                }
            }
        }
    }
    println!("{n} poms");
}
