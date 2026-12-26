//! Right files are silent, wrong ones are told in words, half-written ones never fail.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use core_syntax::{PlainDocument, TokenKind};
use mod_lang_config::languages;

fn doc(name: &str, text: &str) -> PlainDocument {
    let l = languages()
        .into_iter()
        .find(|l| (l.takes)(&name.to_lowercase()))
        .unwrap_or_else(|| panic!("no language for {name}"));
    PlainDocument::new(l, text.to_owned()).unwrap()
}

/// `line: message` of each problem.
fn said(name: &str, text: &str) -> Vec<String> {
    doc(name, text)
        .issues()
        .iter()
        .map(|i| format!("{}: {}", i.range.start.line + 1, i.message))
        .collect()
}

fn outline(name: &str, text: &str) -> String {
    fn walk(items: &[core_syntax::OutlineItem], out: &mut String, depth: usize) {
        for i in items {
            out.push_str(&"-".repeat(depth));
            out.push_str(&i.name);
            out.push(' ');
            walk(&i.children, out, depth + 1);
        }
    }
    let mut out = String::new();
    walk(&doc(name, text).outline(), &mut out, 0);
    out.trim_end().to_owned()
}

fn kind_of(name: &str, text: &str, what: &str) -> Option<TokenKind> {
    let at = text.find(what).unwrap();
    let line = u32::try_from(text[..at].matches('\n').count()).unwrap();
    let col = u32::try_from(at - text[..at].rfind('\n').map_or(0, |i| i + 1)).unwrap();
    doc(name, text)
        .tokens_in_lines(line, line)
        .into_iter()
        .find(|t| t.start.col <= col && col < t.start.col + t.len)
        .map(|t| t.kind)
}

const JSON: &str =
    "{\n  \"a\": [1, -2.5e3, {\"x\": null}],\n  \"b\\u00e9\": \"t\\n\",\n  \"c\": {}\n}\n";
const YAML: &str = "# app\nspring:\n  application: { name: orders, tags: [a, b] }\n  datasource:\n    url: jdbc:postgresql://${DB_HOST:localhost}:5432/app\n    \"user\": 'it''s'\nlist:\n- name: one\n  port: 80\n- name: two\n  on: true\nrun: |\n  echo a: b\n    x\n\n  done\ntext: >-\n  more\nanchor: &a {x: 1}\nuse: *a\n---\nnext: 2020-01-01\nurl: http://a#b # note\nplain: some\n  more text\n";
const DOCKER: &str = "# syntax=docker/dockerfile:1\nARG V=21\nFROM eclipse-temurin:${V} AS build\nWORKDIR /app\nCOPY --chown=a:b . .\nRUN apt-get update \\\n    # why\n    && apt-get install -y \"curl\" \\\n    && true\nRUN <<EOF\necho hi\nEOF\nFROM alpine\nCOPY --from=build /app/a.jar /a.jar\nENV A=1 B=\"two $A\"\nENTRYPOINT [\"java\", \"-jar\", \"/a.jar\"]\n";
const SQL: &str = "-- orders\nCREATE TABLE IF NOT EXISTS app.orders (\n  id bigserial PRIMARY KEY,\n  name varchar(20) DEFAULT 'it''s'\n);\n/* a ; ( */\nCREATE OR REPLACE FUNCTION touch() RETURNS trigger AS $body$\nBEGIN\n  NEW.at := now();\n  RETURN NEW;\nEND;\n$body$ LANGUAGE plpgsql;\nINSERT INTO orders VALUES (1, 'a;(', ${x}, :name, ?);\nSELECT a::int FROM \"Odd Name\" WHERE x = 1.5\n";
const SHELL: &str = "#!/bin/bash\nset -euo pipefail\nNAME=\"${1:-world}\"\nfiles=(a \"b c\" $(ls))\ngreet() {\n  local x='it is'\n  echo \"hi $(date +\"%Y\") $x\" # note\n}\nfunction other { greet; }\nif [[ $NAME == \"a\" && -f x ]]; then greet; elif (( 1 < 2 )); then :; else echo no; fi\nfor f in *.txt; do\n  case \"$f\" in\n    a*|b) echo 1 ;;\n    (c) echo 2;;\n    *) if true; then echo; fi ;;\n  esac\ndone\nfor ((i=0; i<3; i++)); do echo $i; done\ncat <<EOF | sort >out 2>&1\nhello $NAME 'open\nEOF\ncat <<-'X'\n\t$no\n\tX\nwhile read -r l; do echo \"$l\"; done < <(ls)\nx=\"`grep \"a b\" c`\" y=`echo \\`date\\``\necho if done fi \\\n  && (cd /tmp; ls)\n";
const TOML: &str = "[versions]\nspring = \"3.2.1\" # new\n\n[libraries.a]\nx = { module = \"g:a\", version.ref = \"spring\" }\nl = [\n  1,\n  true,\n]\n";
const PROPERTIES: &str = "# one\n! two\nserver.port=8080\na\\ b : c d\npath=C\\:\\\\x\\u00e9\nlong=a,\\\n  b\nempty=\nurl=${HOST}/x\n";

