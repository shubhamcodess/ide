import { Text } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import {
  envsIn,
  fromAnswer,
  inJson,
  namesOf,
  readHttp,
  requestAt,
  taken,
  toHttp,
} from "../core/httpFile";
import { blank, KEPT, pair } from "../core/httpText";
import { asFile } from "../core/openapi";
import { spotsOf } from "../editor/apiCode";
import { isApi } from "../editor/httpKind";

const FILE = `@host = http://localhost:8080
@id=7

### Sign in
# @name login
POST {{host}}/login HTTP/1.1
Content-Type: application/json
// who asks
Accept: */*

{
  "name": "{{user}}"
}

> {%
  client.global.set("token", response.body.items[0].token);
%}

### All orders
GET {{host}}/orders
    ?page=1
    &size={{size}}
Authorization: Bearer {{token}}

###
https://example.com/a b
###

DELETE /orders/1
Host: localhost:9090
Authorization: Basic ann s3c
`;

describe("a file of requests", () => {
  it("is read as other tools write it", () => {
    const f = readHttp(FILE);
    expect(f.wrong).toEqual([]);
    expect(f.vars.map((v) => [v.name, v.value])).toEqual([
      ["host", "http://localhost:8080"],
      ["id", "7"],
    ]);
    const [login, all, plain, gone] = f.requests;
    expect([login?.name, login?.line, login?.req.method, login?.req.url]).toEqual([
      "login",
      6,
      "POST",
      "{{host}}/login",
    ]);
    expect(login?.req.headers.map((h) => h.name)).toEqual(["Content-Type", "Accept"]);
    expect(login?.req.body).toMatchObject({ kind: "json", text: '{\n  "name": "{{user}}"\n}' });
    expect(login?.takes).toEqual([{ name: "token", from: "body.items[0].token" }]);
    expect(all?.req.url).toBe("{{host}}/orders?page=1&size={{size}}");
    expect(all?.req.auth).toMatchObject({ kind: "bearer", secret: "{{token}}" });
    expect(plain?.req).toMatchObject({ method: "GET", url: "https://example.com/a%20b" });
    expect(gone?.req.url).toBe("http://localhost:9090/orders/1");
    expect(gone?.req.auth).toMatchObject({ kind: "basic", user: "ann", secret: "s3c" });
    expect(requestAt(f, 4)?.name).toBe("login");
    expect(requestAt(f, 14)?.name).toBe("login");
    expect(requestAt(f, 22)?.title).toBe("All orders");
  });

  it("has forms and files, which lie beside it", () => {
    const f = readHttp(
      `POST http://a/form
Content-Type: application/x-www-form-urlencoded

a = 1 &
b=x%20y

###
POST http://a/up
Content-Type: multipart/form-data; boundary=XX

--XX
Content-Disposition: form-data; name="about"
Content-Type: application/json

{"a": 1}
--XX
Content-Disposition: form-data; name="photo"; filename="p.png"

< ../p.png
--XX--

###
PUT http://a/raw

< ./body.json
`,
      "/w/http",
    );
    expect(f.requests[0]?.req.body.fields.map((p) => [p.name, p.value])).toEqual([
      ["a", "1"],
      ["b", "x y"],
    ]);
    expect(f.requests[1]?.req.body.fields).toEqual([
      { ...pair("about", '{"a": 1}'), type: "application/json" },
      { ...pair("photo", "/w/p.png"), file: true },
    ]);
    expect(f.requests[1]?.req.headers).toEqual([]);
    expect(f.requests[2]?.req.body).toMatchObject({ kind: "file", text: "/w/http/body.json" });
  });

  it("says what it does not do", () => {
    const say = (t: string) => readHttp(t).wrong.map((w) => `${w.line} ${w.message}`);
    expect(say("GET http://a\n\n> {% client.test('x', () => {}) %}\n")[0]).toMatch(/^3 Scripts/);
    expect(say("< {%\n x\n%}\nGET http://a\n")).toEqual(["1 Scripts are not run."]);
    expect(say("GRAPHQL http://a\n")[0]).toContain("GRAPHQL requests are not supported");
    expect(say("hello\n")[0]).toContain("begins with its method");
    expect(say("GET http://a\nwhat\n")[0]).toMatch(/^2 A header/);
    expect(readHttp("").requests).toEqual([]);
    for (let n = 0; n < FILE.length; n += 3) readHttp(FILE.slice(0, n));
  });

  it("comes back as it was written", () => {
    const f = readHttp(FILE).requests.map((r) => r.req);
    const again = readHttp(f.map((r) => toHttp(r)).join("\n")).requests.map((r) => r.req);
    expect(again.map((r) => ({ ...r, name: "" }))).toEqual(f.map((r) => ({ ...r, name: "" })));
    const r = blank({
      method: "PUT",
      url: "/pets/{id}/{code:[a-z]{2}}?q={{q}}",
      path: { id: "a b" },
      off: [pair("since", "1")],
      auth: { kind: "bearer", user: "", name: "", secret: KEPT, query: false },
      body: { kind: "form", text: "", fields: [pair("a", "1&2")] },
    });
    expect(toHttp(r, "{{baseUrl}}", "Pet")).toBe(
      "### Pet\n# Also: since=1\nPUT {{baseUrl}}/pets/a%20b/{{code}}?q={{q}}\nAuthorization: Bearer {{token}}\nContent-Type: application/x-www-form-urlencoded\n\na=1%262\n",
    );
  });
});

