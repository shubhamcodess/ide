import { expect, test } from "vitest";
import { between } from "../views/pluginChanges";

const marks = (was: string, now: string) => between(was, now).map((l) => l.mark + l.text);

test("old and new lines stand with a few around them", () => {
  const all = Array.from({ length: 20 }, (_, i) => `l${i}`);
  const now = [...all];
  now[10] = "new";
  expect(marks(all.join("\n"), now.join("\n"))).toEqual([
    "…",
    " l7",
    " l8",
    " l9",
    "-l10",
    "+new",
    " l11",
    " l12",
    " l13",
    "…",
  ]);
  expect(marks("a\n", "a\n")).toEqual([]);
  expect(marks("", "a\nb\n")).toEqual(["+a", "+b"]);
});
