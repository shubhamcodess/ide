import { describe, expect, it } from "vitest";
import { filesNamed, splitPath, wholePath } from "../core/agentFiles";
import { fileIn } from "../kit/Markdown";

describe("files an agent names", () => {
  it("finds them in code, links, commands and plain words", () => {
    expect(
      filesNamed("Saved as `/w/My art/logo.png`. Open it:\n```\nopen /w/chart.svg\n```"),
    ).toEqual(["/w/My art/logo.png", "/w/chart.svg"]);
    expect(filesNamed("See [the report](out/report%201.html) and docs/übersicht.pdf.")).toEqual([
      "docs/übersicht.pdf",
    ]);
    expect(filesNamed("[it](/w/report%201.html)")).toEqual(["/w/report 1.html"]);
    expect(filesNamed("python plot.py --out '/tmp/a b.png' && open ~/x\\ y.pdf")).toEqual([
      "/tmp/a b.png",
      "~/x y.pdf",
    ]);
  });
  it("leaves out code and what is on the web", () => {
    expect(filesNamed("`src/App.java`, https://a.b/c.png and `https://a.b/d.png`")).toEqual([]);
  });
  it("makes whole paths", () => {
    expect(wholePath("/Users/me/w/shop", "~/a.png")).toBe("/Users/me/a.png");
    expect(wholePath("/w/shop/", "./out/a.png")).toBe("/w/shop/out/a.png");
    expect(wholePath("/w", "/x/a.png")).toBe("/x/a.png");
    expect(splitPath("/x/y/a.png")).toEqual({ root: "/x/y", path: "a.png" });
  });
  it("links names of files of any kind when the path is whole", () => {
    expect(fileIn("/w/My art/logo.png")).toEqual({ path: "/w/My art/logo.png", line: undefined });
    expect(fileIn("out/logo.png")?.path).toBe("out/logo.png");
    expect(fileIn("GET /orders/{id}")).toBeNull();
  });
});
