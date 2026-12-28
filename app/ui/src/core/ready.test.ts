import { expect, test } from "vitest";
import { chosen, type Ready } from "./ready";

const one = (more: Partial<Ready>): Ready => ({
  id: "a",
  title: "A",
  says: "",
  on: true,
  usual: true,
  agents: [],
  projects: [],
  ...more,
});

test("only what differs from the usual is kept", () => {
  expect(chosen([one({}), one({ id: "b", on: false, usual: false })])).toEqual({});
  expect(
    chosen([
      one({ on: false }),
      one({ id: "b", usual: false, agents: ["kind:codex"] }),
      one({ id: "c", projects: ["/x"] }),
    ]),
  ).toEqual({
    a: { on: false },
    b: { on: true, agents: ["kind:codex"] },
    c: { projects: ["/x"] },
  });
});
