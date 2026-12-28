import { expect, type Page, test } from "@playwright/test";

/** MCP servers that are made up: nothing is started and no address is asked. */
type P = Record<string, unknown>;
const known = (server: P, more: P = {}) => ({
  server,
  is: "off",
  why: "",
  runs: [],
  links: [],
  told: null,
  signing: false,
  signed_in: false,
  settings: false,
  refused: null,
  calls: { n: 0, failed: 0, last: null },
  ...more,
});
const TOLD = { version: "2025-11-25", title: "Tickets of the shop", its_version: "3", tools: 2, prompts: 0, resources: 0, instructions: "" };
const tool = (name: string, more: P = {}) => ({ name, title: null, about: `About ${name}`, off: false, reads: false, destroys: false, ...more });

class Daemon {
  servers: ReturnType<typeof known>[] = [];
  found: P[] = [];
  asked: [string, P][] = [];
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): object {
    this.asked.push([command, p]);
    switch (command) {
      case "mcp.list":
        return { enabled: true, servers: this.servers };
      case "mcp.found":
        return { found: this.found };
      case "mcp.try": {
        const s = p.server as { name: string; url?: string };
        if (/broken/.test(s.url ?? "")) return { is: "failed", why: "Nobody answers at mcp.example.com" };
        return { is: "on", why: "", told: TOLD, names: ["get_ticket", "delete_ticket"] };
      }
      case "mcp.read":
        if (String(p.text).startsWith("{"))
          return {
            servers: Object.entries(JSON.parse(String(p.text)).mcpServers).map(([name, s]) => ({ name, type: (s as P).url ? "http" : "stdio", ...(s as P) })),
          };
        if (!String(p.text).startsWith("claude mcp add")) throw new Error("This is no server.");
        return { servers: [{ name: "tickets", type: "http", url: "https://mcp.example.com/mcp", headers: { "X-Key": "made-up" } }] };
      case "mcp.save": {
        const s = p.server as { name: string; headers?: object };
        this.servers = [...this.servers.filter((k) => k.server.name !== s.name), known({ ...s, headers: Object.keys(s.headers ?? {}) })];
        return { server: s };
      }
      case "mcp.open":
        this.servers = this.servers.map((k) => ({ ...k, is: "on", told: TOLD, links: [{ chat: null, agent: "claude" }] }));
        return {};
      case "mcp.tools":
        return { tools: [tool("get_ticket", { reads: true }), tool("delete_ticket", { destroys: true })], prompts: [], resources: [] };
      case "mcp.history":
        return { calls: [{ seq: 1, at: new Date().toISOString(), server: "tickets", what: "get_ticket", agent: "claude", chat: null, ms: 1300, failed: 1, why: "No such ticket" }] };
      case "ai.instructions":
        return {
          sections: [
            { heading: "Security", body: "Never print a token.", level: "org", locked: true },
            { heading: "Style", body: "Small commits.", level: "repo", path: "/pretend/shop/AGENTS.md", locked: false, itself: false },
          ],
          text: "",
          replaced: [],
          sources: [{ level: "org", path: null }, { level: "repo", path: "/pretend/shop/AGENTS.md" }],
          refused: [{ heading: "Security", level: "repo", path: "/pretend/shop/AGENTS.md" }],
        };
      case "ai.accounts":
        return { agents: [], accounts: [] };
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
      if (/^(mcp\.|ai\.instructions)/.test(command))
        try {
          reply = { result: daemon.answer(command, (m.params?.params ?? {}) as P) };
        } catch (e) {
          reply = { error: { code: -32000, message: (e as Error).message } };
        }
      else if (/^(session|events)\./.test(command)) reply = { result: {} };
      else reply = { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/pretend/shop");
    (await import("/src/core/commands.ts" as string)).runCommand("agents.mcp");
  });
}

test("a line of a terminal adds a server; its tools, history and changes", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await page.getByRole("button", { name: "Add a server" }).click();
  const paste = page.getByLabel(/Paste a command/);
  await paste.fill("what is this");
  await expect(page.getByText("This is no server.")).toBeVisible();
  await paste.fill("claude mcp add --transport http tickets https://mcp.example.com/mcp");
  await expect(page.getByRole("textbox", { name: "Name", exact: true })).toHaveValue("tickets");
  // It is tried first; what came of it counts for this form only.
  await page.getByRole("button", { name: "Test", exact: true }).click();
  await expect(page.getByText("It works and has 2 tools.")).toBeVisible();
  await page.getByLabel("Address", { exact: true }).fill("https://mcp.example.com/broken");
  await expect(page.getByText("It works and has 2 tools.")).toBeHidden();
  await page.getByRole("button", { name: "Test", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Nobody answers");
  await page.getByLabel("Address", { exact: true }).fill("https://mcp.example.com/mcp");
  expect(daemon.of("mcp.save")).toHaveLength(0);
  await page.getByRole("button", { name: "Add this server" }).click();
  const row = page.getByRole("group", { name: "tickets", exact: true });
  await expect(row).toContainText("Connected, 2 tools");
  // A row stays the same element when the list is read again: nothing under the pointer twitches.
  await row.evaluate((el) => el.setAttribute("data-same", "yes"));
  await page.evaluate(async () => (await import("/src/core/mcp.ts" as string)).refresh());
  await expect(row).toHaveAttribute("data-same", "yes");
  expect(daemon.of("mcp.save")[0]).toMatchObject({
    server: { name: "tickets", type: "http", headers: { "X-Key": "made-up" } },
  });
  await page.getByRole("switch", { name: "delete_ticket for agents" }).click();
  await expect.poll(() => daemon.of("mcp.set")).toEqual([{ name: "tickets", without: ["delete_ticket"] }]);
  await page.getByRole("button", { name: "History", exact: true }).click();
  await expect(page.getByText("No such ticket")).toBeVisible();
  await expect(page.getByText("1.3 s")).toBeVisible();
  // Its value is not shown again, and stays when nobody touches it.
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Change it…" }).click();
  await expect(page.getByLabel("Value of X-Key")).toHaveAttribute("placeholder", "Kept in your keychain");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => daemon.of("mcp.save")[1]).toMatchObject({
    was: "tickets",
    server: { headers: { "X-Key": null } },
  });
});

