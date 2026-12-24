import { describe, expect, it } from "vitest";
import { joined, type Look, nameFrom, remembered, sayLook, tidy } from "../core/places";
import { rowsOf } from "../views/estate";

const at = (name: string, git = true, build: string | null = "Maven") => ({
  name,
  path: `/o/${name}`,
  build,
  git,
});
const look = (more: Partial<Look>): Look => ({
  kind: "organisation",
  path: "/o",
  name: "o",
  projects: [],
  groups: [],
  ...more,
});

describe("folders as organisations", () => {
  it("says what a folder is in a few words", () => {
    expect(sayLook(look({ projects: [at("a")] }))).toBe("1 project");
    expect(sayLook(look({ kind: "project", projects: [at("a")] }))).toBe("Maven project");
    expect(sayLook(look({ kind: "empty" }))).toBe("no projects yet");
    expect(sayLook(look({ kind: "missing" }))).toBe("not there any more");
  });

  it("shortens the home folder and joins paths the way the system does", () => {
    expect(tidy("/Users/kim/dev/acme")).toBe("~/dev/acme");
    expect(tidy("/home/kim")).toBe("~");
    expect(tidy("C:\\Users\\kim\\dev")).toBe("~\\dev");
    expect(tidy("/opt/code")).toBe("/opt/code");
    expect(joined("/a/b/", "c")).toBe("/a/b/c");
    expect(joined("C:\\dev", "c")).toBe("C:\\dev\\c");
  });

  it("names a clone after its address", () => {
    expect(nameFrom("acme/pay")).toBe("pay");
    expect(nameFrom("git clone git@git.corp:acme/pay.git")).toBe("pay");
    expect(nameFrom("https://github.com/acme/pay/tree/main/src?x=1")).toBe("pay");
    expect(nameFrom("https://git.corp/team/sub/pay/-/issues")).toBe("pay");
    expect(nameFrom("https://github.com/acme/tree")).toBe("tree");
  });

  it("remembers each folder once, the newest first", () => {
    const b = (root: string, n: number) => ({ root, name: root, at: n });
    expect(remembered([b("/a", 1), b("/b", 2)], b("/b", 3))).toEqual([b("/b", 3), b("/a", 1)]);
    const many = Array.from({ length: 20 }, (_, i) => b(`/${i}`, i));
    expect(remembered(many, b("/new", 99))).toHaveLength(12);
  });

  it("lists projects with what builds them, also without Git", () => {
    const l = look({ projects: [at("pay"), at("notes", false, "Node")] });
    const c = { path: "/o/pay", branch: "main" };
    const rows = rowsOf(l, [{ repo: "acme/pay", worktrees: [c] }] as never);
    expect(rows.map((r) => [r.name, r.build, !!r.c])).toEqual([
      ["acme/pay", "Maven", true],
      ["notes", "Node", false],
    ]);
  });
});
