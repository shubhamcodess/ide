import { describe, expect, it } from "vitest";
import {
  around,
  type Call,
  callRows,
  compareHeaps,
  flame,
  groupThreads,
  lineNote,
  load,
  nameOf,
  ownCalls,
  sayFacts,
  sayMs,
  type Thread,
} from "../core/perf";
import { bytes, share } from "../core/units";
import { READ } from "../editor/springLive";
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

describe("performance", () => {
  const c = (cls: string, total: number, calls: Call[] = [], own = 0): Call => ({
    class: cls,
    method: "m",
    line: 1,
    own,
    total,
    calls,
    ...(cls.startsWith("My") ? { source: `/s/${cls}.java` } : {}),
  });
  const tree = [
    c("Thread", 100, [
      c("Tomcat", 90, [c("MyWeb", 80, [c("Proxy", 80, [c("MyDao", 60, [c("Jdbc", 60)])])])]),
    ]),
  ];
  it("leaves the frameworks out and keeps what they cost", () => {
    const [web] = ownCalls(tree) as [Call];
    expect(web.class).toBe("MyWeb");
    expect(web.calls.map((x) => [x.class, x.total])).toEqual([
      ["MyDao", 60],
      ["Proxy", 20],
    ]);
    expect(web.calls[0]?.calls.map((x) => x.class)).toEqual(["Jdbc"]);
  });
  it("tells who calls and what is called", () => {
    const a = around(tree, { class: "MyDao", method: "m", line: 1 });
    expect(a.callers.map((x) => [x.class, x.total])).toEqual([["Proxy", 60]]);
    expect(a.callees.map((x) => x.class)).toEqual(["Jdbc"]);
  });
  it("lays blocks out, and one over the whole width", () => {
    const all = flame(tree, "");
    expect(all.map((b) => [b.call.class, b.depth, b.wide])).toContainEqual(["MyDao", 4, 0.6]);
    const dao = all.find((b) => b.call.class === "MyDao")?.key ?? "";
    const near = flame(tree, dao);
    expect(near.filter((b) => b.above).length).toBe(4);
    expect(near.find((b) => b.key === dao)?.wide).toBe(1);
  });
  it("names what compilers make as it was written", () => {
    const n = (cls: string, method: string, source?: string) => {
      const x = nameOf({ class: cls, method, ...(source ? { source } : {}) });
      return `${x.at}.${x.method}`;
    };
    expect(n("a.Orders", "lambda$price$3")).toBe("Orders.price (lambda)");
    expect(n("a.AskKt", "main$lambda$0", "/Ask.kt")).toBe("Ask.kt.main (lambda)");
    expect(n("a.Orders$load$2", "invokeSuspend", "/Orders.kt")).toBe("Orders.load (coroutine)");
    expect(n("a.Orders$$SpringCGLIB$$0", "price")).toBe("Orders.price (proxy)");
    expect(n("a.Orders$Line", "<init>")).toBe("Orders.new Line");
    expect(n("a.Orders", "price$default")).toBe("Orders.price");
  });
  it("says times and facts in words", () => {
    expect([sayMs(4.26), sayMs(1650), sayMs(83_000)]).toEqual(["4.3 ms", "1.6 s", "1 min 23 s"]);
    const f = {
      seconds: 12,
      cpu: 34.4,
      cpu_most: 80,
      collections: 1,
      pauses_ms: 4,
      longest_pause_ms: 4,
      heap_most: 0,
      exceptions: 0,
    };
    expect(sayFacts(f, bytes)).toBe(
      "12 s · processor 34%, at most 80% · 1 garbage collection, still for 4.0 ms, longest 4.0 ms",
    );
    expect(lineNote({ line: 1, samples: 38, wait_ms: 1200 }, 100)).toBe("38% · waited 1.2 s");
    expect(lineNote({ line: 1, samples: 0, wait_ms: 20 }, 100)).toBe("");
  });
  it("puts threads of a pool that do the same together", () => {
    const t = (name: string, line: number): Thread => ({
      name,
      state: "WAITING",
      daemon: true,
      cpu_ms: 1,
      frames: [{ class: "A", method: "m", file: "A.java", line }],
    });
    const g = groupThreads([t("exec-1", 1), t("exec-2", 1), t("exec-3", 2), t("main", 1)]);
    expect(g.map((x) => [x.name, x.threads.length])).toEqual([
      ["exec", 2],
      ["exec-3", 1],
      ["main", 1],
    ]);
  });
  it("shows what grew, and the use between two moments", () => {
    const h = (n: number) => ({
      classes: [{ class: "A", count: n, bytes: n * 10 }],
      count: n,
      bytes: 0,
    });
    expect(compareHeaps(h(5), h(2))[0]).toMatchObject({ more: 30, moreCount: 3 });
    expect(compareHeaps(h(5), null)[0]?.more).toBe(0);
    const s = (at_ms: number, cpu_ms: number) => ({ at_ms, cpu_ms, rss_mb: 1, cores: 4 });
    expect(load(s(0, 0), s(1000, 2000))).toBe(50);
  });
});
