import { expect, it } from "vitest";
import { parseBuild } from "../editor/buildErrors";

it("reads compile errors of Maven, javac under Gradle, and Kotlin", () => {
  const got = parseBuild([
    "[INFO] Compiling 3 source files",
    "\u001b[31m[ERROR]\u001b[m /w/a/src/main/java/a/Pay.java:[12,9] cannot find symbol",
    "[ERROR] /w/a/src/main/java/a/Pay.java:[12,9] cannot find symbol",
    "[WARNING] /w/a/src/main/java/a/Pay.java:[3,1] deprecated",
    "/w/b/src/main/java/b/B.java:7: error: ';' expected",
    "e: file:///w/c/src/main/kotlin/C.kt:5:3 Unresolved reference: foo",
    "[ERROR] Failed to execute goal",
  ]);
  expect(Object.keys(got)).toEqual([
    "/w/a/src/main/java/a/Pay.java",
    "/w/b/src/main/java/b/B.java",
    "/w/c/src/main/kotlin/C.kt",
  ]);
  const pay = got["/w/a/src/main/java/a/Pay.java"] ?? [];
  expect(pay.map((i) => [i.range.start.line, i.range.start.col, i.severity])).toEqual([
    [11, 8, "error"],
    [2, 0, "warning"],
  ]);
  expect(got["/w/b/src/main/java/b/B.java"]?.[0]?.message).toBe("';' expected");
  expect(got["/w/c/src/main/kotlin/C.kt"]?.[0]?.range.start).toEqual({ line: 4, col: 2 });
});
