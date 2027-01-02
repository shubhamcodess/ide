import { afterEach, expect, it } from "vitest";
import { discover, moved } from "../core/rpc";

/** The shell gives the endpoint once to a page, and says when it cannot (ADR-0148). */
const win = window as { __TAURI__?: unknown };
const says = (v: unknown) => {
  win.__TAURI__ = { core: { invoke: () => Promise.resolve(v) } };
};
afterEach(() => {
  delete win.__TAURI__;
});

it("takes what the shell gives, and goes on with what it has when that is nothing", async () => {
  const ep = { url: "ws://127.0.0.1:4000", token: "t" };
  says(ep);
  expect(await discover()).toEqual(ep);
  says(null);
  expect(await discover()).toBeUndefined();
  expect(moved()).toBe(false);
});

it("knows that only a new load of the page helps", async () => {
  says({ moved: true });
  expect(await discover()).toBeUndefined();
  expect(moved()).toBe(true);
});
