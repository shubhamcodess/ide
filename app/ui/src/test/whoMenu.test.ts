import { describe, expect, it } from "vitest";
import type { IdCheck, Identity } from "../core/identity";
import type { MenuItem } from "../core/menu";
import { whoEntries } from "../core/whoMenu";

const work: Identity = { id: "work", name: "Ann", email: "ann@corp.example" };
const home: Identity = { id: "home", name: "Ann", email: "ann@home.example" };
const check = (more: Partial<IdCheck>): IdCheck => ({
  ...{ root: "/w/shop", effective: work, expected: null, ok: true },
  ...more,
});
const none = { use: () => {}, add: () => {}, manage: () => {} };
const items = (c: IdCheck, all: Identity[]) =>
  whoEntries(c, all, none).filter((e): e is MenuItem => e !== "-");

describe("the names one can commit under", () => {
  it("ticks the one in use, by address and not by name alone", () => {
    const l = items(check({}), [work, home]);
    expect(l.filter((e) => e.checked).map((e) => e.meta)).toEqual(["ann@corp.example"]);
    expect(l.at(-2)?.label).toBe("Add another…");
  });
  it("shows a name that is not in the list", () => {
    const l = items(check({ effective: { name: "Ann", email: "ann@old.example" } }), [work]);
    expect(l.filter((e) => e.checked).map((e) => e.meta)).toEqual(["ann@old.example"]);
  });
  it("offers the way back only from a choice made by hand", () => {
    const back = (c: IdCheck) =>
      items(c, [work, home]).some((e) => e.label === "Follow the settings again");
    expect(back(check({ rule: { scope: "org" }, by_rule: work }))).toBe(false);
    expect(back(check({ effective: home, rule: { scope: "worktree" }, by_rule: work }))).toBe(true);
    expect(back(check({ effective: home, rule: { scope: "worktree" }, by_rule: null }))).toBe(
      false,
    );
  });
  it("asks for nothing when the one in use is clicked", () => {
    const asked: (string | undefined)[] = [];
    const l = whoEntries(check({}), [work, home], { ...none, use: (id) => asked.push(id) });
    for (const e of l) if (e !== "-" && e.meta) e.run?.();
    expect(asked).toEqual(["home"]);
  });
});