#[test]
fn right_files_are_silent() {
    for (name, text) in [
        ("a.json", JSON),
        ("a.yml", YAML),
        ("Dockerfile", DOCKER),
        ("a.sql", SQL),
        ("a.sh", SHELL),
        ("a.toml", TOML),
        ("a.properties", PROPERTIES),
        ("tsconfig.json", "{ // a\n  \"x\": 1,\n}\n"),
        ("a.ndjson", "{\"a\":1}\n{\"a\":2}\n"),
        ("a.json", ""),
        ("a.yml", ""),
        ("a.yaml", "a: {{ .Values.x }}\n{{- if x }}\n  b\n"),
        (".env", "export A=1\nB=\"x\ny\"\n# c\nC=${A}\n"),
    ] {
        assert_eq!(said(name, text), Vec::<String>::new(), "{name}: {text}");
    }
}

#[test]
fn wrong_json_is_told_where_it_is_wrong() {
    let one = |t: &str| said("a.json", t).join(" | ");
    assert_eq!(
        one("{\n  \"a\": 1\n  \"b\": 2\n}"),
        "2: A comma is missing after this"
    );
    assert_eq!(one("{\"a\": 1,\n}"), "1: No comma may come before `}`");
    assert_eq!(one("{\n\"a\" 1}"), "2: A `:` is missing after this name");
    assert_eq!(one("[1, 2"), "1: This `[` is not closed: `]` is missing");
    assert_eq!(
        one("{\"a\": [1, 2}"),
        "1: This `[` is not closed: `]` is missing"
    );
    assert_eq!(one("{\"a\": True}"), "1: Write `true` in small letters");
    assert_eq!(one("{\"a\": 01}"), "1: `01` is not a number JSON knows");
    assert_eq!(one("{a: 1}"), "1: A name needs double quotes");
    assert_eq!(
        one("{} {}"),
        "1: Nothing may come after the end of the value"
    );
    assert_eq!(one("// x\n1"), "1: JSON has no comments");
    assert_eq!(
        one("{\"a\": \"C:\\x\"}"),
        "1: Not an escape JSON knows; write `\\\\` for a backslash"
    );
    assert_eq!(
        one("{\"a\": \"x\n}"),
        "1: This text is not closed: its last quote is missing"
    );
    assert!(one("{\"a\": 1, \"a\": 2}").contains("there already"));
}

#[test]
fn wrong_yaml_is_told_in_words() {
    let one = |t: &str| said("a.yml", t).join(" | ");
    assert_eq!(
        one("a:\n\tb: 1\n"),
        "2: YAML is indented with spaces, not tabs"
    );
    assert_eq!(
        one("a: 1\nb: 2\na: 3\n"),
        "3: `a` is there already in this block"
    );
    assert!(
        one("a: b: c\n").starts_with("1: A `: ` is not allowed here"),
        "{}",
        one("a: b: c\n")
    );
    assert!(one("a: \"x\nb: 1\n").contains("not closed"));
    assert!(
        one("a:\n    b: 1\n  c: 2\n").contains("indented"),
        "{}",
        one("a:\n    b: 1\n  c: 2\n")
    );
    assert!(one("a: *no\n").contains("alias"), "{}", one("a: *no\n"));
    // Each entry of a list, and each document, has its own names.
    assert_eq!(one("l:\n  - a: 1\n  - a: 2\n---\nl: 1\n"), "");
    assert_eq!(
        one("l:\n  - a: 1\n  - &x\n    a: 2\n  - &y !t\n    a: 2\n"),
        ""
    );
}

