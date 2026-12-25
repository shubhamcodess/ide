import { expect, test } from "vitest";
import { type Around, type Jvm, READY, rowsOf } from "../core/jvms";

const jvm = (o: Partial<Jvm>): Jvm => ({
  pid: 1,
  name: "shop.Till",
  up_ms: 180_000,
  debug: "ready",
  port: 5005,
  root: "/w/shop",
  tool: false,
  run: null,
  ...o,
});
const around: Around = {
  here: "/w/shop",
  names: { till: "Till-3" },
  joined: (j) => [5, 8].includes(j.pid),
};
const all = [
  jvm({ pid: 9, name: "org.gradle.launcher.GradleMain", tool: true, debug: "off", port: null }),
  jvm({ pid: 2, name: "lib.Other", root: "/w/lib", port: 5006 }),
  jvm({ pid: 3, name: "pay.jar", debug: "off", port: null, root: null }),
  jvm({ pid: 4, name: "a.TakenKt", debug: "taken", port: 5007 }),
  jvm({ pid: 5, debug: "taken", port: 6000 }),
  jvm({ pid: 6, run: "till" }),
  jvm({ pid: 7, name: "a.Sleepy", debug: "asleep", port: null }),
  jvm({ pid: 8, name: "a.Woken", debug: "which", port: null, ports: [8080] }),
];

test("what can be joined comes first, the open project's before others", () => {
  const rows = rowsOf(all, "", around);
  expect(rows.map((r) => r.label)).toEqual([
    "Till-3",
    "Sleepy",
    "Other",
    "TakenKt",
    "Till",
    "Woken",
    "pay.jar",
  ]);
  expect(rows[0]?.group).toBe(READY);
  expect(rows[0]?.description).toBe("shop, port 5005, started 3 min ago, process 6");
  // One of another debugger cannot be chosen; ours is shown.
  expect(rows.map((r) => !!r.disabled)).toEqual([false, false, false, true, false, false, false]);
});

test("a port, a name, a project or a build tool that is asked for", () => {
  expect(rowsOf(all, "5006", around).map((r) => r.label)).toEqual([
    "Port 5006 on this computer",
    "Other",
  ]);
  expect(rowsOf(all, "99999", around).map((r) => r.id)).toEqual(["none"]);
  expect(rowsOf(all, "lib", around).map((r) => r.label)).toEqual(["Other"]);
  expect(rowsOf(all, "gradle", around).map((r) => r.label)).toEqual(["GradleMain"]);
});

test("before the answer is there, and when nothing runs", () => {
  expect(rowsOf(null, "", around)[0]?.label).toBe("Looking for running JVMs…");
  expect(rowsOf(null, "5005", around)[0]?.port).toBe(5005);
  expect(rowsOf([], "", around)[0]?.disabled).toBe(true);
});
