import { expect, type Page, test } from "@playwright/test";

/** Instructions that are made up: no file is read. */
type P = Record<string, unknown>;
const account = (id: string, vendor: string, vendor_title: string) => ({
  ...{ id, vendor, vendor_title, name: vendor_title },
  ...{ own_sign_in: false, only_in: [], options: {}, allowed: true, program: "/bin/x" },
});

class Daemon {
  own: P[] = [
    { id: "words", title: "Words", text: "Answer in short.\n\n- No lists", off: false, agents: [], projects: [], files: [], problem: null, path: "/set/own/words.md" },
  ];
  asked: [string, P][] = [];
  settings: P = {};
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): object {
    this.asked.push([command, p]);
    switch (command) {
      case "ai.accounts":
        return { agents: [], accounts: [account("claude", "claude", "Claude Code"), account("codex", "codex", "Codex")] };
      case "ai.rules.list":
        return {
          own: this.own,
          ready: [
            { id: "tools", title: "Tools of the IDE", says: "Agents use the tools of this app.", text: "- Find with `find_symbol`.", on: true, usual: true, agents: [], projects: [] },
            { id: "java", title: "Java and Kotlin here", says: "Read from the build.", text: p.texts ? "- Languages: Java 21, Kotlin 2.1.0." : null, on: false, usual: false, agents: [], projects: [], ...((this.settings["ai.ready.instructions"] as Record<string, P>)?.java ?? {}) },
          ],
          counts: this.settings["ai.instructions.own"] !== false,
          told: [
            { agent: "claude", letters: 4800, itself: [] },
            { agent: "codex", letters: 400, itself: ["/pretend/shop/AGENTS.md"] },
          ],
        };
      case "ai.rules.save": {
        const rule = p.rule as P;
        if (rule.title === "Bad") throw new Error("it could not be kept");
        const id = String(rule.id || "new");
        const kept = { ...rule, id, problem: null, path: `/set/own/${id}.md` };
        this.own = rule.id ? this.own.map((r) => (r.id === id ? kept : r)) : [...this.own, kept];
        return { id };
      }
      case "ai.rules.remove":
        this.own = this.own.filter((r) => r.id !== p.id);
        return {};
      case "ai.instructions": {
        const itself = p.agent === "codex";
        const file = "/pretend/shop/AGENTS.md";
        return {
          text: "x".repeat(itself ? 400 : 4800),
          sections: [
            { heading: "Words", body: "Answer in short.", level: "own", path: "/set/own/words.md", locked: false, itself: false },
            { heading: "Build", body: "Use *Gradle*.", level: "repo", path: file, locked: false, itself },
          ],
          sources: [
            { level: "own", path: "/set/own/words.md" },
            { level: "repo", path: file },
          ],
          refused: [],
          replaced: [{ heading: "Build", level: "own", path: "/set/own/build.md", by: "repo", by_path: file }],
        };
      }
      case "settings.get": {
        const instructions = Object.fromEntries(Object.entries(this.settings).map(([k, v]) => [k.split(".").pop(), v]));
        return { effective: { ai: { instructions } }, locked: ["ai.instructions.from_projects"] };
      }
      case "settings.set":
        this.settings = { ...this.settings, [String(p.key)]: p.value };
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
        reply = /^(ai\.(rules|instructions|accounts)|settings\.|session|events)/.test(command)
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
    (await import("/src/core/commands.ts" as string)).runCommand("agents.rules");
  });
}
const row = (page: Page, name: string) => page.getByRole("group", { name, exact: true });
const shot = async (page: Page, name: string) => {
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}.png` });
};

test("one's own instructions are written, given to some agents, switched and removed", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await expect(row(page, "Words")).toContainText("Answer in short.");
  await page.getByRole("button", { name: "New instruction" }).click();
  await page.getByRole("menuitem", { name: "Write one", exact: true }).click();
  const form = page.getByRole("form", { name: "New instruction" });
  await expect(form.getByRole("button", { name: "Keep it" })).toBeDisabled();
  await form.getByLabel("Title").fill("Bad");
  await form.getByLabel("Words of the instruction").fill("Tests in **Java** and Kotlin.");
  await form.getByRole("button", { name: "Keep it" }).click();
  await expect(form.getByRole("alert")).toContainText("could not be kept");
  await form.getByLabel("Title").fill("Tests");
  await form.getByRole("checkbox", { name: "Codex" }).uncheck();
  await form.getByLabel("Only for files like").fill("*.java, *.kt");
  await form.getByRole("button", { name: "Preview" }).click();
  await expect(form.locator("strong", { hasText: "Java" })).toBeVisible();
  await shot(page, "rule-new");
  await form.getByRole("button", { name: "Keep it" }).click();
  await expect(row(page, "Tests")).toContainText("Only Claude Code, *.java, *.kt");
  expect(daemon.of("ai.rules.save").at(-1)).toMatchObject({
    rule: { id: "", title: "Tests", agents: ["kind:claude"], files: ["*.java", "*.kt"] },
  });

  await row(page, "Words").getByRole("switch").click();
  await expect(row(page, "Words").getByRole("switch")).toHaveAttribute("aria-checked", "false");
  await row(page, "Tests").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Delete…" }).click();
  await page.getByRole("option", { name: /^Delete/ }).or(page.getByRole("button", { name: "Delete", exact: true })).first().click();
  await expect(row(page, "Tests")).toBeHidden();
});

test("the whole is shown as one agent is told it, with what is not told twice and what differs", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const whole = page.getByRole("region", { name: "What an agent is told" });
  await expect(whole).toContainText("about 1,200 tokens");
  await expect(whole).toContainText("“Build” is said in two ways: that of AGENTS.md (this project) counts, that of build.md (yours) does not.");
  await shot(page, "rules");
  await whole.getByRole("button", { name: "As whom" }).click();
  await page.getByRole("menuitemradio", { name: "Codex" }).click();
  await expect(whole).toContainText("Codex reads AGENTS.md by itself, so it is not told twice.");
  await expect(whole).toContainText("about 100 tokens");
  await whole.getByRole("button", { name: "Change Words" }).click();
  await expect(page.getByRole("form", { name: "Change Words" }).getByLabel("Title")).toHaveValue("Words");
  await page.getByRole("button", { name: "Cancel" }).click();

  // The settings hold the rules, and lead back.
  await page.getByRole("button", { name: "Settings of Instructions" }).click();
  await expect(page.getByRole("switch", { name: "Files of projects" })).toBeDisabled();
  await expect(page.getByText("Reads AGENTS.md by itself", { exact: true })).toBeVisible();
  await page.getByRole("switch", { name: "Your own instructions" }).click();
  await expect.poll(() => daemon.settings["ai.instructions.own"]).toBe(false);
  await expect(page.getByRole("switch", { name: "Your own instructions" })).toHaveAttribute("aria-checked", "false");
  await shot(page, "rules-page");
  await page.getByRole("button", { name: "All instructions…" }).click();
  await expect(page.getByText("Not told: they are switched off")).toBeVisible();

  // An agent drafts one: the words are ready, nothing is sent.
  await page.getByRole("button", { name: "New instruction" }).click();
  await page.getByRole("menuitem", { name: /Write it from this project/ }).click();
  await expect(page.locator(".agent-field")).toHaveValue(/instruction_write/);
});

test("those of the IDE are read before they are switched on, and can become one's own", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const ide = page.getByRole("region", { name: "From the IDE" });
  await ide.getByRole("button", { name: "Java and Kotlin here" }).click();
  const about = page.getByRole("region", { name: "About Java and Kotlin here" });
  await expect(about).toContainText("Kotlin 2.1.0");
  await shot(page, "rules-ready");
  await ide.getByRole("switch", { name: "Java and Kotlin here" }).click();
  await expect.poll(() => daemon.settings["ai.ready.instructions"]).toEqual({ java: { on: true } });
  await about.getByRole("button", { name: "Write my own from it" }).click();
  await expect(page.getByLabel("Words of the instruction")).toHaveValue(/Java 21/);
});