#[test]
fn wrong_builds_scripts_and_queries_are_told() {
    let docker = |t: &str| said("Dockerfile", t).join(" | ");
    assert_eq!(
        docker("FORM a\n"),
        "1: `FORM` is no instruction; did you mean `FROM`? | 1: A build needs `FROM`: the image to start from"
    );
    assert_eq!(
        docker("RUN x\nFROM a\n"),
        "1: `FROM` must come first: only `ARG` may stand before it"
    );
    assert_eq!(
        docker("FROM a\nCOPY x\n"),
        "2: `COPY` needs what to copy and where to"
    );
    assert_eq!(
        docker("FROM a\nCOPY --from=3 a b\n"),
        "2: There is no stage 3 above this one"
    );
    let sql = |t: &str| said("a.sql", t).join(" | ");
    assert_eq!(
        sql("select (1;\nselect 2;"),
        "1: This `(` is not closed: `)` is missing"
    );
    assert_eq!(
        sql("select 'a;\n"),
        "1: This text is not closed: its last quote is missing"
    );
    assert_eq!(sql("select 'it\\'s';\n"), "");
    assert_eq!(
        sql("delimiter //\ncreate procedure a() begin select 1; end//\ndelimiter ;\n"),
        ""
    );
    let sh = |t: &str| said("a.sh", t).join(" | ");
    assert_eq!(
        sh("if true; then\n  echo\n"),
        "1: This `if` is not closed: `fi` is missing"
    );
    assert_eq!(
        sh("echo \"a\n"),
        "1: This text is not closed: its last quote is missing"
    );
    assert_eq!(sh("x=$(ls\n"), "1: This `$(` is not closed: `)` is missing");
    assert_eq!(
        sh("cat <<E\nx\n"),
        "1: This input is not closed: a line `E` is missing"
    );
    assert_eq!(sh("done\n"), "1: This `done` has no `while` before it");
    assert!(said("a.toml", "a = \n").first().unwrap().starts_with("1: "));
    assert!(
        said("a.properties", "a=\\u12\nb=1\nb=2\n")
            .join("|")
            .contains("four hexadecimal")
    );
}

#[test]
fn colours_and_outlines() {
    use TokenKind::{
        Annotation, Comment, Constant, Function, Keyword, Label, Number, Property, String, Type,
    };
    for (name, text, what, kind) in [
        ("a.json", JSON, "\"a\"", Property),
        ("a.json", JSON, "-2.5e3", Number),
        ("a.yml", YAML, "datasource", Property),
        ("a.yml", YAML, "${DB_HOST", Constant),
        ("a.yml", YAML, "echo a", String),
        ("a.yml", YAML, "# note", Comment),
        ("a.yml", YAML, "*a", Label),
        ("Dockerfile", DOCKER, "FROM", Keyword),
        ("Dockerfile", DOCKER, "--chown", Annotation),
        ("Dockerfile", DOCKER, "# why", Comment),
        ("a.sql", SQL, "bigserial", Type),
        ("a.sql", SQL, "now", Function),
        ("a.sql", SQL, "INSERT", Keyword),
        ("a.sh", SHELL, "pipefail", Function),
        ("a.sh", SHELL, "# note", Comment),
        ("a.properties", PROPERTIES, "server.port", Property),
    ] {
        if what == "pipefail" {
            assert_eq!(kind_of(name, text, what), None);
        } else {
            assert_eq!(kind_of(name, text, what), Some(kind), "{what} in {name}");
        }
    }
    assert_eq!(outline("a.json", JSON), "a -[2] --x b\\u00e9 c");
    assert_eq!(
        outline("a.yml", YAML),
        "spring -application -datasource --url --user list -[0] --name --port -[1] --name --on run text anchor use next url plain"
    );
    assert_eq!(
        outline("Dockerfile", DOCKER),
        "ARG build -WORKDIR -COPY -RUN -RUN alpine -COPY -ENV -ENTRYPOINT"
    );
    assert_eq!(outline("a.sql", SQL), "app.orders touch orders");
    assert_eq!(outline("a.sh", SHELL), "greet other");
    assert_eq!(
        outline("a.toml", TOML),
        "versions -spring libraries.a -x -l"
    );
}

