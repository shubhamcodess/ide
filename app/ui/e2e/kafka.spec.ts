import { expect, type Page, test } from "@playwright/test";

/** Clusters that are made up: nothing here reaches a real one. */
const cluster = (name: string, more: object = {}) => ({
  name,
  ws: "",
  bootstrap: ["kafka.example.com:9093"],
  security: "plaintext",
  writes: false,
  production: false,
  local: false,
  read_only: true,
  secrets_set: { sasl: false, key: false, registry: false },
  ...more,
});
const LOCAL = cluster("dev", { bootstrap: ["localhost:9092"], local: true, read_only: false });
const LIVE = cluster("shop-live", { production: true, writes: true, color: "#d93025" });
const TOPOLOGY = {
  subtopologies: ["0"],
  nodes: [
    { id: "KSTREAM-SOURCE-0000000000", kind: "source", sub: "0", topics: ["orders"] },
    { id: "KSTREAM-FILTER-0000000001", kind: "processor", sub: "0" },
    { id: "KSTREAM-SINK-0000000002", kind: "sink", sub: "0", topics: ["big-orders"] },
  ],
  edges: [
    ["KSTREAM-SOURCE-0000000000", "KSTREAM-FILTER-0000000001"],
    ["KSTREAM-FILTER-0000000001", "KSTREAM-SINK-0000000002"],
  ],
  sources: ["orders"],
  sinks: ["big-orders"],
  stores: [],
};
type P = Record<string, unknown>;

class Daemon {
  clusters = [LOCAL, LIVE];
  asked: [string, P][] = [];
  members: object[] = [];
  committed = 40;
  broken = "";
  private waiting: ((a: object) => void) | null = null;
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  private read(from: number, n: number, more: object = {}) {
    return {
      messages: Array.from({ length: n }, (_, i) => ({
        partition: 0,
        offset: from + i,
        timestamp: 1_760_000_000_000 + i,
        key: `order-${from + i}`,
        key_format: "string",
        value: `{"id": 90071992547409${from + i}, "tea": "green"}`,
        value_format: "json",
        headers: [{ key: "trace", value: "abc" }],
        size: 40,
      })),
      scanned: n,
      partitions: [{ partition: 0, next: from + n }],
      reached_end: true,
      stopped: false,
      timed_out: false,
      full: false,
      ...more,
    };
  }
  answer(command: string, p: P): unknown {
    this.asked.push([command, p]);
    switch (command) {
      case "kafka.cluster.list":
        return { clusters: this.clusters, remote_writes: { allowed: true, locked: false } };
      case "kafka.cluster.test":
        if (this.broken) throw new Error(this.broken);
        return { ok: true, brokers: 3, topics: 2 };
      case "kafka.cluster.save": {
        const profile = p.cluster as { name: string };
        this.clusters = [...this.clusters, cluster(profile.name)];
        return {};
      }
      case "kafka.topics":
        if (this.broken) throw new Error(this.broken);
        return {
          topics: ["orders", "payments"].map((name) => ({
            name,
            partitions: 2,
            replication: 1,
            under_replicated: 0,
            internal: false,
          })),
          brokers: [],
        };
      case "kafka.consume":
        if (p.follow) return new Promise((done) => (this.waiting = done as (a: object) => void));
        if (p.export) return { ...this.read(0, 100), export: "/pretend/orders-1.jsonl" };
        return this.read(p.from === "next" ? 100 : 0, 100);
      case "kafka.consume.stop":
        this.waiting?.(this.read(100, 1, { stopped: true }));
        return { stopped: true };
      case "kafka.produce":
        return { sent: 1, failed: 0, results: [{ partition: 1, offset: 7 }] };
      case "kafka.collection.list":
        return { collections: [] };
      case "kafka.groups":
        return {
          groups: [{ group: "billing", state: "Empty", protocol: "", members: this.members }],
        };
      case "kafka.group.lag":
        return {
          group: p.group,
          total_lag: 100 - this.committed,
          state: this.members.length ? "Stable" : "Empty",
          members: this.members,
          topics: [
            {
              topic: "orders",
              lag: 100 - this.committed,
              partitions: [
                { partition: 0, committed: this.committed, low: 0, high: 100, lag: 100 - this.committed },
              ],
            },
          ],
        };
      case "kafka.group.reset": {
        const partitions = [{ partition: 0, from: this.committed, to: 0, lag_after: 100 }];
        if (p.apply) this.committed = 0;
        return { applied: !!p.apply, partitions };
      }
      case "kafka.topology":
        return { source: "text", topology: TOPOLOGY, mermaid: "flowchart LR" };
      case "kafka.links":
        return {
          topics: [
            {
              topic: "orders",
              producers: [],
              consumers: [
                {
                  root: "/pretend/shop",
                  path: "src/Till.kt",
                  file: "src/Till.kt",
                  line: 2,
                  role: "consumes",
                  how: "@KafkaListener",
                },
              ],
              config: [],
            },
          ],
          unresolved: [],
          files_scanned: 1,
        };
      case "kafka.broker.status":
        return { running: false, usable: false, output: [], missing: "no Kafka is set up" };
      default:
        return {};
    }
  }
}
const FILE = "class Till {\n  @KafkaListener(topics = [\"orders\"])\n  fun on() {}\n}\n";
const SNAP = {
  id: 1,
  version: 1,
  language: "kotlin",
  tokens: [],
  issues: [],
  outline: [],
  folding: [],
  disk_version: "1",
};

