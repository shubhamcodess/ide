import { describe, expect, it } from "vitest";
import type { TestResult } from "../core/running";
import { isLibraryFrame, jsonLog, mark, paint, plain, whyEnded } from "../editor/logPaint";
import { saidOf, verdictsOf } from "../editor/testing";
import { foldFrames } from "../kit/Output";
import { compared, differs } from "../views/tests";

const of = (line: string) => paint(line).map((p) => [p.text, p.cls ?? ""]);
const whole = (line: string) =>
  paint(line)
    .map((p) => p.text)
    .join("");

describe("colours of what programs print", () => {
  it("a Spring Boot line has its time, level and logger", () => {
    const line =
      "2026-01-02T03:04:05.678+05:30  WARN 4711 --- [           main] o.a.c.c.C.[Tomcat].[localhost].[/]       : Off by one";
    expect(whole(line)).toBe(line);
    expect(of(line)).toContainEqual(["WARN", "log-warn"]);
    expect(of(line)).toContainEqual(["o.a.c.c.C.[Tomcat].[localhost].[/]", "log-name"]);
    expect(of(line).at(-1)).toEqual(["Off by one", "log-warn"]);
  });
  it("Logback's plain pattern and lines that are no log stay whole", () => {
    const line = "13:21:40.548 [main] ERROR com.corp.Orders -- trouble at 10";
    expect(whole(line)).toBe(line);
    expect(of(line)).toContainEqual(["com.corp.Orders", "log-name"]);
    expect(of("just words: nothing more")).toEqual([["just words: nothing more", ""]]);
  });
  it("Maven's words and its end", () => {
    expect(of("[INFO] BUILD SUCCESS")[1]).toEqual(["BUILD SUCCESS", "log-ok log-bold"]);
    expect(of("[ERROR] Tests run: 3, Failures: 1, Errors: 0, Skipped: 0")[1]?.[1]).toBe(
      "log-error",
    );
    expect(of("[INFO] Tests run: 3, Failures: 0, Errors: 0, Skipped: 0")[1]?.[1]).toBe("log-ok");
  });
  it("the program's own colours win, and 256 colours leave no trace", () => {
    expect(of("\u001b[31mred\u001b[0m and \u001b[1;32mgreen\u001b[m")).toEqual([
      ["red", "ansi-red"],
      [" and ", ""],
      ["green", "ansi-green log-bold"],
    ]);
    expect(of("\u001b[38;5;31mtext")).toEqual([["text", ""]]);
    expect(plain("\u001b[31mred\u001b[0m\r")).toBe("red");
  });
  it("a frame of one's own opens its class, one of a library does not", () => {
    const own = "\tat app//com.corp.Orders$Line.lambda$sum$0(Orders.java:12)";
    expect(whole(own)).toBe(own);
    expect(paint(own).find((p) => p.link)?.link).toEqual({
      kind: "class",
      name: "com.corp.Orders",
      line: 12,
    });
    expect(paint("\tat org.junit.Assert.fail(Assert.java:89)").some((p) => p.link)).toBe(false);
    expect(isLibraryFrame("\tat java.base/java.lang.Thread.run(Thread.java:840)")).toBe(true);
    expect(isLibraryFrame(own)).toBe(false);
    expect(isLibraryFrame("\tat com.corp.A$$SpringCGLIB$$0.b(<generated>)")).toBe(true);
    expect(isLibraryFrame("\t... 30 common frames omitted")).toBe(true);
  });
  it("folds frames of libraries until they are opened", () => {
    const lib = "\tat org.junit.Assert.fail(Assert.java:89)";
    const lines = ["Oops", lib, lib, lib, "\tat com.corp.A.b(A.java:1)", lib].map((text, n) => ({
      n,
      text,
    }));
    expect(foldFrames(lines, new Set())).toEqual([
      lines[0],
      { fold: 1, count: 3 },
      lines[4],
      lines[5],
    ]);
    expect(foldFrames(lines, new Set([1]))).toHaveLength(6);
  });
});

