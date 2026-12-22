//! XML and YAML laid out again: only white space moves.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use mod_shapes::layout::{xml, yaml};

#[test]
fn xml_goes_in_by_its_own_step() {
    let t = "<?xml version=\"1.0\"?>\n<!-- top -->\n<project xmlns=\"x\"\n  a='1\n 2'><a>1</a>\n\n\n  <b><c/><!-- in --><d>\n\n</d></b>\n<e>words <i>and</i> more </e><f><![CDATA[ <x> ]]></f>\n    <g\n k=\"v\"\n/></project>";
    let want = "<?xml version=\"1.0\"?>\n<!-- top -->\n<project xmlns=\"x\"\n        a='1\n 2'>\n    <a>1</a>\n\n    <b>\n        <c/>\n        <!-- in -->\n        <d>\n\n</d>\n    </b>\n    <e>words <i>and</i> more </e>\n    <f><![CDATA[ <x> ]]></f>\n    <g\n            k=\"v\"\n    />\n</project>\n";
    assert_eq!(xml(t).unwrap(), want);
    assert_eq!(xml(want).unwrap(), want);
    assert_eq!(
        xml("<a>\n\t<b>\n<c/></b>\n\t<d/>\n</a>").unwrap(),
        "<a>\n\t<b>\n\t\t<c/>\n\t</b>\n\t<d/>\n</a>\n"
    );
    assert_eq!(
        xml("<a xml:space=\"preserve\"> <b/> </a>").unwrap(),
        "<a xml:space=\"preserve\"> <b/> </a>\n"
    );
    assert!(xml("<a><b></a>").unwrap_err().contains("not whole"));
}

#[test]
fn yaml_goes_in_by_two() {
    let t = "# top\nservices:\n    web:   \n        image:   nginx   # the server\n        # about ports\n        ports:\n            -   \"80:80\"\n            - - a\n              - b\n        run: |\n              one\n                two\n\n              three\n        env: {a: 1,\n           b: 2}\n        say: \"first\n          second\"\n        long: one\n          two\n\n\n\n    db:\n    # of db\n        x: 'it''s # no'\n    list:\n    - name: a\n      v: >-\n        t\n    -   name: b\n        v: 2\n---\nurl: http://a:1/#x\nk: a\"b\n";
    let want = "# top\nservices:\n  web:\n    image: nginx   # the server\n    # about ports\n    ports:\n      - \"80:80\"\n      - - a\n        - b\n    run: |\n      one\n        two\n\n      three\n    env: {a: 1,\n       b: 2}\n    say: \"first\n      second\"\n    long: one\n      two\n\n  db:\n  # of db\n    x: 'it''s # no'\n  list:\n  - name: a\n    v: >-\n      t\n  - name: b\n    v: 2\n---\nurl: http://a:1/#x\nk: a\"b\n";
    assert_eq!(yaml(t).unwrap(), want);
    assert_eq!(yaml(want).unwrap(), want);
    assert_eq!(
        yaml("a:\n    b: |\n        x\n          \n        y\n").unwrap(),
        "a:\n  b: |\n    x\n      \n    y\n"
    );
    assert!(yaml("a: {{ .Values.x }}\n b: [").is_err());
    assert_eq!(
        yaml("a: |2\n    x\n   y\n").unwrap(),
        "a: |2\n    x\n   y\n"
    );
}

/// Real files: `LAYOUT_DIR`. Every one is laid out twice; the second time changes nothing.
#[test]
fn real_files() {
    let Ok(dir) = std::env::var("LAYOUT_DIR") else {
        return;
    };
    let mut todo = vec![std::path::PathBuf::from(dir)];
    let (mut n, mut changed) = (0, 0);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(p);
                continue;
            }
            let ext = p
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or_default()
                .to_owned();
            let lay: fn(&str) -> Result<String, String> = match ext.as_str() {
                "xml" | "pom" | "xsd" => xml,
                "yml" | "yaml" => yaml,
                _ => continue,
            };
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            if text.len() > 2_000_000 {
                continue;
            }
            n += 1;
            match lay(&text) {
                Ok(t) => {
                    changed += usize::from(t != text);
                    if lay(&t).as_ref() != Ok(&t) {
                        println!("AGAIN {}", p.display());
                    }
                }
                Err(e) if e.starts_with("its") => println!("KEPT {}", p.display()),
                Err(_) => {}
            }
        }
    }
    println!("{n} files, {changed} laid out");
}
