import { expect, test } from "vitest";
import { isLong, isPasted, pastedPiece, sizeOf } from "../core/attach";
import { match, matchWords } from "../core/palette";
import { has } from "../core/wild";

test("wildcards stand for any letters, anywhere", () => {
  expect(match("*Controller", "VetController.java")?.hits.length).toBe(10);
  expect(match("vet*ller.k?", "VetController.kt")).not.toBeNull();
  expect(match("Con*Vet", "VetController")).toBeNull();
  const by = (n: string) => match("*Controller", n)?.score ?? 0;
  expect(by("VetController")).toBeGreaterThan(by("VetControllerTest"));
  expect(matchWords("open f*l", "Open a file")).not.toBeNull();
  expect(has("orders.created.v1", "orders*v?")).toBe(true);
  expect(has("why?", "why?")).toBe(true);
  expect(has("a.b", "a+b")).toBe(false);
  expect(has("anything", "*")).toBe(true);
  // Many stars take no time where nothing fits.
  expect(has("a".repeat(200_000), `${"a*".repeat(20)}b`)).toBe(false);
});

test("a long text is a piece, a short one is words", () => {
  expect(isLong("a\n".repeat(15))).toBe(false);
  expect(isLong("a\n".repeat(16))).toBe(true);
  expect(isLong("a".repeat(1501))).toBe(true);
  const one = pastedPiece("x\r\ny\r\n", []);
  expect(one).toEqual({ title: "Pasted text", text: "x\ny\n" });
  const two = pastedPiece("z", one ? [one] : []);
  expect(two?.title).toBe("Pasted text 2");
  expect(two && isPasted(two)).toBe(true);
  expect(sizeOf("x\ny\n")).toBe("2 lines");
  expect(pastedPiece("a".repeat(200_001), [])).toBeNull();
});
