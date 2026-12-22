import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { closeFor, commentTokens, markup, openAt, pairsOf, tagsOf } from "../editor/markup";

describe("XML tags", () => {
  it("are read past comments, CDATA and quoted text", () => {
    const t = `<?xml version="1.0"?><a x=">"><!-- <b> --><![CDATA[<c>]]><d/></a>`;
    expect(tagsOf(t).map((x) => `${x.kind} ${x.name}`)).toEqual(["open a", "empty d", "close a"]);
  });

  it("pair by nesting, and one left open does not take another's end", () => {
    const tags = tagsOf("<a><a></a><b></a>");
    const { pair, open } = pairsOf(tags);
    expect([...pair].map(([a, b]) => [tags.indexOf(a), tags.indexOf(b)])).toContainEqual([0, 4]);
    expect(open.map((o) => o.name)).toEqual(["b"]);
  });

  const at = (t: string) => [t.replace("|", ""), t.indexOf("|")] as const;
  it("close themselves only when nothing closes them", () => {
    expect(closeFor(...at("<p><dep|</p>"))).toBe("</dep>");
    expect(closeFor(...at("<p><dep|</dep></p>"))).toBe("");
    expect(closeFor(...at("<p><p|</p>"))).toBe("</p>");
    expect(closeFor(...at("<p><dep/|</p>"))).toBe("");
    expect(closeFor(...at("<p></p|"))).toBe("");
    expect(closeFor(...at("<p>a |</p>"))).toBe("");
    expect(closeFor(...at("<p><!-- <x|--></p>"))).toBe("");
  });

  it("know what `</` ends", () => {
    expect(openAt("<a><b></b><c>x", 14)).toBe("c");
    expect(openAt("<a></a>", 7)).toBe("");
  });

  it("change their name together, and only the name", () => {
    let s = EditorState.create({ doc: "<dep>x</dep>", extensions: [markup] });
    const type = (from: number, to: number, insert: string) => {
      s = s.update({ changes: { from, to, insert }, userEvent: "input.type" }).state;
      return s.doc.toString();
    };
    expect(type(4, 4, "s")).toBe("<deps>x</deps>");
    // From the closing tag too, and what is not a name stays in its own.
    expect(type(9, 13, "a")).toBe("<a>x</a>");
    expect(type(2, 2, " ")).toBe("<a >x</a>");
    expect(type(4, 4, "yz")).toBe("<a >yzx</a>");
  });
});

it("comments are written as each kind of file wants them", () => {
  expect(commentTokens("a/pom.xml").block?.open).toBe("<!--");
  expect(commentTokens("A.java").line).toBe("//");
  expect(commentTokens("k8s/app.yaml").line).toBe("#");
  expect(commentTokens("x.json")).toEqual({});
});
