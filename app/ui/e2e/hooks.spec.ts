import { expect, type Page, test } from "@playwright/test";

/** Hooks that are made up: nothing runs. */
type P = Record<string, unknown>;
const account = (id: string, vendor: string, vendor_title: string) => ({
  ...{ id, vendor, vendor_title, name: vendor_title },
  ...{ own_sign_in: false, only_in: [], options: {}, allowed: true, program: "/bin/x" },
});

const FILE = '{ "hooks": [{ "name": "Hands off", "on": "before", "do": "refuse", "match": "git push*" }] }';
const THEIRS = { name: "Hands off", on: "before", do: "refuse", match: "git push*" };
class Daemon {
  hooks: P[] = [
    { name: "Compiles", on: "edit", do: "run", match: ["*.java", "*.kt"], run: "mvn -q compile" },
    { name: "Ticket", on: "start", do: "say", text: "This work is for {ticket}." },
    { name: "Tell the phone", on: "waits", do: "run", run: "/no/such/tell.sh", agents: ["kind:codex"] },
  ];
  off = true;
  agreed = false;
  settings: P = {};
  ready: Record<string, P> = {};
  asked: [string, P][] = [];
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): object {
    this.asked.push([command, p]);
    switch (command) {
      case "ai.accounts":
        return { agents: [], accounts: [account("claude", "claude", "Claude Code"), account("codex", "codex", "Codex")] };
      case "ai.hooks.list":
        return {
          own: this.hooks.map((hook) => ({
            id: String(hook.name),
            hook,
            ...(hook.name === "Tell the phone" && this.off
              ? { fails: 3, off_since: 1, why: "tell.sh: not found" }
              : {}),
          })),
          ready: [
            { id: "branches", title: "Keep shared branches safe", says: "Refuses a forced push.", costs: "Nothing you notice.", on: true, usual: true, agents: [], projects: [], ...this.ready.branches },
            { id: "tests", title: "Run the tests a change touches", says: "Runs the test classes named after what changed.", costs: "A build for each turn.", on: false, usual: false, agents: [], projects: [], ...this.ready.tests },
          ],
          counts: true,
          projects_count: true,
          projects: [
            this.agreed
              ? { root: "/pretend/shop", path: "/pretend/shop/.ide/hooks.json", stands: "on", counts: [{ id: "h", hook: THEIRS }] }
              : { root: "/pretend/shop", path: "/pretend/shop/.ide/hooks.json", stands: "waits", counts: null, hooks: [{ id: "h", hook: THEIRS }], text: FILE, sum: "abc" },
          ],
          runs: [
            { at: Date.now() - 60_000, id: "Compiles", name: "Compiles", on: "edit", chat: "c", about: "src/App.kt", result: "found", code: 1, ms: 4200, output: "App.kt:3 unresolved reference" },
            { at: Date.now() - 90_000, id: "x", name: "Nothing that cannot be undone", on: "before", chat: "c", about: "git push --force", result: "refused", code: null, ms: 0, output: "" },
          ],
        };
      case "ai.hooks.again":
        this.off = false;
        return {};
      case "ai.hooks.project":
        this.agreed = !!p.sum;
        return {};
      case "ai.hooks.found":
        return {
          files: [
            {
              kind: "claude",
              path: "/home/me/.claude/settings.json",
              hooks: [{ name: "guard.sh", on: "before", do: "run", run: "/home/me/guard.sh", like: "claude", match: ["Bash"], agents: ["kind:codex"] }],
              left: [{ event: "ConfigChange", what: "x.sh", why: "this moment is not known here" }],
            },
          ],
        };
      case "ai.hooks.try":
        return { fits: true, gets: { command: p.command }, result: "refused", output: "Refused by the person's rule." };
      case "ai.tools":
        return { groups: [{ key: "code", title: "Code", about: "", mode: "ask", tools: [{ name: "problems", title: "Problems of a file", about: "", need: "free" }] }] };
      case "settings.get":
        return { effective: { ai: { hooks: this.hooks, hooking: this.settings } }, locked: ["ai.hooking.projects"] };
      case "settings.set":
        if (p.key === "ai.ready.hooks") this.ready = p.value as Record<string, P>;
        else if (p.key === "ai.hooks") this.hooks = p.value as P[];
        else this.settings = { ...this.settings, [String(p.key).split(".").pop() ?? ""]: p.value };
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
      try {
        reply = /^(ai\.(hooks|tools|accounts)|settings\.|session|events)/.test(command)
          ? { result: daemon.answer(command, (m.params?.params ?? m.params ?? {}) as P) }
          : { error: { code: -32000, message: "not in this test" } };
      } catch (e) {
        reply = { error: { code: -32000, message: (e as Error).message } };
      }
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/pretend/shop");
    (await import("/src/core/commands.ts" as string)).runCommand("agents.hooks");
  });
}
const row = (page: Page, name: string) => page.getByRole("region", { name: "Yours" }).getByRole("group", { name, exact: true });
const shot = async (page: Page, name: string) => {
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}.png` });
};

test("hooks are written, tried and kept", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await expect(row(page, "Compiles")).toContainText("After files were changed");
  await expect(row(page, "Tell the phone")).toContainText("Switched off after 3 failures");
  await shot(page, "hooks");
  await page.getByRole("switch", { name: "Tell the phone counts" }).click();
  await expect(row(page, "Tell the phone")).toContainText("Run a program");
  expect(daemon.of("ai.hooks.again")).toEqual([{ id: "Tell the phone" }]);
  await page.getByRole("button", { name: "Compiles", exact: true }).last().click();
  await expect(page.getByText("unresolved reference")).toBeVisible();

  await page.getByRole("button", { name: "New hook" }).click();
  await page.getByRole("menuitem", { name: "Write one" }).click();
  await expect(page.getByText("Say what it is about")).toBeVisible();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill("No push");
  await page.getByRole("textbox", { name: "About", exact: true }).fill("git push *");
  await page.getByLabel("A made-up step").fill("git push origin main");
  await page.getByRole("button", { name: "Try it" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Refused by" })).toBeVisible();
  expect(daemon.of("ai.hooks.try")[0]).toMatchObject({ command: "git push origin main", root: "/pretend/shop" });
  await shot(page, "hook-form");
  await page.getByRole("button", { name: "Keep it" }).click();
  await expect(row(page, "No push")).toContainText("Refuse it: git push *");
  expect(daemon.hooks.at(-1)).toEqual({ on: "before", do: "refuse", name: "No push", match: ["git push *"] });

  await page.getByRole("button", { name: "New hook" }).click();
  await page.getByRole("menuitem", { name: "Write one" }).click();
  await page.getByRole("button", { name: /^What:/ }).click();
  await page.getByRole("menuitemradio", { name: "Call an address" }).or(page.getByRole("menuitemradio", { name: "Let an address" })).click();
  await page.getByRole("textbox", { name: "Address", exact: true }).fill("http://example.com");
  await expect(page.getByText("It needs an address on this computer")).toBeVisible();
});

test("hooks of a project and of other tools count only after a yes", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const project = page.getByRole("region", { name: "In shop" });
  await expect(project).toContainText("before you looked and said yes");
  await project.getByRole("button", { name: "Show the whole file" }).click();
  await expect(project).toContainText('"Hands off", "on"');
  await project.getByRole("button", { name: "Use them" }).click();
  await expect(project).toContainText("You said yes to them");
  expect(daemon.of("ai.hooks.project")).toEqual([{ root: "/pretend/shop", sum: "abc" }]);
  await project.getByRole("button", { name: "Stop using them" }).click();
  await expect(project.getByRole("button", { name: "Use them" })).toBeVisible();

  await page.getByRole("button", { name: "New hook" }).click();
  await page.getByRole("menuitem", { name: "Bring in from other tools" }).click();
  const theirs = page.getByRole("region", { name: "From Claude Code" });
  await expect(theirs).toContainText("this moment is not known here");
  await shot(page, "hooks-found");
  await theirs.getByRole("button", { name: "Take guard.sh" }).click();
  await expect(theirs.getByRole("button", { name: "Take guard.sh" })).toBeDisabled();
  expect(daemon.hooks.at(-1)).toMatchObject({ like: "claude", agents: ["kind:codex"] });

  await page.getByRole("button", { name: "Settings of Hooks" }).click();
  await expect(page.getByRole("switch", { name: "Hooks of projects" })).toBeDisabled();
  await page.getByRole("switch", { name: "Call addresses on this computer" }).click();
  expect(daemon.settings.addresses).toBe(false);
  await shot(page, "hooks-settings");
});

test("those of the IDE are switched and given to some agents", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const ide = page.getByRole("region", { name: "From the IDE" });
  await expect(ide.getByRole("switch", { name: "Keep shared branches safe" })).toHaveAttribute("aria-checked", "true");
  await ide.getByRole("switch", { name: "Run the tests a change touches" }).click();
  await expect.poll(() => daemon.ready).toEqual({ tests: { on: true } });
  await ide.getByRole("button", { name: "Run the tests a change touches" }).click();
  const about = page.getByRole("region", { name: "About Run the tests a change touches" });
  await expect(about).toContainText("Cost: A build for each turn.");
  await about.getByRole("checkbox", { name: "Codex" }).uncheck();
  await expect.poll(() => daemon.ready).toEqual({ tests: { on: true, agents: ["kind:claude"] } });
  await expect(ide.getByRole("group", { name: "Run the tests a change touches" })).toContainText("Only Claude Code");
  await shot(page, "hooks-ready");
  await ide.getByRole("switch", { name: "Keep shared branches safe" }).click();
  await expect.poll(() => daemon.ready.branches).toEqual({ on: false });
  await page.getByRole("button", { name: "Settings of Hooks" }).click();
  await expect(page.getByText("1 of 2 are on.")).toBeVisible();
});
