import { expect, test } from "vitest";
import { afterMove, type Mark, withMark } from "../core/marks";
import { movedTo } from "../editor/apply";
import { gitMarks, type Status } from "../editor/gitStatus";
import { freeName, movable, outermost, settled } from "../views/treeActions";

test("what goes along with a chosen folder is not moved twice, and nothing into itself", () => {
  expect(outermost(["a", "a/b", "ab", "c/d"])).toEqual(["a", "ab", "c/d"]);
  expect(movable(["a", "a/b", "c/d"], "c")).toEqual(["a"]);
  expect(movable(["a"], "a/x")).toEqual([]);
  expect(movable(["a/b", "c"], "")).toEqual(["a/b"]);
});

test("copies get a name that is free; classes one that is a class", () => {
  const used =
    (...l: string[]) =>
    (n: string) =>
      l.includes(n);
  expect(freeName("Order.java", used())).toBe("OrderCopy.java");
  expect(freeName("Order.kt", used("OrderCopy.kt"))).toBe("OrderCopy2.kt");
  expect(freeName("notes.txt", used("notes copy.txt"))).toBe("notes copy 2.txt");
  expect(freeName(".env", used())).toBe(".env copy");
  expect(freeName("package-info.java", used())).toBe("package-info copy.java");
});

test("a class from another project gets the package of its folder", () => {
  const java = "// a\npackage a.b;\n\nclass Order { Order next; Orders all; }\n";
  expect(settled(java, "com.corp", "java")).toBe(java.replace("a.b", "com.corp"));
  expect(settled("class A {}\n", "x", "java")).toBe("package x;\n\nclass A {}\n");
  expect(settled("class A {}\n", "", "java")).toBe("class A {}\n");
  expect(settled("package a\n\nclass A\n", "x.y", "kotlin")).toBe("package x.y\n\nclass A\n");
  expect(settled(java, "a.b", "java", "Order", "Bill")).toContain(
    "class Bill { Bill next; Orders all; }",
  );
});

test("a path follows the folder it is in, and only that", () => {
  const set = [{ kind: "move", from: "/w/dto", to: "/w/model" }];
  expect(movedTo("/w/dto/A.java", set)).toBe("/w/model/A.java");
  expect(movedTo("/w/dto", set)).toBe("/w/model");
  expect(movedTo("/w/dtos/A.java", set)).toBe("/w/dtos/A.java");
});

test("marks replace each other and follow their folder", () => {
  const one: Mark[] = [{ path: "/w/gen", as: "sources" }];
  expect(withMark(one, "/w/gen", "tests")).toEqual([{ path: "/w/gen", as: "tests" }]);
  expect(withMark(one, "/w/gen", null)).toEqual([]);
  expect(afterMove(one, "/w", "/v")).toEqual([{ path: "/v/gen", as: "sources" }]);
  expect(afterMove(one, "/w/ge", "/v")).toEqual(one);
});

test("Git marks names, the folders above them, and new folders with all in them", () => {
  const f = (path: string, more = {}) => ({
    path,
    index: ".",
    worktree: "M",
    untracked: false,
    conflicted: false,
    ...more,
  });
  const repo = (files: Status["files"]) =>
    ({ root: "/w/r", branch: "b", upstream: null, ahead: 0, behind: 0, files }) as Status;
  const at = gitMarks("/w", [
    repo([
      f("src/A.java"),
      f("src/x/B.java", { conflicted: true }),
      f("docs/", { untracked: true }),
      f("target/A.class", { untracked: true }),
      f("New.java", { index: "A" }),
    ]),
  ]);
  expect(at("r/src/A.java")).toBe("changed");
  expect(at("r/src/x")).toBe("conflict");
  expect(at("r")).toBe("conflict");
  expect(at("r/docs")).toBe("new");
  expect(at("r/docs/a/b.md")).toBe("new");
  expect(at("r/New.java")).toBe("new");
  expect(at("r/target")).toBeUndefined();
  expect(at("r/src/C.java")).toBeUndefined();
});
