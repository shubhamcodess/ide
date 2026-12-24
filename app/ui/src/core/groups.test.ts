import { describe, expect, it } from "vitest";
import { formFrom, formOf, specOf, TEMPLATES } from "../editor/savedContainer";
import { boxesToldOf, toldOf } from "./groups";

const none = { containers: [], started: [], failed: [], skipped: [] };
describe("how a group start is told", () => {
  it("counts what runs", () =>
    expect(
      toldOf("Shop", {
        ...none,
        containers: [{ name: "db" }],
        started: [{ run: "a" }, { run: "b" }],
        elapsed_ms: 4200,
      }),
    ).toEqual({ ok: true, text: "Shop runs: 1 container and 2 services, ready in 4 s." }));
  it("names what is left out by what it needs", () =>
    expect(
      toldOf("Shop", {
        ...none,
        failed: [
          { run: "orders", error: "x" },
          { run: "till", error: "y" },
        ],
        skipped: [{ run: "web", because: "orders" }],
      }).text,
    ).toBe("Shop: orders, till did not start. web was left out, as it needs orders."));
  it("says one reason once", () => {
    const error = "no container engine answers (no engine socket found)";
    expect(
      boxesToldOf([
        { container: "db", error },
        { container: "cache", error },
      ]),
    ).toEqual([{ text: "db, cache: no container engine answers on this computer.", engine: true }]);
  });
});

describe("a saved container", () => {
  const made = (over: object, t = TEMPLATES[0]) =>
    specOf({ ...formOf(t, (n) => n === "postgres"), ...over });
  it("asks for a password and keeps only its key", () => {
    expect(made({})).toMatch(/POSTGRES_PASSWORD needs a value/);
    const form = formOf(TEMPLATES[0], () => false);
    form.vars = form.vars.map((v) => (v.secret ? { ...v, value: "test-only" } : v));
    const r = specOf(form);
    if (typeof r === "string") throw new Error(r);
    expect(r.secrets).toEqual([["postgres/postgres_password", "test-only"]]);
    expect(JSON.stringify(r.spec)).not.toContain("test-only");
    expect(r.spec.volumes).toEqual([
      { source: "postgres-data", target: "/var/lib/postgresql/data" },
    ]);
    // Renamed, it still has its data and its password.
    const again = specOf({ ...formFrom(r.spec), name: "orders-db" });
    if (typeof again === "string") throw new Error(again);
    expect(again.spec.volumes?.[0]?.source).toBe("postgres-data");
    expect(again.spec.secret_env).toEqual({ POSTGRES_PASSWORD: "postgres/postgres_password" });
    expect(again.secrets).toEqual([]);
  });
  it("takes a free name and other ports, and says what is wrong", () => {
    expect(formOf(TEMPLATES[0], (n) => n === "postgres").name).toBe("postgres-2");
    const redis = TEMPLATES.find((t) => t.id === "redis");
    const r = made({ ports: "6380:6379" }, redis);
    if (typeof r === "string") throw new Error(r);
    expect(r.spec.ports).toEqual([{ container: 6379, host: 6380 }]);
    expect(made({ ports: "x" }, redis)).toMatch(/not a port/);
    expect(made({ name: "a b" }, redis)).toMatch(/name/);
    expect(made({ memory: "2" }, redis)).toMatch(/Memory/);
  });
});
