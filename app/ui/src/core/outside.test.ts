import { describe, expect, it } from "vitest";
import { type Config, type Outside, type Running, withOutside } from "./running";

const shop: Config = {
  ...{ run: "pay", ws: "", name: "payments", root: "/pretend/shop" },
  ...{ kind: "spring_boot", main: "shop.App" },
};
const one = (more: Partial<Outside> = {}): Outside => ({
  ...{ pid: 7, name: "shop.App", root: "/pretend/shop", run: "pay", ports: [8080, 9090] },
  ...{ started_ms: 1, ...more },
});
const run = (status: string): Running => ({ run: "pay", name: "payments", status, ports: {} });

describe("what was started in a terminal", () => {
  it("stands as the run of its setting", () => {
    const r = withOutside({ configs: [shop], runs: [run("stopped")] }, [one({ term: 3 })]);
    expect(r.configs).toEqual([shop]);
    expect(r.runs).toHaveLength(1);
    expect(r.runs[0]).toMatchObject({
      ...{ run: "pay", status: "running", pid: 7 },
      ...{ ports: { http: 8080, also: 9090 }, outside: { term: 3 } },
    });
  });

  it("has an entry of its own without a setting, or beside one that runs here", () => {
    const till = one({ pid: 8, name: "shop.till.TillKt", run: null, ports: [8081] });
    const jar = one({ pid: 9, name: "till-1.4.jar", module: "till", run: null, ports: [8082] });
    const r = withOutside({ configs: [shop], runs: [run("running")] }, [one(), till, jar]);
    expect(r.configs.map((c) => c.name)).toEqual(["payments", "App", "TillKt", "till"]);
    expect(r.runs[0]?.outside).toBeUndefined();
    expect(new Set(r.runs.map((x) => x.run)).size).toBe(4);
    // A jar says no class to start it by.
    expect(r.configs[3]?.main).toBeNull();
  });

  it("keeps two of the same apart", () => {
    const r = withOutside({ configs: [shop], runs: [] }, [one(), one({ pid: 8 })]);
    expect(r.runs.map((x) => x.pid)).toEqual([7, 8]);
    expect(r.runs[1]?.run).not.toBe(r.runs[0]?.run);
  });
});
