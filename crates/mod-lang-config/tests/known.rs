//! Files known by what is in them: manifests, workflows, OpenAPI.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use mod_lang_config::{about, languages, suggest};

fn said(name: &str, text: &str) -> Vec<String> {
    let l = languages().into_iter().find(|l| (l.takes)(name)).unwrap();
    let r = (l.read)(text);
    r.notes
        .iter()
        .map(|n| {
            let line = text[..n.start].matches('\n').count() + 1;
            format!("{line}: {}", n.message)
        })
        .collect()
}
fn offered(name: &str, text: &str) -> Vec<String> {
    let at = text.find('|').unwrap();
    suggest(name, &text.replacen('|', "", 1), at)
        .map(|s| s.choices.into_iter().map(|c| c.insert).collect())
        .unwrap_or_default()
}

const DEPLOYMENT: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: shop
  labels: { app: shop }
spec:
  replicas: 2
  selector:
    matchLabels:
      app: shop
  template:
    metadata:
      labels:
        app: shop
    spec:
      containers:
        - name: app
          image: example/app:1.0
          env:
            - name: PORT
              value: \"8080\"
          ports:
            - containerPort: 8080
          resources:
            requests: { cpu: 100m, memory: 128Mi }
          readinessProbe:
            httpGet: { path: /health, port: http }
          volumeMounts:
            - { name: files, mountPath: /files }
      volumes:
        - name: files
          emptyDir: {}
---
apiVersion: v1
kind: Service
metadata: { name: shop }
spec:
  selector: { app: shop }
  ports: [{ port: 80, targetPort: http }]
---
apiVersion: example.com/v1
kind: Thing
anything: goes
";

#[test]
fn manifests_are_checked() {
    assert!(
        said("a.yaml", DEPLOYMENT).is_empty(),
        "{:?}",
        said("a.yaml", DEPLOYMENT)
    );
    let bad = DEPLOYMENT
        .replace("replicas: 2", "replicas: two")
        .replace(
            "      app: shop\n  template",
            "      app: store\n  template",
        )
        .replace("value: \"8080\"", "value: 8080")
        .replace("ports:\n            - c", "prots:\n            - c")
        .replace("memory: 128Mi", "memory: 128MB")
        .replace("name: files, m", "name: flies, m")
        .replace("apiVersion: v1", "apiVersion: apps/v1");
    assert_eq!(
        said("a.yaml", &bad),
        [
            "7: `replicas` needs a number",
            "10: The pods below `template` have no label `app: store`: the selector must find them",
            "21: `value` needs a text: put it in quotes",
            "22: `prots` is no key of a container; did you mean `ports`?",
            "25: `memory` needs an amount, such as `500m` or `128Mi`",
            "29: There is no volume `flies`; did you mean `files`?",
            "34: `apiVersion` needs `v1`",
        ]
    );
    // A template of Helm is no manifest yet.
    assert!(said("a.yaml", "apiVersion: v1\nkind: Service\nspce: {{ x }}\n").is_empty());
    assert_eq!(
        said(
            "a.json",
            "{\n \"apiVersion\": \"v1\", \"kind\": \"Pod\",\n \"metadata\": {},\n \"spec\": {\"containers\": [{\"image\": \"a\"}]}\n}"
        ),
        ["4: `name` is missing in a container"]
    );
}

#[test]
fn workflows_are_checked() {
    let right = "name: CI
on:
  push:
    branches: [main]
  pull_request:
permissions:
  contents: read
jobs:
  build:
    runs-on: ubuntu-latest
    strategy:
      matrix:
        java: [17, 21]
    steps:
      - uses: actions/checkout@v4
      - name: Test
        if: ${{ matrix.java == 21 }}
        run: ./mvnw verify
        env:
          A: 1
  ship:
    needs: build
    uses: ./.github/workflows/ship.yml
    secrets: inherit
";
    assert!(
        said("ci.yml", right).is_empty(),
        "{:?}",
        said("ci.yml", right)
    );
    let bad = right
        .replace("needs: build", "needs: biuld")
        .replace("    runs-on: ubuntu-latest\n", "")
        .replace("        run: ./mvnw verify\n", "")
        .replace("contents: read", "contents: reed");
    assert_eq!(
        said("ci.yml", &bad),
        [
            "7: `reed` is nothing `contents` knows; did you mean `read`?",
            "9: A job needs `runs-on`: the machine it runs on",
            "15: A step needs `uses` or `run`",
            "20: There is no job `biuld`; did you mean `build`?",
        ]
    );
}

#[test]
fn openapi_is_checked() {
    let y = "openapi: 3.0.3
info: { title: Shop, version: \"1\" }
paths:
  /orders/{id}:
    get:
      parameters:
        - { name: id, in: path, required: true, schema: { type: strng } }
      responses:
        \"200\":
          description: ok
          content:
            application/json:
              schema: { $ref: \"#/components/schemas/Ordr\" }
components:
  schemas:
    Order: { type: object, properties: { id: { type: string } } }
";
    assert_eq!(
        said("api.yaml", y),
        [
            "7: `strng` is nothing `type` knows; did you mean `string`?",
            "13: There is no `components/schemas/Ordr` in this file",
        ]
    );
    let json = "{\n\"openapi\": \"3.1.0\",\n\"info\": {\"title\": \"a\"},\n\"paths\": {}\n}";
    assert_eq!(
        said("api.json", json),
        ["3: `version` is missing in `info`"]
    );
}

#[test]
fn what_fits_is_offered_and_explained() {
    let k = |t: &str| offered("k8s/a.yaml", t);
    let pod = "apiVersion: v1\nkind: Service\n---\napiVersion: v1\nkind: Pod\nspec:\n";
    assert_eq!(
        k(&format!("{pod}  contai|")),
        [
            "containers:\n    - |",
            "initContainers:\n    - |",
            "ephemeralContainers: |"
        ]
    );
    assert_eq!(
        k(&format!(
            "{pod}  containers:\n    - name: a\n      imagePullPolicy: I|\n"
        )),
        ["IfNotPresent|"]
    );
    assert_eq!(k("apiVersion: apps/v1\nkind: Depl|"), ["Deployment|"]);
    assert!(k("name: a\nkin|").is_empty());
    let w = |t: &str| offered("x/.github/workflows/ci.yml", t);
    assert_eq!(w("jo|"), ["jobs:\n  |"]);
    assert_eq!(
        w("jobs:\n  a:\n    runs-on: x\n  b:\n    needs: |\n")[0],
        "a|"
    );
    let at = DEPLOYMENT.find("containerPort").unwrap() + 3;
    assert_eq!(
        about("a.yaml", DEPLOYMENT, at).as_deref(),
        Some("The port it listens on")
    );
    assert_eq!(about("a.yaml", DEPLOYMENT, 14), None);
    let c = "services:\n  web:\n    image: a\n";
    let at = c.find("image").unwrap();
    assert!(about("compose.yaml", c, at).is_some());
}
