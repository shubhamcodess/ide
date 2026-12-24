import { beforeEach, describe, expect, test } from "vitest";
import { openFolder } from "../core/layout";
import {
  type Config,
  chosen,
  forgetTests,
  pick,
  recentTests,
  rememberTests,
  setConfigs,
  setRepoHere,
  setTestRun,
  stayed,
  stayWith,
  stoppable,
  type TestRun,
  testRunOf,
  testsName,
} from "../core/running";
import { groupsOf, lookOf } from "../shell/RunPanel";

const app = (root: string, name: string): Config => ({
  run: `w/${name}`,
  ws: "w",
  name,
  root,
  kind: "spring_boot",
  main: `com.${name}`,
});
const none = { find: "", running: [], here: [], file: [], recent: [], others: [], found: [] };

describe("the top bar's run area", () => {
  beforeEach(() => {
    openFolder("/w");
    setConfigs([app("/w/shop", "shop"), app("/w/pay", "pay")]);
    setRepoHere({ root: "/w/shop", build: true });
    stayWith("");
    setTestRun(null);
  });

  test("follows the open file, or stays with one of another repository", () => {
    expect(chosen()?.name).toBe("shop");
    stayWith("w/pay");
    expect(stayed()?.name).toBe("pay");
    expect(chosen()?.name).toBe("pay");
    // Another folder is in front: a setting of the one before does not stay.
    openFolder("/other");
    expect(stayed()).toBeUndefined();
    openFolder("/w");
    setRepoHere({ root: "/w/pay", build: true });
    expect(stayed()).toBeUndefined();
    expect(chosen()?.name).toBe("pay");
    setRepoHere({ root: "/w/shop", build: true });
    pick(app("/w/shop", "shop"));
    expect(chosen()?.name).toBe("shop");
  });

  test("tests run from the code are next, once each, and say how they stand", () => {
    rememberTests("/w/shop", [{ class: "a.PriceTest", method: "finds" }]);
    rememberTests("/w/shop", [{ class: "a.PriceTest" }]);
    rememberTests("/w/shop", [{ class: "a.PriceTest", method: "finds" }]);
    expect(recentTests().map((c) => c.name)).toEqual(["PriceTest.finds", "PriceTest"]);
    const c = chosen() as Config;
    expect(c.name).toBe("PriceTest.finds");
    const run = (state: string, failed = 0) =>
      setTestRun({
        id: 1,
        root: "/w/shop",
        tests: [{ class: "a.PriceTest", method: "finds" }],
        state,
        counts: { total: 1, passed: 1 - failed, failed, errors: 0, skipped: 0 },
      } as TestRun);
    run("running");
    expect(stoppable(c)).toBe(true);
    expect(lookOf(c).dot).toBe("live");
    run("failed", 1);
    expect(lookOf(c)).toMatchObject({ dot: "bad", words: "1 failed" });
    expect(testRunOf(recentTests()[1] as Config)).toBeUndefined();
    forgetTests(c);
    expect(chosen()?.name).toBe("shop");
  });

  test("names", () => {
    expect(testsName([])).toBe("All tests");
    expect(testsName([{ class: "a.b.OrderTest$Refunds" }])).toBe("Refunds");
    expect(testsName([{ class: "A" }, { class: "B" }])).toBe("2 tests");
  });

  test("each thing is listed once, where it matters most", () => {
    const shop = app("/w/shop", "shop");
    const pay = app("/w/pay", "pay");
    const main = (m: string) => ({
      id: `main:${m}`,
      name: m.split(".").pop() ?? m,
      main: m,
      icon: "play" as const,
      root: "/w/shop",
    });
    const g = groupsOf({
      ...none,
      root: "/w/shop",
      running: [pay],
      here: [shop],
      file: [main("com.shop"), main("com.Tool")],
      found: [main("com.Tool"), main("com.Job")],
      others: [pay],
    });
    expect(g.map((x) => [x.title, x.rows.map((r) => r.name)])).toEqual([
      ["Running", ["pay"]],
      ["shop", ["shop"]],
      ["In the open file", ["Tool"]],
      ["Can be started, no setting yet", ["Job"]],
    ]);
    expect(groupsOf({ ...none, root: "/w/shop", here: [shop], others: [pay], find: "PA" })).toEqual(
      [expect.objectContaining({ title: "Other repositories" })],
    );
  });
});
