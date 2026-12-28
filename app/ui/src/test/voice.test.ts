import { describe, expect, it } from "vitest";
import { base64, join, loud, RATE, Slower, size } from "../core/voiceText";
import { moodOf } from "../views/atWork";

describe("what is said, put in the box", () => {
  it("stands between what was there", () => {
    expect(join("", "rename it", "")).toEqual({ text: "Rename it", at: 9 });
    expect(join("Please", "The tests first", "then stop")).toEqual({
      text: "Please the tests first then stop",
      at: 22,
    });
    expect(join("Done. ", "Then run Maven", ".").text).toBe("Done. Then run Maven.");
    // A name keeps its look.
    expect(join("look at", "Docker", "").text).toBe("look at Docker");
    expect(join("", "getTotal is wrong", "").text).toBe("getTotal is wrong");
    expect(join("a", "", "b")).toEqual({ text: "ab", at: 1 });
  });
});

describe("the sound", () => {
  const tone = (hz: number, rate: number, n: number) =>
    Float32Array.from({ length: n }, (_, i) => 0.5 * Math.sin((2 * Math.PI * hz * i) / rate));
  const strong = (s: Int16Array) =>
    Math.sqrt(s.reduce((a, x) => a + (x / 32768) ** 2, 0) / s.length);
  it.each([48_000, 44_100, 16_000])("comes at the right rate from %i", (rate) => {
    const slow = new Slower(rate);
    const all = tone(440, rate, rate);
    const out: number[] = [];
    for (let i = 0; i < all.length; i += 2048) out.push(...slow.more(all.subarray(i, i + 2048)));
    expect(Math.abs(out.length - RATE)).toBeLessThan(40);
    const zero = out.slice(100).filter((x, i, a) => i > 0 && x >= 0 && (a[i - 1] ?? 0) < 0).length;
    expect(Math.abs(zero - 440)).toBeLessThan(6);
    expect(strong(Int16Array.from(out))).toBeCloseTo(0.353, 1);
  });
  it("has nothing of what the ear of the model cannot hear", () => {
    expect(strong(new Slower(48_000).more(tone(12_000, 48_000, 48_000)))).toBeLessThan(0.02);
  });
  it("is told by how loud it is", () => {
    expect(loud(new Float32Array(100))).toBe(0);
    expect(loud(tone(300, 16_000, 1000))).toBeGreaterThan(0.9);
  });
  it("goes over the wire whole", () => {
    const b = Uint8Array.from({ length: 20_000 }, (_, i) => i % 256);
    expect(Uint8Array.from(atob(base64(b)), (c) => c.charCodeAt(0))).toEqual(b);
    expect([size(477_274_496), size(1_350_000_000)]).toEqual(["477 MB", "1.4 GB"]);
  });
});

it("the mark of an agent at work shows what it does", () => {
  expect([moodOf("read"), moodOf("edit")]).toEqual(["read", "edit"]);
  expect(moodOf(undefined)).toBe("think");
});
