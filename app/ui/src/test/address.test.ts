import { describe, expect, it } from "vitest";
import { addressEntries, type Near } from "../core/address";
import type { MenuItem } from "../core/menu";
import { fileNameOf, partsOf, textOf } from "../kit/logParts";

const near = (more: Partial<Near> = {}): Near => ({
  ip: "192.168.1.7",
  name: "en0",
  vpn: false,
  answers: true,
  ...more,
});
const items = (...a: Parameters<typeof addressEntries>) =>
  addressEntries(...a).filter((e): e is MenuItem => e !== "-");

describe("the address of what runs", () => {
  it("opens, is asked, and is copied for here and for the network", () => {
    const all = items({ port: 8080 }, [near(), near({ ip: "10.8.0.2", vpn: true })]);
    expect(all.map((i) => `${i.label} ${i.meta ?? ""}`.trim())).toEqual([
      "Open in the browser localhost:8080",
      "Send a request…",
      "Copy link localhost:8080",
      "Copy link for the network 192.168.1.7:8080",
      "Copy link for the VPN 10.8.0.2:8080",
    ]);
    expect(all.every((i) => !i.disabled)).toBe(true);
  });
  it("says why others cannot reach it", () => {
    expect(items({ port: 1 }, [near({ answers: false })]).at(-1)).toMatchObject({
      disabled: true,
      reason: expect.stringContaining("server.address"),
    });
    expect(items({ port: 1 }, []).at(-1)?.reason).toContain("no network");
  });
  it("a database has no page", () => {
    expect(items({ port: 5432, page: false }, [near()]).map((i) => i.label)).toEqual([
      "Copy address",
      "Copy address for the network",
    ]);
  });
});

describe("parts of an output", () => {
  const T = 1_000_000_000_000;
  const all = [
    { n: 1, text: "\u001b[32mstarts\u001b[0m", level: "INFO", at_ms: T },
    { n: 2, text: "ERROR no", level: "ERROR", at_ms: T + 400_000 },
    { n: 3, text: "\tat a.B.c(B.java:1)", level: "ERROR", at_ms: T + 400_000 },
    { n: 4, text: "goes on", at_ms: T + 500_000 },
  ];
  it("offers what differs from everything", () => {
    const parts = partsOf({ all, shown: all.slice(1, 3), picked: all.slice(0, 1) });
    expect(parts.map((p) => [p.label, p.lines.length])).toEqual([
      ["Selected lines", 1],
      ["What the filter shows", 2],
      ["Everything", 4],
      ["Errors with stack traces", 2],
      ["The last 5 minutes", 3],
    ]);
    const two = all.slice(1, 3);
    expect(partsOf({ all: two, shown: two, picked: [] }).map((p) => p.label)).toEqual([
      "Everything",
    ]);
  });
  it("takes a stack trace that was only printed for an error", () => {
    const said = [
      "order 1 is paid",
      'Exception in thread "main" java.lang.IllegalStateException: no tea',
      "\tat c.Pay.main(Pay.java:12)",
      "Caused by: java.io.IOException",
      "\t... 3 more",
      "look at this (now)",
    ].map((text, n) => ({ n, text, level: n > 1 ? "INFO" : undefined }));
    const errors = partsOf({ all: said, shown: said, picked: [] })[1];
    expect(errors?.lines.map((l) => l.n)).toEqual([1, 2, 3, 4]);
  });
  it("is text without colours, with the names of several programs", () => {
    expect(textOf(all.slice(0, 2))).toBe("starts\nERROR no");
    expect(textOf([{ n: 1, text: "x", from: { text: "api" } }])).toBe("api | x");
  });
  it("has a name every system takes", () => {
    expect(fileNameOf("shop/api: a", new Date(2026, 0, 2, 3, 4, 5))).toBe(
      "shop-api- a 2026-01-02 03.04.05.log",
    );
  });
});
