import { beforeEach, expect, it, vi } from "vitest";

/** Trust asked for where something stopped for want of it (ADR-0147). */
const d = vi.hoisted(() => ({ answer: true, saved: [] as unknown[], asked: [] as string[] }));
vi.mock("../core/confirm", () => ({
  askConfirm: (q: { title: string }) => {
    d.asked.push(q.title);
    return Promise.resolve(d.answer);
  },
}));
vi.mock("../core/prefs", async (real) => ({
  ...((await real()) as object),
  savePref: (_: string, v: unknown) => {
    d.saved.push(v);
    return Promise.resolve(true);
  },
}));

import { failed, Told } from "../core/access";
import { shown } from "../core/notify";
import { setTrusted, wantsTrust, withTrust } from "../core/trust";

const no = (root: string) =>
  new Error(
    `\`${root}\` is not trusted yet, and an agent can start programs its files name: trust the folder first`,
  );

beforeEach(() => {
  setTrusted([]);
  d.saved.length = 0;
  d.asked.length = 0;
  d.answer = true;
});

it("knows which folder an answer wants trusted", () => {
  expect(wantsTrust(no("/w/shop"))).toBe("/w/shop");
  expect(
    wantsTrust("the Git settings of `/w/a b` start a program (filter.x): trust the folder first"),
  ).toBe("/w/a b");
  expect(wantsTrust(new Error("`/w/shop` is gone"))).toBeNull();
});

it("asks for each folder by its name and goes on by itself", async () => {
  const left = ["/w/shop", "/w/libs"];
  const got = await withTrust(async () => {
    const root = left[d.saved.length];
    if (root) throw no(root);
    return "begun";
  });
  expect(got).toBe("begun");
  expect(d.asked).toEqual(["Trust shop?", "Trust libs?"]);
  expect(d.saved.at(-1)).toEqual(["/w/shop", "/w/libs"]);
});

it("leaves it at a no, and never asks twice for one folder", async () => {
  d.answer = false;
  await expect(withTrust(() => Promise.reject(no("/w/shop")))).rejects.toBeInstanceOf(Told);
  expect(d.saved).toEqual([]);
  d.answer = true;
  await expect(withTrust(() => Promise.reject(no("/w/shop")))).rejects.toThrow("trust the folder");
  expect(d.asked).toHaveLength(2);
});

it("puts the way out on an error shown from anywhere", async () => {
  failed(no("/w/shop"));
  const act = shown().at(-1)?.actions?.[0];
  expect(act?.label).toBe("Trust shop");
  act?.run();
  await vi.waitFor(() => expect(d.saved).toEqual([["/w/shop"]]));
});
