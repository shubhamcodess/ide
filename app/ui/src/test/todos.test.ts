import { describe, expect, it } from "vitest";
import { markPattern, marksFrom, todoIn, todosOf, USUAL_MARKS } from "../editor/todos";
import { todoRows } from "../views/todo";

const said = (line: string, path = "a/B.java") => {
  const t = todoIn(line, path, USUAL_MARKS);
  return t && [t.kind, t.who, t.text];
};

describe("what is still to do", () => {
  it("is read out of comments of every kind", () => {
    expect(said("  x(); // TODO: ask twice")).toEqual(["TODO", "", "ask twice"]);
    expect(said("/* FIXME(sam) wrong */")).toEqual(["FIXME", "sam", "wrong"]);
    expect(said(" * TODO @sam - later")).toEqual(["TODO", "sam", "later"]);
    expect(said("   HACK until the next release")).toEqual(["HACK", "", "until the next release"]);
    expect(said("   * well as queue. TODO: enhance")).toEqual(["TODO", "", "enhance"]);
    expect(said("a: 1 # TODO raise", "k.yml")).toEqual(["TODO", "", "raise"]);
    expect(said("# TODO raise", "api/Dockerfile")).toEqual(["TODO", "", "raise"]);
    expect(said("<!-- TODO: newer -->", "pom.xml")).toEqual(["TODO", "", "newer"]);
    expect(said("select 1 -- XXX slow", "V1__a.sql")).toEqual(["XXX", "", "slow"]);
    expect(said("Then TODO: write this", "README.md")).toEqual(["TODO", "", "write this"]);
    expect(said("// TODO")).toEqual(["TODO", "", ""]);
  });
  it("is not a name of the code or a word of a text", () => {
    for (const line of [
      '  String s = "TODO: x";',
      '  log("see http://x/TODO");',
      '  s = "// TODO no";',
      "  TODO, DONE;",
      '  TODO("to do"),',
      "  TODO(1);",
      "  return State.TODO;",
      "  // TODOS are fine",
      "  TODO = 1",
    ])
      expect(said(line), line).toBeNull();
    expect(said("TODO: 1", "k.yml")).toBeNull();
    expect(said("url: http://x#TODO", "k.yml")).toBeNull();
  });
  it("knows Kotlin's own call", () => {
    expect(said('    fun pay() = TODO("needs the bank")', "a/B.kt")).toEqual([
      "TODO",
      "",
      "needs the bank",
    ]);
    expect(said("    TODO()", "a/B.kt")).toEqual(["TODO", "", ""]);
    expect(said("    x() // TODO(sam): y", "a/B.kt")).toEqual(["TODO", "sam", "y"]);
    expect(said('    val s = "TODO(1)"', "a/B.kt")).toBeNull();
    expect(said("    fun TODO(s: String) {}", "a/B.kt")).toBeNull();
  });
  it("takes the person's own words", () => {
    expect(marksFrom("todo, @later  NOTE, a b(c")).toEqual(["todo", "@later", "NOTE"]);
    expect(marksFrom(null)).toEqual([]);
    expect(new RegExp(markPattern(["TO", "TO-DO", "@later"])).exec("x TO-DO")?.[0]).toBe("TO-DO");
    expect(todoIn("// @later sleep", "a.ts", ["@later"])).toMatchObject({ kind: "@later", col: 4 });
  });
  it("is listed by file, once for a line", () => {
    const m = (line: number, text: string) => ({ line, col: 0, end_col: 4, text });
    const files = todosOf(
      [
        {
          root: "/w/a",
          path: "x/A.java",
          matches: [
            m(3, "// TODO one FIXME two"),
            m(3, "// TODO one FIXME two"),
            m(8, "// FIXME b"),
          ],
        },
        { root: "/w/a", path: "x/B.java", matches: [m(1, "State.TODO")] },
      ],
      USUAL_MARKS,
    );
    expect(files.map((f) => f.todos.map((t) => [t.line, t.kind]))).toEqual([
      [
        [4, "TODO"],
        [9, "FIXME"],
      ],
    ]);
    const ids = (kind: string, words: string, closed: string[] = []) =>
      todoRows(files, { kind, words }, new Set(closed)).map((r) => r.id);
    expect(ids("", "")).toEqual(["/w/a/x/A.java", "/w/a/x/A.java#4", "/w/a/x/A.java#9"]);
    expect(ids("FIXME", "")).toEqual(["/w/a/x/A.java", "/w/a/x/A.java#9"]);
    // A filter opens what is folded.
    expect(ids("", "", ["/w/a/x/A.java"])).toHaveLength(1);
    expect(ids("", "one", ["/w/a/x/A.java"])).toHaveLength(2);
  });
});
