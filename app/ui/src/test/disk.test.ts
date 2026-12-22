import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type Marks = Record<string, string | null>;
const asked: Marks[] = [];
let answer: (changed: Marks) => void = () => {};
vi.mock("../core/rpc", () => ({
  call: vi.fn((_: string, p: { paths: Marks }) => {
    asked.push(p.paths);
    return new Promise((done) => {
      answer = (changed) => done({ changed });
    });
  }),
}));

import { followDisk } from "../core/disk";

beforeEach(() => {
  asked.length = 0;
  vi.useFakeTimers();
});
afterEach(() => vi.useRealTimers());

describe("following what is on screen", () => {
  it("asks once for all, tells each its own, and goes on from the new marks", async () => {
    const dirs: Marks = { "": "1", src: "1" };
    const file: Marks = { "src/A.java": "1" };
    const heard: string[] = [];
    const follow = (marks: Marks) =>
      followDisk("/one", {
        paths: () => ({ ...marks }),
        changed: (path, stamp) => {
          heard.push(`${path}=${stamp}`);
          marks[path] = stamp;
        },
      });
    const stops = [follow(dirs), follow(file)];
    await vi.advanceTimersByTimeAsync(60);
    expect(asked).toEqual([{ "": "1", src: "1", "src/A.java": "1" }]);
    answer({ src: "2", "src/A.java": null });
    await vi.advanceTimersByTimeAsync(200);
    expect(heard).toEqual(["src=2", "src/A.java=null"]);
    expect(asked[1]).toEqual({ "": "1", src: "2", "src/A.java": null });
    for (const stop of stops) stop();
  });

  it("is silent once nothing is shown any more", async () => {
    const changed = vi.fn();
    const stop = followDisk("/two", { paths: () => ({ a: "1" }), changed });
    await vi.advanceTimersByTimeAsync(60);
    stop();
    answer({ a: "2" });
    await vi.advanceTimersByTimeAsync(5000);
    expect(changed).not.toHaveBeenCalled();
    expect(asked).toHaveLength(1);
  });
});
