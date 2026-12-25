import { beforeEach, expect, test, vi } from "vitest";

const asked: [string, Record<string, unknown>][] = [];
let answer: (command: string, p: Record<string, unknown>) => unknown = () => ({});
vi.mock("../core/rpc", async (real) => ({
  ...(await real<object>()),
  call: async (command: string, p: Record<string, unknown> = {}) => {
    asked.push([command, p]);
    return answer(command, p);
  },
}));

import {
  asking,
  type Cluster,
  locked,
  mayWrite,
  plainly,
  sayAccess,
  sayTime,
  timeOf,
} from "../core/kafka";
import { formOf, isLocal, profileOf, secretsOf } from "../core/kafkaForm";
import { type Links, rowsOf, type Site } from "../core/kafkaLinks";
import { blank, filtered, type Msg, paramsOf, Reader } from "../core/kafkaRead";
import { again, draftOf, fromSaved, messageOf, same } from "../core/kafkaSend";
import { cut, draw, nameOf, type Topology } from "../core/topology";
import { moveOf } from "../views/kafkaGroups";
import { sayTold } from "../views/kafkaMessages";
import { withPlaceholder } from "../views/kafkaSend";

const cluster = (o: Partial<Cluster> = {}): Cluster => ({
  name: "dev",
  ws: "",
  bootstrap: ["kafka.example.com:9093"],
  security: "plaintext",
  writes: true,
  production: false,
  local: false,
  read_only: false,
  secrets_set: { sasl: false, key: false, registry: false },
  ...o,
});
const msg = (offset: number, o: Partial<Msg> = {}): Msg =>
  ({
    partition: 0,
    offset,
    timestamp: 0,
    key: "k",
    key_format: "string",
    value: "{}",
    value_format: "json",
    headers: [],
    size: 2,
    ...o,
  }) as Msg;
const read = (messages: Msg[], o: object = {}) => ({
  messages,
  scanned: messages.length,
  partitions: [{ partition: 0, next: (messages.at(-1)?.offset ?? -1) + 1 }],
  reached_end: true,
  stopped: false,
  timed_out: false,
  full: false,
  ...o,
});
beforeEach(() => {
  asked.length = 0;
  answer = () => ({});
});

test("nothing is written before the person said what the cluster wants", async () => {
  const q = { what: "send 1 message to orders", action: "Send" };
  expect(await mayWrite(cluster({ local: true }), q)).toEqual({});
  expect(await mayWrite(cluster({ writes: false }), q)).toBeNull();
  // Elsewhere a yes is enough.
  const far = mayWrite(cluster(), q);
  expect(asking()?.word).toBe("");
  asking()?.answer(true);
  expect(await far).toEqual({ confirm: true });
  // In production it is the cluster's name.
  const live = mayWrite(cluster({ name: "shop-live", production: true }), q);
  expect(asking()?.word).toBe("shop-live");
  asking()?.answer(true);
  expect(await live).toEqual({ confirm: "shop-live" });
  const off = mayWrite(cluster(), q);
  asking()?.answer(false);
  expect(await off).toBeNull();
  // Another question takes the place of the one before.
  const first = mayWrite(cluster(), q);
  const second = mayWrite(cluster(), q);
  expect(await first).toBeNull();
  asking()?.answer(false);
  expect(await second).toBeNull();
});

test("why nothing can be written", () => {
  expect(locked(cluster({ local: true, writes: false }))).toBe("");
  expect(locked(cluster({ writes: false }))).toBe("dev is read only.");
  expect(locked(cluster(), { allowed: false, locked: true })).toContain("organisation");
});

test("failures in plain words, with the client's own below", () => {
  const say = (t: string) => plainly(new Error(t)).text;
  expect(say("ssl: certificate verify failed: unable to get local issuer")).toContain("CA file");
  expect(say("SASL authentication error: Authentication failed")).toContain("the password");
  expect(say("Connect to ipv4#127.0.0.1:1 failed: Connection refused")).toContain(
    "Nothing answers",
  );
  expect(say("Topic authorization failed")).toContain("may not do that");
  expect(plainly(new Error("no topic named `x`"))).toEqual({
    text: "no topic named x",
    detail: "",
  });
});

test("times as one types them", () => {
  const now = new Date(2026, 0, 31, 12, 0, 0).getTime();
  expect(timeOf("15m", now)).toBe(now - 900_000);
  expect(timeOf("2h ago", now)).toBe(now - 7_200_000);
  expect(timeOf("09:30", now)).toBe(new Date(2026, 0, 31, 9, 30).getTime());
  expect(timeOf("2026-01-30", now)).toBe(new Date(2026, 0, 30).getTime());
  expect(timeOf("2026-01-30 08:15", now)).toBe(new Date(2026, 0, 30, 8, 15).getTime());
  expect(timeOf("25:00", now)).toBeNull();
  expect(timeOf("soon", now)).toBeNull();
  expect(sayTime(new Date(2026, 0, 31, 9, 5, 7, 8).getTime(), now)).toBe("09:05:07.008");
  expect(sayTime(new Date(2026, 0, 30, 9, 5, 7, 8).getTime(), now)).toBe("2026-01-30 09:05:07.008");
  expect(sayTime(null)).toBe("");
});

