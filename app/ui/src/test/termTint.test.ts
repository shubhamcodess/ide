import { expect, it } from "vitest";
import { tintsIn } from "../editor/termTint";

/** `tone:words` of what is coloured. */
const seen = (line: string) => tintsIn(line).map((t) => `${t.tone}:${line.slice(t.start, t.end)}`);

it("colours a plain prompt and the command behind it", () => {
  expect(seen("ann@mac shop % kubectl get pods -n shop --watch=true | grep 'a b'")).toEqual([
    "good:ann@mac",
    "path:shop",
    "dim:%",
    "good:kubectl",
    "value:-n",
    "value:--watch",
    "dim:|",
    "good:grep",
    "text:'a b'",
  ]);
  expect(seen("ann@mac shop %   ")).toEqual(["good:ann@mac", "path:shop", "dim:%"]);
  expect(seen("ann@box:~/shop$ sudo ls")).toEqual([
    "good:ann@box",
    "path:~/shop",
    "dim:$",
    "good:sudo",
    "good:ls",
  ]);
});

it("reads the tables of kubectl", () => {
  expect(seen("NAME           READY   UP-TO-DATE   AVAILABLE   AGE")).toHaveLength(1);
  expect(seen("shop-api       3/3     3            3           41d")).toEqual([
    "good:3/3",
    "dim:41d",
  ]);
  expect(seen("order-worker   1/2     2            1           41d")).toEqual([
    "warn:1/2",
    "dim:41d",
  ]);
  expect(seen("catalog        0/1     1            0           41d")).toEqual([
    "bad:0/1",
    "dim:41d",
  ]);
  expect(seen("old-shop       0/0     0            0           41d")).toEqual([
    "dim:0/0",
    "dim:41d",
  ]);
  expect(seen("mail-1   0/1   CrashLoopBackOff   7 (2m ago)   5h")).toContain(
    "bad:CrashLoopBackOff",
  );
  expect(seen("job-1    0/1   Completed          0            5h")[0]).toBe("dim:0/1");
  expect(seen("web-1    1/1   Running            0            5h")).toContain("good:Running");
});

it("colours errors, log levels, YAML and JSON", () => {
  expect(seen("Error from server (Forbidden): pods is forbidden")).toEqual([
    "bad:Error from server (Forbidden)",
  ]);
  expect(seen("2026-12-26T10:00:00.123Z  WARN 1 --- [main] c.e.Shop : slow")).toEqual([
    "dim:2026-12-26T10:00:00.123Z",
    "warn:WARN",
  ]);
  expect(seen("  replicas: 3")).toEqual(["key:replicas", "value:3"]);
  expect(seen('  "name": "shop",')).toEqual(['key:"name"', 'text:"shop"']);
  expect(seen("Controlled By:  ReplicaSet/shop")).toEqual(["key:Controlled By"]);
});

it("leaves prose alone, and long data", () => {
  expect(seen("Running the tests of the shop, it is Ready")).toEqual([]);
  expect(seen("total 48")).toEqual([]);
  expect(tintsIn("NAME  A ".repeat(1000))).toEqual([]);
});
