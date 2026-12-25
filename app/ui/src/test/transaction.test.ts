import { expect, test } from "vitest";
import { answer, question } from "../core/transaction";

test("Spring's answer in words", () => {
  const v = (result: string) => answer({ result, reference: 0 });
  expect(v('"-"')).toEqual({ open: false, readOnly: false, by: "" });
  expect(v('"rcom.shop.Orders.find"')).toEqual({ open: true, readOnly: true, by: "Orders.find" });
  expect(v("wnull")).toEqual({ open: true, readOnly: false, by: "" });
  expect(v("name cannot be resolved")).toBe(null);
  expect(question("java")).toContain("? ");
  expect(question("kotlin")).toMatch(/^if \(/);
});
