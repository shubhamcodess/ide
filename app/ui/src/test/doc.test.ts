import { describe, expect, it } from "vitest";
import { commentsOf, docOf, isProse } from "../kit/doc/comments";
import { drawText } from "../kit/doc/draw";
import { drawDoc } from "../kit/doc/drawComment";
import {
  type Block,
  blocksOf,
  cellsOf,
  defsOf,
  type Node,
  nodesOf,
  slugOf,
  textOf,
} from "../kit/doc/read";

const short = (t: string) =>
  blocksOf(t).map((b) => [
    b.kind,
    b.level ?? b.mark?.text ?? b.lang ?? "",
    b.depth,
    textOf(t, b).text,
  ]);
/** `strong(a em(b))` */
const tree = (l: Node[]): string =>
  l
    .map((n) =>
      n.kids
        ? `${n.tag ?? n.kind}(${tree(n.kids)}${n.url ? ` -> ${n.url}` : ""})`
        : n.kind === "text"
          ? n.text
          : `${n.tag ?? n.kind}<${n.kind === "soft" ? "" : n.text}${n.url ? ` ${n.url}` : ""}>`,
    )
    .join("");
const said = (t: string) => tree(nodesOf(t));

describe("Markdown is read", () => {
  it("into blocks", () => {
    expect(
      short(
        "---\ntitle: x\n---\n# One #\nTwo\n===\ntext\nmore\n\n- a\n  on\n  - [x] b\n\n    c\n1. d\n\n```java\nx\n\ny\n```\n\n    code\n\n***\n[r]: http://a.b",
      ),
    ).toEqual([
      ["front", "", 0, "title: x"],
      ["head", 1, 0, "One"],
      ["head", 1, 0, "Two"],
      ["para", "", 0, "text\nmore"],
      ["item", "-", 1, "a\non"],
      ["item", "-", 2, "b"],
      ["para", "", 2, "c"],
      ["item", "1.", 1, "d"],
      ["code", "java", 0, "x\n\ny"],
      ["code", "", 0, "code"],
      ["rule", "", 0, "***"],
      ["def", "", 0, "[r]: http://a.b"],
    ]);
  });
  it("with notes, tables and tags", () => {
    const t =
      '> [!WARNING]\n> Hot *x*\n\n| a | b |\n|:-:|--:|\n| 1 \\| 2 | `|` |\n\n<div align="center">\n\n# T\n\n</div>\n\nz';
    const b = blocksOf(t);
    expect(b.map((x) => [x.kind, x.note, x.center])).toEqual([
      ["para", "warning", undefined],
      ["para", "warning", undefined],
      ["table", undefined, undefined],
      ["html", undefined, undefined],
      ["head", undefined, true],
      ["html", undefined, true],
      ["para", undefined, undefined],
    ]);
    expect(b[2]?.align).toEqual(["center", "right"]);
    expect(cellsOf("| 1 \\| 2 | `|` |").map((c) => c.text)).toEqual([" 1 \\| 2 ", " `|` "]);
  });
  it("with what stands inside", () => {
    expect(said("a **b *c* d** __e__ ~~f~~ snake_case_name 2 * 3")).toBe(
      "a strong(b em(c) d) strong(e) strike(f) snake_case_name 2 * 3",
    );
    expect(said("***x*** `a*b*` \\*n\\*")).toBe("em(strong(x)) code<a*b*> escape<*>nescape<*>");
    expect(said('[a **b**](c.md#d "t") ![p](x.png) <https://a.b> https://a.b/c_(d).')).toBe(
      "link(a strong(b) -> c.md#d) image<p x.png> link(https://a.b -> https://a.b) link(https://a.b/c_(d) -> https://a.b/c_(d)).",
    );
    expect(said("[![b](https://i.o/x.svg)](https://a.b)")).toBe(
      "link(image<b https://i.o/x.svg> -> https://a.b)",
    );
    expect(said("<kbd>K</kbd> a<br>b &amp; &copy;  \nc")).toBe(
      "kbd(K) abr<>b entity<&> entity<©>break<\n>c",
    );
    const t = "[one][r] [R] [no]\n\n[r]: http://a.b";
    expect(tree(nodesOf("[one][r] [R] [no]", defsOf(t, blocksOf(t))))).toBe(
      "link(one -> http://a.b) link(R -> http://a.b) [no]",
    );
    expect(slugOf("What's New? (v2)")).toBe("whats-new-v2");
  });

  it("whatever it is, in order and in little time", () => {
    const parts = [
      "#",
      "-",
      "*",
      "_",
      "`",
      "~",
      "[",
      "]",
      "(",
      ")",
      "!",
      "<",
      ">",
      "|",
      "\n",
      "\n\n",
      " ",
      "    ",
      "a",
      "1.",
      "é",
      "http://x.yy",
      "<b>",
      "</b>",
      "<div>",
      "```",
      "---",
      "\\",
      "&lt;",
      ":",
      "[!NOTE]",
      "\t",
    ];
    let seed = 7;
    const rnd = (n: number) => {
      seed = (seed * 48271) % 2147483647;
      return seed % n;
    };
    const check = (t: string, list: Block[]) => {
      let last = 0;
      for (const b of list) {
        expect(b.from).toBeGreaterThanOrEqual(last);
        expect(b.to).toBeGreaterThanOrEqual(b.from);
        last = b.to;
        let at = 0;
        const walk = (l: Node[]) => {
          for (const n of l) {
            if (n.from < at || n.to < n.from) throw new Error(`${JSON.stringify(t)}: ${n.kind}`);
            at = n.kids ? n.from : n.to;
            if (n.kids) walk(n.kids);
            at = n.to;
          }
        };
        walk(nodesOf(textOf(t, b).text));
      }
      expect(last).toBeLessThanOrEqual(t.length);
    };
    for (let i = 0; i < 4000; i++) {
      const t = Array.from({ length: rnd(40) }, () => parts[rnd(parts.length)]).join("");
      check(t, blocksOf(t));
    }
    const t0 = performance.now();
    for (const p of ["[", "*a ", "**a", "<div ", "`", "> ", "- ", "| a ", "![", "<a ", "_a_ "]) {
      const t = p.repeat(20000);
      for (const b of blocksOf(t)) nodesOf(textOf(t, b).text.slice(0, 20000));
    }
    expect(performance.now() - t0).toBeLessThan(4000);
  });
});

