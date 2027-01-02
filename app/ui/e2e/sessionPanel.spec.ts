import { expect, type Page, test } from "@playwright/test";

type P = Record<string, unknown>;
const t = Date.now();
const said = (n: number, who: string, text: string, more: P = {}) => ({
  n, at: t - 60_000 + n, until: null, rev: n, kind: "said", who, text, ...more,
});
const did = (n: number, tool: string, title: string, more: P = {}) => ({
  n, at: t - 60_000 + n, until: t - 50_000, rev: n, kind: "did", call: `k${n}`, title, tool,
  status: "completed", files: [], out: [], ...more,
});
const java = "class Price {\n  long cents;\n}\n";
const changes = [
  { path: "src/Price.java", file: "/pretend/shop/src/Price.java", before: java.replace("long", "double"), after: java, unreadable: false },
  { path: "src/Total.kt", file: "/pretend/shop/src/Total.kt", before: null, after: "class Total(val cents: Long)\n", unreadable: false },
];
const chat = {
  chat: "c1", agent: "copilot", root: "/pretend/shop", title: "Prices in cents", created: t - 60_000,
  used: t, parent: null, at: null, turns: 1, running: true, state: "works", ended: null, error: null,
  files: changes.map((c) => c.path), edits: 2, want: {}, commands: [], line: [], queue: [], asks: [],
  options: [
    { id: "model", name: "Model", category: "model", type: "select", currentValue: "s", options: [{ value: "s", name: "Claude Sonnet 5.6 (Preview)" }, { value: "h", name: "Claude Haiku" }] },
    { id: "effort", name: "Effort", category: "thought_level", type: "select", currentValue: "medium", options: [{ value: "medium", name: "medium" }, { value: "high", name: "high" }] },
    { id: "context", name: "Context", type: "select", currentValue: "200k", options: [{ value: "200k", name: "200K" }, { value: "1m", name: "1M" }] },
  ],
  usage: { used: 76_000, size: 200_000 }, terminals: [{ term: 4, title: "./gradlew test" }], rev: 9,
};
const steps = [
  said(1, "person", "Change prices to cents", { pieces: [{ title: "git", text: "", at: { kind: "skill", path: "" } }] }),
  did(2, "read", "Order.java", { files: [{ path: "src/Order.java" }] }),
  did(3, "other", "Look for uses", { input: { subagent_type: "Explore", description: "Find every use of the price" }, status: "in_progress" }),
  did(4, "edit", "NOTES.md", { files: [{ path: "NOTES.md" }], out: [{ path: "NOTES.md", old: null, new: "# Notes" }] }),
  { n: 5, at: t - 40_000, until: null, rev: 5, kind: "plan", steps: [
    { content: "Find the prices", status: "completed" }, { content: "Change Price.java", status: "in_progress" }, { content: "Run the tests", status: "pending" } ] },
  said(6, "agent", "The order service is done. Now I change the Kotlin side."),
];
async function open(page: Page, more: P = {}) {
  const asked: [string, P][] = [];
  await page.route("**/__daemon", (r) => r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }));
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const c = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as P;
      asked.push([c, p]);
      if (c === "ai.chat.watch" && Number(p.rev) >= 9) await new Promise((r) => setTimeout(r, 3000));
      const known: P = {
        "settings.get": { effective: {}, locked: [] },
        "ai.accounts": { accounts: [{ id: "copilot", name: "GitHub Copilot", vendor: "copilot", vendor_title: "GitHub Copilot", allowed: true, program: "/x", sign_in: true,
              only_in: [],
              own_sign_in: false }], default: "copilot" },
        "ai.chat.watch": { rev: 9, chats: [{ ...chat, ...more }], items: { c1: steps }, gone: [], all: true },
        "ai.swarm.list": { teams: [] },
        "ai.logs": { logs: {} },
        "memory.list": { notes: [], odd: [] },
        "memory.state": { on: true, folder: null, asks: [], accounts: {}, today: { asked: 0, runs: 0, letters: 0 }, runs: 3, joined: 0, slept: 0 },
        "memory.where": { projects: [], organisation: null },
        "ai.skills.list": { skills: [], lent: true },
        "repo.scan": { repos: [] },
        "ai.chat.changes": { files: changes },
        "file.here": { files: ((p.paths as string[]) ?? []).map(() => ({ size: 9, dir: false, modified: t })) },
        "file.read": { text: "# Notes\n\nPrices are **cents** now.\n", version: "1" },
        "git.status": { root: "/pretend/shop", branch: "feature/cents", upstream: "origin/feature/cents", ahead: 1, behind: 0, files: changes.map((x) => ({ path: x.path })), head: "a" },
      };
      const result = c === "file.here" ? ((p.paths as string[]) ?? []).map(() => ({ size: 9, dir: false, modified: t })) : (known[c] ?? {});
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/pretend/shop");
    const a = await import("/src/core/agents.ts" as string);
    a.openAgents();
    (await import("/src/core/agentPrefs.ts" as string)).showWork(false);
  });
  await page.getByText("Prices in cents").first().click();
  return asked;
}
const shot = (page: Page, name: string) =>
  process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined;