test("a server of one agent is taken for all after its whole command was shown", async ({ page }) => {
  const daemon = new Daemon();
  const args = ["-y", "a-server", "--folder", "/a/very/long/place/".repeat(8)];
  daemon.found = [
    { of: "Claude Code", file: "/home/.claude.json", project: null, name: "files", known: false, server: { name: "files", type: "stdio", command: "npx", args, env: ["FILES_KEY"] } },
    { of: "Cursor", file: "/home/.cursor/mcp.json", project: null, name: "bad", known: false, refused: "your organisation does not allow it", server: { name: "bad", type: "stdio", command: "x" } },
  ];
  await openWith(page, daemon);
  // A group for each tool they are found in.
  const cursor = page.getByRole("region", { name: "In Cursor" });
  await expect(cursor.getByRole("button", { name: "Add bad" })).toBeDisabled();
  await page.getByRole("region", { name: "In Claude Code" }).getByRole("button", { name: "Add files" }).click();
  const ask = page.getByRole("group", { name: "Use files for all agents?" });
  await expect(ask).toContainText(args.join(" "));
  await expect(ask).toContainText("FILES_KEY");
  expect(daemon.of("mcp.take")).toHaveLength(0);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/mcp.png` });
  await ask.getByRole("button", { name: "Use it" }).click();
  await expect.poll(() => daemon.of("mcp.take")[0]).toMatchObject({ file: "/home/.claude.json", name: "files" });
});

test("what agents are told, where it comes from, and what is locked", async ({ page }) => {
  await openWith(page, new Daemon());
  // Each is one click away at the top of the list, and in place of the session.
  const list = page.getByRole("region", { name: "Sessions" });
  await expect(list.getByRole("button", { name: "MCP servers" })).toHaveAttribute("aria-current", "page");
  await list.getByRole("button", { name: "Instructions" }).click();
  const security = page.locator(".rules-part", { hasText: "Never print a token." });
  await expect(security).toContainText("Locked");
  await expect(security).toContainText("Your organisation");
  await expect(page.getByText(/Security of this project is not used/)).toBeVisible();
  await list.getByRole("button", { name: "New session" }).click();
  await expect(security).toBeHidden();
  // The same servers from the edge of the window, below.
  await page.locator(".dock").getByRole("button", { name: "MCP servers" }).click();
  await expect(page.getByRole("button", { name: "Add a server" })).toBeVisible();
});

test("several servers of one JSON are looked over, tried and added together, in Settings too", async ({ page }) => {
  const daemon = new Daemon();
  daemon.servers = [known({ name: "wiki", type: "http", url: "https://wiki.example.com/mcp" })];
  await openWith(page, daemon);
  await page.evaluate(async () => (await import("/src/core/commands.ts" as string)).openSettings("MCP servers"));
  const settings = page.locator(".mcp-page");
  await settings.getByRole("button", { name: "Add a server" }).click();
  const args = ["-y", "a-server", "--folder", "/a/very/long/place/".repeat(8)];
  await settings.getByLabel(/Paste a command/).fill(
    JSON.stringify({
      mcpServers: {
        files: { command: "npx", args, env: { FILES_KEY: "made-up" } },
        wiki: { url: "https://other.example.com/mcp" },
        old: { url: "https://mcp.example.com/broken" },
      },
    }),
  );
  const list = settings.getByRole("list", { name: "Servers of this text" });
  await expect(list.getByRole("listitem")).toHaveCount(3);
  await expect(list).toContainText(args.join(" "));
  await expect(list).toContainText("Is given FILES_KEY");
  // A name that is taken holds all of them back until it is another one.
  await expect(list).toContainText("There is one with this name already");
  await expect(settings.getByRole("button", { name: "Add 2 servers" })).toBeDisabled();
  await list.getByLabel("Name of server 2").fill("wiki2");
  await settings.getByRole("button", { name: "Test all" }).click();
  await expect(list.getByText("It works and has 2 tools.")).toHaveCount(2);
  await expect(list.getByRole("alert")).toContainText("Nobody answers");
  await list.getByRole("checkbox", { name: "Add old" }).uncheck();
  expect(daemon.of("mcp.save")).toHaveLength(0);
  await settings.getByRole("button", { name: "Add 2 servers" }).click();
  await expect(settings.locator(".thing")).toHaveCount(3);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/mcp-settings.png` });
  expect(daemon.of("mcp.save")).toMatchObject([
    { server: { name: "files", command: "npx", args, env: { FILES_KEY: "made-up" } } },
    { server: { name: "wiki2", url: "https://other.example.com/mcp" } },
  ]);
  // What is set for all of them stands beside the list.
  await settings.getByRole("button", { name: "Limits" }).click();
  await expect(settings.getByRole("switch", { name: "Agents may use MCP servers" })).toBeVisible();
  await expect(settings.locator(".thing")).toHaveCount(0);
});