describe("an OpenAPI description", () => {
  const at = (t: string) =>
    spotsOf(Text.of(t.split("\n"))).map((s) => `${s.line} ${s.method} ${s.path}`);
  it("has a mark at each operation, in YAML and JSON", () => {
    expect(
      isApi("a.yaml", "# x\nopenapi: 3.0.1\n") && isApi("a.json", '{\n "swagger": "2.0"'),
    ).toBe(true);
    expect(isApi("a.yaml", "apiVersion: v1\n") || isApi("a.java", "openapi: 3")).toBe(false);
    expect(
      at(
        "openapi: 3.0.0\npaths:\n  /a/{id}:\n    parameters:\n      - get: 1\n    get:\n      responses:\n        get: x\n    'post': {}\n  /b:\n    get: {}\ncomponents:\n  get: 1\n",
      ),
    ).toEqual(["2  ", "6 get /a/{id}", "9 post /a/{id}", "11 get /b"]);
    expect(
      at(
        '{\n  "swagger": "2.0",\n  "paths": {\n    "/a": {\n      "get": {\n        "x": 1\n      }\n    }\n  }\n}',
      ),
    ).toEqual(["3  ", "5 get /a"]);
  });
  it("is written as a file", () => {
    const request = blank({ method: "GET", url: "/a/{id}", path: { id: "1" }, name: "One" });
    const o = { path: "/a/{id}", tag: "", summary: "", deprecated: false, request };
    const text = asFile({ title: "Shop", servers: [], prefix: "", operations: [o] }, "http://h");
    expect(text).toBe("# Shop\n@baseUrl = http://h\n\n### One\nGET {{baseUrl}}/a/1\n");
    expect(readHttp(text)).toMatchObject({ wrong: [], vars: [{ name: "baseUrl" }] });
  });
});

describe("values for it", () => {
  const came = {
    headers: [["X-Id", "9"]] as [string, string][],
    body: '{"a":[{"id":1234567890123456789,"n":"x"}],"o":{"k":1}}',
  };
  it("come from answers", () => {
    expect(inJson(came.body, "$.a[0].id")).toBe("1234567890123456789");
    expect(inJson(came.body, ".o")).toBe('{"k":1}');
    expect(inJson(came.body, "$.z.y")).toBeUndefined();
    expect(taken({ name: "x", from: "header:x-id" }, came)).toBe("9");
    const of = (n: string) => (n === "login" ? came : undefined);
    expect(fromAnswer("login.response.body.$.a[0].n", of)).toBe("x");
    expect(fromAnswer("login.response.headers.X-Id", of)).toBe("9");
    expect(fromAnswer("other.response.body.$.a", of)).toBeUndefined();
  });
  it("come from the files of environments", () => {
    const e = envsIn(
      '{"dev": {"host": "h", "n": 1}, "$shared": {"v": "1"}}',
      '{"dev": {"token": "t"}}',
      "{",
    );
    expect(e).toEqual({ dev: { v: "1", host: "h", n: "1", token: "t" } });
  });
  it("are named with their places", () => {
    expect(namesOf("a {{ b }} {{$random.integer(1, 5)}} {{}}").map((n) => n.name)).toEqual([
      "b",
      "$random.integer(1, 5)",
    ]);
  });
});
