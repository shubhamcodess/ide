import { describe, expect, it } from "vitest";
import { jobsOf } from "../core/background";
import { explain } from "../core/startFailure";

describe("a start that failed is explained", () => {
  it("names the first place that does not compile, in Java and Kotlin", () => {
    const j = explain(
      "compile failed:\n[ERROR] COMPILATION ERROR :\n[ERROR] /w/pay/src/Pay.java:[12,5] cannot find symbol",
    );
    expect(j.title).toBe("The code does not compile");
    expect(j.say).toBe("Pay.java, line 12: cannot find symbol");
    expect(j.at).toEqual({ file: "/w/pay/src/Pay.java", line: 12, col: 5 });
    const k = explain("compile failed:\ne: file:///w/shop/Shop.kt:3:7 Unresolved reference 'x'.");
    expect(k.at).toEqual({ file: "/w/shop/Shop.kt", line: 3, col: 7 });
    const m = explain("compile failed:\n[ERROR] file:///w/a/A.kt:[4,2] Expecting an element");
    expect(m.at).toEqual({ file: "/w/a/A.kt", line: 4, col: 2 });
    const g = explain("compile failed:\n/w/a/A.java:9: error: ';' expected");
    expect(g.say).toBe("A.java, line 9: ';' expected");
  });

  it("says what helps for the others", () => {
    expect(explain("process `job.x` is already running").help).toBe("background");
    expect(explain("no JDK found for this profile; install one").title).toMatch(/No Java/);
    const l = explain("The build tool could not tell the libraries: offline\n[ERROR] a");
    expect([l.say, l.details]).toEqual(["offline", "[ERROR] a"]);
    expect(explain("something new").say).toBe("something new");
  });

  it("lists jobs that run, with their project", () => {
    const p = (id: string, kind: string, ms: number | null) => ({
      id,
      kind,
      state: "running",
      running_ms: ms,
      cwd: "/w/pay",
    });
    const l = jobsOf(
      [
        p("job.a.run.run.pay.compile", "job", 10),
        p("job.a.build.classpath-1", "job", 500),
        p("job.a.tests.run-1", "job", null),
        p("svc.java", "service", 9000),
      ],
      1000,
    );
    expect(l.map((j) => [j.text, j.project, j.since])).toEqual([
      ["Reading the libraries", "pay", 500],
      ["Compiling", "pay", 990],
    ]);
  });
});
