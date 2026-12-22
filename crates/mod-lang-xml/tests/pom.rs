//! A `pom.xml` in the syntax engine: colours, outline and folds.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use core_syntax::{Document, Language, TokenKind};

const POM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <!-- ${not.this} -->
  <artifactId>shop</artifactId>
  <dependencies>
    <dependency>
      <groupId>org.example</groupId>
      <artifactId>mail</artifactId>
      <version>${mail.version}</version>
    </dependency>
    <dependency><artifactId>web</artifactId></dependency>
  </dependencies>
</project>
"#;

fn open(text: &str) -> Document {
    Document::new(
        Language::compile(&mod_lang_xml::spec()).unwrap(),
        text.to_owned(),
    )
    .unwrap()
}

fn words(d: &Document) -> Vec<(TokenKind, String)> {
    let lines: Vec<&str> = d.text().lines().collect();
    d.tokens()
        .iter()
        .map(|t| {
            let l = lines[t.start.line as usize];
            let (s, n) = (t.start.col as usize, t.len as usize);
            (t.kind, l[s..s + n].to_owned())
        })
        .collect()
}

#[test]
fn colours_outline_and_folds() {
    let d = open(POM);
    let w = words(&d);
    let has = |k, t: &str| assert!(w.contains(&(k, t.to_owned())), "{k:?} {t}: {w:?}");
    has(TokenKind::Keyword, "project");
    has(TokenKind::Keyword, "artifactId");
    has(TokenKind::Annotation, "xmlns");
    has(TokenKind::String, "\"http://maven.apache.org/POM/4.0.0\"");
    has(TokenKind::Constant, "${mail.version}");
    has(TokenKind::Comment, "<!-- ${not.this} -->");
    assert_eq!(d.issues(), []);

    let o = d.outline();
    assert_eq!(
        (o.len(), o[0].name.as_str(), o[0].detail.as_str()),
        (1, "project", "shop")
    );
    let deps = &o[0].children[1];
    let told: Vec<_> = deps
        .children
        .iter()
        .map(|c| (c.name.as_str(), c.detail.as_str()))
        .collect();
    assert_eq!(told, [("dependency", "mail"), ("dependency", "web")]);
    assert!(
        d.folding()
            .iter()
            .any(|f| f.start.line == 5 && f.end.line == 9)
    );
}

#[test]
fn colours_stay_while_a_tag_is_typed() {
    let d = open(&POM.replace(
        "    <dependency><artifactId>web",
        "    <dep\n    <dependency><artifactId>web",
    ));
    let n = words(&d)
        .iter()
        .filter(|(k, t)| *k == TokenKind::Keyword && t == "artifactId")
        .count();
    assert!(n >= 6, "{n}");
    let said = d.issues();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        said[0].message,
        "The tag `<dep` is not finished: `>` is missing"
    );
}

#[test]
fn a_misspelt_closing_tag_leaves_the_others_coloured() {
    let d = open(&POM.replacen("</dependency>", "</dependncy>", 1));
    let w = words(&d);
    let ends = |t: &str| {
        w.iter()
            .filter(|(k, x)| *k == TokenKind::Keyword && x == t)
            .count()
    };
    assert_eq!(
        (ends("dependncy"), ends("dependencies"), ends("project")),
        (1, 2, 2),
        "{w:?}"
    );
    assert_eq!(d.issues().len(), 1);
}
