import { beforeEach, expect, it, vi } from "vitest";

const calls: [string, Record<string, unknown>][] = [];
let answer: (cmd: string) => unknown = () => ({});
vi.mock("../core/rpc", () => ({
  subscribe: vi.fn(async () => () => {}),
  call: vi.fn(async (cmd: string, p: Record<string, unknown>) => {
    calls.push([cmd, p]);
    return answer(cmd);
  }),
}));

import { shown } from "../core/notify";
import { unsavedText } from "../editor/state";
import { isJava, toKotlin } from "../editor/toKotlin";

const f = { root: "/w", path: "a/Order.java" };
beforeEach(() => {
  calls.length = 0;
  unsavedText.clear();
});

it("makes a file beside the Java, which stays until it is deleted", async () => {
  answer = (cmd) =>
    cmd === "file.read"
      ? { text: "class Order {}" }
      : cmd === "code.to_kotlin"
        ? { text: "class Order\n", notes: [{ line: 3, message: "look" }] }
        : { trash_id: "1" };
  await toKotlin(f);
  expect(calls).toContainEqual([
    "file.create",
    { root: "/w", path: "a/Order.kt", text: "class Order\n" },
  ]);
  expect(calls.some(([c]) => c === "file.delete")).toBe(false);
  const n = shown().at(-1);
  expect(n?.text).toContain("1 place to look at");
  expect(n?.actions?.map((a) => a.label)).toEqual(["Show them", "Compare", "Delete Order.java"]);
  n?.actions?.at(-1)?.run();
  await vi.waitFor(() =>
    expect(calls).toContainEqual(["file.delete", { root: "/w", path: "a/Order.java" }]),
  );
});

it("a refusal makes nothing", async () => {
  answer = (cmd) => {
    if (cmd === "code.to_kotlin") throw new Error("the Java has a syntax error on line 2");
    return { text: "class {" };
  };
  await toKotlin(f);
  expect(calls.some(([c]) => c === "file.create")).toBe(false);
  expect(shown().at(-1)?.text).toContain("syntax error on line 2");
  expect(isJava("a/package-info.java")).toBe(false);
});
