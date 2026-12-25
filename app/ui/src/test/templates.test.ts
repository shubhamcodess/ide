// biome-ignore-all lint/suspicious/noTemplateCurlyInString: places to fill in, not JavaScript.
import { snippet } from "@codemirror/autocomplete";
import { EditorState } from "@codemirror/state";
import { expect, it } from "vitest";
import { declaredAs, elementOf, fits, paramNames, typeFrom, valueFor } from "../editor/expand";
import {
  AROUND,
  aroundText,
  BEHIND,
  BUILT_IN,
  behindText,
  type CodeLang,
  importsToAdd,
  itemOf,
  nameFor,
  negate,
  ownFrom,
  wordsFor,
} from "../editor/templates";

/** What stands in the file after a template went in. */
const made = (text: string) => {
  let out = "";
  snippet(text)(
    {
      state: EditorState.create({ doc: "" }),
      dispatch: (t) => {
        out = t.state.doc.toString();
      },
    },
    null,
    0,
    0,
  );
  return out;
};
const behind = (lang: CodeLang, word: string, value: string) => {
  const b = BEHIND[lang].find((x) => x.word === word);
  if (!b) throw new Error(word);
  return made(behindText(b, value, lang));
};

it("gives names a person would give", () => {
  expect(
    ["repo.findUsers(1)", "getUserName()", "new Order(a)", '"x"', "7", "repo.findById(id)"].map(
      nameFor,
    ),
  ).toEqual(["users", "userName", "order", "text", "number", "value"]);
  expect(nameFor("URL")).toBe("url");
  expect(nameFor("x.getClass()")).toBe("class1");
  expect(["users", "entries", "boxes", "userList", "data"].map(itemOf)).toEqual([
    "user",
    "entry",
    "box",
    "user",
    "item",
  ]);
});

it("turns a condition around", () => {
  expect(["a", "!a", "a == b", "a.b() < 3", "a && b", "true"].map(negate)).toEqual([
    "!a",
    "a",
    "a != b",
    "a.b() >= 3",
    "!(a && b)",
    "false",
  ]);
});

it("puts words behind a value", () => {
  expect(behind("java", "for", "repo.findUsers()")).toBe(
    "for (var user : repo.findUsers()) {\n  \n}",
  );
  expect(behind("java", "else", "a == null")).toBe("if (a != null) {\n  \n}");
  expect(behind("java", "soutv", "a.b()")).toBe('System.out.println("a.b() = " + a.b());');
  expect(behind("java", "return", "new int[] {1}")).toBe("return new int[] {1};");
  expect(behind("kotlin", "soutv", "a.b")).toBe('println("a.b = ${a.b}")');
  expect(behind("kotlin", "soutv", "who")).toBe('println("who = $who")');
  expect(behind("kotlin", "val", "makeOrder()")).toBe("val order = makeOrder()");
});

it("every built in one can be put in", () => {
  for (const lang of ["java", "kotlin"] as const) {
    for (const t of BUILT_IN[lang]) expect(made(t.text), t.word).not.toMatch(/\\|\$\{\}/);
    for (const b of BEHIND[lang])
      expect(behind(lang, b.word, "x"), b.word).not.toMatch(/\\|\$[A-Z]/);
    for (const a of AROUND[lang])
      expect(made(aroundText(a, "x")), a.name).not.toMatch(/\\|\$[A-Z]/);
  }
  const text = (l: CodeLang, w: string) => made(BUILT_IN[l].find((t) => t.word === w)?.text ?? "");
  expect(text("java", "psfi")).toBe("public static final int NAME = 0;");
  expect(text("kotlin", "soutv")).toBe('println("value = ${value}")');
});

it("puts something around lines and keeps how far in they are", () => {
  const a = { name: "if", text: "if (${x}) {\n\t$SELECTION$\n}" };
  expect(made(aroundText(a, "    a {\n      b\n    }"))).toBe("if (x) {\n  a {\n    b\n  }\n}");
});

it("knows where a word means something", () => {
  const t = { word: "x", says: "", text: "x" };
  expect(fits({ ...t, at: "statement" }, "  ", "statement", false)).toBe(true);
  expect(fits({ ...t, at: "statement" }, "  ", "member", false)).toBe(false);
  expect(fits({ ...t, at: "statement" }, "int a = ", "statement", false)).toBe(false);
  expect(fits({ ...t, at: "statement" }, "a.", "statement", false)).toBe(false);
  expect(fits({ ...t, at: "statement" }, "() -> ", "statement", false)).toBe(true);
  expect(fits({ ...t, at: "member" }, "  ", "member", false)).toBe(true);
  expect(fits({ ...t, at: "member" }, "", "top", true)).toBe(true);
});

it("takes the value a word is for", () => {
  const short = { whole: false, statement: 0, n: "b" };
  const long = { whole: true, statement: 0, n: "a > b" };
  const of = (w: string) => BEHIND.java.find((b) => b.word === w) as (typeof BEHIND.java)[0];
  expect(valueFor(of("if"), [short, long])?.n).toBe("a > b");
  expect(valueFor(of("if"), [short])).toBeNull();
  expect(valueFor(of("cast"), [short, long])?.n).toBe("b");
});

it("adds the imports that are missing, after the last one", () => {
  const code = "package a;\n\nimport java.util.List;\n\nclass A {}";
  expect(importsToAdd(code, ["java.util.List"], "java")).toBeNull();
  expect(importsToAdd(code, ["java.util.Arrays"], "java")).toEqual({
    at: 34,
    insert: "\nimport java.util.Arrays;",
  });
  expect(importsToAdd("package a\n\nclass A", ["x.Y"], "kotlin")).toEqual({
    at: 9,
    insert: "\n\nimport x.Y",
  });
  expect(importsToAdd("import java.util.*;\n", ["java.util.Arrays"], "java")).toBeNull();
});

it("reads parameters and types", () => {
  expect(paramNames("(Map<String, Long> limits, int max)", false)).toEqual(["limits", "max"]);
  expect(paramNames("(a: Int, f: (Int) -> String)", true)).toEqual(["a", "f"]);
  const code = "private final List<User> users = x;\nint f(Map<A, B> m, int[] n) { return users;";
  expect(["users", "m", "n", "z"].map((n) => declaredAs(code, n))).toEqual([
    "List<User>",
    "Map<A, B>",
    "int[]",
    null,
  ]);
  expect(typeFrom("List<User> com.acme.Repo.all()", "all")).toBe("List<User>");
  expect(typeFrom("java.util.List<User> users", "users")).toBe("List<User>");
  expect([elementOf("List<User>"), elementOf("int[]"), elementOf("Map<A, B>")]).toEqual([
    "User",
    "int",
    null,
  ]);
});

it("one's own come first, and wrong ones are left out", () => {
  const mine = ownFrom([
    { word: "sout", says: "", text: "log(${});", lang: "java" },
    { word: "two words", text: "x" },
    { word: "around", text: "a $SELECTION$", lang: "all" },
    null,
  ]);
  expect(mine.map((o) => o.word)).toEqual(["sout", "around"]);
  const java = wordsFor("A.java", mine).filter((t) => t.word === "sout");
  expect(java.map((t) => t.text)).toEqual(["log(${});"]);
  expect(wordsFor("A.kt", mine).some((t) => t.text === "log(${});")).toBe(false);
  expect(wordsFor("notes.txt", mine)).toEqual([]);
});