async function openWith(page: Page, daemon: Daemon, last = "dev") {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? {}) as P;
      let reply: object;
      if (command.startsWith("kafka."))
        reply = await Promise.resolve()
          .then(() => daemon.answer(command, p))
          .then(
            (result) => ({ result }),
            (e: Error) => ({ error: { code: -32000, message: e.message } }),
          );
      else if (/^(session|events)\./.test(command)) reply = { result: {} };
      else if (command === "file.read")
        reply = { result: { text: FILE, binary: false, version: "1", size: FILE.length } };
      else if (command === "doc.open") reply = { result: { ...SNAP, ...p } };
      else reply = { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async (last) => {
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    const { choose } = await import("/src/core/kafka.ts" as string);
    openFolder("/pretend/shop");
    choose(last);
    openView("kafka", { singleton: true, where: "main" });
  }, last);
}
const view = (page: Page) => page.locator(".kafka-view");
const button = (page: Page, name: string) =>
  view(page).getByRole("button", { name, exact: true });
const option = (page: Page, name: RegExp) => view(page).getByRole("option", { name });

test("messages are read, chosen, read on and followed; a stop is at once", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await option(page, /^orders/).click();
  const told = page.locator(".kafka-told");
  await expect(told).toContainText("100 messages, that is all until now");
  // Only the rows in view are in the page.
  await expect(page.locator(".kafka-row[role=option]").last()).toContainText("order-99");
  expect(await page.locator(".kafka-row[role=option]").count()).toBeLessThan(70);
  await option(page, /order-99/).click();
  // Long numbers keep every digit.
  await expect(page.locator(".kafka-one")).toContainText("9007199254740999");
  await page.getByRole("listbox", { name: "Messages" }).press("ArrowUp");
  await expect(page.locator(".kafka-one")).toContainText("9007199254740998");
  await button(page, "Headers 1").click();
  await expect(page.locator(".kafka-one")).toContainText("trace");
  await button(page, "Follow").click();
  await expect(told).toContainText("Waiting for new messages");
  await button(page, "Stop").click();
  await expect(told).toContainText("101 messages, stopped");
  expect(daemon.of("kafka.consume").at(-1)).toMatchObject({ from: "next", next: { 0: 100 } });
  expect(daemon.of("kafka.consume.stop")[0]?.read).toBe(daemon.of("kafka.consume").at(-1)?.read);
});

test("filters go to the daemon; a wrong time is told before anything is asked", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await option(page, /^orders/).click();
  await expect(page.locator(".kafka-told")).toContainText("100 messages");
  await page.getByLabel("Find in key, value and headers").fill("green");
  await page.getByLabel("Find in key, value and headers").press("Enter");
  await expect
    .poll(() => daemon.of("kafka.consume").at(-1)?.filter)
    .toMatchObject({ text: "green", regex: false });
  await button(page, "From: The latest").click();
  await page.getByText("A time", { exact: true }).click();
  await page.getByLabel("Time", { exact: true }).fill("sometime");
  const before = daemon.of("kafka.consume").length;
  await button(page, "Read").click();
  await expect(page.locator(".kafka-told")).toContainText("Type a time like 15m");
  expect(daemon.of("kafka.consume")).toHaveLength(before);
});

test("in production nothing is sent before its name is typed", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon, "shop-live");
  await expect(page.locator(".kafka-prod")).toHaveText("Production");
  await expect(page.locator(".kafka-head")).toHaveClass(/production/);
  await option(page, /^orders/).click();
  await page.locator(".kafka-main .kafka-tabs").getByText("Send").click();
  await page.locator(".kafka-send .req-send").click();
  const asked = page.locator(".kafka-ask");
  await expect(asked).toContainText("shop-live, production");
  const go = asked.getByRole("button", { name: "Send" });
  await expect(go).toBeDisabled();
  await asked.getByRole("textbox").fill("shop");
  await expect(go).toBeDisabled();
  // Leaving is a no.
  await page.keyboard.press("Escape");
  await expect(asked).toBeHidden();
  expect(daemon.of("kafka.produce")).toHaveLength(0);
  await page.locator(".kafka-send .req-send").click();
  await asked.getByRole("textbox").fill("shop-live");
  await asked.getByRole("textbox").press("Enter");
  await expect(page.locator(".kafka-told")).toContainText("partition 1, offset 7");
  expect(daemon.of("kafka.produce")).toHaveLength(1);
  expect(daemon.of("kafka.produce")[0]).toMatchObject({ confirm: "shop-live", topic: "orders" });
  // Its topics are not deleted from here.
  await option(page, /^orders/).click({ button: "right" });
  await expect(page.locator(".context-menu").getByText("Delete…")).toBeDisabled();
});

