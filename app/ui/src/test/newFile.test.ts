import { beforeEach, describe, expect, it, vi } from "vitest";

const disk: Record<string, string[]> = {
  "": ["pom.xml", "api/", ".github/"],
  ".github": ["ci.yml"],
  api: ["build.gradle.kts", "src/"],
  "api/src/main": ["java/", "resources/"],
  "api/src/main/java": ["com/"],
  "api/src/main/java/com": ["corp/"],
  "api/src/main/java/com/corp": ["App.java", "core/"],
  "api/src/test": ["kotlin/"],
  "api/src/test/kotlin": [],
};
const calls: [string, Record<string, unknown>][] = [];
vi.mock("../core/rpc", () => ({
  call: vi.fn(async (cmd: string, p: Record<string, unknown>) => {
    calls.push([cmd, p]);
    if (cmd !== "file.list") return {};
    const list = disk[p.path as string];
    if (!list) throw new Error("no such folder");
    return { entries: list.map((n) => ({ name: n.replace("/", ""), dir: n.endsWith("/") })) };
  }),
}));

import { picker } from "../core/palette";
import { areaOf, iconOf } from "../views/fileKinds";
import {
  newChoices,
  newMenu,
  parseName,
  placesFor,
  sourceRoot,
  sourceText,
} from "../views/newFile";

beforeEach(() => {
  calls.length = 0;
});

describe("new files", () => {
  it("find where types go", async () => {
    expect(sourceRoot("api/src/main/java/com/corp")?.pkg).toBe("com.corp");
    expect(sourceRoot("api/src/main")).toBeNull();
    // From a module: its sources, starting at its own package.
    const p = await placesFor("/r", "api");
    expect(p.java).toEqual({ dir: "api/src/main/java", pkg: "", start: "com.corp." });
    expect(p.kotlin).toEqual(p.java);
    // Kotlin sources: javac does not read them.
    const t = await placesFor("/r", "api/src/test");
    expect([t.main, t.java, t.kotlin?.dir]).toEqual(["kotlin", undefined, "api/src/test/kotlin"]);
    // Not a place for sources, or a parent without any.
    expect(await placesFor("/r", ".github")).toEqual({});
    expect((await placesFor("/r", "")).java).toBeUndefined();
  });

  it("make a type in its package", async () => {
    const made = vi.fn();
    const places = await placesFor("/r", "api");
    const list = newChoices("/r", "api", places, made);
    list.find((c) => c.group === "Java" && c.label === "Record")?.run();
    const p = picker();
    expect(p?.initial).toBe("com.corp.");
    expect(p?.items("com.corp.")[0]?.disabled).toBe(true);
    p?.items("com.corp.order.Line")[0]?.run();
    await vi.waitFor(() => expect(made).toHaveBeenCalled());
    expect(calls.at(-1)).toEqual([
      "file.create",
      {
        root: "/r",
        path: "api/src/main/java/com/corp/order/Line.java",
        text: "package com.corp.order;\n\npublic record Line() {\n}\n",
      },
    ]);
  });

  it("offer only plain files outside sources", async () => {
    const list = newChoices("/r", ".github", await placesFor("/r", ".github"), () => {});
    expect(list.some((c) => c.group === "Java" || c.group === "Package")).toBe(false);
    const menu = newMenu(
      newChoices("/r", "api", await placesFor("/r", "api"), () => {}),
      "java",
    );
    expect(menu.map((m) => (m === "-" ? m : m.label)).slice(0, 9)).toEqual([
      "Java class",
      "Java interface",
      "Java record",
      "Java enum",
      "Java annotation",
      "Java exception",
      "Java type from JSON",
      "Kotlin",
      "-",
    ]);
  });

  it("check names and write packages", () => {
    expect(parseName("a.b.Order", "java")).toEqual({ pkg: ["a", "b"], name: "Order" });
    for (const bad of ["", "a.", "1a", "new.Order", "a/b", "../x"])
      expect(parseName(bad, "java")).toBeNull();
    expect(parseName("com.val.in.Order", "java")).not.toBeNull();
    expect(parseName("com.val.Order", "kotlin")).toBeNull();
    expect(sourceText("kotlin", "a.b", "class X\n")).toBe("package a.b\n\nclass X\n");
    expect(sourceText("java", "", "class X\n")).toBe("class X\n");
  });
});

describe("areas of the tree", () => {
  const maven = [{ name: "pom.xml" }];
  it("tell tests and build output from sources", () => {
    expect(areaOf(undefined, "api", "target", true, maven)).toBe("build");
    expect(areaOf(undefined, "docs", "build", true, [])).toBeUndefined();
    expect(areaOf(undefined, "api/src", "test", true, [])).toBe("test");
    expect(areaOf(undefined, "api/src", "integrationTest", true, [])).toBe("test");
    expect(areaOf(undefined, "api/src", "main", true, [])).toBeUndefined();
    expect(areaOf("test", "api/src/test", "java", true, [])).toBe("test");
    expect(areaOf(undefined, "ui/src/x", "a.test.ts", false, [])).toBe("test");
  });
  it("give files their icon", () => {
    expect(
      ["A.java", "mvnw", "a.yml", "docker-compose.yml", "x.sql", "b", ".gitignore"].map((n) =>
        iconOf(n, false),
      ),
    ).toEqual(["class", "terminal", "settings", "server", "database", "file", "branch"]);
  });
});
