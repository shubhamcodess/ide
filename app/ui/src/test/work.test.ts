import { expect, test } from "vitest";
import { movedOwners, newId, sharedBy } from "../core/identity";
import { byDay, dayName, dayOf, shift } from "../core/work";
import { fitted, ownWords } from "../views/commitBox";

const rule = (value: string, identity: string) => ({ scope: "org", value, identity });

test("an organisation has one name in commits, or says that its owners differ", () => {
  const rules = [rule("h/A", "work"), rule("h/b", "work"), rule("h/c", "home")];
  expect(sharedBy(["h/a", "h/b"], rules)).toBe("work");
  expect(sharedBy(["h/a", "h/c"], rules)).toBeNull();
  expect(sharedBy(["h/x"], rules)).toBe("");
});

test("the name goes along with the owners of an organisation", () => {
  const rules = [rule("h/a", "work"), rule("h/b", "work")];
  expect(movedOwners(["h/a", "h/b"], ["h/a", "h/c"], rules)).toEqual({
    save: ["h/c"],
    forget: ["h/b"],
    identity: "work",
  });
  expect(movedOwners([], ["h/a"], rules).save).toEqual([]);
});

test("ids of names are plain and not taken", () => {
  expect(newId("Ann.B@Work.example", [])).toBe("ann-b-work-example");
  expect(newId("a@b.c", ["a-b-c"])).toBe("a-b-c-2");
});

test("days follow this computer's calendar", () => {
  expect(shift("2026-03-01", -1)).toBe("2026-02-28");
  expect(dayName("2026-12-24", "2026-12-24")).toBe("Today");
  expect(dayName("2026-12-23", "2026-12-24")).toBe("Yesterday");
  const at = (h: number) => new Date(2026, 11, 24, h).toISOString();
  const days = byDay([
    { ts: at(23) },
    { ts: at(1) },
    { ts: new Date(2026, 11, 23, 23).toISOString() },
  ]);
  expect(days.map((d) => [d.day, d.rows.length])).toEqual([
    [dayOf(new Date(2026, 11, 24)), 2],
    ["2026-12-23", 1],
  ]);
});

test("own words stay when a message is fitted to the rules", () => {
  expect(ownWords("PAY-12: Retry twice\n\nWhy")).toBe("Retry twice");
  expect(ownWords("[PAY-12] Retry")).toBe("Retry");
  const d = { message: "all", title: "PAY-1: Retry", trailers: ["Signed-off-by: A <a@b.c>"] };
  expect(fitted("", d)).toBe("all");
  expect(fitted("Retry\n\nBecause it fails.", d)).toBe(
    "PAY-1: Retry\n\nBecause it fails.\n\nSigned-off-by: A <a@b.c>",
  );
  expect(fitted("x\n\nWhy.\n\nSigned-off-by: A <a@b.c>", d)).toBe(
    "PAY-1: Retry\n\nWhy.\n\nSigned-off-by: A <a@b.c>",
  );
});
