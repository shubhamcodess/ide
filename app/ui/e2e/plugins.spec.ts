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

const LIST = "https://git.example/team/plugins";
const entry = (name: string, more: P = {}) => ({ name, title: name, about: `About ${name}`, version: "1.0.0", author: "Team", category: "work", had: null, cannot: null, ...more });

class Daemon {
  own: P[] = [];
  lists: string[] = [];
  found: P[] = [];
  asked: [string, P][] = [];
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): object {
    this.asked.push([command, p]);
    switch (command) {
      case "ai.plugins.list":
        return { on: true, plugins: this.own };
      case "ai.plugins.lists": {
        const all = [...new Set([...this.lists, ...(p.again ? [p.again] : [])])];
        const plugins = [entry("order-kit"), ...Array.from({ length: 9 }, (_, i) => entry(`kit-${i}`)), entry("odd", { cannot: "it comes as a package of npm" })];
        return { only: false, lists: all.map((source) => ({ source, read: Date.now(), name: "Team list", about: "Ours", plugins })) };
      }
      case "ai.plugins.found":
        return { found: this.found };
      case "ai.plugins.check":
        return {
          source: LIST,
          plugin: {
            ...kit("/cache/new"), version: "2.0.0", sum: "sum-2", had: false,
            changes: { version: "1.2.0", dir: "/home/plugins/order-kit", parts: [{ kind: "hook", name: "plugin:order-kit:1", how: "new" }, { kind: "skill", name: "old-one", how: "gone" }], files: [{ file: "note.sh", how: "changed" }] },
          },
        };
      case "ai.plugins.make":
        return { dir: "/out/team-kit", notes: [{ what: "tell", why: "it was left out" }] };
      case "ai.rules.list":
        return { own: [{ id: "java", title: "Java here", text: "Use records." }], told: [], counts: true };
      case "ai.plugins.fetch":
        if (String(p.source).includes("nothing")) throw new Error("there is no plugin in it");
        return { plugins: [{ ...kit("/cache/kit"), had: null }] };
      case "ai.plugins.read":
        return { text: `text of ${p.file}\n${p.dir === "/cache/new" ? "echo new" : "echo old"}\n` };
      case "ai.plugins.take":
        this.own = [{ ...kit("/home/plugins/order-kit"), on: true, source: p.source, without: [], for: {}, list: p.sum === "sum-2" ? LIST : "", servers_now: [{ ...server, plugin: "order-kit" }] }];
        return { name: "order-kit", missed: [] };
      case "ai.plugins.set":
        if (p.values) {
          this.own = this.own.map((o) => ({ ...o, needs: [], secrets: ["api_token"], values: { service: "shop" } }));
          return { missed: [] };
        }
        this.own = this.own.map((o) => (p.part ? { ...o, without: p.on ? [] : [p.part] } : { ...o, on: p.on }));
        return {};
      case "ai.plugins.remove":
        this.own = [];
        return {};
      case "ai.skills.list":
        return { lent: true, room: [], skills: this.own.length ? [{ ...skill, dir: "/home/plugins/order-kit/skills/order-tests" }] : [] };
      case "settings.set":
        if (p.key === "ai.plugins.lists") this.lists = p.value as string[];
        return {};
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
      if (/^(ai\.(skills|plugins|rules)\.|mcp\.set|settings\.(set|get))/.test(command))
        try {
          reply = { result: daemon.answer(command, (m.params?.params ?? m.params ?? {}) as P) };
        } catch (e) {
          reply = { error: { code: -32000, message: (e as Error).message } };
        }
      else if (command === "ai.accounts") reply = { result: { agents: [], accounts: [{ id: "claude", name: "Claude Code", vendor: "claude", vendor_title: "Claude Code", signed_in: true }] } };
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
  await page.getByRole("menuitem", { name: /From a folder/ }).click();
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

test("a list is added and searched, an update shows what changes", async ({ page }) => {
  const daemon = new Daemon();
  daemon.found = [{ kind: "claude", agents: ["claude"], plugins: [{ ...kit("/claude/kit"), name: "theirs", title: "Theirs", had: null, on: true }] }];
  await openWith(page, daemon);
  await expect(page.getByRole("region", { name: "In Claude Code" }).getByRole("group", { name: "Theirs" })).toBeVisible();
  await page.getByRole("button", { name: "Add a list of plugins" }).click();
  await page.getByLabel("Address or path").fill(LIST);
  await page.getByRole("button", { name: "Look", exact: true }).click();
  await expect.poll(() => daemon.lists).toEqual([LIST]);
  const list = page.getByRole("region", { name: "Team list" });
  await expect(list.getByRole("group")).toHaveCount(6);
  await list.getByRole("button", { name: "Show all 11" }).click();
  await expect(list.getByRole("group", { name: "odd" })).toContainText("package of npm");
  await page.getByLabel("Search the plugins").fill("order");
  await expect(list.getByRole("group")).toHaveCount(1);
  await shot(page, "plugin-lists");
  await list.getByRole("button", { name: /Look at order-kit/ }).click();
  const detail = page.getByRole("complementary", { name: "Order kit" });
  await detail.getByRole("button", { name: "Add it" }).click();
  await expect.poll(() => daemon.of("ai.plugins.fetch")).toEqual([{ list: LIST, entry: "order-kit" }]);
  await expect.poll(() => daemon.of("ai.plugins.take")).toMatchObject([{ dir: "/cache/kit" }]);

  await page.getByRole("button", { name: "Look for updates" }).click();
  const news = page.getByRole("region", { name: "Updates" });
  await news.getByRole("button", { name: /Look at Order kit/ }).click();
  const what = detail.getByRole("region", { name: "What changes" });
  await expect(what).toContainText("1.2.0 to 2.0.0");
  await expect(what).toContainText("old-one");
  await expect(what).toContainText("note.sh");
  await expect(detail.locator(".plugin-diff .n-del")).toHaveText("- echo old");
  await expect(detail.locator(".plugin-diff .n-add")).toHaveText("+ echo new");
  await shot(page, "plugin-update");
  await detail.getByRole("button", { name: "Replace yours" }).click();
  await expect.poll(() => daemon.of("ai.plugins.take").at(-1)).toMatchObject({ dir: "/cache/new", sum: "sum-2" });
  await expect(news).toBeHidden();
});

test("a plugin is given what it asks for, and one is made", async ({ page }) => {
  const daemon = new Daemon();
  const ask = (key: string, more: P) => ({ key, title: key, about: "", kind: "string", required: false, secret: false, ...more });
  daemon.own = [{
    ...kit("/home/plugins/order-kit"), on: true, source: "/x", without: [], for: {}, needs: ["Service"], secrets: [], values: {},
    asks: [ask("service", { title: "Service", required: true }), ask("api_token", { title: "Token", secret: true }), ask("strict", { title: "Strict", kind: "boolean" })],
  }];
  await openWith(page, daemon);
  const row = page.getByRole("group", { name: "Order kit", exact: true });
  await expect(row).toContainText("Waits for: Service");
  await row.getByRole("button", { name: /Order kit/ }).first().click();
  const form = page.getByRole("form", { name: "Values for Order kit" });
  await form.getByLabel("Service").fill("shop");
  await expect(form.getByLabel("Token")).toHaveAttribute("type", "password");
  await form.getByLabel("Token").fill("made-up");
  await form.getByLabel("Strict").check();
  await shot(page, "plugin-asks");
  await form.getByRole("button", { name: "Keep them" }).click();
  await expect.poll(() => daemon.of("ai.plugins.set")).toEqual([{ name: "order-kit", values: { service: "shop", api_token: "made-up", strict: true } }]);
  await expect(form.getByLabel("Token")).toHaveValue("");
  await expect(row).not.toContainText("Waits for");

  await page.getByRole("button", { name: "Add a plugin" }).click();
  await page.getByRole("menuitem", { name: /Make one/ }).click();
  const make = page.getByRole("form", { name: "Make a plugin" });
  await make.getByLabel("Name").fill("team-kit");
  await make.getByLabel("Folder").fill("/out");
  await expect(make.getByRole("button", { name: "Make it" })).toBeDisabled();
  await make.getByLabel("Java here").check();
  await shot(page, "plugin-make");
  await make.getByRole("button", { name: "Make it" }).click();
  await expect.poll(() => daemon.of("ai.plugins.make")).toMatchObject([{ into: "/out", name: "team-kit", texts: ["java"], skills: [], hooks: [] }]);
  await expect(page.getByText("/out/team-kit")).toBeVisible();
});
