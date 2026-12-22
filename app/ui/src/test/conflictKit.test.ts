import { beforeAll, expect, it } from "vitest";
import { type ConflictHandle, mountConflict } from "../editor/conflictKit";
import { linesOf } from "../editor/merge3";

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

let open = -1;
const mount = (b: string, m: string, t: string, more = {}): ConflictHandle =>
  mountConflict(document.createElement("div"), {
    path: "a.txt",
    base: linesOf(b),
    mine: linesOf(m),
    theirs: linesOf(t),
    onChange: (n) => {
      open = n;
    },
    ...more,
  });
const settle = () => new Promise((r) => setTimeout(r));

it("takes a side, changes its mind, and counts what is open", async () => {
  const k = mount("a\nb\nc\nd\ne\n", "a\nx\ny\nc\nd\nE\n", "a\nz\nc\nd\ne\n");
  expect([k.clashes, open]).toEqual([1, 1]);
  k.take("mine");
  await settle();
  expect([k.text(), open]).toEqual(["a\nx\ny\nc\nd\nE\n", 0]);
  k.take("both");
  expect(k.text()).toBe("a\nx\ny\nz\nc\nd\nE\n");
  k.take("theirs");
  expect(k.text()).toBe("a\nz\nc\nd\nE\n");
  k.take("base");
  expect(k.text()).toBe("a\nb\nc\nd\nE\n");
  k.destroy();
});

it("keeps the end of the file right, with and without a last line break", () => {
  const k = mount("a\nb", "a\nx\ny", "a");
  k.take("theirs");
  expect(k.text()).toBe("a");
  k.take("both");
  expect(k.text()).toBe("a\nx\ny");
  k.take("base");
  expect(k.text()).toBe("a\nb");
  k.destroy();
});

it("puts a deletion and its return in the same place", () => {
  const k = mount("a\nb\nc\nd\n", "a\nc\nd\n", "a\nB\nc\nd\n");
  k.take("mine");
  expect(k.text()).toBe("a\nc\nd\n");
  k.take("theirs");
  expect(k.text()).toBe("a\nB\nc\nd\n");
  k.destroy();
});

it("settles a whole file from nothing", () => {
  const k = mount("", "a\nb\n", "c\n");
  k.takeAll("theirs");
  expect(k.text()).toBe("c\n");
  k.takeAll("mine");
  expect(k.text()).toBe("a\nb\n");
  k.destroy();
});

it("takes every clash from one side and goes on from a draft", async () => {
  const b = "1\n2\n3\n4\n5\n6\n7\n";
  const k = mount(b, "1\nm\n3\n4\n5\nm\n7\n", "1\nt\n3\n4\n5\nt\nt\n7\n");
  k.takeAll("theirs");
  expect(k.text()).toBe("1\nt\n3\n4\n5\nt\nt\n7\n");
  const draft = k.draft();
  k.destroy();
  const again = mount(b, "1\nm\n3\n4\n5\nm\n7\n", "1\nt\n3\n4\n5\nt\nt\n7\n", { draft });
  await settle();
  expect(open).toBe(0);
  again.takeAll("mine");
  expect(again.text()).toBe("1\nm\n3\n4\n5\nm\n7\n");
  again.destroy();
});

it("counts an answer given before as settled, and can still change it", async () => {
  const k = mount("a\nb\nc\n", "a\nx\nc\n", "a\nz\nc\n", { answer: linesOf("a\nx and z\nc\n") });
  await settle();
  expect(open).toBe(0);
  k.take("theirs");
  expect(k.text()).toBe("a\nz\nc\n");
  k.destroy();
});
