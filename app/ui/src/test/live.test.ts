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
import {
  type ConfigValues,
  fileOf,
  type LiveGroup,
  originOf,
  ownBy,
  READ,
  shownWith,
} from "../editor/springLive";
import { rowsOf } from "../views/springRunning";
import { todoIn } from "../views/todo";

describe("what a running application says", () => {
  const about = { own: ownBy("com.corp.ShopKt"), context: "/shop", files: [] as ConfigValues[] };
  it("shows the setting that counts, and which are overridden", () => {
    const files: ConfigValues[] = [
      {
        path: "api/src/main/resources/application.yml",
        module: "api",
        entries: [
          { key: "server.port", value: "8080", line: 2, hidden: false },
          { key: "db.password", value: "", line: 4, hidden: true },
          { key: "shop.name", value: "tea", line: 6, hidden: false },
        ],
      },
    ];
    const at = (line: number) => ({
      value: "******",
      origin: `class path resource [application.yml] - ${line}:9`,
    });
    const [profiles, file, jvm] = READ.env(
      {
        activeProfiles: ["dev"],
        propertySources: [
          { name: "systemProperties", properties: { "server.port": { value: "9000" } } },
          {
            name: "Config resource 'class path resource [application.yml]' via location 'x'",
            properties: { "server.port": at(3), "db.password": at(5), "shop.name": at(7) },
          },
        ],
      },
      { ...about, files },
    );
    expect(profiles?.lines[0]?.text).toBe("dev");
    // The files one writes stand first, although the JVM's word counts more.
    expect([file?.name, jvm?.name, jvm?.quiet]).toEqual([
      "application.yml",
      "JVM properties",
      true,
    ]);
    expect(file?.lines.map((l) => [l.meta, l.note, !!l.dim])).toEqual([
      ["8080", "overridden by JVM properties", true],
      ["hidden", "line 5", false],
      ["tea", "line 7", false],
    ]);
    expect(jvm?.lines[0]).toMatchObject({ meta: "9000", note: "" });
  });
  it("finds the file Spring names", () => {
    const f = (path: string) => ({ path, module: null, entries: [] });
    const all = [f("a/src/main/resources/application.yml"), f("config/application.yml")];
    expect(fileOf({ file: "application.yml" }, all)).toBe(all[0]);
    expect(fileOf({ file: "/work/shop/config/application.yml" }, all)).toBe(all[1]);
    expect(fileOf({ file: "other.yml" }, all)).toBeUndefined();
    expect(originOf("class path resource [a.yml] from x.jar - 3:9")).toEqual({
      file: "a.yml",
      line: 3,
    });
    expect(originOf('System Environment Property "PATH"')).toBeUndefined();
  });
  it("keeps the person's beans apart, with who needs whom", () => {
    const [own, rest] = READ.beans(
      {
        contexts: {
          shop: {
            beans: {
              a: { scope: "singleton", type: "org.springframework.X", dependencies: [] },
              z: {
                scope: "singleton",
                type: "com.corp.Price$$SpringCGLIB$$0",
                resource: "file [/w/target/classes/com/corp/Price.class]",
                dependencies: ["a", "clock"],
              },
              clock: {
                scope: "singleton",
                type: "java.time.Clock$SystemClock",
                resource: "class path resource [com/corp/Config.class]",
                dependencies: [],
              },
            },
          },
        },
      },
      about,
    );
    expect(own?.lines.map((l) => l.text)).toEqual(["clock", "z"]);
    expect(own?.lines[0]).toMatchObject({ maker: "com.corp.Config", usedBy: ["z"] });
    expect(own?.lines[1]).toMatchObject({ type: "com.corp.Price", note: "needs 2" });
    expect(own?.lines[1]?.maker).toBeUndefined();
    expect(rest).toMatchObject({ quiet: true, lines: [{ text: "a", usedBy: ["z"] }] });
    // An opened bean has them under it; a closed group only its title.
    const rows = rowsOf(
      [own, rest] as LiveGroup[],
      "",
      new Set(),
      new Set([own?.lines[1]?.id ?? ""]),
    );
    expect(rows.map((r) => r.head ?? r.tie?.name ?? r.line?.text)).toEqual([
      "Your beans",
      "clock",
      "z",
      "a",
      "clock",
      "From Spring and libraries",
    ]);
  });
  it("lists addresses with the path they begin with", () => {
    const on = (methods: string[], patterns: string[]) => ({
      requestMappingConditions: { methods, patterns, consumes: [], produces: [], params: [] },
    });
    const [own, rest] = READ.mappings(
      {
        contexts: {
          shop: {
            mappings: {
              servlets: [{ name: "x" }],
              dispatcherServlets: {
                dispatcherServlet: [
                  {
                    handler: "e",
                    details: {
                      ...on([], ["/error"]),
                      handlerMethod: { className: "org.springframework.E", name: "e" },
                    },
                  },
                  {
                    handler: "h",
                    details: {
                      ...on(["GET"], ["/orders/{id}"]),
                      handlerMethod: { className: "com.corp.Orders", name: "one" },
                    },
                  },
                  { handler: "ResourceHttpRequestHandler [x]", predicate: "/**" },
                ],
              },
            },
          },
        },
      },
      about,
    );
    expect(own?.lines).toMatchObject([
      { tag: "GET", text: "/shop/orders/{id}", meta: "Orders.one", method: "one" },
    ]);
    expect(own?.lines[0]?.ask).toEqual({ method: "GET", path: "/shop/orders/{id}" });
    expect(rest?.lines.map((l) => l.text)).toEqual(["/**", "/shop/error"]);
  });
  it("names what is down, also inside a part", () => {
    const [h] = READ.health(
      {
        status: "DOWN",
        components: {
          db: {
            status: "DOWN",
            components: { main: { status: "DOWN", details: { error: "refused" } } },
          },
        },
      },
      about,
    );
    expect(h?.lines[2]).toMatchObject({ text: "db › main", bad: true, meta: "error: refused" });
  });
  it("opens what is missing and keeps what was shown", () => {
    expect(shownWith(["prometheus", "health"])["management.endpoints.web.exposure.include"]).toBe(
      "health,info,beans,env,mappings,prometheus",
    );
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
