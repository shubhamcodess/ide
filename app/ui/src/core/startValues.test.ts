import { describe, expect, it } from "vitest";
import { placeOf, rowsOf, type StartValues } from "./startValues";

const all: StartValues = {
  env: {
    SHOP_DB_URL: { layer: "folder", from: "/work/shop", value: "a" },
    REGION: {
      layer: "group",
      from: "Checkout",
      value: "eu",
      overrides: [
        { layer: "folder", from: "/work/shop", value: "us" },
        { layer: "profile", secret: true },
      ],
    },
  },
  props: { "shop.db-url": { layer: "profile", value: "b" } },
  group: "Checkout",
  running: { changed: ["REGION"] },
};

describe("what an application starts with", () => {
  it("has what was replaced, the last one first", () => {
    const [region] = rowsOf(all, "env", false);
    expect(region?.name).toBe("REGION");
    expect(region?.was.map(placeOf)).toEqual(["This run setting", "Shared in shop"]);
    expect(region?.changed).toBe(true);
  });
  it("says when Spring takes a property instead of a variable", () => {
    expect(rowsOf(all, "env", true).find((r) => r.name === "SHOP_DB_URL")?.beaten).toBe(
      "shop.db-url",
    );
    expect(rowsOf(all, "env", false).every((r) => !r.beaten)).toBe(true);
    expect(rowsOf(all, "props", true)[0]?.beaten).toBeUndefined();
  });
  it("finds by name, value, place, and by what was replaced", () => {
    const names = (q: string) => rowsOf(all, "env", false, q).map((r) => r.name);
    expect(names("region")).toEqual(["REGION"]);
    expect(names("us")).toEqual(["REGION"]);
    expect(names("shared in")).toEqual(["REGION", "SHOP_DB_URL"]);
    expect(names("nothing")).toEqual([]);
  });
});