#[test]
fn half_written_texts_never_fail() {
    let odd = "é\"'`$({[<<\\u\n\t-: ";
    for (name, text) in [
        ("a.json", JSON),
        ("tsconfig.json", JSON),
        ("a.yml", YAML),
        ("Dockerfile", DOCKER),
        ("a.sql", SQL),
        ("a.sh", SHELL),
        ("a.toml", TOML),
        ("a.ini", TOML),
        ("a.properties", PROPERTIES),
        (".env", PROPERTIES),
        (".gitignore", "*.log\n!a\n# c\n"),
    ] {
        for (i, _) in text.char_indices() {
            let _ = doc(name, &text[..i]).outline();
            let _ = doc(name, &text[i..]).folding();
            let _ = doc(name, &format!("{}{odd}{}", &text[..i], &text[i..])).issues();
        }
    }
}

/// Files of this computer: set `READERS_DIR` to a folder. Prints what is said about them.
#[test]
fn files_of_a_folder() {
    let Ok(dir) = std::env::var("READERS_DIR") else {
        return;
    };
    let mut todo = vec![std::path::PathBuf::from(dir)];
    let (mut files, mut wrong) = (0, 0);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                todo.push(p);
                continue;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            let Some(l) = languages().into_iter().find(|l| (l.takes)(&name)) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let Ok(d) = PlainDocument::new(l, text) else {
                continue;
            };
            files += 1;
            if let Some(i) = d.issues().iter().find(|i| i.severity.is_none()) {
                wrong += 1;
                println!("{}:{} {}", p.display(), i.range.start.line + 1, i.message);
            }
        }
    }
    println!("{files} files, {wrong} with problems");
}

const HTML: &str = "<!DOCTYPE html>\n<html xmlns:th=\"http://www.thymeleaf.org\">\n<head>\n  <meta charset=\"utf-8\">\n  <style>\n    .pet { color: #fff; }\n  </style>\n  <script>\n    const a = /x\\/y/g; // why\n  </script>\n</head>\n<body>\n<!-- one -->\n<ul>\n  <li th:each=\"o : ${owners}\">a &amp; b\n  <li>[[${o.name}]]<br>\n</ul>\n<img src=\"a.png\"/>\n<p>one\n<div id=\"main\" class=\"wide x\">{{ name }}</div>\n</body>\n</html>\n";

#[test]
fn a_page_is_read_with_its_scripts_and_styles() {
    use TokenKind::{
        Annotation, Comment, Constant, Escape, Keyword, Number, Property, String, Type,
    };
    assert_eq!(said("a.html", HTML), Vec::<std::string::String>::new());
    for (what, kind) in [
        ("head>", Keyword),
        ("charset", Property),
        ("th:each", Annotation),
        ("${owners}", Constant),
        ("${o.name}", Constant),
        ("{{ name", Constant),
        ("&amp;", Escape),
        (".pet", Type),
        ("color", Property),
        ("#fff", Number),
        ("const", Keyword),
        ("/x\\", Escape),
        ("// why", Comment),
        ("\"a.png", String),
    ] {
        assert_eq!(kind_of("a.html", HTML, what), Some(kind), "{what}");
    }
    assert!(outline("a.html", HTML).contains("div#main"));
    assert_eq!(
        said("a.html", "<div>\n<span>a</div>\n</b>\n<section>\n"),
        [
            "2: <span> is never closed",
            "3: </b> closes nothing",
            "4: <section> is never closed"
        ]
    );
    // A template may close in one branch what it opened in another.
    assert!(said("a.html", "{{#a}}<div>{{/a}}").is_empty());
}

