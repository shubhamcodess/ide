import { describe, expect, it } from "vitest";
import { folderOf, splitName, tabLabel } from "../shell/tabLabel";

const tab = (type: string, props: Record<string, string>) => tabLabel({ type, props });

describe("tab names", () => {
  it("tell files, sources of libraries and comparisons apart", () => {
    expect(tab("editor", { root: "/w/a/", path: "src/A.java" })).toEqual({
      name: "A.java",
      file: "/w/a/src/A.java",
      readOnly: undefined,
    });
    expect(tab("editor", { root: "/h/lsp/library", path: "A.java" })?.readOnly).toBe(true);
    const of = (props: Record<string, string>) => {
      const l = tab("diff", { root: "/w", ...props });
      return `${l?.name} ${l?.against}`;
    };
    expect(of({ mode: "head", path: "src/a.yml", title: "a.yml (HEAD ↔ now)" })).toBe(
      "a.yml vs HEAD",
    );
    expect(of({ mode: "files", a: "x/a.yml", b: "x/b.yml" })).toBe("b.yml vs a.yml");
    expect(of({ mode: "files", a: "x/a.yml", b: "y/a.yml" })).toBe("a.yml vs x");
    expect(of({ mode: "clipboard", path: "a.yml" })).toBe("a.yml vs clipboard");
    expect(of({ mode: "commit", path: "a.yml", title: "a.yml (1a2b3c4d)" })).toBe("a.yml 1a2b3c4d");
    expect(tab("terminal", {})).toBeNull();
  });
  it("name the folder only when two files share a name", () => {
    const a = "/w/orders/src/main/resources/application.properties";
    const b = "/w/billing/src/main/resources/application.properties";
    expect(folderOf(a, [a, b, "/w/x/Other.java"])).toBe("orders");
    expect(folderOf(a, [a, a])).toBe("");
    expect(folderOf("/w/a/test/A.java", ["/w/a/test/A.java", "/w/a/main/A.java"])).toBe("test");
  });
  it("keep the ending of a long name", () => {
    expect(splitName("PlannedOrderPathServiceImpl.java")).toEqual([
      "PlannedOrderPathServ",
      "iceImpl.java",
    ]);
    expect(splitName("cd.yml")).toEqual(["", "cd.yml"]);
    expect(splitName(".gitignore")).toEqual(["", ".gitignore"]);
  });
});