describe("comments of the code", () => {
  const J = `/**
 * Finds {@link java.util.List#of(int, int) owners} by <b>name</b>, {@code a<b>}.
 * <p>
 * Second {@link Pet}.
 * <ul>
 * <li>one
 * <li>two</li>
 * </ul>
 * <pre>{@code
 *   @Bean
 *   void a() { }
 * }</pre>
 * @param name the name
 *   of it
 * @param <T> type
 * @return all, never {@literal null}
 * @throws IllegalStateException when *
 * @author A B
 * @author C D
 * @deprecated use {@link #other}
 */`;
  it("Javadoc becomes Markdown with places", () => {
    const d = docOf(J, false);
    const at = (w: string) => J.indexOf(w);
    expect(d.body).toBe(
      `Finds [\`owners\`](sym:${at("of(int")}) by <b>name</b>, \`a<b>\`.\n\n\nSecond [\`Pet\`](sym:${at("Pet}")}).\n\n\n- one\n\n- two\n\n\n\n\n\`\`\`\`java\n@Bean\nvoid a() { }\n\`\`\`\``,
    );
    expect(d.deprecated).toBe(`use [\`other\`](sym:${at("other}")})`);
    expect(d.rows.map((r) => [r.label, r.items.length])).toEqual([
      ["Parameters", 2],
      ["Returns", 1],
      ["Throws", 1],
      ["Author", 2],
    ]);
    expect(d.rows[0]?.items[0]).toEqual({ name: "name", text: "the name\nof it" });
  });
  it("KDoc keeps its Markdown", () => {
    const k = "/** See [Pet] and [it][a.b.Owner] `[x]`.\n * - one\n * @property id the id */";
    const d = docOf(k, true);
    expect(d.body).toBe(
      `See [\`Pet\`](sym:${k.indexOf("Pet")}) and [\`it\`](sym:${k.indexOf("Owner")}) \`[x]\`.\n- one`,
    );
    expect(d.rows).toEqual([{ label: "Properties", items: [{ name: "id", text: "the id" }] }]);
  });
  it("are found outside texts only", () => {
    const t = `a("http://x") // one\nb = "\${c["//"]}" /* two */ '"' // three\n"""// no""" /** four */ /**/`;
    expect(commentsOf(t).map((c) => [c.kind, t.slice(c.from, c.to)])).toEqual([
      ["line", "// one"],
      ["block", "/* two */"],
      ["line", "// three"],
      ["doc", "/** four */"],
      ["block", "/**/"],
    ]);
  });
  it("code put aside is not prose", () => {
    for (const t of [
      "// saves the owner",
      "// TODO: later",
      "// if the name is empty, all of them",
      "//fixed (see above)",
    ])
      expect(isProse(t), t).toBe(true);
    for (const t of [
      "// foo();",
      "// val a = b(1)",
      "// -----",
      "//noinspection x",
      "// }",
      "// @Bean",
      "// int a = 3",
      "// a.b(c)",
    ])
      expect(isProse(t), t).toBe(false);
  });
  it("are drawn without what could run", () => {
    const opened: string[] = [];
    const ways = { open: (u: string) => opened.push(u) };
    const d = drawDoc(docOf(J.replace(/ \* @dep.*\n/, ""), false), ways);
    expect(d.querySelectorAll("li").length).toBe(2);
    expect(d.querySelector(".doc-rows")?.textContent).toContain("A B, C D");
    d.querySelector("p a")?.dispatchEvent(new MouseEvent("click"));
    expect(opened).toEqual([`sym:${J.indexOf("of(int")}`]);
    const p = drawText(
      '<div onclick="x()"><script>bad()</script><img src=x onerror=y><b>ok</b></div>\n\n[a](javascript:x) <iframe src=y></iframe>\n\n- [x] a\n  1. b\n\n> [!TIP]\n> c\n\n|a|b|\n|-|-|\n|1|2|',
      ways,
    );
    expect(p.querySelector("script, iframe, [onclick], [onerror], img")).toBeNull();
    expect(p.querySelector("ul ol li")?.textContent).toBe("b");
    expect(p.querySelector(".doc-note.tip")?.textContent).toBe("Tipc");
    expect(p.querySelectorAll("td").length).toBe(2);
  });
});