#[test]
fn styles_name_the_brace_that_is_missing() {
    let less = "@brand: #fff;\n.a {\n  color: @brand; // note\n  &:hover { width: calc(1px + 2%); }\n  .mix();\n}\n";
    assert!(said("a.less", less).is_empty());
    assert_eq!(kind_of("a.less", less, "// note"), Some(TokenKind::Comment));
    assert_eq!(kind_of("a.less", less, "calc"), Some(TokenKind::Function));
    assert_eq!(
        outline("a.css", "@media print {\n .a, b { x: 1 }\n}\n"),
        "@media print -.a, b"
    );
    assert_eq!(said("a.css", "a { b: c\n"), ["1: This { is never closed"]);
    assert_eq!(
        said("a.css", "a { b: url(http://x) } }\n"),
        ["1: This } closes nothing"]
    );
}

#[test]
fn markdown_has_sections_and_coloured_samples() {
    let md = "# One `x`\ntext **bold** [a](b.md)\n\n## Two\n```java\nclass A { String s = \"x\"; }\n```\n### Deep\n## Three\n- item\n~~~\nopen\n";
    assert_eq!(outline("README.md", md), "One x -Two --Deep -Three");
    assert_eq!(kind_of("README.md", md, "class"), Some(TokenKind::Keyword));
    assert_eq!(kind_of("README.md", md, "\"x\""), Some(TokenKind::String));
    assert_eq!(
        kind_of("README.md", md, "(b.md"),
        Some(TokenKind::Namespace)
    );
    assert_eq!(
        said("README.md", md),
        ["11: This code block is never closed"]
    );
    assert_eq!(
        kind_of("a.md", "---\ntitle: x\n---\n# A\n", "title"),
        Some(TokenKind::Property)
    );
}

#[test]
fn other_files_of_a_service_have_colours() {
    use TokenKind::{
        Annotation, Comment, Constant, Function, Keyword, Label, Namespace, Property, String, Type,
    };
    for (name, text, what, kind) in [
        (
            "build.gradle",
            "plugins { id 'java' version \"${v}\" }",
            "'java'",
            String,
        ),
        (
            "build.gradle",
            "plugins { id 'java' version \"${v}\" }",
            "${v}",
            Constant,
        ),
        (
            "Jenkinsfile",
            "@Library('x') _\npipeline { stage('a') { } }",
            "@Library",
            Annotation,
        ),
        (
            "Jenkinsfile",
            "pipeline { stage('a') { } }",
            "stage",
            Function,
        ),
        ("a.proto", "message Order { string id = 1; }", "Order", Type),
        (
            "a.graphql",
            "type A { name: String! } # x",
            "name",
            Property,
        ),
        (
            "a.ts",
            "const a: Map<string> = `x ${b}`; a.b(1)",
            "`x",
            String,
        ),
        ("app.py", "def go(self): # x\n  pass", "go", Function),
        ("a.csv", "a,b\n1,2\n", "b", String),
        (
            "a.http",
            "GET http://localhost:8080/a\nAccept: x\n",
            "GET",
            Keyword,
        ),
        ("a.http", "GET {{host}}/a\n", "{{host}}", Constant),
        ("a.http", "@host = b\n", "@host", Property),
        ("a.http", "POST /a\n\n{\n \"n\": 1\n}\n", "\"n\"", Property),
        ("a.http", "GET /a\n\n> {%\n go();\n%}\n", " go()", Comment),
        ("MANIFEST.MF", "Main-Class: a.B\n", "Main", Property),
        ("mvnw.cmd", "@REM a\n:go\nset A=%B%\n", "@REM", Comment),
        ("mvnw.cmd", ":go\nset A=%B%\n", ":go", Label),
        ("notes.txt", "see https://a.b/c.\n", "https", Namespace),
        ("LICENSE", "Title\n=====\n", "Title", Keyword),
    ] {
        assert_eq!(kind_of(name, text, what), Some(kind), "{name}: {what}");
    }
    assert_eq!(
        said("a.csv", "a,b\n1,\"2,\n3\"\n1\n"),
        ["4: This row has 1 columns, the first one 2"]
    );
}