test("a cluster is typed, and typed right", () => {
  const f = { ...formOf(), name: "shop", bootstrap: "a.example.com:9093, b.example.com:9093" };
  expect(profileOf(f)).toMatchObject({ bootstrap: ["a.example.com:9093", "b.example.com:9093"] });
  expect(profileOf({ ...f, name: "my shop" })).toContain("letters");
  expect(profileOf({ ...f, bootstrap: "a.example.com" })).toContain("needs a port");
  expect(profileOf({ ...f, security: "sasl_ssl" })).toContain("user");
  expect(profileOf({ ...f, security: "ssl", cert: "/x/me.pem" })).toContain("belong together");
  const oauth = { ...f, security: "sasl_ssl" as const, mechanism: "OAUTHBEARER" as const };
  expect(profileOf({ ...oauth, client_id: "me", token_url: "http://x" })).toContain("https://");
  const all = {
    ...f,
    security: "sasl_ssl" as const,
    username: "me",
    ca: " /x/ca.pem ",
    registry: "https://registry.example.com",
    registry_auth: "basic" as const,
    registry_user: "me",
    props: "isolation.level=read_committed",
  };
  const p = profileOf(all);
  expect(p).toMatchObject({
    tls: { ca: "/x/ca.pem", verify_hostname: true },
    sasl: { mechanism: "SCRAM-SHA-512", username: "me" },
    props: { "isolation.level": "read_committed" },
  });
  // A password is never part of the profile.
  expect(JSON.stringify(p)).not.toContain("secret");
  expect(secretsOf(all)).toEqual(["sasl", "registry"]);
  expect(typeof p === "string" ? "" : sayAccess(p)).toBe("TLS, SCRAM-SHA-512");
  expect(isLocal("localhost:9092, 127.0.0.1:9093")).toBe(true);
  expect(isLocal("localhost:9092, kafka.example.com:9093")).toBe(false);
});

test("the question of a read", () => {
  expect(paramsOf({ ...blank(), from: "offset", at: "x" })).toBeTypeOf("string");
  expect(paramsOf({ ...blank(), from: "timestamp", at: "never" })).toBeTypeOf("string");
  const p = paramsOf({ ...blank(), text: "tea", path: "customer.id", equals: "7", partition: "2" });
  expect(p).toMatchObject({
    filter: { text: "tea", path: "customer.id", equals: "7", regex: false, ignore_case: true },
  });
  expect(filtered(blank())).toBe(false);
  expect(paramsOf(blank())).not.toHaveProperty("filter");
});

test("a read goes on where it ended, and a stop ends it at once", async () => {
  const r = new Reader(cluster(), "orders");
  answer = () => read([msg(0), msg(1)], { reached_end: false });
  await r.read();
  expect(r.rows().map((m) => m.offset)).toEqual([0, 1]);
  answer = () => read([msg(2)]);
  await r.read(true);
  expect(asked.at(-1)?.[1]).toMatchObject({ from: "next", next: { 0: 2 } });
  expect(r.rows().map((m) => m.offset)).toEqual([0, 1, 2]);
  expect(r.told()?.scanned).toBe(3);

  let end: (a: unknown) => void = () => undefined;
  answer = (command) =>
    command === "kafka.consume" ? new Promise((done) => (end = done)) : { stopped: true };
  const going = r.follow();
  expect(r.reading()).toBe("follow");
  r.stop();
  const [read1, stop] = asked.slice(-2);
  expect(stop?.[0]).toBe("kafka.consume.stop");
  expect(stop?.[1].read).toBe(read1?.[1].read);
  end(read([msg(3)], { stopped: true }));
  await going;
  expect(r.reading()).toBe("");
  expect(r.rows()).toHaveLength(4);
  answer = () => {
    throw new Error("Connection refused");
  };
  await r.read();
  expect(r.error()).toContain("refused");
  expect(r.rows()).toEqual([]);
});

test("how a read went", () => {
  const t = { scanned: 6000, end: true, stopped: false, timedOut: false, full: false, dropped: 0 };
  expect(sayTold(t, 2, true)).toBe("2 messages, looked through 6,000, that is all until now");
  expect(sayTold({ ...t, stopped: true }, 1, false)).toBe("1 message, stopped");
});

test("a message is written, kept and taken from one that was read", () => {
  const c = cluster();
  again(c, "orders", msg(4, { value: null, headers: [{ key: "trace", value: "t" }] }));
  const d = draftOf(c, "orders");
  // No value deletes the key; it is not an empty text.
  expect(messageOf(d)).toMatchObject({
    key: "k",
    value: null,
    headers: [{ key: "trace", value: "t" }],
  });
  expect(messageOf({ ...d, value_format: "json", value: " " })).toBeTypeOf("string");
  const kept = { name: "one", topic: "orders", key: "a", value: { id: 1 }, partition: 2 };
  const back = fromSaved(kept);
  expect(JSON.parse(back.value)).toEqual({ id: 1 });
  expect(same(back, kept)).toBe(true);
  expect(same({ ...back, key: "b" }, kept)).toBe(false);
  expect(withPlaceholder("{\n  \n}", "{{uuid}}")).toBe('{\n  "id": "{{uuid}}"\n}');
  expect(withPlaceholder('{"a": ""}', "{{now}}")).toBe('{"a": "{{now}}"}');
});