test("the session panel shows what belongs to the session, and one of it at full size", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await open(page, { running: false, state: "done" });
  const panel = page.getByRole("complementary", { name: "This session" });
  const card = (name: string) => panel.getByRole("region", { name, exact: true });
  await expect(card("Tasks")).toContainText("1/3");
  await expect(card("Changes")).toContainText("Total.kt");
  await expect(card("Made")).toContainText("NOTES.md");
  await expect(card("Running")).toContainText("./gradlew test");
  await expect(card("Helpers")).toContainText("Find every use of the price");
  await expect(card("Context")).toContainText("76k / 200k");
  await expect(card("Project")).toContainText("feature/cents");
  // Not a second time above the box.
  await expect(page.locator(".shelf")).toHaveCount(0);
  await shot(page, "panel");

  await card("Changes").getByText("Price.java").click();
  await expect(panel.getByText("1 of 2")).toBeVisible();
  await panel.locator(".cm-line", { hasText: "long cents" }).click();
  await shot(page, "panel-change");
  await panel.getByLabel("About line 2").fill("Use BigDecimal");
  await page.keyboard.press("Enter");
  const box = page.getByLabel("Tell this session");
  await expect(box).toHaveValue("Price.java, line 2: Use BigDecimal");
  await expect(page.locator(".say-piece", { hasText: "Price.java" })).toBeVisible();
  await panel.getByRole("button", { name: "Back to the session panel" }).click();
  await card("Made").getByText("NOTES.md").click();
  await expect(panel.getByRole("heading", { name: "Notes", exact: true })).toBeVisible();
  await shot(page, "panel-doc");
  await page.keyboard.press("Escape");
  await expect(card("Tasks")).toBeVisible();

  await panel.getByRole("button", { name: "Choose what is shown here" }).click();
  await page.getByRole("menuitemradio", { name: "Helpers" }).click();
  await expect(card("Helpers")).toHaveCount(0);
});

test("with the code open the same parts are tabs that never cover the talk", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await open(page);
  await page.evaluate(async () => (await import("/src/core/agentPrefs.ts" as string)).showWork(true));
  const tabs = page.getByRole("toolbar", { name: "This session" });
  await tabs.getByRole("button", { name: "Changes" }).click();
  // The list made room for the code. Asked for, it is there again; and with the full screen anyway.
  const list = page.locator(".agents-rail");
  await expect(list).toHaveCount(0);
  await page.getByRole("button", { name: "Show the sessions" }).click();
  await expect(list).toBeVisible();
  const code = (shown: boolean) =>
    page.evaluate(
      async (on) => (await import("/src/core/agentPrefs.ts" as string)).showWork(on),
      shown,
    );
  await code(false);
  await code(true);
  await expect(list).toHaveCount(0);
  await code(false);
  await expect(list).toBeVisible();
  await code(true);
  const drawer = page.locator(".sp-drawer");
  await expect(drawer).toContainText("Price.java");
  const [d, talk] = [await drawer.boundingBox(), await page.locator(".agent-scroll").boundingBox()];
  expect((d?.y ?? 0) + (d?.height ?? 0)).toBeLessThanOrEqual((talk?.y ?? 0) + 1);
  // The model is said whole.
  const name = page.locator(".say-model > .truncate").first();
  expect(await name.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  await shot(page, "panel-tabs");
  await tabs.getByRole("button", { name: "Changes" }).click();
  await expect(drawer).toHaveCount(0);
});