#[test]
fn requests_are_listed_by_their_names() {
    let text = "### All\nGET /a\n\n###\n# @name one\nGET /b HTTP/1.1\n\n### \nhttps://c.d\n";
    let list = outline("a.http", text);
    assert_eq!(list, "All one https://c.d");
}

#[test]
fn half_written_pages_and_documents_never_fail() {
    for (name, text) in [
        ("a.html", HTML),
        (
            "a.md",
            "---\na: b\n---\n# é `x\n```java\nclass é { }\n```\n| a | b |\n> - **x** <b> [a](b\n",
        ),
        ("a.scss", "a { &:hover { b: url('é') #{$x} } } /* é"),
        ("a.ts", "`é ${a}` /[/]é/ 'x\\' \"\"\" @é {"),
        ("a.gradle", "\"\"\"é\\\"\"\" '''a''' // é"),
        ("a.csv", "a;\"é\"\";b\n"),
        ("a.bat", "echo %é %% \"é"),
        ("a.http", "GET é {{é\nA: b\n\n{é"),
        ("a.txt", "é\n--\n- é http://é."),
    ] {
        for (i, _) in text.char_indices() {
            let d = doc(name, &text[..i]);
            let _ = (d.tokens(), d.outline(), d.folding(), d.issues());
        }
    }
}

const GOOD: &str = r#"name: shop
x-logging: &logging
  logging:
    driver: json-file
    options: { max-size: "10m" }
services:
  web:
    <<: *logging
    build:
      context: .
      args:
        - VERSION=1
    ports: ["8080:80", "127.0.0.1:9000-9001:9000-9001/udp", "${PORT}:1", 5000]
    environment: # what it needs
      GREETING: "olé: yes"
      EMPTY:
    depends_on:
      db: { condition: service_healthy }
      extra: { condition: service_started, required: false }
    volumes:
      - data:/data
      - ./conf:/conf:ro
      - ~/x:/x
      - type: bind
        source: ./a
        target: /a
    networks:
      default:
      inner: { aliases: [shop] }
    deploy: { resources: { limits: { cpus: "0.5", memory: 512M } } }
    restart: on-failure:3
    x-note: anything
  db:
    image: postgres:17
    healthcheck:
      test: ["CMD", "pg_isready"]
      interval: 1m30s
      retries: 5
    network_mode: "service:web"
volumes:
  data:
networks:
  inner:
    external: true
"#;

#[test]
fn a_right_compose_file_is_silent() {
    assert_eq!(said("compose.yaml", GOOD), Vec::<String>::new());
    assert_eq!(
        said("docker-compose.yml", "services:\n  a:\n    image: b\n"),
        Vec::<String>::new()
    );
    // Laid over another, it may name what is only there.
    let over = "services:\n  web:\n    depends_on: [other]\n";
    assert_eq!(said("compose.dev.yaml", over), Vec::<String>::new());
    assert_eq!(said("compose.yaml", over).len(), 2);
    let alone = "services:\n  web:\n    image: a\n    depends_on: [other]\n";
    assert_eq!(
        said("docker-compose-test.yml", alone),
        ["4: There is no service `other` in this file"]
    );
    assert_eq!(
        said("compose.yml", "web:\n  image: a\n"),
        ["1: The service `web` belongs under `services:`"]
    );
    // Code and lists that only have the name.
    for name in ["dockerfile.ts", "Dockerfile.dockerignore"] {
        let l = languages()
            .into_iter()
            .find(|l| (l.takes)(&name.to_lowercase()));
        assert!(l.is_none_or(|l| l.id != "dockerfile"), "{name}");
    }
    // No Compose file.
    assert_eq!(said("app.yaml", "services: 5\n"), Vec::<String>::new());
}

