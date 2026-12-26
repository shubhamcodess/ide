import { describe, expect, it } from "vitest";
import { partsOf } from "../kit/CodeBox";
import {
  age,
  amount,
  type Box,
  grouped,
  long,
  nameFor,
  type Pod,
  plainly,
  sayAmount,
  sayPod,
  sayWork,
  shareOf,
  shortImage,
  soundsLive,
  type Work,
} from "./kubeText";

const NOW = Date.parse("2026-01-02T00:00:00Z");
const box = (more: Partial<Box> = {}): Box => ({
  name: "app",
  state: "runs",
  ready: true,
  since: "2026-01-01T21:00:00Z",
  ...more,
});
const pod = (more: Partial<Pod> = {}): Pod => ({
  id: more.name ?? "p",
  name: "p",
  namespace: "shop",
  phase: "Running",
  containers: [box()],
  ...more,
});
const work = (more: Partial<Work> = {}): Work => ({
  kind: "Deployment",
  name: "api",
  namespace: "shop",
  want: 1,
  ready: 1,
  ...more,
});

describe("how a pod stands", () => {
  const say = (p: Partial<Pod>) => {
    const s = sayPod(pod(p), NOW);
    return [s.text, s.tone];
  };
  it("runs, is not ready, starts, stops, is done", () => {
    expect(say({})).toEqual(["Runs 3 hours", "good"]);
    expect(say({ containers: [box({ ready: false })] })).toEqual([
      "Runs 3 hours, not ready",
      "wait",
    ]);
    expect(say({ containers: [box({ state: "waits", why: "ContainerCreating" })] })).toEqual([
      "Starts",
      "wait",
    ]);
    expect(say({ ending: true })).toEqual(["Stops", "wait"]);
    expect(say({ phase: "Succeeded" })).toEqual(["Done", "off"]);
  });
  it("says why it fails in plain words", () => {
    const loop = { state: "waits", why: "CrashLoopBackOff" } as const;
    expect(say({ containers: [box({ ...loop, last_why: "OOMKilled", last_code: 137 })] })).toEqual([
      "Fails and starts again, it used more memory than it may have",
      "bad",
    ]);
    expect(say({ containers: [box({ ...loop, last_why: "Error", last_code: 1 })] })).toEqual([
      "Fails and starts again, code 1",
      "bad",
    ]);
    expect(say({ containers: [box({ state: "waits", why: "ImagePullBackOff" })] })[0]).toBe(
      "Its image cannot be had",
    );
    expect(say({ phase: "Pending", unplaced: "0/3 nodes", containers: [] })).toEqual([
      "No node takes it",
      "bad",
    ]);
  });
  it("knows the steps before it", () => {
    const first = (more: Partial<Box>) => box({ name: "db", first: true, ...more });
    const waits = box({ state: "waits", why: "PodInitializing" });
    expect(
      say({ containers: [first({ state: "ended", code: 0 }), first({ state: "runs" }), waits] }),
    ).toEqual(["Prepares, step 2 of 2", "wait"]);
    expect(
      say({
        containers: [first({ state: "waits", why: "CrashLoopBackOff", last_code: 2 }), waits],
      }),
    ).toEqual(["Fails and starts again, code 2 (step 1 of 1)", "bad"]);
    expect(say({ containers: [first({ state: "ended", code: 0 }), box()] })[1]).toBe("good");
  });
});

