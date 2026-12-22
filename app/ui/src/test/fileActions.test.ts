import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: [string, Record<string, unknown>][] = [];
let answer: (cmd: string, p: Record<string, unknown>) => unknown = () => ({});
vi.mock("../core/rpc", () => ({
  subscribe: vi.fn(async () => () => {}),
  call: vi.fn(async (cmd: string, p: Record<string, unknown>) => {
    calls.push([cmd, p]);
    return answer(cmd, p);
  }),
}));

import { shown } from "../core/notify";
import { picker } from "../core/palette";
import {
  buildTool,
  convertTo,
  copyAsJson,
  counterparts,
  goToTest,
  imageName,
  quoted,
  testFor,
  testsUnder,
} from "../editor/fileActions";
import { unsavedText } from "../editor/state";

const main = "svc/src/main/java/a/b/Order.java";
const copied = vi.fn(async (_: string) => {});
beforeEach(() => {
  calls.length = 0;
  answer = () => ({});
  copied.mockClear();
  unsavedText.clear();
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: copied },
  });
});

describe("a class and its test", () => {
  it("know each other by name", () => {
    expect(counterparts(main)).toContain("OrderTest");
    expect(counterparts(main)).toContain("OrderIT");
    const of = (n: string) => counterparts(`svc/src/test/java/a/b/${n}.java`);
    expect(of("OrderTest")).toEqual(["Order"]);
    expect(of("OrderIntegrationTest")).toEqual(["Order"]);
    expect(of("TestOrder")).toEqual(["Order"]);
    expect(of("Fixtures")).toEqual([]);
  });

  it("a test goes to the same package of the module's tests", () => {
    const t = testFor(main, "OrderTest");
    expect(t?.path).toBe("svc/src/test/java/a/b/OrderTest.java");
    expect(t?.text).toMatch(/^package a\.b;\n\nimport org\.junit/);
    expect(testFor("src/main/kotlin/a/B.kt", "BTest")?.text).toMatch(
      /^package a\n[\s\S]*fun works/,
    );
    expect(testFor("scripts/A.java", "ATest")).toBeNull();
  });

  it("offers to make one only when none is found", async () => {
    answer = (cmd) => (cmd === "search.files" ? { files: [] } : {});
    await goToTest({ root: "/w", path: main });
    expect(picker()?.initial).toBe("OrderTest");
    expect(picker()?.items("OrderTest")[0]?.label).toContain("src/test/java/a/b/OrderTest.java");
  });
});

it("tests under a folder: whole modules, else the classes in it", () => {
  const c = (id: string, file: string, nested_in?: string) => ({ id, file, nested_in });
  const d = {
    root: "/w",
    modules: [
      {
        module: "api",
        dir: "api",
        classes: [
          c("a.X", "api/src/test/java/a/X.java"),
          c("a.X$In", "api/src/test/java/a/X.java", "a.X"),
          c("ab.Y", "api/src/test/java/ab/Y.java"),
        ],
      },
      { module: "empty", dir: "empty", classes: [] },
    ],
  };
  expect(testsUnder(d, "api")).toEqual([{ module: "api" }]);
  expect(testsUnder(d, "")).toEqual([{ module: "api" }]);
  expect(testsUnder(d, "api/src/test/java/a")).toEqual([{ module: "api", class: "a.X" }]);
  expect(testsUnder(d, "ap")).toEqual([]);
});

it("the sample is of the unsaved text, and says what it could not find", async () => {
  unsavedText.set(`/w/${main}`, { text: "record Order(Money m) {}", saved: "" });
  answer = () => ({ name: "Order", json: "{}", missing: ["Money"], cut: false });
  await copyAsJson({ root: "/w", path: main });
  expect(calls[0]).toEqual([
    "code.sample",
    { root: "/w", path: main, text: "record Order(Money m) {}" },
  ]);
  expect(copied).toHaveBeenCalledWith("{}");
  expect(shown().at(-1)?.text).toContain("Money");
});

it("converting makes a new file, and says that comments are lost", async () => {
  answer = (cmd) =>
    cmd === "file.read"
      ? { text: "# note\na: 1\n" }
      : cmd === "data.convert"
        ? { text: "a=1\n" }
        : {};
  await convertTo({ root: "/w", path: "r/application-dev.yml" }, "properties");
  expect(calls.at(-1)).toEqual([
    "file.create",
    { root: "/w", path: "r/application-dev.properties", text: "a=1\n" },
  ]);
  expect(shown().at(-1)?.text).toContain("Comments were not carried over");
});

describe("in a terminal", () => {
  it("the wrapper of the nearest folder above is used, and none of another repository", async () => {
    const files: Record<string, string[]> = {
      "a/b": ["pom.xml"],
      a: ["mvnw", ".git"],
      "": ["gradlew"],
    };
    answer = (cmd, p) =>
      cmd === "file.list"
        ? { entries: (files[String(p.path)] ?? []).map((name) => ({ name, dir: false })) }
        : { executable: true };
    expect(await buildTool({ root: "/w", path: "a/b/pom.xml" }, "maven")).toBe("../mvnw");
    expect(await buildTool({ root: "/w", path: "a/build.gradle" }, "gradle")).toBe("gradle");
  });
  it("names are safe", () => {
    expect(quoted("compose.yml")).toBe("compose.yml");
    expect(quoted("a b'; rm.yml")).toBe("'a b'\\''; rm.yml'");
    expect(imageName("My Service_API")).toBe("my-service-api");
  });
});