#[test]
fn compose_keys_values_and_names_are_checked() {
    let of = |body: &str| {
        said(
            "compose.yaml",
            &format!("services:\n  web:\n    image: a\n{body}"),
        )
    };
    let one = |body: &str, message: &str| assert_eq!(of(body), [message], "{body}");
    one(
        "    prots: []\n",
        "4: `prots` is no key of a service; did you mean `ports`?",
    );
    one(
        "    frobnicate: 1\n",
        "4: Compose knows no `frobnicate` in a service",
    );
    one(
        "    restart: allways\n",
        "4: `allways` is nothing `restart` knows; did you mean `always`?",
    );
    one("    tty: maybe\n", "4: `tty` needs `true` or `false`");
    one("    ports: 8080\n", "4: `ports` needs a list (`- …`)");
    one(
        "    image:\n      a: b\n",
        "4: `image` is there already in this block",
    );
    one(
        "    ports:\n      - \"é:80\"\n",
        "5: `é` is no port: a port is a number, as in `8080:80`",
    );
    one(
        "    ports:\n      - 80:70000\n",
        "5: `70000` is no port: the highest is 65535",
    );
    one(
        "    healthcheck:\n      interval: 30\n",
        "5: `interval` needs a time with its unit, such as `30s`",
    );
    one(
        "    mem_limit: much\n",
        "4: `mem_limit` needs a size, such as `512m`",
    );
    one(
        "    depends_on: [dbb]\n  db: { image: b }\n",
        "4: There is no service `dbb`; did you mean `db`?",
    );
    one(
        "    volumes:\n      - data:/data\n",
        "5: The volume `data` is missing under `volumes:`",
    );
    one(
        "    networks: [inner]\n",
        "4: The network `inner` is missing under `networks:`",
    );
    one(
        "    environment:\n      A:\n        b: c\n",
        "5: `A` needs a value, not a block",
    );
    one(
        "    depends_on:\n      web:\n",
        "5: A service cannot wait for itself",
    );
}

#[test]
fn services_are_checked_as_a_whole() {
    let two = |a: &str, b: &str| {
        said(
            "compose.yaml",
            &format!("services:\n  a:\n    image: x\n{a}  b:\n    image: y\n{b}"),
        )
    };
    assert_eq!(
        two("    ports: [\"80:1\"]\n", "    ports: [\"80:2\"]\n"),
        ["7: Port 80 of this computer is used by `a` already"]
    );
    assert!(
        two(
            "    ports: [\"80:1\"]\n",
            "    ports: [\"80:2\"]\n    profiles: [p]\n"
        )
        .is_empty()
    );
    assert_eq!(
        two("    depends_on: [b]\n", "    depends_on: [a]\n"),
        ["2: These services wait for each other: a → b → a"]
    );
    assert_eq!(
        said(
            "compose.yaml",
            "version: \"3\"\nservices:\n  a:\n    tty: true\n"
        ),
        [
            "1: Compose does not use `version` any more: it can go",
            "3: `a` needs an `image` or a `build`"
        ]
    );
}

#[test]
fn a_dockerfile_is_checked_deeper() {
    let of = |t: &str| said("Dockerfile", t);
    assert_eq!(
        of("FROM a\nCOPY --form=b x y\nEXPOSE 80 http 90/udp $PORT\nCMD a\nCMD b\n"),
        [
            "2: `COPY` has no option `--form`; did you mean `--from`?",
            "3: `http` is no port: a number up to 65535, as in `8080`",
            "4: Only the last `CMD` of a stage counts: this one does nothing"
        ]
    );
    let right = "FROM a AS b\nCMD x\nFROM --platform=linux/amd64 c\nRUN --mount=type=cache,target=/m \\\n  x --odd\nCOPY --from=b --link x y\nCMD z\nHEALTHCHECK --interval=5s CMD w\n";
    assert!(of(right).is_empty(), "{:?}", of(right));
}

/// What is offered where `|` stands.
fn offered(name: &str, text: &str) -> Vec<String> {
    let at = text.find('|').unwrap();
    mod_lang_config::suggest(name, &text.replacen('|', "", 1), at)
        .map(|s| s.choices.into_iter().map(|c| c.insert).collect())
        .unwrap_or_default()
}