test("a new session has the project beside it", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await open(page);
  await page.evaluate(async () => (await import("/src/core/agents.ts" as string)).newSession());
  await expect(page.getByRole("region", { name: "Project" })).toContainText("2 files not committed");
  await shot(page, "panel-new");
  // Shut, it leaves no second line under the head: the tabs are for the open code only.
  await page.getByText("Prices in cents").first().click();
  await page.getByRole("button", { name: "Hide the session panel" }).click();
  await expect(page.getByRole("complementary", { name: "This session" })).toHaveCount(0);
  await expect(page.getByRole("toolbar", { name: "This session" })).toHaveCount(0);
});

test("Back and Forward lead through sessions, pages and tabs", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await open(page);
  const back = page.getByRole("button", { name: "Back", exact: true });
  const forward = page.getByRole("button", { name: "Forward", exact: true });
  const talk = page.getByRole("heading", { name: "Prices in cents" });
  const rail = page.locator(".agents-rail");
  await expect(talk).toBeVisible();
  while (await back.isEnabled()) await back.click();
  await page.getByText("Prices in cents").first().click();
  await expect(talk).toBeVisible();

  await rail.getByRole("button", { name: "Skills", exact: true }).click();
  await expect(talk).toBeHidden();
  await rail.getByRole("button", { name: "Agent settings" }).click();
  const settings = page.locator(".desk-main");
  await expect(settings).toBeVisible();
  await expect(forward).toBeDisabled();
  await shot(page, "ways");

  await back.click();
  await expect(settings).toBeHidden();
  await expect(page.getByLabel("Search the skills")).toBeVisible();
  await back.click();
  await expect(talk).toBeVisible();
  await forward.click();
  await expect(page.getByLabel("Search the skills")).toBeVisible();
  // By its keys too.
  await page.keyboard.press("Meta+]");
  await expect(settings).toBeVisible();
  await expect(forward).toBeDisabled();
  // Elsewhere from here: what was ahead is gone.
  await back.click();
  await back.click();
  await rail.getByRole("button", { name: "New session" }).click();
  await expect(forward).toBeDisabled();
  await back.click();
  await expect(talk).toBeVisible();
});

test("an agent answers with a panel, and what is pressed goes into the message box", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 1250 });
  const days = ["Mon", "Tue", "Wed", "Thu", "Fri"];
  const parts = [
    { kind: "figures", of: [{ label: "Services up", value: "5 of 6", state: "warn" }, { label: "Requests", value: "12 480", note: "since 09:00" }] },
    { kind: "table", of: { columns: ["Service", "Language", "MB"], rows: [["visits", "Java", 312], [{ text: "customers", state: "bad" }, "Kotlin", 95.5], ["gateway", "Java", 1204]] } },
    { kind: "chart", of: { kind: "bars", x: days, unit: "ms", series: [{ name: "visits", values: [12, 18, 9, 22, 15] }, { name: "customers", values: [30, 26, null, 41, 28] }] } },
    { kind: "chart", of: { kind: "line", x: days, unit: "", series: [{ name: "errors", values: [2, 0, 5, 1, 0] }] } },
    { kind: "states", of: [{ name: "visits-service", state: "good" }, { name: "customers-service", state: "bad", note: "restarts" }, { name: "kafka", state: "busy" }] },
    { kind: "steps", of: [{ text: "Read the log", state: "good" }, { text: "Raise the memory" }] },
    { kind: "buttons", of: [{ label: "Restart customers", say: "Restart customers-service in test" }] },
    { kind: "form", of: { say: "Scale customers-service", fields: [{ label: "Copies", kind: "number", options: [], value: "2" }, { label: "Cluster", kind: "choice", options: ["test", "stage"], value: null }] } },
  ];
  steps.push({ n: 99, at: Date.now(), until: null, rev: 9, kind: "panel", title: "Pods of the shop", parts } as never);
  await open(page);
  steps.pop();
  const p = page.getByRole("region", { name: "Pods of the shop" });
  await expect(p.getByRole("cell", { name: "gateway" })).toBeVisible();
  await p.scrollIntoViewIfNeeded();
  // Numbers by size, not as words.
  await p.getByRole("button", { name: "MB" }).click();
  await expect(p.getByRole("row").nth(1)).toContainText("customers");
  await p.getByRole("img", { name: /^visits, customers/ }).hover();
  await expect(p.locator(".pn-legend").first()).toContainText("Wed");
  await expect(p.locator(".pn-legend").first()).toContainText("none");
  await page.waitForTimeout(200);
  await shot(page, "panel-answer");
  await p.getByRole("button", { name: "As a table" }).first().click();
  await expect(p.getByRole("columnheader", { name: "visits (ms)" })).toBeVisible();

  const box = page.getByLabel("Tell this session");
  await p.getByRole("button", { name: "Restart customers" }).click();
  await expect(box).toHaveValue("Restart customers-service in test");
  await p.getByLabel("Copies").fill("3");
  await p.getByRole("button", { name: "Fill in the message" }).click();
  await expect(box).toHaveValue("Restart customers-service in test\nScale customers-service\nCopies: 3\nCluster: test");
  if (process.env.SHOTS) {
    await page.evaluate(() => { document.documentElement.dataset.mode = "light"; });
  }
});

