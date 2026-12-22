import { describe, expect, it } from "vitest";
import {
  ago,
  type CatalogFilter,
  type CatalogRepo,
  type Checkout,
  filterCatalog,
  needs,
} from "../core/estate";

const repo = (full: string, more: Partial<CatalogRepo> = {}): CatalogRepo => ({
  full_name: full,
  owner: full.split("/")[0] ?? "",
  name: full.split("/")[1] ?? "",
  default_branch: "main",
  topics: [],
  archived: false,
  pushed_at: null,
  language: "Java",
  pinned: false,
  tags: [],
  cloned: false,
  ...more,
});
const all: CatalogFilter = { text: "", owner: null, language: null, archived: false };

describe("catalog filter", () => {
  const list = [
    repo("acme/payment-router", { topics: ["kafka"] }),
    repo("acme/payment-ui", { language: "TypeScript" }),
    repo("other/ledger", { archived: true, tags: ["money"] }),
  ];
  const names = (f: Partial<typeof all>) =>
    filterCatalog(list, { ...all, ...f }).map((r) => r.name);
  it("needs every word, in the name, topics or tags", () => {
    expect(names({ text: "pay kafka" })).toEqual(["payment-router"]);
    expect(names({ text: "MONEY", archived: true })).toEqual(["ledger"]);
  });
  it("hides archived ones unless asked, and filters owner and language", () => {
    expect(names({})).toEqual(["payment-router", "payment-ui"]);
    expect(names({ owner: "other", archived: true })).toEqual(["ledger"]);
    expect(names({ language: "TypeScript" })).toEqual(["payment-ui"]);
  });
  it("is far inside the 50 ms budget for 2,000 repositories", () => {
    const many = Array.from({ length: 2000 }, (_, i) => repo(`acme/service-${i}`));
    const t = performance.now();
    expect(filterCatalog(many, { ...all, text: "service 1999" })).toHaveLength(1);
    expect(performance.now() - t).toBeLessThan(50);
  });
});

describe("what a checkout needs", () => {
  const c = (status: Checkout["status"]): Checkout => ({
    branch: "main",
    path: "/r",
    linked: false,
    status,
  });
  it("says it in words, and nothing when clean", () => {
    expect(needs(c({ exists: true }))).toEqual([]);
    expect(
      needs(c({ exists: true, staged: 1, untracked: 2, ahead: 3, behind: 4 }), 1).map(
        (n) => n.text,
      ),
    ).toEqual(["3 changed", "3 to push", "4 behind", "1 stashed"]);
    expect(needs(c({ exists: false }))[0]?.tone).toBe("danger");
  });
});

it("tells times roughly", () => {
  const now = Date.parse("2026-12-20T12:00:00Z");
  expect(ago(now / 1000 - 30, now)).toBe("just now");
  expect(ago("2026-12-20T09:00:00Z", now)).toBe("3 h ago");
  expect(ago("2026-12-10T12:00:00Z", now)).toBe("10 days ago");
  expect(ago("2026-02-10T12:00:00Z", now)).toBe("10 months ago");
  expect(ago("2024-01-10T12:00:00Z", now)).toBe("3 years ago");
  expect(ago(null, now)).toBe("");
});
