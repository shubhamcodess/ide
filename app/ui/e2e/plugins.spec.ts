import { expect, type Page, test } from "@playwright/test";

/** Plugins that are made up: no folder is read. */
type P = Record<string, unknown>;
const skill = { name: "order-tests", about: "Tests of orders in Java and Kotlin", from: "plugin", of: "order-kit", root: null, files: [], programs: [], problem: null, sum: "s", stands: "on" };
const server = { name: "orders", type: "stdio", command: "/kit/server", args: ["--stdio"], env: ["ORDERS_TOKEN"] };
const kit = (dir: string) => ({
  name: "order-kit",
  title: "Order kit",
  about: "What the team does with orders",
  version: "1.2.0",
  author: "Orders team",
  homepage: "https://git.example/orders/kit",
  dir,
  sum: "sum-1",
  files: [".claude-plugin/plugin.json", "note.sh", "skills/order-tests/SKILL.md"],
  programs: ["note.sh"],
  skills: [{ ...skill, dir: `${dir}/skills/order-tests` }],
  texts: [{ id: "java", title: "Orders", text: "Money is a BigDecimal.", off: false, files: [], agents: [], projects: [] }],
  hooks: [{ id: "plugin:order-kit:1", hook: { on: "before", do: "run", run: 'sh "${CLAUDE_PLUGIN_ROOT}/note.sh"', match: ["Bash"], name: "note.sh" } }],
  servers: [server],
  commands: [{ name: "ship", about: "Ship it", file: "commands/ship.md" }],
  helpers: [],
  left: [{ what: "lspServers", why: "language servers: this app has its own" }],
  letters: 480,
});

class Daemon {
  own: P[] = [];
  asked: [string, P][] = [];
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): object {
    this.asked.push([command, p]);
    switch (command) {
      case "ai.plugins.list":
        return { on: true, plugins: this.own };
      case "ai.plugins.fetch":
        if (String(p.source).includes("nothing")) throw new Error("there is no plugin in it");
        return { plugins: [{ ...kit("/cache/kit"), had: null }] };
      case "ai.plugins.read":
        return { text: `text of ${p.file}` };
      case "ai.plugins.take":
        this.own = [{ ...kit("/home/plugins/order-kit"), on: true, source: p.source, without: [], for: {}, servers_now: [{ ...server, plugin: "order-kit" }] }];
        return { name: "order-kit", missed: [] };
      case "ai.plugins.set":
        this.own = this.own.map((o) => (p.part ? { ...o, without: p.on ? [] : [p.part] } : { ...o, on: p.on }));
        return {};
      case "ai.plugins.remove":
        this.own = [];
        return {};
      case "ai.skills.list":
        return { lent: true, room: [], skills: this.own.length ? [{ ...skill, dir: "/home/plugins/order-kit/skills/order-tests" }] : [] };
      default:
        return {};
    }
  }
}

async function openWith(page: Page, daemon: Daemon) {
  await page.route("**/__daemon", (r) => r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }));
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      let reply: object;
      if (/^(ai\.(skills|plugins)\.|mcp\.set|settings\.(set|get))/.test(command))
        try {
          reply = { result: daemon.answer(command, (m.params?.params ?? m.params ?? {}) as P) };
        } catch (e) {
          reply = { error: { code: -32000, message: (e as Error).message } };
        }
      else if (command === "ai.accounts") reply = { result: { agents: [], accounts: [] } };
      else if (/^(session|events)\./.test(command)) reply = { result: {} };
      else reply = { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/pretend/shop");
    (await import("/src/core/commands.ts" as string)).runCommand("agents.plugins");
  });
}
const shot = async (page: Page, name: string) => {
  if (!process.env.SHOTS) return;
  await page.waitForTimeout(300);
  await page.screenshot({ path: `${process.env.SHOTS}/${name}.png` });
};

test("a plugin is seen whole, added, switched by part and removed", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await page.getByRole("button", { name: "Add a plugin" }).click();
  const at = page.getByLabel("Address or path");
  await at.fill("/nothing");
  await at.press("Enter");
  await expect(page.getByText("there is no plugin in it")).toBeVisible();
  await at.fill("https://git.example/orders/kit");
  await at.press("Enter");

  // All in it is there to read before the yes.
  const detail = page.getByRole("complementary", { name: "Order kit" });
  for (const part of ["note.sh", "/kit/server --stdio", "ORDERS_TOKEN", "Tests of orders", "BigDecimal", "/order-kit:ship", "language servers", "run on this computer as you"])
    await expect(detail).toContainText(part);
  await expect(detail.getByRole("switch")).toHaveCount(0);
  await expect(detail).toContainText("text of note.sh");
  await shot(page, "plugin-look");
  expect(daemon.of("ai.plugins.take")).toHaveLength(0);
  await detail.getByRole("button", { name: "Add it" }).click();
  await expect.poll(() => daemon.of("ai.plugins.take")).toMatchObject([{ dir: "/cache/kit", sum: "sum-1", source: "https://git.example/orders/kit" }]);

  await detail.getByRole("switch", { name: "note.sh of Order kit" }).click();
  await expect.poll(() => daemon.of("ai.plugins.set")).toMatchObject([{ name: "order-kit", part: "plugin:order-kit:1", on: false }]);
  await expect(detail.getByRole("switch", { name: "note.sh of Order kit" })).toHaveAttribute("aria-checked", "false");
  await detail.getByRole("switch", { name: "orders of Order kit", exact: true }).click();
  await expect.poll(() => daemon.of("mcp.set")).toMatchObject([{ name: "orders", off: true }]);
  await shot(page, "plugin-own");

  const row = page.getByRole("group", { name: "Order kit", exact: true });
  await row.getByRole("switch").click();
  await expect.poll(() => daemon.of("ai.plugins.set").at(-1)).toMatchObject({ on: false });
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Remove…" }).click();
  await page.getByRole("option", { name: /^Remove/ }).or(page.getByRole("button", { name: "Remove", exact: true })).first().click();
  await expect(row).toBeHidden();
  expect(daemon.of("ai.plugins.remove")).toEqual([{ name: "order-kit" }]);
});