test("Up in the message box brings back what was said before", async ({ page }) => {
  await open(page);
  const box = page.getByLabel("Tell this session");
  await box.fill("a draft");
  await box.press("ArrowUp"); // to the start of the words
  await box.press("ArrowUp");
  await expect(box).toHaveValue("Change prices to cents");
  await box.press("ArrowDown");
  await expect(box).toHaveValue("a draft");
});

test("steps say what they were for, and open to all of it; wide tables scroll", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 1250 });
  const wide = `| Service | Main class | Port | Endpoints | Notes |\n|---|---|---|---|---|\n${["visits", "customers"].map((s) => `| ${s} | \`org.springframework.samples.petclinic.${s}.Application\` | 8080 | GET /owners/{ownerId}/pets/{petId}/visits and POST for the same path | Reads from the discovery server at the start and waits for it |`).join("\n")}`;
  const more = [
    did(20, "execute", "cd /pretend/shop && ls", { input: { command: "cd /pretend/shop && find . -name '*Application.java'", description: "Find the startup classes" }, out: [{ text: "visits/VisitsApplication.java\ncustomers/CustomersApplication.java" }], until: t - 53_000 }),
    said(21, "agent", "Two services start here."),
    did(22, "execute", "./gradlew test", { input: { command: "./gradlew test" }, status: "failed", out: [{ text: "FAILURE: Build failed" }] }),
    said(23, "agent", wide),
    did(24, "other", "mcp__tracker__find_issue", { input: { query: "price", limit: 5 }, out: [{ text: '{"issues":[{"id":1}]}' }] }),
    did(25, "think", "Explore", { call: "h", input: { subagent_type: "Explore", description: "Look at the Kotlin side" }, status: "in_progress" }),
    did(26, "read", "Total.kt", { within: "h", files: [{ path: "src/Total.kt" }] }),
  ];
  steps.push(...(more as never[]));
  chat.queue.push({ id: 1, text: "Then update the docs", soon: true } as never);
  const asked: unknown[] = [];
  page.on("request", (r) => { if (r.postData()?.includes("ai.chat.now")) asked.push(1); });
  await open(page);
  steps.splice(-more.length);
  chat.queue.pop();
  await page.getByRole("button", { name: /Find the startup classes/ }).click();
  await page.getByRole("button", { name: /tracker: find issue/ }).click();
  await page.getByRole("button", { name: /Look at the Kotlin side/ }).last().click();
  await expect(page.locator(".act-under")).toContainText("Total.kt");
  await expect(page.locator(".act-part").first()).toContainText("*Application.java");
  const table = page.locator(".doc-table").last();
  expect(await table.evaluate((e) => e.scrollWidth > e.clientWidth)).toBe(true);
  expect(await table.locator("td").nth(3).evaluate((e) => e.clientWidth)).toBeGreaterThan(150);
  const ghost = page.locator(".unheard");
  await expect(ghost).toContainText("Then update the docs");
  await expect(ghost.getByRole("button", { name: "Cancel" })).toBeVisible();
  await ghost.getByRole("button", { name: "Send now" }).scrollIntoViewIfNeeded();
  await page.waitForTimeout(200);
  await shot(page, "steps");
  await page.setViewportSize({ width: 1000, height: 800 });
  await page.waitForTimeout(300);
  await shot(page, "tasks");
});

test("a session is compacted, and tells what fills it", async ({ page }) => {
  steps.push({ n: 30, at: t, until: t, rev: 30, kind: "compacted", id: "k", status: "completed", summary: "Prices are in cents now.", before: 176_000, after: 31_000 } as never);
  const asked = await open(page, {
    running: false, state: "done", ended: "end_turn", asks: [], queue: [],
    commands: [{ name: "compact" }, { name: "context" }],
    fills: { at: t, used: 76_000, text: "", groups: [
      { title: "", parts: [{ name: "System prompt", tokens: 3100 }, { name: "MCP tools (deferred)", tokens: 14_000 }, { name: "Skills", tokens: 7000 }, { name: "Messages", tokens: 65_900 }, { name: "Free space", tokens: 91_000 }, { name: "Autocompact buffer", tokens: 33_000 }] },
      { title: "MCP tools", parts: [{ name: "find_issue", tokens: 900 }, { name: "run_tests", tokens: 1200 }] },
      { title: "Skills", parts: [{ name: "pdf", tokens: 150 }] } ] },
  });
  steps.pop();
  await page.getByRole("button", { name: "Session compacted" }).click();
  await expect(page.locator(".act-cut")).toContainText("176k to 31k tokens");
  await expect(page.locator(".act-cut-text")).toContainText("in cents");
  const memory = page.locator(".sp-memory");
  await expect(memory).toContainText("Compacts by itself at 167k, 91k left");
  await expect(memory.getByRole("list", { name: "Available, not loaded" })).toContainText("MCP tools214k");
  await expect(memory).toContainText("Kept for compacting33k16.5 %");
  await expect(memory.getByRole("listitem").first()).toContainText("Messages65.9k33.0 %");
  await memory.getByRole("button", { name: "Compact now" }).click();
  await expect.poll(() => asked.some(([c]) => c === "ai.chat.compact")).toBe(true);
  await page.locator(".pick.memory").click();
  await page.waitForTimeout(200);
  await shot(page, "memory");
  const pop = page.getByRole("dialog", { name: "Context" });
  await pop.getByRole("button", { name: /^Compact a session when/ }).click();
  await page.getByRole("menuitem", { name: /^70 %/ }).or(page.getByRole("menuitemradio", { name: /^70 %/ })).click();
  await expect.poll(() => asked.find(([c]) => c === "settings.set")?.[1]).toEqual({ key: "ai.sessions.compact_at", value: 70 });
  await expect(pop).toContainText("Compacts by itself at 140k, 64k left");
});

test("a wider or narrower panel selects nothing and keeps the text one reads", async ({ page }) => {
  const words = "the price of an order is kept in cents and rounded once at the very end ".repeat(9);
  const before = steps.length;
  for (let i = 0; i < 24; i++) steps.push(said(40 + i, "agent", `Part ${i}: ${words}`) as never);
  await page.setViewportSize({ width: 1400, height: 800 });
  await open(page, { running: false, state: "done" });
  steps.length = before;
  await page.evaluate(async () => {
    (await import("/src/core/agentPrefs.ts" as string)).showWork(true);
    (await import("/src/core/tools.ts" as string)).openTool("changes");
  });
  const list = page.locator(".agent-steps");
  await expect(list).toContainText("Part 23");
  const edge = page.getByRole("separator", { name: "Width of the panel" });
  await expect(edge).toBeVisible();
  // Somewhere in the middle; the wheel is one's own way up.
  const l = await list.boundingBox();
  if (!l) throw new Error("no list");
  await page.mouse.move(l.x + 60, l.y + 200);
  await page.mouse.wheel(0, -2500);
  await page.waitForTimeout(300);
  const first = () =>
    list.evaluate((el) => {
      const top = el.getBoundingClientRect().top;
      const p = [...el.querySelectorAll("p")].find((x) => x.getBoundingClientRect().bottom > top + 1);
      const r = p?.getBoundingClientRect();
      return { text: p?.textContent?.slice(0, 8), part: r ? (top - r.top) / r.height : 0 };
    });
  const was = await first();
  const g = await edge.boundingBox();
  if (!g) throw new Error("no edge");
  const y = g.y + 300;
  await page.mouse.move(g.x, y);
  await page.mouse.down();
  for (const by of [-40, -120, -60, 80, 140, 20, -90]) {
    await page.mouse.move(g.x + by, y + by, { steps: 4 });
    await page.waitForTimeout(30);
    const now = await first();
    expect(now.text).toBe(was.text);
    expect(Math.abs(now.part - was.part)).toBeLessThan(0.12);
  }
  await page.mouse.up();
  expect((await edge.boundingBox())?.x).not.toBe(g.x);
  expect(await page.evaluate(() => String(getSelection()))).toBe("");
});