test("where a group goes on", () => {
  expect(moveOf("earliest", "", "")).toEqual({ to: "earliest" });
  expect(moveOf("offset", "1,200", "0, 2")).toEqual({
    to: "offset",
    value: 1200,
    partitions: [0, 2],
  });
  expect(moveOf("shift", "-100", "")).toEqual({ to: "shift", value: -100 });
  expect(moveOf("shift", "0", "")).toBeTypeOf("string");
  expect(moveOf("timestamp", "yesterday", "")).toBeTypeOf("string");
  expect(moveOf("latest", "", "first")).toBeTypeOf("string");
});

test("topics in the code, found by name or by file", () => {
  const site = (path: string): Site => ({
    root: "/w",
    path,
    file: path,
    line: 3,
    role: "consumes",
    how: "@KafkaListener",
  });
  const l: Links = {
    topics: [
      {
        topic: "orders",
        producers: [site("a/Pay.kt")],
        consumers: [site("a/Till.java")],
        config: [],
      },
      { topic: "mails", producers: [], consumers: [site("a/Mail.kt")], config: [] },
    ],
    unresolved: [],
    files_scanned: 3,
  };
  expect(rowsOf(l).map((r) => r.kind)).toEqual(["topic", "site", "site", "topic", "site"]);
  expect(rowsOf(l, "pay.kt")).toHaveLength(2);
  expect(rowsOf(l, "", "orders").map((r) => r.kind === "site" && r.does)).toEqual([
    "sends",
    "reads",
  ]);
});

const streams: Topology = {
  subtopologies: ["0"],
  nodes: [
    { id: "KSTREAM-SOURCE-0000000000", kind: "source", sub: "0", topics: ["orders"] },
    { id: "KSTREAM-FILTER-0000000001", kind: "processor", sub: "0" },
    { id: "totals", kind: "processor", sub: "0", stores: ["by-customer"] },
    { id: "KSTREAM-SINK-0000000003", kind: "sink", sub: "0", topics: ["totals-out"] },
    { id: "KSTREAM-SINK-0000000004", kind: "sink", sub: "0", topics: ["orders"] },
  ],
  edges: [
    ["KSTREAM-SOURCE-0000000000", "KSTREAM-FILTER-0000000001"],
    ["KSTREAM-FILTER-0000000001", "totals"],
    ["KSTREAM-FILTER-0000000001", "KSTREAM-SINK-0000000003"],
    ["totals", "KSTREAM-SINK-0000000003"],
    ["totals", "KSTREAM-SINK-0000000004"],
  ],
  sources: ["orders"],
  sinks: ["totals-out", "orders"],
  stores: ["by-customer"],
};
test("a topology is drawn from left to right, also when it goes in a circle", () => {
  const d = draw(streams);
  const of = (id: string) => d.boxes.find((b) => b.id === id) as (typeof d.boxes)[number];
  // One box for a topic that is read and written.
  expect(d.boxes.filter((b) => b.label === "orders")).toHaveLength(1);
  expect(of("topic orders").x).toBeLessThan(of("KSTREAM-FILTER-0000000001").x);
  expect(of("totals").x).toBeLessThan(of("topic totals-out").x);
  expect(d.lines.filter((l) => l.back)).toHaveLength(1);
  for (const [i, a] of d.boxes.entries())
    for (const b of d.boxes.slice(i + 1))
      expect(
        a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y,
        `${a.id} over ${b.id}`,
      ).toBe(true);
  for (const b of d.boxes) {
    expect(b.x + b.w).toBeLessThanOrEqual(d.width);
    expect(b.y + b.h).toBeLessThanOrEqual(d.height);
    expect(b.y).toBeGreaterThanOrEqual(0);
  }
  expect(draw({ ...streams, nodes: [], edges: [] }).boxes).toEqual([]);
});
test("a large topology takes no time", () => {
  const nodes = Array.from({ length: 600 }, (_, i) => ({
    id: `step-${i}`,
    kind: "processor" as const,
    sub: "0",
  }));
  const edges = nodes.slice(1).map((n, i): [string, string] => [`step-${Math.floor(i / 3)}`, n.id]);
  const from = performance.now();
  expect(draw({ ...streams, nodes, edges }).boxes).toHaveLength(600);
  expect(performance.now() - from).toBeLessThan(500);
});
test("names of steps", () => {
  expect(nameOf("KSTREAM-FILTER-0000000001")).toBe("Filter");
  expect(nameOf("KTABLE-TOSTREAM-0000000005")).toBe("To stream");
  expect(nameOf("join-payments")).toBe("join-payments");
  expect(cut("a".repeat(60)).length).toBeLessThanOrEqual(34);
});
