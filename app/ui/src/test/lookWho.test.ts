import { expect, test, vi } from "vitest";

const call = vi.fn();
vi.mock("../core/rpc", () => ({ call, subscribe: async () => () => undefined }));

test("who is signed in is asked once at a time, and no answer is no news", async () => {
  const { lookWho, who } = await import("../core/accounts");
  const yes = { signed_in: true, as: "someone@example.com" };
  call.mockResolvedValueOnce(yes);
  const [a, b] = await Promise.all([lookWho("x"), lookWho("x")]);
  expect([a, b]).toEqual([yes, yes]);
  expect(call).toHaveBeenCalledTimes(1);
  call.mockRejectedValueOnce(new Error("already runs"));
  expect(await lookWho("x")).toEqual(yes);
  call.mockResolvedValueOnce({ signed_in: null });
  await lookWho("x");
  expect(who().x).toEqual(yes);
  call.mockResolvedValueOnce({ signed_in: false });
  await lookWho("x");
  expect(who().x).toEqual({ signed_in: false });
});
