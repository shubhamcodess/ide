import { describe, expect, it } from "vitest";
import { treeRows } from "./fileRows";

const show = (paths: string[], shut: string[] = []) =>
  treeRows(
    paths,
    (p) => p,
    (d) => !shut.includes(d),
  ).map(
    (r) => `${"  ".repeat(r.depth)}${r.kind === "dir" ? `${r.name}/ ${r.files.length}` : r.name}`,
  );

describe("treeRows", () => {
  it("has only the files given, folders first and lone folders joined", () => {
    expect(
      show([
        "pom.xml",
        "src/main/java/a/Cart.java",
        "src/main/kotlin/a/Vat.kt",
        "src/main/java/a/b/Fee.java",
      ]),
    ).toEqual([
      "src/main/ 3",
      "  java/a/ 2",
      "    b/ 1",
      "      Fee.java",
      "    Cart.java",
      "  kotlin/a/ 1",
      "    Vat.kt",
      "pom.xml",
    ]);
  });
  it("keeps a folded folder's count", () => {
    expect(show(["src/a/A.kt", "src/b/B.kt"], ["src"])).toEqual(["src/ 2"]);
  });
  it("takes a folder that is new as a whole, and Windows paths", () => {
    expect(show(["lib/new/", "lib\\x\\A.java"])).toEqual([
      "lib/ 2",
      "  x/ 1",
      "    A.java",
      "  new",
    ]);
  });
});