describe("logs in JSON", () => {
  const line = JSON.stringify({
    "@timestamp": "2026-12-24T10:00:00Z",
    level: "ERROR",
    logger_name: "com.corp.Pay",
    message: "no money",
    stack_trace:
      "com.corp.Broke: no\n\tat com.corp.Pay.run(Pay.java:4)\n\tat java.lang.Thread.run(Thread.java:1)",
  });
  it("are said in words, with their own frames under them", () => {
    expect(
      jsonLog(line)
        ?.pieces.map((p) => p.text)
        .join(""),
    ).toBe("2026-12-24T10:00:00Z ERROR com.corp.Pay : no money");
    const rows = foldFrames([{ n: 1, text: line, level: "ERROR" }], new Set());
    expect(rows.slice(1).map((r) => "text" in r && r.text)).toEqual([
      "com.corp.Broke: no",
      "\tat com.corp.Pay.run(Pay.java:4)",
    ]);
    expect(jsonLog('{"a":1}')).toBeNull();
    expect(jsonLog("{broken")).toBeNull();
  });
  it("marks what is looked for", () => {
    expect(mark([{ text: "No money, no fun" }], "no").map((p) => [p.text, !!p.hit])).toEqual([
      ["No", true],
      [" money, ", false],
      ["no", true],
      [" fun", false],
    ]);
  });
});

describe("why a program ended", () => {
  const of = (text: string) => whyEnded(text.split("\n").map((t, n) => ({ n, text: t })));
  it("is the last cause of the last exception", () => {
    expect(
      of(
        "ok\norg.x.BeanCreationException: outer\n\tat a.B.c(B.java:1)\nCaused by: org.x.JdbcException: no url\n\t... 30 common frames omitted\n",
      ),
    ).toEqual({ n: 3, text: "no url (JdbcException)" });
  });
  it("is Spring's own description when it has one, and nothing for a plain end", () => {
    expect(
      of(
        "java.net.BindException: x\nAPPLICATION FAILED TO START\n***\n\nDescription:\n\nPort 80 was in use.\n",
      ),
    ).toEqual({ n: 6, text: "Port 80 was in use." });
    expect(of("done")).toBeNull();
  });
});

describe("what a failed test says", () => {
  it("reads expected and actual from the usual libraries", () => {
    const both = { expected: "200", actual: "500" };
    for (const m of [
      "expected: <200> but was: <500>",
      "Wrong answer ==> expected: <200> but was: <500>",
      "Status expected:<200> but was:<500>",
      "\nExpected: 200\n     but: was 500",
      "\nexpected: 200\n but was: 500",
    ])
      expect(compared(m)).toEqual(both);
    expect(compared("no price")).toBeNull();
    expect(differs("abc 31", "abc 30")).toEqual({ start: 5, endA: 6, endB: 6 });
    expect(differs("aa", "aaa")).toEqual({ start: 2, endA: 2, endB: 3 });
  });
  it("keeps the first failure of a method and counts for its class", () => {
    const r = (method: string, outcome: TestResult["outcome"], message?: string): TestResult => ({
      class: "a.B",
      method,
      name: method,
      outcome,
      time_ms: 5,
      message,
      location: message ? { file_name: "B.java", line: 9 } : undefined,
    });
    const s = saidOf([r("x", "failed", "one"), r("x", "failed", "two"), r("y", "passed")]);
    expect(s.get("a.B#x")).toMatchObject({ message: "one", line: 9, failed: 2, ms: 10 });
    expect(s.get("a.B")).toMatchObject({ passed: 1, failed: 2, ms: 15 });
    // A failure in a nested class is one of the class around it.
    const inner = [r("x", "passed"), { ...r("y", "failed", "no"), class: "a.B$In" }];
    expect(verdictsOf(inner).get("a.B")).toBe("failed");
    expect(saidOf(inner).get("a.B")).toMatchObject({ passed: 1, failed: 1 });
  });
});