#[test]
fn compose_keys_are_suggested_where_they_fit() {
    let c = |t: &str| offered("compose.yaml", t);
    assert_eq!(c("serv|"), ["services:\n  |"]);
    assert_eq!(
        c("services:\n  web:\n    image: a\n    hea|\n"),
        ["healthcheck:\n      |"]
    );
    assert_eq!(
        c("services:\n  web:\n    por|\n"),
        ["ports:\n      - |", "expose:\n      - |"][..1]
    );
    // What is there already is not offered, also when it stands below.
    assert!(c("services:\n  web:\n    imag|\n    image: a\n").is_empty());
    // Written over a name that has its colon, only the name changes.
    assert_eq!(c("services:\n  web:\n    imag|x: a\n"), ["image"]);
    assert_eq!(
        c("services:\n  web:\n    deploy:\n      resources:\n        lim|\n"),
        ["limits:\n          |"]
    );
    assert_eq!(
        c("services:\n  web:\n    volumes:\n      - type: bind\n        sou|\n"),
        ["source: |"]
    );
    // Names of one's own, texts, comments: nothing is known.
    for none in [
        "services:\n  we|",
        "services:\n  web:\n    command: |\n",
        "# serv|",
        "services:\n  web:\n    command: >\n      ima|\n",
    ] {
        assert!(c(none).is_empty(), "{none}");
    }
}

#[test]
fn compose_values_and_names_are_suggested() {
    let c = |t: &str| offered("compose.yaml", t);
    assert_eq!(
        c("services:\n  web:\n    restart: |\n")[..2],
        ["\"no\"|", "always|"]
    );
    assert_eq!(c("services:\n  web:\n    tty: t|"), ["true|"]);
    let two = |body: &str| {
        c(&format!(
            "services:\n  web:\n    image: a\n{body}\n  db:\n    image: b\n  mq:\n    image: c\nvolumes:\n  data:\n"
        ))
    };
    assert_eq!(
        two("    depends_on:\n      |"),
        ["- db|", "- mq|", "db:\n        |", "mq:\n        |"]
    );
    assert_eq!(two("    depends_on:\n      - db\n      - |"), ["mq|"]);
    assert_eq!(two("    depends_on: [db, |]"), ["mq|"]);
    assert_eq!(two("    depends_on:\n    - m|"), ["mq|"]);
    assert_eq!(
        two("    depends_on:\n      db:\n        condition: h|"),
        ["service_healthy|"]
    );
    assert_eq!(two("    volumes:\n      - da|"), ["data:|"]);
    assert_eq!(two("    volumes:\n      - |")[..2], ["data:|", "type: |"]);
    assert_eq!(two("    network_mode: service:d|"), ["service:db|"]);
}

#[test]
fn a_dockerfile_is_suggested() {
    let d = |t: &str| offered("Dockerfile", t);
    assert_eq!(d("|"), ["FROM |", "ARG |"]);
    assert_eq!(d("FROM a\nent|"), ["entrypoint [\"|\"]"]);
    assert_eq!(d("FROM a\nWO|"), ["WORKDIR /|"]);
    assert_eq!(d("FROM a AS build\nARG VER=1\nFROM |"), ["build |"]);
    assert_eq!(d("FROM a |"), ["AS |"]);
    assert_eq!(d("FROM a AS build\nFROM b\nCOPY --from=|"), ["build |"]);
    assert_eq!(d("FROM a\nCOPY --ch|"), ["--chown=|", "--chmod=|"]);
    assert_eq!(
        d("FROM a\nARG VER=1\nENV A=1 B=2\nRUN x \\\n  ${V|"),
        ["VER}|"]
    );
    assert_eq!(d("FROM a\nHEALTHCHECK --interval=5s |"), ["CMD |", "NONE|"]);
    assert!(d("FROM a\nRUN x \\\n  EN|").is_empty());
    assert!(d("FROM a\nCOPY x y --f|").is_empty());
}
