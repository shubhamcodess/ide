import { expect, test } from "vitest";
import { pastOf, type Walk, walkOn } from "../core/said";

test("earlier messages come back with Up, and the draft with Down", () => {
  const past = pastOf([
    { at: 1, text: "one" },
    { at: 3, text: "two\nlines" },
    { at: 2, text: " " },
    { at: 4, text: "one" },
  ]);
  expect(past).toEqual(["one", "two\nlines"]);
  let text = "draft";
  let walk: Walk | null = null;
  const press = (key: string, caret = text.length) => {
    const r = walkOn(key, { text, caret, walk }, past);
    if (r) ({ text, walk } = r);
    return r ? text : null;
  };
  // Within one's own words the cursor moves as always.
  expect(press("ArrowUp")).toBeNull();
  expect(press("ArrowDown")).toBeNull();
  expect(press("ArrowUp", 0)).toBe("one");
  expect(press("ArrowUp")).toBe("two\nlines");
  expect(press("ArrowUp")).toBe("two\nlines");
  expect(press("ArrowDown")).toBe("one");
  expect(press("ArrowDown")).toBe("draft");
  // One that was changed is one's own.
  press("ArrowUp", 0);
  text += "!";
  expect(press("ArrowUp")).toBeNull();
});
