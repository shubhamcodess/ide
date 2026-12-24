import { describe, expect, it } from "vitest";
import {
  blank,
  fromCurl,
  headersIn,
  kindOf,
  laidOut,
  namesIn,
  notJson,
  pair,
  paramsOf,
  pretty,
  prettyXml,
  shellWords,
  toCurl,
  withParams,
} from "../core/httpText";
import { partsOf } from "../kit/CodeBox";
import { fileOf } from "../views/requestAnswer";

describe("the address", () => {
  it("has its parameters in a table, and back", () => {
    const url = "/a/{id}?q=a%20b&on&u={{who}}#end";
    expect(paramsOf(url).map((p) => [p.name, p.value])).toEqual([
      ["q", "a b"],
      ["on", ""],
      ["u", "{{who}}"],
    ]);
    expect(withParams(url, [pair("x", "1&2=3"), pair("u", "{{who}}")])).toBe(
      "/a/{id}?x=1%262=3&u={{who}}#end",
    );
    expect(withParams(url, [])).toBe("/a/{id}#end");
  });
  it("names what has to be filled in, but no variables", () => {
    expect(namesIn("{{host}}/a/{id}/{code:[a-z]{2}}/{*rest}?x={y}")).toEqual([
      "id",
      "code",
      "rest",
    ]);
  });
});

describe("texts laid out", () => {
  it("moves JSON without reading its numbers", () => {
    const t = '{"id":1234567890123456789,"a":[],"b":{ },"c":[1.10,"x, {y}\\""],"d":null}';
    expect(pretty(t)).toBe(
      '{\n  "id": 1234567890123456789,\n  "a": [],\n  "b": {},\n  "c": [\n    1.10,\n    "x, {y}\\""\n  ],\n  "d": null\n}',
    );
    expect(pretty(pretty(t))).toBe(pretty(t));
    expect(pretty("{no")).toBe("{no");
    expect(notJson('{"a": {{n}}}')).toBe("");
    expect(notJson('{"a": }')).not.toBe("");
  });
  it("puts one element of XML on a line, and leaves mixed text alone", () => {
    expect(prettyXml('<?xml version="1.0"?><a><b x="1">t</b><c/><d></d></a>')).toBe(
      '<?xml version="1.0"?>\n<a>\n  <b x="1">t</b>\n  <c/>\n  <d></d>\n</a>',
    );
    expect(prettyXml("<p>one <b>two</b> three</p>")).toBe("<p>one <b>two</b> three</p>");
    expect(laidOut("text/html", "<p><b>x</b></p>")).toBe("<p><b>x</b></p>");
    expect(kindOf("application/problem+json", "")).toBe("json");
    expect(kindOf("", "[1]")).toBe("json");
  });
  it("colours names, texts, numbers and variables", () => {
    const t = '{"a": "b", "n": -1.5, "v": {{x}}, "t": true}';
    expect(partsOf("json", t).map((p) => [t.slice(p.from, p.to), p.cls])).toEqual([
      ['"a"', "t-property"],
      ['"b"', "t-string"],
      ['"n"', "t-property"],
      ["-1.5", "t-number"],
      ['"v"', "t-property"],
      ["{{x}}", "t-param"],
      ['"t"', "t-property"],
      ["true", "t-constant"],
    ]);
  });
});

describe("curl", () => {
  it("is read as a browser copies it", () => {
    const r = fromCurl(
      `curl 'https://a.b/o?x=1' \\\n  -H 'accept: */*' -H 'Authorization: Bearer abc' \\\n  --data-raw $'{"n":"it\\'s"}' -H 'content-type: application/json' --compressed`,
    );
    expect(r).toMatchObject({
      method: "POST",
      url: "https://a.b/o?x=1",
      auth: { kind: "bearer", secret: "abc" },
      body: { kind: "json", text: '{\n  "n": "it\'s"\n}' },
    });
    expect(r?.headers.map((h) => h.name)).toEqual(["accept", "content-type"]);
  });
  it("is read with short options, forms and files", () => {
    expect(fromCurl("curl -sSL -u me:pw -XDELETE localhost:8080/x")).toMatchObject({
      method: "DELETE",
      url: "localhost:8080/x",
      follow: true,
      auth: { kind: "basic", user: "me", secret: "pw" },
    });
    expect(fromCurl("curl -d a=1 -d b=2 http://x")?.body.fields.length).toBe(2);
    expect(fromCurl("curl -F f=@/tmp/a.png -F n=1 http://x")?.body).toMatchObject({
      kind: "files",
      fields: [{ name: "f", value: "/tmp/a.png", file: true }, { name: "n" }],
    });
    expect(fromCurl("-G curl")).toBeNull();
    expect(fromCurl("curl -G -d q=1 http://x")?.url).toBe("http://x?q=1");
  });
  it("is written so that it can be read again, without what is kept", () => {
    const r = blank({
      method: "PUT",
      url: "/o/{id}?q={{q}}",
      path: { id: "7" },
      headers: [pair("X-A", "it's"), { ...pair("X-Off"), on: false }],
      auth: { kind: "bearer", user: "", name: "", secret: "(kept)", query: false },
      body: { kind: "json", text: '{"a": 1}', fields: [] },
    });
    const text = toCurl(r, "http://localhost:8080", { q: "tea" });
    expect(text).not.toContain("(kept)");
    const again = fromCurl(text);
    expect(again).toMatchObject({ method: "PUT", url: "http://localhost:8080/o/7?q=tea" });
    expect(again?.headers[0]).toMatchObject({ name: "X-A", value: "it's" });
    expect(pretty(again?.body.text ?? "")).toBe('{\n  "a": 1\n}');
  });
  it("splits words as a shell does", () => {
    expect(shellWords(`a "b \\"c" 'd e'f $'g\\nh' i\\ j`)).toEqual([
      "a",
      'b "c',
      "d ef",
      "g\nh",
      "i j",
    ]);
  });
});

it("reads headers that are pasted, and names files", () => {
  expect(headersIn("A: 1\nnothing\nX-B:  c:d ").map((h) => [h.name, h.value])).toEqual([
    ["A", "1"],
    ["X-B", "c:d"],
  ]);
  expect(fileOf("http://x/a/orders?x=1", "application/json", "json")).toBe("orders.json");
  expect(fileOf("/vets.json", "", "json")).toBe("vets.json");
  expect(fileOf("/", "text/html", "xml")).toBe("answer.html");
});
