import { expect, it } from "vitest";
import { notify, shown } from "../core/notify";

it("shows a repeated message once, with the newest action", () => {
  let hit = 0;
  notify({ text: "Done.", actions: [{ label: "Undo", run: () => (hit = 1) }] });
  notify({ text: "Done.", actions: [{ label: "Undo", run: () => (hit = 2) }] });
  expect(shown()).toHaveLength(1);
  shown()[0]?.actions?.[0]?.run();
  expect(hit).toBe(2);
});