test("a cluster that is read only takes nothing", async ({ page }) => {
  const daemon = new Daemon();
  daemon.clusters = [cluster("stage")];
  await openWith(page, daemon, "stage");
  await option(page, /^orders/).click();
  await page.locator(".kafka-main .kafka-tabs").getByText("Send").click();
  await expect(page.locator(".kafka-send .req-send")).toBeDisabled();
  await expect(page.locator(".kafka-locked")).toContainText("stage is read only.");
  await button(page, "Allow writing…").click();
  await expect(view(page).getByText("Allow writing", { exact: true })).toBeVisible();
});

test("a cluster is tried before it is saved, and says why it does not work", async ({ page }) => {
  const daemon = new Daemon();
  daemon.clusters = [];
  daemon.broken = "ssl handshake failed: certificate verify failed";
  await openWith(page, daemon);
  await button(page, "Add a cluster").click();
  await page.getByLabel("Name", { exact: true }).fill("stage");
  await page.getByLabel("Brokers", { exact: true }).fill("kafka.example.com:9093");
  await button(page, "Security: None").click();
  await page.getByRole("option", { name: "TLS and sign-in" }).or(page.getByText("TLS and sign-in", { exact: true })).first().click();
  await page.getByLabel("User", { exact: true }).fill("me");
  await page.getByLabel("Password", { exact: true }).fill("made-up");
  await button(page, "Test the connection").click();
  await expect(page.locator(".kafka-said")).toContainText("Choose the CA file of your company");
  await button(page, "Save").click();
  await expect(option(page, /stage/)).toBeVisible();
  // The password goes on its own way, never with the profile.
  expect(JSON.stringify(daemon.of("kafka.cluster.save"))).not.toContain("made-up");
  expect(daemon.of("kafka.secret.set")).toHaveLength(1);
});

test("a group moves only after one saw what changes, and only when nobody reads", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await button(page, "Consumer groups").click();
  await option(page, /^billing/).click();
  await expect(page.locator(".kafka-main")).toContainText("60 messages behind");
  await button(page, "Move the place…").click();
  await expect(button(page, "Move it")).toBeHidden();
  await button(page, "See what changes").click();
  await expect(page.getByRole("table", { name: "What would change" })).toContainText("100");
  expect(daemon.of("kafka.group.reset").every((p) => p.apply === false)).toBe(true);
  // Another question takes the answer away.
  await page.getByLabel("Partitions", { exact: true }).fill("0");
  await expect(button(page, "Move it")).toBeHidden();
  await button(page, "See what changes").click();
  await button(page, "Move it").click();
  await expect(page.locator(".kafka-main")).toContainText("100 messages behind");
  daemon.committed = 40;
  daemon.members = [{ id: "c-1", client_id: "till", host: "/10.0.0.1" }];
  await button(page, "More for this group").click();
  await page.locator(".context-menu").getByText("Look again").click();
  await expect(page.locator(".kafka-main")).toContainText("1 member");
  await button(page, "Move the place…").click();
  await expect(view(page)).toContainText("stop the service first");
  await button(page, "See what changes").click();
  await expect(button(page, "Move it")).toBeDisabled();
});

test("a topology is drawn and leads to its topics; the code to its line", async ({ page }) => {
  await openWith(page, new Daemon());
  await button(page, "Streams").click();
  await button(page, "Where the description comes from: Output of a service").click();
  await page.getByText("Pasted text", { exact: true }).click();
  await view(page).locator(".cm-content").click();
  await page.keyboard.insertText("Topologies:");
  await button(page, "Draw").click();
  await expect(page.locator(".kafka-box")).toHaveCount(3);
  await expect(page.locator(".kafka-edge")).toHaveCount(2);
  await page.getByRole("button", { name: "Topic orders" }).press("Enter");
  await expect(page.locator(".kafka-title")).toHaveText("orders");
  await page.locator(".kafka-main .kafka-tabs").getByText("In the code").click();
  await option(page, /Till\.kt:2/).click();
  await expect(page.locator(".editor .cm-content")).toContainText("KafkaListener");
});

test("a cluster that does not answer says so, and can be asked again", async ({ page }) => {
  const daemon = new Daemon();
  daemon.broken = "Meta data fetch error: Connection refused";
  await openWith(page, daemon);
  await expect(page.locator(".kafka-trouble")).toContainText("Nothing answers at this address");
  daemon.broken = "";
  await button(page, "Try again").click();
  await expect(option(page, /^orders/)).toBeVisible();
});