describe("workloads", () => {
  it("say how many are ready and what keeps the others", () => {
    expect(sayWork(work(), [], NOW)).toEqual({ text: "1 of 1 ready", tone: "good" });
    expect(sayWork(work({ want: 0, ready: 0 }), [], NOW).tone).toBe("off");
    const bad = pod({ containers: [box({ state: "waits", why: "ErrImagePull" })] });
    expect(sayWork(work({ want: 2 }), [bad], NOW)).toMatchObject({
      text: "1 of 2 ready. Its image cannot be had",
      tone: "bad",
    });
    expect(sayWork(work({ kind: "CronJob", last: "2026-01-01T22:00:00Z" }), [], NOW).text).toBe(
      "Last 2 hours ago",
    );
  });
  it("hold their pods; runs of a cron job are its own", () => {
    const g = grouped(
      [
        work({ kind: "CronJob", name: "night" }),
        work({ kind: "Job", name: "night-1", owner: { kind: "CronJob", name: "night" } }),
        work(),
      ],
      [
        pod({ name: "api-1", owner: { kind: "Deployment", name: "api" } }),
        pod({ name: "night-1-x", owner: { kind: "Job", name: "night-1" } }),
        pod({ name: "alone" }),
        pod({ name: "op-0", owner: { kind: "Cluster", name: "op" } }),
      ],
    );
    expect(g.map((x) => [x.name, x.pods.map((p) => p.name)])).toEqual([
      ["api", ["api-1"]],
      ["night", ["night-1-x"]],
      ["On their own", ["alone"]],
      ["op", ["op-0"]],
    ]);
  });
});

describe("words", () => {
  it("say how long in one unit", () => {
    expect(long(1000)).toBe("1 second");
    expect(long(47 * 3_600_000)).toBe("47 hours");
    expect(long(49 * 3_600_000)).toBe("2 days");
    expect(age(undefined)).toBe("");
  });
  it("name what clouds name at length", () => {
    expect(nameFor("arn:aws:eks:eu-1:123456789012:cluster/shop-test")).toBe("shop-test");
    expect(nameFor("gke_my-project_europe-west1_shop")).toBe("shop");
    expect(nameFor("shop/api-example-com:6443/me")).toBe("example-com shop");
    expect(nameFor("kind-kind")).toBe("kind-kind");
    expect(shortImage("registry.example.com:5000/team/shop:1.2")).toBe("shop:1.2");
  });
  it("hear production, and nothing in other words", () => {
    expect(soundsLive("shop-prod")).toBe(true);
    expect(soundsLive("PRD-eu")).toBe(true);
    expect(soundsLive("product-test", "delivery")).toBe(false);
  });
  it("tell what to do when it fails", () => {
    expect(plainly("error: You must be logged in to the server (Unauthorized)").text).toMatch(
      /sign in again/,
    );
    expect(plainly("dial tcp: lookup a.example.com: no such host").text).toMatch(/VPN/);
    expect(plainly("getting credentials: exec: executable aws not found").text).toMatch(
      /program that signs you in/,
    );
    expect(plainly("The connection to the server a:1 was refused").text).toMatch(/Nothing answers/);
    expect(plainly("something else")).toEqual({ text: "something else", detail: "" });
  });
});

it("colours YAML by its parts", () => {
  const text = 'a:\n  - name: "x"\n    port: 80\n    on: true\n# why\n    url: http://h:1\n';
  expect(partsOf("yaml", text).map((p) => [text.slice(p.from, p.to), p.cls])).toEqual([
    ["a", "t-property"],
    ["name", "t-property"],
    ['"x"', "t-string"],
    ["port", "t-property"],
    ["80", "t-number"],
    ["on", "t-property"],
    ["true", "t-constant"],
    ["# why", "t-comment"],
    ["url", "t-property"],
  ]);
});

it("reads the amounts of a manifest", () => {
  expect([amount("250m"), amount("2"), amount("1Gi"), amount("1500M"), amount("much")]).toEqual([
    0.25,
    2,
    1024 ** 3,
    1.5e9,
    undefined,
  ]);
  expect(sayAmount("limits.memory", "1536Mi")).toBe("1.5 GiB");
  expect(sayAmount("requests.cpu", "250m")).toBe("25 % of a core");
  expect(sayAmount("cpu", "1")).toBe("1 core");
  expect(sayAmount("pods", "10")).toBe("10");
  expect(shareOf("500m", "2")).toBe(0.25);
  expect(shareOf("1", "0")).toBeUndefined();
});
