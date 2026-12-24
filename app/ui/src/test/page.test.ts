import { EditorState } from "@codemirror/state";
import { EditorView, runScopeHandlers } from "@codemirror/view";
import { afterEach, describe, expect, it } from "vitest";
import { commentPages } from "../editor/comments";
import { pageView } from "../editor/page";
import { beside, headingAt } from "../editor/pageFile";

let view: EditorView;
/** `|` is the cursor. */
function page(t: string, cursor = "|") {
  const at = t.indexOf(cursor);
  view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc: t.replace(cursor, ""),
      selection: { anchor: Math.max(0, at) },
      extensions: [pageView({ open() {} })],
    }),
  });
}
const key = (name: string, shiftKey = false) =>
  runScopeHandlers(view, new KeyboardEvent("keydown", { key: name, shiftKey }), "editor");
const now = () => {
  const { head } = view.state.selection.main;
  const t = view.state.doc.toString();
  return `${t.slice(0, head)}|${t.slice(head)}`;
};
afterEach(() => view.destroy());

describe("a Markdown file as a page", () => {
  it.each([
    ["a|", "a\n\n|"],
    ["- a|", "- a\n- |"],
    ["3. a|\n", "3. a\n4. |\n"],
    ["- [x] a|", "- [x] a\n- [ ] |"],
    ["- a\n- |", "- a\n\n|"],
    ["> a|", "> a\n>\n> |"],
    ["> a\n>\n> |", "> a\n>\n\n|"],
    ["```\n  a|\n```", "```\n  a\n  |\n```"],
    ["# A|", "# A\n\n|"],
  ])("Enter in %j", (from, to) => {
    page(from);
    key("Enter");
    if (from.startsWith("> a\n>\n")) expect(now()).not.toMatch(/> \|/);
    else expect(now()).toBe(to);
  });
  it.each([
    ["- |a", "|a"],
    ["## |a", "|a"],
    ["  - |a", "  |a"],
    ["> |a", "|a"],
  ])("Backspace takes the mark of %j", (from, to) => {
    page(from);
    key("Backspace");
    expect(now()).toBe(to);
  });
  it("Tab puts an item into the one above", () => {
    page("1. a\n2. b|");
    key("Tab");
    expect(now()).toBe("1. a\n   2. b|");
    key("Tab", true);
    expect(now()).toBe("1. a\n2. b|");
  });
  it("shows no marks, and lines of a paragraph as one", () => {
    page("# A `b`\n\none\ntwo **x**  \nthree\n\n- [ ] t\n\n<b>k</b>");
    const lines = [...view.dom.querySelectorAll(".cm-line")].map((l) => l.textContent);
    expect(lines).toEqual(["A b", "", "one two x  ", "three", "", "t", "", "k"]);
    expect(view.dom.querySelector(".doc-box")).not.toBeNull();
  });
  it("a table is written in its cells", () => {
    page("| a | b |\n|--|--|\n| 1 | 2 |\n", "¦");
    const cell = view.dom.querySelectorAll("td")[1] as HTMLElement;
    cell.textContent = "x | y";
    cell.dispatchEvent(new Event("input"));
    expect(view.state.doc.toString()).toBe("| a | b |\n|--|--|\n| 1 | x \\| y |\n");
    expect(cell.isConnected).toBe(true);
    cell.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab" }));
    expect(view.state.doc.line(4).text).toBe("|  |  |");
  });
  it("knows where links lead", () => {
    expect(beside("docs/a.md", "../b%20c.md#x")).toBe("b c.md");
    expect(beside("docs/a.md", "/x/y.md")).toBe("x/y.md");
    expect(beside("a.md", "../../etc/passwd")).toBeNull();
    expect(headingAt("# A b\n## A b\n", "a-b-1")).toBe(6);
  });
});

describe("comments of the code", () => {
  const code = "/** Doc. */\nclass A {\n  // said here\n  int a; // b = 1;\n}\n";
  it("are drawn, and are source where the cursor is", () => {
    view = new EditorView({
      parent: document.body,
      state: EditorState.create({
        doc: code,
        selection: { anchor: code.length },
        extensions: [commentPages({ kotlin: false, go() {}, web() {} })],
      }),
    });
    const drawn = () => view.dom.querySelectorAll(".cm-doc").length;
    expect(drawn()).toBe(1);
    expect(view.dom.textContent).toContain("  said here");
    expect(view.dom.textContent).not.toContain("// said");
    expect(view.dom.textContent).toContain("// b = 1;");
    view.dispatch({ selection: { anchor: 5 } });
    expect(drawn()).toBe(0);
    view.dispatch({ selection: { anchor: code.indexOf("said") } });
    expect(drawn()).toBe(1);
    expect(view.dom.textContent).toContain("// said");
    expect(view.state.doc.toString()).toBe(code);
  });
});
