import { expect, it } from "vitest";
import type { Profile } from "../core/running";
import { holdsSecrets, movedTo } from "../views/reviewRuns";

const profile = (more: Partial<Profile> = {}) =>
  ({
    name: "shop",
    root: "/w/shop",
    kind: "main",
    launch: "direct",
    args: ["--file=/w/shop/data.json"],
    vm_args: [],
    env: { HOME_DIR: "/w/shop", OTHER: "/w/shop.worktrees/x" },
    props: {},
    secret_env: {},
    secret_props: {},
    depends_on: [],
    ...more,
  }) as unknown as Profile;

it("moves every path of a run setting to the other folder, and only those", () => {
  const p = movedTo(profile(), "/w/shop", "/w/shop.worktrees/pr-7");
  expect(p.root).toBe("/w/shop.worktrees/pr-7");
  expect(p.args).toEqual(["--file=/w/shop.worktrees/pr-7/data.json"]);
  expect(p.env).toEqual({ HOME_DIR: "/w/shop.worktrees/pr-7", OTHER: "/w/shop.worktrees/x" });
  expect(p.name).toBe("shop");
});

it("tells which run settings hold secrets", () => {
  expect(holdsSecrets(profile())).toBe(false);
  expect(holdsSecrets(profile({ secret_env: { X: "run/x" } }))).toBe(true);
  expect(holdsSecrets(profile({ env: { DB_PASSWORD: "x" } }))).toBe(true);
  expect(holdsSecrets(profile({ args: ["--spring.datasource.password=x"] }))).toBe(true);
});
