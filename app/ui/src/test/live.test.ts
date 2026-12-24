import { describe, expect, it } from "vitest";
import { bytes, share } from "../core/units";
import { READ } from "../editor/springLive";
import { type Call, callRows } from "../views/performance";
import { gaps, headersIn, pretty } from "../views/request";
import { todoIn } from "../views/todo";

describe("what a running application says", () => {
  it("shows the setting that counts, and which are overridden", () => {
    const [profiles, first, second] = READ.env({
      activeProfiles: ["dev"],
      propertySources: [
        { name: "systemProperties", properties: { "server.port": { value: "9000" } } },
        {
          name: "Config resource 'class path resource [application.yml]' via location 'x'",
          properties: {
            "server.port": {
              value: 8080,
              origin: "class path resource [application.yml] - 3:9",
            },
            "a.b": { value: "******", origin: "class path resource [application.yml] - 5:9" },
          },
        },
      ],
    });
    expect(profiles?.lines[0]?.text).toBe("dev");
    expect(first?.lines[0]).toMatchObject({ meta: "9000", note: "" });
    expect(second?.lines.map((l) => l.note)).toEqual(["overridden", "application.yml:5"]);
  });
  it("puts the person's beans before the framework's", () => {
    const [app] = READ.beans({
      contexts: {
        shop: {
          beans: {
            a: { scope: "singleton", type: "org.springframework.X", dependencies: [] },
            z: { scope: "singleton", type: "com.corp.Price$$SpringCGLIB$$0", dependencies: ["a"] },
          },
        },
      },
    });
    expect(app?.lines.map((l) => l.text)).toEqual(["z", "a"]);
    expect(app?.lines[0]).toMatchObject({ type: "com.corp.Price", note: "needs 1" });
  });
  it("names what is down", () => {
    const [h] = READ.health({
      status: "DOWN",
      components: { db: { status: "DOWN", details: { error: "refused" } } },
    });
    expect(h?.lines[1]).toMatchObject({ text: "db", bad: true, meta: "error: refused" });
  });
});

describe("requests", () => {
  it("reads headers, names what is not filled in, and lays JSON out", () => {
    expect(headersIn("A: 1\nnothing\nX-B:  c:d ")).toEqual({ A: "1", "X-B": "c:d" });
    expect(gaps("/a/{id}/b/{n}")).toEqual(["{id}", "{n}"]);
    expect(pretty('{"a":1}')).toBe('{\n  "a": 1\n}');
    expect(pretty("{no")).toBe("{no");
  });
});

describe("lists", () => {
  it("opens the way to where the time goes", () => {
    const c = (method: string, total: number, calls: Call[] = []): Call => ({
      class: "A",
      method,
      line: 1,
      own: 0,
      total,
      calls,
    });
    const tree = [c("run", 100, [c("hot", 90, [c("leaf", 90)]), c("cold", 10, [c("x", 10)])])];
    expect(callRows(tree, 100, new Set()).map((r) => r.call.method)).toEqual([
      "run",
      "hot",
      "leaf",
      "cold",
    ]);
    expect(callRows(tree, 100, new Set(["/A.run"])).length).toBe(1);
  });
  it("takes the words of a mark", () => {
    expect(todoIn("  // TODO: ask twice", 5)).toEqual({ kind: "TODO", text: "ask twice" });
    expect(todoIn("/* FIXME(sam) wrong */", 3)).toEqual({ kind: "FIXME", text: "(sam) wrong" });
  });
  it("writes sizes and shares shortly", () => {
    expect([bytes(12), bytes(1500), bytes(25e6), bytes(1.2e9)]).toEqual([
      "12 B",
      "1.5 KB",
      "25 MB",
      "1.2 GB",
    ]);
    expect([share(1, 200), share(50, 100), share(0, 0)]).toEqual(["0.5%", "50%", "0%"]);
  });
});
