import { expect, type Page, test } from "@playwright/test";

/** An agent that is made up: no program runs and nobody is signed in. */
type P = Record<string, unknown>;
const JAVA = ["class Prices {", "  int total(int a, int b) {", "    return a;", "  }", "}", ""];
const NOW = JAVA.with(2, "    return a + b;");
const DOT =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const account = (id: string, name: string, more: object = {}) => ({
  id,
  vendor: "claude",
  vendor_title: "Claude Code",
  name,
  own_sign_in: false,
  only_in: [],
  options: {},
  allowed: true,
  program: "/bin/agent",
  needs: "claude-agent-acp",
  tool: "/bin/claude",
  needs_tool: "claude",
  offer: null,
  sign_in: { run: "claude auth login", env: {} },
  running: false,
  ...more,
});

class Daemon {
  asked: [string, P][] = [];
  chats: P[] = [];
  steps: Record<string, P[]> = {};
  changed = true;
  used = 41;
  /** More files that changed. */
  also: P[] = [];
  terms: P[] = [];
  logs: Record<string, P[]> = {};
  /** An event, as the daemon tells one. */
  event: (topic: string, payload: P) => void = () => {};
  says = "It forgets **b**.";
  /** The company's account is all there is, and one's own waits for a sign-in. */
  only = false;
  inside = false;
  settings: Record<string, unknown> = {};
  teams: P[] = [];
  rev = 1;
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  chat(more: P) {
    const t = Date.now();
    const c = {
      chat: `c${this.chats.length + 1}`,
      agent: "claude",
      root: "/pretend/shop",
      title: "Repair the total",
      created: t - 60_000,
      used: t,
      parent: null,
      at: null,
      turns: 1,
      running: false,
      state: "done",
      ended: null,
      error: null,
      files: [],
      edits: 0,
      want: {},
      options: [],
      commands: [],
      usage: null,
      line: [["edit", t - 50_000, t - 40_000]],
      queue: [],
      asks: [],
      rev: ++this.rev,
      ...more,
    };
    this.chats.push(c);
    return c;
  }
  tell(chat: string, more: P) {
    const c = this.chats.find((x) => x.chat === chat);
    if (c) Object.assign(c, more, { rev: ++this.rev });
  }
  async answer(command: string, p: P): Promise<object> {
    this.asked.push([command, p]);
    switch (command) {
      case "ai.accounts":
        return {
          accounts: [
            account("claude", "Claude Code"),
            ...(this.only
              ? []
              : [account("claude-company", "Claude, company", { own_sign_in: true })]),
            ...Object.entries(
              ((this.settings.ai as P)?.agents ?? {}) as Record<string, { name: string }>,
            ).map(([id, a]) => account(id, a.name, { own_sign_in: true })),
          ],
          default: "claude",
        };
      case "ai.account.check":
        if (this.only && p.agent === "claude")
          return {
            signed_in: true,
            address: { host: "ai.company.example", from: "/home/me/.claude/settings.json" },
          };
        if (this.only && !this.inside) return { signed_in: false };
        return { signed_in: true, as: "someone@example.com", plan: "team" };
      case "ai.chat.watch": {
        for (let i = 0; i < 20 && Number(p.rev) >= this.rev; i++)
          await new Promise((r) => setTimeout(r, 50));
        const items: Record<string, P[]> = {};
        for (const [id, after] of Object.entries((p.after ?? {}) as Record<string, number>))
          items[id] = (this.steps[id] ?? []).filter((s) => Number(s.rev) > after);
        return { rev: this.rev, chats: this.chats, gone: [], items, whole: true };
      }
      case "ai.chat.start": {
        const c = this.chat({
          title: String(p.text ?? "").slice(0, 40),
          at: p.at ?? null,
          agent: p.agent ?? "claude",
          root: p.root,
          also: p.also ?? [],
          group: p.group ?? null,
        });
        this.steps[c.chat] = [
          {
            ...{ kind: "said", who: "person", n: 1, at: 1, until: 1, rev: ++this.rev },
            ...{ text: p.text, pieces: p.pieces, pictures: [] },
          },
          { kind: "said", who: "agent", n: 2, at: 2, until: 2, rev: ++this.rev, text: this.says },
          {
            ...{ kind: "ended", n: 3, at: 3, until: 3, rev: ++this.rev },
            ...{ reason: "end_turn", error: null },
          },
        ];
        return { chat: c.chat };
      }
      case "file.here":
        return (p.paths as string[]).map((x) =>
          x.endsWith("logo.png") ? { size: 70, dir: false, modified: Date.now() } : null,
        );
      case "file.picture":
        return { data: DOT };
      case "terminal.list":
        return { terminals: this.terms };
      case "terminal.stop":
      case "terminal.close":
        return {};
      case "terminal.open":
        return { id: 7 };
      case "terminal.run":
        return { id: 7, from: 12 };
      case "terminal.said":
        return { text: "$ ls\npom.xml", busy: false, ended: false };
      case "terminal.read":
        await new Promise((r) => setTimeout(r, 500));
        return { data: "", next: 0, dropped: false, running: true, exit_code: null };
      case "terminal.resize":
      case "ai.chat.send":
        return {};
      case "ai.logs":
        return { logs: this.logs };
      case "ai.logs.attach": {
        const chat = String(p.chat);
        const rest = (this.logs[chat] ?? []).filter(
          (l) => l.run !== p.run || l.terminal !== p.terminal,
        );
        const { chat: _, on, ...log } = p;
        this.logs = { ...this.logs, [chat]: on ? [...rest, { ...log, state: "running" }] : rest };
        return { logs: this.logs };
      }
      case "ai.options":
        return {
          options: [
            {
              ...{ id: "model", name: "Model", category: "model", type: "select" },
              currentValue: (p.want as P)?.model ?? "fast",
              options: [
                { value: "fast", name: "Fast" },
                { value: "deep", name: "Deep" },
              ],
            },
            {
              ...{ id: "effort", name: "Effort", category: "thought_level", type: "select" },
              currentValue: (p.want as P)?.effort ?? "normal",
              options: [
                { value: "normal", name: "Default" },
                { value: "high", name: "High" },
              ],
            },
          ],
          commands: [{ name: "review", description: "Reads what changed" }],
          fresh: true,
        };
      case "ai.chat.back":
        return { files: ["/pretend/shop/Prices.java"] };
      case "ai.chat.rewind": {
        const id = String(p.chat);
        const said = this.steps[id]?.find((s) => s.n === p.n);
        this.steps[id] = (this.steps[id] ?? []).filter((s) => Number(s.n) < Number(p.n));
        this.tell(id, {});
        return {
          said: { text: said?.text, pieces: said?.pieces ?? [], pictures: [] },
          files: [],
        };
      }
      case "ai.chat.branch": {
        const c = this.chat({ title: "A second way", parent: p.chat });
        this.steps[c.chat] = (this.steps[String(p.chat)] ?? []).map((s) => ({
          ...s,
          rev: ++this.rev,
        }));
        return { chat: c.chat };
      }
      case "ai.chat.group":
        for (const id of p.chats as string[]) this.tell(id, { group: p.group });
        return { group: p.group };
      case "ai.usage":
        return {
          ...{ agent: p.agent, at: Date.now(), says: true },
          pools: [
            {
              ...{ id: "plan", label: "Plan usage", note: null, url: "https://example.com/usage" },
              meters: [
                { id: "five", label: "5-hour limit", percent: this.used, resets: null },
                { id: "week", label: "Weekly limit", percent: 12, resets: null },
              ],
            },
          ],
        };
      case "ai.chat.answer":
        this.tell("c1", { asks: [], state: "done", running: false });
        return {};
      case "ai.chat.changes":
        return {
          files:
            this.changed && p.chat === "c1"
              ? [
                  ...this.also,
                  {
                    path: "Prices.java",
                    file: "/pretend/shop/Prices.java",
                    before: JAVA.join("\n"),
                    after: NOW.join("\n"),
                    unreadable: false,
                  },
                ]
              : [],
        };
      case "ai.swarm.list":
        return { teams: this.teams };
      case "ai.swarm.switch":
        this.tell(String(p.chat), { team: p.on });
        return { teams: this.teams };
      case "ai.swarm.change": {
        const parts = this.teams[0]?.parts as P[];
        if (p.reviewer) {
          const who = p.reviewer as P;
          const swarm = this.teams[0] as P;
          const old = swarm.review as P | null;
          swarm.review = who.agent
            ? { agent: who.agent, want: { ...(old?.want as P), ...(who.want as P) } }
            : null;
          return { teams: this.teams };
        }
        const at = parts.findIndex((x) => x.name === p.part);
        if (p.leave_out) parts.splice(at, 1);
        else {
          const { chat: _, part: __, want, ...rest } = p;
          const old = parts[at] as P;
          Object.assign(old, rest, want ? { want: { ...(old.want as P), ...(want as P) } } : {});
        }
        return { teams: this.teams };
      }
      case "ai.swarm.try":
        (this.teams[0] as P).trials = [
          {
            ...{ id: "1", root: "/pretend/shop", dir: "/pretend/together", branch: "agents/together-1" },
            ...{ base: "a", head: "b", parts: ["fee", "vat"], clash: [], state: "done", note: null },
            checks: [{ command: "./gradlew test", ok: false, said: "TaxTest: 2 is not 3" }],
            old: false,
          },
        ];
        return { teams: this.teams };
      case "ai.swarm.bring":
      case "ai.swarm.go_on":
      case "ai.swarm.stop":
      case "ai.swarm.drop": {
        const part = (this.teams[0]?.parts as P[]).find((x) => x.name === p.part);
        const to = { bring: "brought", go_on: "works", stop: "stopped", drop: "dropped" };
        if (part) part.state = to[command.slice(9) as keyof typeof to];
        this.event("ai.swarm.changed", { chat: "c1" });
        return command === "ai.swarm.bring" ? {} : { teams: this.teams };
      }
      case "ai.chat.keep":
      case "ai.chat.undo":
        if (p.path && this.also.length) {
          this.also = this.also.filter((f) => f.path !== p.path);
          this.tell(String(p.chat), {});
          return {};
        }
        this.changed = false;
        this.tell(String(p.chat), { files: [] });
        return {};
      case "settings.get":
        return { effective: this.settings, locked: [] };
      case "settings.set": {
        let at = this.settings;
        const keys = String(p.key).split(".");
        for (const k of keys.slice(0, -1)) at = (at[k] ??= {}) as Record<string, unknown>;
        at[keys.at(-1) as string] = p.value;
        return { ok: true };
      }
      case "fs.read":
        return { text: NOW.join("\n"), encoding: "UTF-8", bom: false, version: "1", stamp: "1" };
      case "file.read":
        return { text: NOW.join("\n"), binary: false, version: "1", size: 90 };
      case "doc.open":
        return {
          ...{ id: 1, version: 1, language: "java", tokens: [], issues: [], outline: [], folding: [] },
          ...{ root: p.root, path: p.path },
        };
      case "ai.skills.read":
        return { text: p.file === "SKILL.md" ? "---\nname: slides\n---\n# Slides\n\nHow to make them." : "print('made up')\n".repeat(60) };
      case "ai.skills.list": {
        const one = (name: string, about: string) => ({ name, about, from: "own", of: "", root: null, dir: `/s/${name}`, files: [], programs: [], problem: null, sum: name, stands: "on" });
        return { lent: true, skills: [one("release-notes", `Write release notes. ${"Use it for all that is told to others. ".repeat(20)}`), one("kafka-tests", "Tests of listeners in Java and Kotlin"), { ...one("git", "Everything with Git"), from: "ide" }, { ...one("telegraph", "Fewest words"), from: "ide", lasting: true }] };
      }
      default:
        throw new Error("not in this test");
    }
  }
}

async function openWith(page: Page, daemon: Daemon) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    daemon.event = (topic, payload) =>
      ws.send(
        JSON.stringify({ jsonrpc: "2.0", method: "event", params: { topic, payload, seq: 1 } }),
      );
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as P;
      const reply = /^(session|events)\./.test(command)
        ? { result: {} }
        : await daemon.answer(command, p).then(
            (result) => ({ result }),
            (e: Error) => ({ error: { code: -32000, message: e.message } }),
          );
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    openFolder("/pretend/shop");
    const { openAgents } = await import("/src/core/agents.ts" as string);
    openAgents();
  });
}

test("a session is begun, answered and looked at, with the code or without", async ({ page }) => {
  const daemon = new Daemon();
  daemon.chat({
    state: "asks",
    running: true,
    asks: [
      {
        kind: "asked",
        n: 3,
        at: 3,
        until: null,
        rev: 3,
        id: "q1",
        call: "t1",
        title: "mvn test",
        options: [
          { optionId: "yes", name: "Allow once", kind: "allow_once" },
          { optionId: "no", name: "Reject", kind: "reject_once" },
        ],
        answer: null,
        by: null,
      },
    ],
  });
  await openWith(page, daemon);
  const row = page.getByRole("option", { name: /Repair the total/ });
  await expect(row).toContainText("asks you");
  // The start shows it as well, with its question.
  await expect(page.getByRole("article", { name: "Repair the total" })).toContainText("mvn test");
  await row.click();
  await page.getByRole("button", { name: "Allow once" }).click();
  await expect(page.locator(".agent-state")).toContainText("done");
  expect(daemon.of("ai.chat.answer")[0]).toMatchObject({ option: "yes" });

  await page.evaluate(async () =>
    (await import("/src/core/agents.ts" as string)).newSession(),
  );
  await page.getByLabel("What a new session is to do").fill("Why is b forgotten?");
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await expect(page.getByText("It forgets b.")).toBeVisible();
  expect(daemon.of("ai.chat.start")[0]).toMatchObject({
    root: "/pretend/shop",
    text: "Why is b forgotten?",
  });

  // The code folds away and comes back; the agents do, and one of the two stays.
  const code = page.getByRole("button", { name: "Code and tools" });
  const agents = page.locator(".halves").getByRole("button", { name: "Agents" });
  const work = page.locator(".desk-main");
  const talk = page.locator(".agents-view");
  await code.click();
  await expect(work).toBeHidden();
  await page.getByRole("button", { name: "Terminal" }).first().waitFor();
  await page.locator(".dock").getByRole("button", { name: "Agent activity" }).click();
  await expect(work).toBeVisible();
  await expect(page.getByText("It forgets b.")).toBeVisible();
  await code.click();
  await agents.click();
  await expect(talk).toBeHidden();
  await expect(work).toBeVisible();
  await agents.click();
  await expect(page.getByText("It forgets b.")).toBeVisible();
  await page.getByRole("button", { name: "Hide the sessions" }).click();
  await expect(row).toBeHidden();
  await page.getByRole("button", { name: "Show the sessions" }).click();
  await expect(row).toBeVisible();
});

test("a session works in several projects, and says what is used", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await page.evaluate(async () => {
    const { setHere } = await import("/src/core/places.ts" as string);
    const at = (name: string) => ({ name, path: `/pretend/shop/${name}`, build: "Maven", git: true });
    setHere({
      ...{ kind: "organisation", path: "/pretend/shop", name: "shop", groups: [] },
      projects: [at("orders"), at("prices")],
    });
  });
  const add = page.locator(".say-tray").getByRole("button", { name: "Projects:" });
  await add.click();
  await page.getByText("orders", { exact: true }).first().click();
  await add.click();
  await page.getByText("prices", { exact: true }).first().click();
  await page.getByLabel("What a new session is to do").fill("Both of them");
  await page.keyboard.press("Enter");
  await expect
    .poll(() => daemon.of("ai.chat.start")[0])
    .toMatchObject({ root: "/pretend/shop/orders", also: ["/pretend/shop/prices"] });
  await expect(page.getByRole("button", { name: "Projects: orders, prices" })).toBeVisible();
  // In a session at rest the first one can go too.
  await expect(page.getByText("It forgets b.")).toBeVisible();
  await add.click();
  await page.getByRole("menuitemradio", { name: "orders" }).click();
  await expect
    .poll(() => daemon.of("ai.chat.folders").at(-1))
    .toEqual({ chat: "c1", root: "/pretend/shop/prices", also: [] });

  // Nothing to choose in it, and Escape closes it all the same.
  await page.evaluate(async () => {
    const { openContextMenu } = await import("/src/core/menu.ts" as string);
    openContextMenu(200, 200, [{ label: "Nothing here", disabled: true }]);
  });
  await expect(page.getByRole("menu")).toContainText("Nothing here");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toBeHidden();

  await page.locator(".plan-left").click();
  const plans = page.getByRole("dialog", { name: "What is used of your plans" });
  await expect(plans).toContainText("5-hour limit");
  await expect(plans).toContainText("41 %");
  await page.keyboard.press("Escape");
  await expect(plans).toBeHidden();
  await expect(page.locator(".plan-left")).toHaveAttribute("aria-label", /41 % of the 5-hour limit/);

  // Near its end it stands above the field, until one closes it.
  const near = page.locator(".say-near");
  await expect(near).toHaveCount(0);
  daemon.used = 84;
  const read = () =>
    page.evaluate(async () => {
      const u = await import("/src/core/agentUsage.ts" as string);
      await u.readUsage("claude", true);
    });
  await read();
  await expect(near).toContainText("5-hour limit at 84 %");
  await expect(near.getByRole("button", { name: "Plan usage" })).toHaveAttribute(
    "title",
    "Open https://example.com/usage",
  );
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/near.png` });
  await near.getByRole("button", { name: "Close" }).click();
  await expect(near).toBeHidden();
  daemon.used = 86;
  await read();
  await expect(near).toBeHidden();
  daemon.used = 97;
  await read();
  await expect(near).toContainText("97 %");

  // Each project of the session has its own instructions.
  await page.getByRole("button", { name: "Instructions", exact: true }).click();
  const rules = page.getByRole("region", { name: "Instructions" });
  await expect
    .poll(() => daemon.of("ai.instructions").at(-1))
    .toMatchObject({ repo: "/pretend/shop/orders", also: ["/pretend/shop/prices"] });
  await rules.getByRole("button", { name: "Back to the session" }).click();
  await expect(rules).toBeHidden();
  await expect(page.getByRole("button", { name: "Projects: orders, prices" })).toBeVisible();
});

test("a session begins with the model chosen, and what was said can be taken back", async ({
  page,
}) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await page.locator(".agent-talk").getByRole("button", { name: /Fast/ }).click();
  await page.getByText("Deep", { exact: true }).click();
  await page.evaluate(async () => {
    const { addPieces } = await import("/src/core/agents.ts" as string);
    const at = { kind: "lines", path: "/pretend/shop/Prices.java", from: 2, to: 4 };
    addPieces([{ title: "Prices.java 2–4", text: "return a;", at }]);
  });
  const chip = page.locator(".agent-talk .say-piece", { hasText: "Prices.java 2–4" });
  await expect(chip).toBeVisible();
  await page.getByLabel("What a new session is to do").fill("Why is b forgotten?");
  await page.keyboard.press("Enter");
  await expect(page.getByText("It forgets b.")).toBeVisible();
  expect(daemon.of("ai.chat.start")[0]).toMatchObject({
    options: { model: "deep" },
    pieces: [{ title: "Prices.java 2–4", at: { kind: "lines", from: 2, to: 4 } }],
  });
  // It goes along as a chip, not as a path in the words.
  const mine = page.locator(".mine");
  await expect(mine.locator(".say-piece")).toContainText("Prices.java 2–4");

  // A part of the answer goes into the box.
  await page.getByText("It forgets b.").click({ clickCount: 3 });
  await page.getByRole("button", { name: "Add to chat" }).click();
  await expect(page.locator(".agent-talk .say-piece", { hasText: "It forgets" })).toBeVisible();

  await page.getByRole("button", { name: /^Go on from here/ }).click();
  await expect(page.locator(".agent-head")).toContainText("A second way");

  // Back to before the words: asked first, as a file changed since.
  await mine.hover();
  await page.getByRole("button", { name: "Go back to before these words" }).click();
  await expect(page.locator(".picker, [role=dialog]").first()).toContainText("put the file back");
  await page.keyboard.press("Escape");
  await expect(mine).toHaveCount(1);
  expect(daemon.of("ai.chat.rewind")).toHaveLength(0);
  await mine.hover();
  await page.getByRole("button", { name: "Go back to before these words" }).click();
  await page.getByRole("option", { name: /leave the file as now/ }).click();
  await expect(mine).toHaveCount(0);
  expect(daemon.of("ai.chat.rewind")[0]).toMatchObject({ n: 1, files: false });
  await expect(page.locator(".agent-talk .agent-field")).toHaveValue("Why is b forgotten?");
});

test("sessions by agent, a tab for each account, and a computer kept awake", async ({ page }) => {
  const daemon = new Daemon();
  daemon.chat({ title: "One of the company", agent: "claude-company" });
  daemon.chat({ title: "One of mine" });
  await openWith(page, daemon);
  await page.getByRole("button", { name: "Which sessions, and how they are put together" }).click();
  await page.getByRole("menuitemradio", { name: /agent/i }).or(page.getByText("By agent")).first().click();
  const company = page.getByRole("group", { name: "Claude, company" });
  await expect(company).toContainText("One of the company");
  await company.locator(".sessions-group").click();
  await expect(page.getByRole("option", { name: /One of the company/ })).toBeHidden();
  await expect(page.getByRole("option", { name: /One of mine/ })).toBeVisible();

  await page.getByRole("button", { name: "Keep the computer awake while an agent works" }).click();
  await expect
    .poll(() => daemon.of("settings.set").find((p) => p.key === "ai.sessions.awake")?.value)
    .toBe(false);

  await page.locator(".plan-left").click();
  const plans = page.getByRole("dialog", { name: "What is used of your plans" });
  await plans.getByRole("tab", { name: /Claude, company/ }).click();
  await expect(plans.getByRole("region", { name: "Claude, company" })).toContainText("41 %");
  await expect(plans.getByRole("region")).toHaveCount(1);
});

test("a branch hangs on its session, both go into a group, and two stand side by side", async ({
  page,
}) => {
  const daemon = new Daemon();
  const first = daemon.chat({ title: "The first way" });
  daemon.steps[first.chat] = [
    {
      ...{ kind: "said", who: "person", n: 1, at: 1, until: 1, rev: ++daemon.rev },
      ...{ text: "Which way?", pieces: [], pictures: [] },
    },
    { kind: "said", who: "agent", n: 2, at: 2, until: 2, rev: ++daemon.rev, text: "This one." },
    { kind: "ended", n: 3, at: 3, until: 3, rev: ++daemon.rev, reason: "end_turn", error: null },
  ];
  daemon.chat({ title: "Something else" });
  await openWith(page, daemon);
  const row = (name: RegExp) => page.getByRole("option", { name });
  await row(/The first way/).click();
  await page.getByRole("button", { name: /Go on from here/ }).click();
  await expect(row(/A second way/)).toBeVisible();
  await page.getByRole("button", { name: "Fold the branches of The first way" }).click();
  await expect(row(/A second way/)).toBeHidden();
  await page.getByRole("button", { name: "Show the branches of The first way" }).click();

  await row(/The first way/).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Group" }).hover();
  await page.getByRole("menuitem", { name: "New group…" }).click();
  await page.keyboard.type("Payments");
  await page.keyboard.press("Enter");
  const group = page.getByRole("group", { name: "Payments" });
  await expect(group.getByRole("option")).toHaveCount(2);
  await expect(group).not.toContainText("Something else");

  await row(/Something else/).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Open beside" }).click();
  const second = page.getByRole("region", { name: "The second session" });
  await expect(second).toContainText("Something else");
  await expect(page.getByRole("region", { name: "The session", exact: true })).toContainText(
    "A second way",
  );
  // What is said in one goes to that one.
  await second.getByLabel("Tell this session").fill("And you?");
  await page.keyboard.press("Enter");
  await expect.poll(() => daemon.of("ai.chat.send")[0]?.text).toBe("And you?");
  expect(daemon.of("ai.chat.send")[0]?.chat).toBe(
    daemon.chats.find((c) => c.title === "Something else")?.chat,
  );
  await second.getByRole("button", { name: "Close this one" }).click();
  await expect(second).toHaveCount(0);

  // The plus of a group begins one inside it.
  await page.locator(".sessions-head", { hasText: "Payments" }).hover();
  await page.getByRole("button", { name: "New session in the group Payments" }).click();
  await expect(page.getByRole("button", { name: /In the group Payments/ })).toBeVisible();
  await page.waitForTimeout(200);
  await page.locator(".sessions-head", { hasText: "Payments" }).hover();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/group.png` });
  await page.locator(".agent-start textarea").fill("Refunds as well");
  await page.keyboard.press("Enter");
  await expect(group).toContainText("Refunds as well");
  expect(daemon.of("ai.chat.start")[0]?.group).toBe("Payments");

  await page.getByRole("button", { name: "Payments", exact: false }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: /Take the group apart/ }).click();
  await expect(group).toHaveCount(0);
  await expect(row(/A second way/)).toBeVisible();
});

test("files and pictures go along with a question", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const png =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
  await page.locator(".agent-talk input[type=file]").setInputFiles([
    { name: "screen.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") },
    { name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("b is forgotten") },
  ]);
  await expect(page.getByRole("img", { name: "screen.png" })).toBeVisible();
  await page.getByLabel("What a new session is to do").fill("See this");
  await page.keyboard.press("Enter");
  await expect
    .poll(() => daemon.of("ai.chat.start")[0])
    .toMatchObject({
      pieces: [{ title: "notes.txt", text: "b is forgotten" }],
      pictures: [{ name: "screen.png", mime: "image/png", data: png }],
    });
});

test("a long pasted text goes along as a piece", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const box = page.getByLabel("What a new session is to do");
  const paste = (text: string) =>
    box.evaluate((el, t) => {
      const data = new DataTransfer();
      data.setData("text/plain", t);
      el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    }, text);
  const log = Array.from({ length: 412 }, (_, i) => `line ${i} of the log`).join("\n");
  await box.fill("Why does it fail?");
  await paste(log);
  await paste(`second\n${log}`);
  await expect(box).toHaveValue("Why does it fail?");
  const chip = page.getByRole("button", { name: /^Pasted text 412 lines/ });
  await chip.click();
  await expect(page.getByRole("region", { name: "Pasted text" })).toContainText("line 411 of the log");
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/pasted.png` });
  await page.getByRole("button", { name: "Leave out Pasted text 2" }).click();
  await box.press("Enter");
  await expect
    .poll(() => daemon.of("ai.chat.start")[0])
    .toMatchObject({ text: "Why does it fail?", pieces: [{ title: "Pasted text", text: log }] });
});

test("a skill goes along with a message, picked or typed", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await page.getByRole("button", { name: "Skills", exact: true }).last().click();
  const pick = page.getByRole("dialog", { name: "Skills" });
  // The name is whole, however long the purpose beside it.
  const name = pick.getByRole("option", { name: /release-notes/ }).locator(".pl-label");
  expect(await name.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  const [w, words] = await name.evaluate((e) => {
    const r = document.createRange();
    r.selectNodeContents(e);
    return [e.getBoundingClientRect().width, r.getBoundingClientRect().width];
  });
  expect(w).toBeGreaterThanOrEqual((words ?? 0) - 0.001);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/skill-pick.png` });
  await pick.getByText("kafka-tests").click();
  const box = page.getByLabel("What a new session is to do");
  await expect(page.locator(".say-piece", { hasText: "kafka-tests" })).toBeVisible();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/skill-box.png` });
  // One that is made for it counts for the whole session, and is taken off with one click.
  const on = page.getByRole("button", { name: /^telegraph is on/ });
  const flip = async () => {
    await page.getByRole("button", { name: "Skills", exact: true }).last().click();
    await pick.getByRole("option", { name: /telegraph/ }).click();
  };
  await flip();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/skill-on.png` });
  await on.click();
  await expect(on).toHaveCount(0);
  await flip();
  await expect(on).toBeVisible();
  await box.fill("/release-notes since v2");
  await page.keyboard.press("Enter");
  await expect.poll(() => daemon.of("ai.chat.start").at(-1)).toMatchObject({
    text: "since v2",
    lasting: { telegraph: true },
    pieces: [
      { title: "kafka-tests", at: { kind: "skill" } },
      { title: "release-notes", at: { kind: "skill" } },
    ],
  });
});

test("a skill an agent wants to add is read in its question", async ({ page }) => {
  const daemon = new Daemon();
  daemon.chat({
    title: "Install a skill",
    state: "asks",
    running: true,
    asks: [
      {
        ...{ kind: "asked", n: 3, at: 3, until: null, rev: 3, id: "q1", call: "t1", ours: true, answer: null, by: null },
        title: "Add the skill slides from https://git.example/skills\n\nMakes slides",
        skill: { dir: "/cache/slides", files: ["notes.md", ...Array.from({ length: 40 }, (_, i) => `schemas/part-${i}.xsd`), "scripts/make.py"], programs: ["scripts/make.py"] },
        options: [
          { optionId: "everywhere", name: "For me, everywhere", kind: "allow_once" },
          { optionId: "here", name: "For me, only in shop", kind: "allow_once" },
          { optionId: "project", name: "Into the project, shared", kind: "allow_once" },
          { optionId: "reject_once", name: "Refuse", kind: "reject_once" },
        ],
      },
    ],
  });
  await openWith(page, daemon);
  await expect(page.locator(".live-card").getByRole("button", { name: "For me, everywhere" })).toHaveCount(0);
  await page.getByRole("button", { name: "See the skill" }).click();
  const ask = page.getByRole("group", { name: "The agent asks" });
  await expect(ask.getByRole("button", { name: "Into the project, shared" })).toBeVisible();
  await expect(ask.getByRole("heading", { name: "Slides" })).toBeVisible();
  await ask.getByRole("button", { name: "scripts/make.py" }).click();
  await expect(ask.locator("pre", { hasText: "made up" })).toBeVisible();
  const go = ask.getByRole("button", { name: "For me, only in shop" });
  await expect(go).toBeInViewport({ ratio: 1 });
  if (process.env.SHOTS) {
    await page.waitForTimeout(300);
    await page.screenshot({ path: `${process.env.SHOTS}/skill-ask.png` });
  }
});

test("a plan for Git is read step by step before the answer", async ({ page }) => {
  const daemon = new Daemon();
  const step = (title: string, command: string, more = {}) => ({
    ...{ title, shown: [command], command: "git.x", about: [], destructive: false, lasting: false, status: "pending" },
    ...more,
  });
  daemon.chat({
    title: "Bring it out",
    state: "asks",
    running: true,
    asks: [
      {
        ...{ kind: "asked", n: 3, at: 3, until: null, rev: 3, id: "q1", call: "t1", ours: true, answer: null, by: null },
        title: "In shop: Commit, then push",
        git: {
          ...{ summary: "Commit 2 files, rebase feature/price onto origin/main, then push", repository: "shop", branch: "feature/price" },
          steps: [
            step("Commit 2 files: Count prices in cents", "git commit -m 'Count prices in cents'", { about: ["src/Price.kt", "src/Order.java"] }),
            step("Rebase feature/price onto origin/main", "git rebase --autostash origin/main", { destructive: true }),
            step("Push feature/price", "git push --force-with-lease origin feature/price", { destructive: true, lasting: true }),
          ],
        },
        options: [
          { optionId: "allow_once", name: "Allow once", kind: "allow_once" },
          { optionId: "reject_once", name: "Refuse", kind: "reject_once" },
        ],
      },
    ],
  });
  await openWith(page, daemon);
  await page.getByRole("button", { name: "See the plan" }).click();
  const ask = page.getByRole("group", { name: "The agent asks" });
  await expect(ask).toContainText("has a plan for Git");
  await expect(ask.locator(".gitask-step")).toHaveCount(3);
  await expect(ask).toContainText("src/Price.kt");
  await expect(ask).toContainText("Cannot be undone");
  await expect(ask.getByRole("button", { name: "Allow once" })).toBeInViewport({ ratio: 1 });
  if (process.env.SHOTS) {
    await page.waitForTimeout(300);
    await page.screenshot({ path: `${process.env.SHOTS}/git-plan-ask.png` });
  }
});

test("Ask Git makes the session one is in ready for Git", async ({ page }) => {
  const daemon = new Daemon();
  const { chat } = daemon.chat({});
  await openWith(page, daemon);
  const ask = (root: string) =>
    page.evaluate(async (r) => {
      const { askGit } = await import("/src/core/skills.ts" as string);
      await askGit(r);
    }, root);
  const ready = page.locator(".git-ready");
  // Without a session it is a new one.
  await ask("/pretend/shop");
  await expect(page.getByLabel("What a new session is to do")).toBeFocused();
  await expect(ready).toContainText("Ready for Git");
  await ready.getByRole("button", { name: "Close" }).click();
  await expect(ready).toHaveCount(0);

  await page.evaluate(
    async (id) => (await import("/src/core/agents.ts" as string)).select(id),
    chat,
  );
  await ask("/pretend/elsewhere");
  const box = page.getByLabel("Tell this session");
  await expect(box).toBeFocused();
  await expect(page.locator(".say-piece", { hasText: "git" })).toBeVisible();
  await expect(page.locator(".say-piece", { hasText: "elsewhere" })).toBeVisible();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/ask-git.png` });
  await ready.getByRole("button", { name: "Commit my changes in sensible parts" }).click();
  await expect(box).toHaveValue("Commit my changes in sensible parts");
  await box.press("Enter");
  await expect(ready).toHaveCount(0);
});

test("a wide panel gives way to the agents and never leaves the window", async ({ page }) => {
  const daemon = new Daemon();
  daemon.chat({});
  await page.setViewportSize({ width: 1240, height: 800 });
  await openWith(page, daemon);
  await page.evaluate(async () => {
    const { openTool } = await import("/src/core/tools.ts" as string);
    const { resize, ws } = await import("/src/core/layout.ts" as string);
    const { openPage } = await import("/src/core/agents.ts" as string);
    openTool("changes");
    resize(ws().layout.id, 0, 1, { a: 260, b: 1200 }, 700);
    openPage("");
    openTool("changes");
    // With a file open: without one the panel stands beside the agents alone.
    const { openView } = await import("/src/core/layout.ts" as string);
    openView("editor", { props: { root: "/pretend/shop", path: "A.java" } });
  });
  const inside = async () => {
    const edge = (await page.locator(".dock.right").boundingBox())?.x ?? 0;
    for (const box of await page.locator(".desk-main .stack").all()) {
      const b = await box.boundingBox();
      if (b) expect(b.x + b.width).toBeLessThanOrEqual(edge + 1);
    }
  };
  await expect(page.locator(".agents-view")).toBeVisible();
  await expect(page.locator(".changes")).toBeVisible();
  await inside();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/wide-panel.png` });
  // Dragged far to the right it stops where the next one needs its room, and comes back at once.
  const grip = page.locator(".desk-main .gutter.dir-row").first();
  const at = await grip.boundingBox();
  if (!at) throw new Error("no edge to drag");
  await page.mouse.move(at.x, 300);
  await page.mouse.down();
  await page.mouse.move(at.x + 900, 300);
  await inside();
  await page.mouse.move(at.x - 60, 300);
  await page.mouse.up();
  await inside();
  const now = (await grip.boundingBox())?.x ?? 0;
  expect(Math.abs(now - (at.x - 60))).toBeLessThan(4);
  const talk = page.getByRole("separator", { name: "Width of the conversation" });
  const t = await talk.boundingBox();
  if (!t) throw new Error("no edge of the conversation");
  await page.mouse.move(t.x, 300);
  await page.mouse.down();
  await page.mouse.move(t.x + 600, 300);
  await page.mouse.up();
  await inside();
});

test("a tool stands beside the agents alone, and files are put away", async ({ page }) => {
  const daemon = new Daemon();
  daemon.chat({});
  await page.setViewportSize({ width: 1600, height: 900 });
  await openWith(page, daemon);
  const work = page.locator(".desk-main");
  const middle = page.locator('[data-stack="main"]');
  const width = async (l: typeof work) => (await l.boundingBox())?.width ?? 0;
  await page.evaluate(async () => {
    (await import("/src/core/agentPrefs.ts" as string)).showWork(true);
    (await import("/src/core/tools.ts" as string)).openTool("files");
  });
  // No file is open: no empty middle, the tool at its width and the rest for the conversation.
  await expect(page.locator('[data-stack="left"]')).toBeVisible();
  await expect(middle).toHaveCount(0);
  expect(await width(work)).toBeCloseTo(340, -1);
  const edge = page.getByRole("separator", { name: "Width of the panel" });
  const at = await edge.boundingBox();
  if (!at) throw new Error("no edge");
  await page.mouse.move(at.x + 1, 400);
  await page.mouse.down();
  await page.mouse.move(at.x - 199, 400, { steps: 5 });
  await page.mouse.up();
  expect(await width(work)).toBeCloseTo(540, -1);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/tool-alone.png` });
  // A file brings the middle; it is put away with its tab, and is back by the button.
  await page.evaluate(async () => {
    const { openView } = await import("/src/core/layout.ts" as string);
    openView("editor", { props: { root: "/pretend/shop", path: "A.java" } });
  });
  await expect(middle).toBeVisible();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/tool-and-file.png` });
  await page.getByRole("button", { name: "Hide the open files" }).click();
  await expect(middle).toHaveCount(0);
  expect(await width(work)).toBeCloseTo(540, -1);
  await page.getByRole("button", { name: "Show the open files" }).click();
  await expect(middle.getByRole("tab", { name: /A\.java/ })).toBeVisible();
  // The file alone, without the tool.
  await page.getByRole("button", { name: "Hide this panel" }).click();
  await expect(page.locator('[data-stack="left"]')).toHaveCount(0);
  await expect(middle).toBeVisible();
});

test("accounts and what is allowed are set in Settings", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  // The way there from the pane of the agents.
  await page.evaluate(async () =>
    (await import("/src/core/agents.ts" as string)).openPage(""),
  );
  await page.getByRole("button", { name: "Agent settings", exact: true }).click();
  const accounts = page.getByRole("region", { name: "Accounts" });
  await expect(accounts).toContainText("Claude, company");
  await expect(accounts).toContainText("Signed in as someone@example.com, team");

  await accounts.getByRole("button", { name: "Add an account" }).click();
  await accounts.getByRole("textbox", { name: "Name" }).fill("Claude, private");
  await accounts.getByRole("textbox", { name: "Only in" }).fill("/pretend/own\nacme");
  await accounts.getByRole("button", { name: "Add", exact: true }).click();
  await expect
    .poll(() => daemon.of("settings.set").find((p) => p.key === "ai.agents.claude_private")?.value)
    .toEqual({
      kind: "claude",
      name: "Claude, private",
      own_sign_in: true,
      only_in: ["/pretend/own", "acme"],
    });

  await page.getByRole("switch", { name: "Edit files" }).click();
  await expect
    .poll(() => daemon.of("settings.set").find((p) => p.key === "ai.allow")?.value)
    .toEqual(["edit"]);
  await expect(page.getByRole("switch", { name: "Edit files" })).toBeChecked();
});

test("one's own subscription goes beside the account of a company", async ({ page }) => {
  const daemon = new Daemon();
  daemon.only = true;
  await openWith(page, daemon);
  await page.evaluate(async () =>
    (await import("/src/core/commands.ts" as string)).openSettings("Agents"),
  );
  const accounts = page.getByRole("region", { name: "Accounts" });
  await expect(accounts).toContainText("ai.company.example");
  await accounts.getByRole("button", { name: "Use my own" }).click();
  await page.getByText("Another Claude Code account").click();
  await expect(accounts).toContainText("Waits for your sign-in");
  expect(daemon.of("settings.set").find((p) => p.key === "ai.agents.claude_personal")?.value).toEqual({
    kind: "claude",
    name: "Claude Code, personal",
    own_sign_in: true,
    only_in: [],
  });
  daemon.inside = true;
  await expect(accounts).toContainText("Signed in as someone@example.com, team");
  await expect(accounts).toContainText("ai.company.example");
  await expect
    .poll(() => daemon.of("settings.set").find((p) => p.key === "ai.agent")?.value)
    .toBe("claude_personal");

  // A changed name is saved, and the page says so.
  await accounts.getByRole("button", { name: "More for Claude Code, personal" }).click();
  await page.getByText("Change…").click();
  await accounts.getByRole("textbox", { name: "Name" }).fill("Claude, mine");
  await accounts.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Claude, mine is saved.")).toBeVisible();
  await expect(accounts.getByRole("button", { name: "Save", exact: true })).toHaveCount(0);
  await expect(accounts).toContainText("Claude, mine");
});

test("what agents did is listed at the bottom", async ({ page }) => {
  const daemon = new Daemon();
  const c = daemon.chat({});
  const did = (n: number, more: P) => ({
    ...{ kind: "did", n, at: n * 1000, until: n * 1000, rev: ++daemon.rev, call: `t${n}` },
    ...{ title: "x", status: "completed", files: [], out: [], input: null },
    ...more,
  });
  daemon.steps[c.chat] = [
    did(1, { tool: "edit", files: [{ path: "/pretend/shop/Prices.java" }] }),
    did(2, {
      ...{ tool: "execute", status: "failed", input: { command: "mvn test" } },
      out: [{ text: "Tests run: 1, Failures: 1" }],
    }),
  ];
  await openWith(page, daemon);
  await page.getByRole("button", { name: "Agent activity" }).first().click();
  const list = page.getByRole("listbox", { name: "What the agents did" });
  await expect(list.getByRole("option")).toHaveText([/Ran.*mvn test.*failed/, /Edited.*Prices/]);
  await list.getByRole("option", { name: /mvn test/ }).click();
  await expect(page.getByRole("complementary", { name: "Details" })).toContainText("Failures: 1");
  await page.getByRole("button", { name: /^Changes 1/ }).click();
  await expect(list.getByRole("option")).toHaveCount(1);
});

test("a picture an agent made is shown, and a command of its answer runs", async ({ page }) => {
  const daemon = new Daemon();
  daemon.says = "Saved as `/elsewhere/my art/logo.png`.\n\n```bash\nls\n```\n\n```java\nint a;\n```";
  await openWith(page, daemon);
  await page.getByLabel("What a new session is to do").fill("Draw it");
  await page.getByRole("button", { name: "Start", exact: true }).click();
  const made = page.getByRole("list", { name: "Files of this turn" });
  await expect(made.getByRole("img", { name: "logo.png" })).toBeVisible();
  await made.getByRole("button", { name: "Open logo.png" }).click();
  await expect(page.locator(".picture-file img")).toBeVisible();
  expect(daemon.of("file.picture")[0]).toEqual({ root: "/elsewhere/my art", path: "logo.png" });

  // Only the command has it, not the code.
  const run = page.locator(".md-run").getByRole("button", { name: "Run", exact: true });
  await expect(run).toHaveCount(1);
  expect(daemon.of("terminal.run")).toHaveLength(0);
  await run.click();
  await expect(page.getByText("Ended in")).toBeVisible();
  expect(daemon.of("terminal.run")[0]).toEqual({ id: 7, text: "ls" });
  expect(daemon.of("ai.logs.attach")[0]).toMatchObject({ terminal: 7, on: true });
  // Its output goes only on a click.
  expect(daemon.of("ai.chat.send")).toHaveLength(0);
  await page.getByRole("button", { name: "Give Claude Code the output" }).click();
  await expect(page.getByText("Claude Code has the output")).toBeVisible();
  expect(daemon.of("ai.chat.send")[0]).toMatchObject({
    pieces: [{ title: "Output of ls", text: "$ ls\npom.xml" }],
  });
});

test("a name in an answer opens the file it means, wherever it is", async ({ page }) => {
  const daemon = new Daemon();
  const c = daemon.chat({ running: false, state: "done" });
  const root = String(c.root);
  const text =
    "Called in `Prices.java:4-6`, `pages/Vets.js:2`, `pom.xml`, `Till.java:1` and `Gone.java:9`.";
  const files = ["vets/src/Prices.java", "web/old/Vets.js", "web/pages/Vets.js"];
  files.push("a/src/Till.java", "b/src/Till.java", "a/src/NoPrices.java");
  daemon.steps[c.chat] = [
    { kind: "said", who: "agent", n: 1, at: 1, until: 1, rev: ++daemon.rev, text },
  ];
  const plain = daemon.answer.bind(daemon);
  daemon.answer = async (command, p) => {
    if (command === "file.here")
      return (p.paths as string[]).map((x) =>
        x === `${root}/pom.xml` ? { size: 1, dir: false, modified: 1 } : null,
      );
    if (command === "search.files") return { files: files.map((path) => ({ root, path })) };
    return plain(command, p);
  };
  await openWith(page, daemon);
  await page.getByRole("option", { name: /Repair the total/ }).click();
  const link = (name: string) => page.getByRole("link", { name });
  const read = () =>
    daemon.asked
      .filter(([, p]) => /\.(java|js|xml)$/.test(String(p.path)))
      .map(([, p]) => String(p.path));
  const opens = async (name: string, path: string) => {
    await link(name).click();
    await expect.poll(() => read().some((r) => r.endsWith(path))).toBe(true);
  };
  await opens("Prices.java:4-6", "vets/src/Prices.java");
  await opens("Vets.js:2", "web/pages/Vets.js");
  await opens("pom.xml", "pom.xml");
  // Two of that name: the person says which.
  await link("Till.java:1").click();
  await page.getByRole("option", { name: "b/src/Till.java" }).click();
  await expect.poll(() => read().some((r) => r.endsWith("b/src/Till.java"))).toBe(true);
  // None: it is said, and no tab of a file that never was is opened.
  await link("Gone.java:9").click();
  await expect(page.getByText("Gone.java is not in this project.")).toBeVisible();
  expect(read().filter((r) => /Gone|old\/|NoPrices|a\/src/.test(r))).toEqual([]);
  expect(read()).not.toContain(`${root}/Prices.java`);
});

test("a place in an answer has a short name, comes into view and lights up", async ({ page }) => {
  const daemon = new Daemon();
  const c = daemon.chat({ running: false, state: "done" });
  const root = String(c.root);
  const path = "vets/src/main/java/shop/Prices.java";
  const text = `See \`${path}:61\`, \`${path}:150\` and \`${path}:180-183\`.`;
  daemon.steps[c.chat] = [
    { kind: "said", who: "agent", n: 1, at: 1, until: 1, rev: ++daemon.rev, text },
  ];
  const range = (a: number, b: number) => ({ start: { line: a, col: 0 }, end: { line: b, col: 1 } });
  const outline = [{ name: "total", kind: "method", range: range(59, 64), selection: range(60, 60) }];
  const plain = daemon.answer.bind(daemon);
  daemon.answer = async (command, p) => {
    const words = Array.from({ length: 200 }, (_, i) => `int line${i + 1} = 0;`).join("\n");
    if (command === "file.here")
      return (p.paths as string[]).map((x) =>
        x === `${root}/${path}` ? { size: 1, dir: false, modified: 1 } : null,
      );
    if (command === "file.read") return { text: words, binary: false, version: "1", size: 90 };
    if (command === "doc.open") return { ...(await plain(command, p)), outline };
    if (command === "doc.outline") return { outline };
    if (command === "doc.folding") return { folding: [] };
    return plain(command, p);
  };
  await openWith(page, daemon);
  await page.getByRole("option", { name: /Repair the total/ }).click();
  const link = page.getByRole("link", { name: "Prices.java:61" });
  await expect(link).toHaveText("Prices.java:61");
  await expect(link).toHaveAttribute("title", new RegExp(`${path}:61`));
  const lit = page.locator(".cm-line.cm-spot");
  const shows = async (name: string, from: number, to: number) => {
    await page.getByRole("link", { name }).click();
    const all = Array.from({ length: to - from + 1 }, (_, i) => `int line${from + i} = 0;`);
    await expect(lit).toHaveText(all);
    for (const l of [lit.first(), lit.last()]) await expect(l).toBeInViewport({ ratio: 1 });
  };
  // The head of a method means all of it, one line itself, and lines those.
  await shows("Prices.java:61", 60, 65);
  if (process.env.SHOTS) {
    await page.waitForTimeout(350);
    await page.screenshot({ path: `${process.env.SHOTS}/spot.png` });
  }
  await expect(lit).toHaveCount(0);
  await shows("Prices.java:150", 150, 150);
  await shows("Prices.java:180-183", 180, 183);
  await expect(lit).toHaveCount(0);
  // The same place lights up again.
  await shows("Prices.java:180-183", 180, 183);
});

test("the talk stays where it is while an agent works below a picture", async ({ page }) => {
  const daemon = new Daemon();
  const c = daemon.chat({ running: true, state: "works" });
  const said = (n: number, who: string, text: string) => ({
    ...{ kind: "said", who, n, at: n, until: n, rev: ++daemon.rev, text, pieces: [], pictures: [] },
  });
  const steps = [
    said(1, "person", "Draw it"),
    said(2, "agent", `${"A long answer.\n\n".repeat(60)}Saved as \`/elsewhere/logo.png\`.`),
    { kind: "ended", n: 3, at: 3, until: 3, rev: ++daemon.rev, reason: "end_turn", error: null },
    said(4, "person", "And now the rest"),
    said(5, "agent", "One moment.\n\n".repeat(60)),
  ];
  daemon.steps[c.chat] = steps;
  await openWith(page, daemon);
  await page.getByRole("option", { name: /Repair the total/ }).click();
  await expect(page.getByRole("img", { name: "logo.png" })).toBeAttached();
  await page.waitForTimeout(300);
  // Where it stands after each step, and whether the picture was ever taken away.
  await page.evaluate(() => {
    const w = window as unknown as { least: number; gone: number };
    w.least = Number.POSITIVE_INFINITY;
    w.gone = 0;
    const look = () => {
      const el = document.querySelector(".agent-steps");
      w.least = Math.min(w.least, el?.scrollTop ?? 0);
      if (!document.querySelector(".made-pic img")) w.gone++;
      requestAnimationFrame(look);
    };
    look();
  });
  const at = () => page.locator(".agent-steps").evaluate((el) => el.scrollTop);
  const work = async (from: number) => {
    for (let n = from; n < from + 6; n++) {
      const more = { tool: "read", title: "x", status: "completed", files: [], out: [], input: null };
      daemon.steps[c.chat] = [
        ...(daemon.steps[c.chat] ?? []),
        { kind: "did", n, at: n, until: n, rev: ++daemon.rev, call: `t${n}`, ...more },
      ];
      daemon.tell(String(c.chat), {});
      await page.waitForTimeout(120);
    }
  };
  // At the end it follows the end.
  await work(6);
  const left = () =>
    page
      .locator(".agent-steps")
      .evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
  expect(await left()).toBeLessThan(24);
  expect(await page.evaluate(() => (window as unknown as { least: number }).least)).toBeGreaterThan(400);
  // Further up it stays at the line one reads.
  await page.locator(".agent-steps").evaluate((el) => el.scrollTo({ top: 500 }));
  await page.waitForTimeout(100);
  await work(20);
  expect(Math.abs((await at()) - 500)).toBeLessThan(2);
  expect(await page.evaluate(() => (window as unknown as { gone: number }).gone)).toBe(0);
});

test("a mark for each message leads to it, where there is room", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  const daemon = new Daemon();
  const c = daemon.chat({ turns: 4 });
  const said = (n: number, who: string, text: string) => ({
    ...{ kind: "said", who, n, at: n, until: n, rev: ++daemon.rev, text, pieces: [], pictures: [] },
  });
  daemon.steps[c.chat] = [1, 2, 3, 4].flatMap((k) => [
    said(k * 10, "person", `Question ${k}`),
    // More steps than are drawn at first lie between the first and the last.
    ...Array.from({ length: 70 }, (_, i) => said(k * 1000 + i, "agent", `Answer ${k} ${i}`)),
  ]);
  (daemon.steps[c.chat] ?? []).forEach((s, i) => {
    s.n = i + 1;
  });
  await openWith(page, daemon);
  await page.getByRole("option", { name: /Repair the total/ }).click();
  const marks = page.getByRole("navigation", { name: "Your messages" });
  await page.getByText("Answer 4 69").waitFor();
  // Beside a file there is no room for them.
  await page.evaluate(async () => {
    const { openView } = await import("/src/core/layout.ts" as string);
    openView("editor", { props: { root: "/pretend/shop", path: "A.java" } });
  });
  await expect(marks).toBeHidden();
  await page.getByRole("button", { name: "Code and tools" }).click();
  await expect(marks.getByRole("button")).toHaveCount(4);
  await expect(marks.getByRole("button", { name: "Question 4" })).toHaveAttribute("aria-current", "true");
  await marks.getByRole("button", { name: "Question 2" }).hover();
  await expect(page.locator(".pass-card")).toHaveText("Question 2Answer 2 0");
  for (const k of [1, 3, 2]) {
    await marks.getByRole("button", { name: `Question ${k}` }).click();
    await expect(page.locator(".mine", { hasText: `Question ${k}` })).toBeInViewport();
    await expect(marks.getByRole("button", { name: `Question ${k}` })).toHaveAttribute("aria-current", "true");
  }
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(page.locator(".mine", { hasText: "Question 1" })).toBeInViewport();
});

test("the editor goes along with an agent until one does something there", async ({ page }) => {
  const daemon = new Daemon();
  const c = daemon.chat({ running: true, state: "works" });
  await openWith(page, daemon);
  await page.getByRole("option", { name: /Repair the total/ }).click();
  const follow = page.getByRole("button", { name: "Follow in the editor" });
  await expect(follow).toHaveAttribute("aria-pressed", "true");
  const field = page.locator(".agent-talk .agent-field");
  await field.focus();
  const at = (line: number, more: P = {}) =>
    daemon.tell(String(c.chat), {
      spot: {
        ...{ path: "/pretend/shop/Prices.java", line, text: null, tool: "read" },
        ...{ live: true, at: Date.now(), ...more },
      },
    });
  at(2);
  const name = page.locator(".cm-agent-name");
  await expect(name).toHaveText("Claude Code reads");
  await expect(page.locator(".cm-line.cm-agent-at")).toHaveCount(1);
  // What one types goes on where it was, and one's own cursor is not moved.
  await expect(field).toBeFocused();
  // A line that is not written yet is not made up.
  at(1, { text: "not there yet", tool: "edit" });
  await expect(name).toHaveCount(0);
  at(3);
  await expect(name).toBeVisible();
  await page.locator(".cm-content").click();
  await expect(follow).toHaveAttribute("aria-pressed", "false");
  await follow.click();
  await expect(follow).toHaveAttribute("aria-pressed", "true");
  daemon.tell(String(c.chat), { running: false, state: "done", spot: null });
  await expect(name).toHaveCount(0);
  await expect(follow).toHaveCount(0);
});

test("a command of an agent is seen as it runs, opened and stopped", async ({ page }) => {
  const daemon = new Daemon();
  daemon.terms = [{ id: 9, title: "npm test", cwd: "/pretend/shop", running: true, busy: true }];
  const c = daemon.chat({ running: true, state: "works" });
  const id = String(c.chat);
  const step = (status: string, out: P) => ({
    ...{ kind: "did", n: 1, at: 1, until: null, rev: ++daemon.rev, call: "t1", title: "npm test" },
    ...{ tool: "execute", status, files: [], input: { command: "npm test" } },
    out: [{ terminal: "cmd-9", term: 9, ...out }],
  });
  daemon.steps[id] = [step("in_progress", { text: "first\n" })];
  await openWith(page, daemon);
  await page.getByRole("option", { name: new RegExp(String(c.title)) }).first().click();
  const out = page.locator(".act-out");
  await expect(out).toHaveText("first");
  daemon.steps[id] = [step("in_progress", { text: "first\nsecond\n", less: true })];
  daemon.tell(id, {});
  await expect(out).toContainText("second");
  await expect(out).toContainText("Earlier output is left out.");
  await page.getByRole("button", { name: "Open terminal" }).click();
  const tab = page.getByRole("tab", { name: "npm test" });
  await expect(tab).toBeVisible();
  // Its tab closes, the command goes on.
  await tab.click({ button: "middle" });
  await expect(tab).toHaveCount(0);
  expect(daemon.of("terminal.close")).toHaveLength(0);
  await page.getByRole("button", { name: "Stop command" }).click();
  await expect.poll(() => daemon.of("terminal.stop")).toEqual([{ id: 9 }]);
  daemon.steps[id] = [
    step("failed", { text: "first\n", ended: true, stopped: true, by_person: true }),
  ];
  // Another one goes on after its step.
  daemon.tell(id, {
    ...{ running: false, state: "done" },
    terminals: [{ term: 12, title: "npm run dev" }],
  });
  await expect(page.getByRole("button", { name: "Stop command" })).toHaveCount(0);
  await page.locator(".act-row").click();
  await expect(page.getByText("You stopped it")).toBeVisible();
  await page.getByRole("button", { name: "Stop npm run dev" }).click();
  await expect.poll(() => daemon.of("terminal.stop")).toContainEqual({ id: 12 });
});

test("logs of what runs are attached to a session, shown and taken off", async ({ page }) => {
  const daemon = new Daemon();
  const c = daemon.chat({});
  daemon.logs = {
    c1: [{ run: "w/till", name: "till", state: "running", errors: 2, last_error: "no card" }],
  };
  await openWith(page, daemon);
  await page.evaluate(async () => {
    const { setRuns } = await import("/src/core/running.ts" as string);
    setRuns([{ run: "w/pay", name: "pay", status: "running", ports: { http: 8080 } }]);
  });
  // For a session that is not there yet it is picked, and goes with the first words.
  await page.getByRole("button", { name: "New session" }).first().click();
  await page.getByRole("button", { name: "Add a picture, a file or code" }).click();
  await page.getByRole("menuitem", { name: /Log of a running application/ }).click();
  await page.getByRole("option", { name: /pay/ }).click();
  await expect(page.getByRole("button", { name: "Show the log of pay" })).toBeVisible();
  expect(daemon.of("ai.logs.attach")).toHaveLength(0);
  await page.getByLabel("What a new session is to do").fill("Why is it slow");
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await expect.poll(() => daemon.of("ai.chat.start")[0]?.logs).toEqual([
    { run: "w/pay", name: "pay" },
  ]);

  // Attached by the agent, with what is new in it.
  await page.getByRole("option", { name: new RegExp(String(c.title)) }).first().click();
  const chip = page.getByRole("button", { name: "Show the log of till" });
  await expect(chip).toContainText("2 new errors");
  daemon.event("ai.logs.changed", { c1: [{ run: "w/till", name: "till", state: "exited" }] });
  await expect(chip).toHaveText("tillexited");
  daemon.event("run.started", { run: "w/till" });
  await page.getByRole("button", { name: "Take till off the session" }).click();
  await expect(chip).toHaveCount(0);
  expect(daemon.of("ai.logs.attach")[0]).toMatchObject({ chat: "c1", run: "w/till", on: false });
});

test("a terminal goes to the chat by its button or by dragging its tab", async ({ page }) => {
  const daemon = new Daemon();
  daemon.chat({});
  daemon.terms = [{ id: 9, title: "server", cwd: "/pretend/shop", running: true, busy: true }];
  await openWith(page, daemon);
  await page.evaluate(async () => {
    const { openSession } = await import("/src/core/agents.ts" as string);
    openSession("c1");
    const { nowUsed } = await import("/src/core/agentPrefs.ts" as string);
    nowUsed();
    const { openView } = await import("/src/core/layout.ts" as string);
    const props = { title: "server", cwd: "/pretend/shop", key: "k", term: "9" };
    openView("terminal", { props, where: "bottom" });
  });
  await page.getByRole("button", { name: "Attach to chat" }).click();
  const chip = page.getByRole("button", { name: "Show the terminal of server" });
  await expect(chip).toBeVisible();
  expect(daemon.of("ai.logs.attach")[0]).toMatchObject({ chat: "c1", terminal: 9, on: true });
  await page.getByRole("button", { name: "Attached to chat" }).click();
  await expect(chip).toHaveCount(0);

  await page.getByRole("tab", { name: "server" }).hover();
  await page.mouse.down();
  const to = await page.getByRole("region", { name: "The session", exact: true }).boundingBox();
  if (!to) throw new Error("no session");
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 5 });
  await expect(page.getByText("Attach server to this chat")).toBeVisible();
  await page.mouse.up();
  await expect(chip).toBeVisible();
  // It stays where it was.
  await expect(page.getByRole("tab", { name: "server" })).toBeVisible();
});

test("a new session is begun from the top, without the list", async ({ page }) => {
  const daemon = new Daemon();
  daemon.chat({ title: "Repair the prices" });
  await openWith(page, daemon);
  await page.evaluate(async () => {
    const { openSession } = await import("/src/core/agents.ts" as string);
    openSession("c1");
  });
  const one = page.getByRole("region", { name: "The session", exact: true });
  await expect(one.getByRole("heading", { name: "Repair the prices" })).toBeVisible();
  await page.getByRole("button", { name: "Hide the sessions" }).click();
  await one.getByRole("button", { name: "New session" }).click();
  await expect(one.getByRole("heading", { name: "Repair the prices" })).toHaveCount(0);
  await expect(page.getByText("What shall be done?")).toBeVisible();
});

test("the model and what belongs to it are chosen in one place, at any width", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const field = page.getByLabel("What a new session is to do");
  await field.click();
  const model = page.getByRole("button", { name: /^Model: / });
  await expect(model).toHaveAccessibleName("Model: Fast");
  await model.click();
  const sheet = page.getByRole("dialog", { name: "Model" });
  await sheet.getByRole("button", { name: "High", exact: true }).click();
  // It stays open for the next choice; a model closes it.
  await expect(model).toHaveAccessibleName("Model: Fast, High");
  await sheet.getByRole("radio", { name: "Fast" }).focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(sheet).toBeHidden();
  await expect(model).toHaveAccessibleName("Model: Deep, High");
  await expect(model).toBeFocused();

  // Nothing is pushed out of the box when the panel is narrow.
  for (const width of [420, 340, 280]) {
    await page.addStyleTag({ content: `.agent-talk { width: ${width}px !important; }` });
    for (const row of [".say-foot", ".say-tray"])
      await expect
        .poll(() => page.locator(row).evaluate((n) => n.scrollWidth - n.clientWidth))
        .toBeLessThanOrEqual(0);
    await expect(model).toBeVisible();
  }

  await field.fill("Round it up");
  await page.keyboard.press("Enter");
  await expect
    .poll(() => daemon.of("ai.chat.start")[0])
    .toMatchObject({ options: { model: "deep", effort: "high" } });
});

test("each changed file is kept or undone where it stands, and the settings are at hand", async ({
  page,
}) => {
  const daemon = new Daemon();
  daemon.changed = true;
  const of = (path: string, before: string | null, after: string | null) => ({
    ...{ path, file: `/pretend/shop/${path}`, unreadable: false },
    ...{ before, after },
  });
  daemon.also = [
    of("pay/src/main/kotlin/shop/Till.kt", null, "class Till\n"),
    of("pay/src/main/java/shop/Old.java", "class Old {}\n", null),
  ];
  daemon.chat({ chat: "c1", title: "Repair the total", files: ["Prices.java"] });
  await openWith(page, daemon);
  await page.evaluate(async () =>
    (await import("/src/core/agents.ts" as string)).openSession("c1"),
  );
  const card = page.getByRole("region", { name: "What it changed" });
  await expect(card).toContainText("3 files changed");
  await expect(card).toContainText("Till.ktnewpay/…/shop");
  await expect(card).toContainText("Old.javadeleted");
  // Seen without pointing at the row.
  await page.mouse.move(0, 0);
  const undo = card.getByRole("button", { name: "Undo Till.kt" });
  await expect(undo).toHaveCSS("opacity", "1");
  await undo.click();
  await expect.poll(() => daemon.of("ai.chat.undo")).toHaveLength(1);
  await expect(card).toContainText("2 files changed");
  await card.getByRole("button", { name: "Keep Old.java" }).click();

  // One that is left is the card itself, with words in place of signs.
  await expect(card).not.toContainText("files changed");
  await expect(card).toContainText("Prices.java");
  await card.getByRole("button", { name: "Keep", exact: true }).click();
  await expect(card).toBeHidden();
  expect(daemon.of("ai.chat.keep").at(-1)).toMatchObject({ path: "Prices.java" });

  await page.getByRole("button", { name: "More for this session" }).click();
  await expect(page.getByRole("menuitem", { name: "Agent settings" })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.locator(".agent-head").getByRole("button", { name: "Agent settings" }).click();
  await expect(page.getByRole("heading", { name: "Agents", exact: true }).first()).toBeVisible();
});

test("a session leads a swarm: the plan is agreed to, and its parts are brought in", async ({
  page,
}) => {
  const daemon = new Daemon();
  daemon.changed = false;
  const part = (name: string, title: string, more: P = {}) => ({
    ...{ name, title, brief: `Change ${name}.`, root: "/pretend/shop", after: [], agent: "claude" },
    ...{ state: "planned", chat: null, dir: null, branch: null, note: null },
    ...more,
  });
  daemon.teams = [
    {
      chat: "c1",
      goal: "Tax and fees",
      review: { agent: "claude", want: { model: "deep" } },
      parts: [
        part("fee", "Count fees in Java", {
          ...{ size: "small", want: { model: "fast" }, check: "./mvnw -q test" },
        }),
        part("vat", "Count tax in Kotlin", { after: ["fee"] }),
        part("docs", "Write it down"),
      ],
    },
  ];
  daemon.chat({
    title: "Tax and fees",
    state: "asks",
    running: true,
    team: true,
    asks: [
      {
        ...{ kind: "asked", n: 3, at: 3, until: null, rev: 3, id: "q1", call: "t1" },
        ...{ title: "Let 3 agents work on this?", ours: true, plan: true, answer: null, by: null },
        options: [
          { optionId: "allow_once", name: "Start", kind: "allow_once" },
          { optionId: "reject_once", name: "Not like this", kind: "reject_once" },
        ],
      },
    ],
  });
  await openWith(page, daemon);
  // Where all sessions are seen it is not agreed to unread.
  await expect(page.locator(".live-card").getByRole("button", { name: "Start" })).toHaveCount(0);
  await page.getByRole("button", { name: "See the plan" }).click();

  const plan = page.getByRole("group", { name: "The agent asks" });
  await expect(plan.getByText("Let 3 agents work on this?")).toBeVisible();
  await expect(plan.getByText("After Count fees in Java")).toBeVisible();
  await plan.getByText("Count fees in Java", { exact: true }).click();
  const told = plan.getByRole("textbox", { name: "What the agent of Count fees in Java is told" });
  await expect(told).toHaveValue("Change fee.");
  await told.fill("Change the fee, and test it.");
  const check = plan.getByRole("textbox", { name: "Command that checks Count fees in Java" });
  await check.fill("./mvnw -q -pl fees test");
  await check.blur();
  await expect(plan.getByText("Checked with ./mvnw -q -pl fees test")).toBeVisible();
  await plan.getByText("Count fees in Java", { exact: true }).click();
  // Small work goes to a small model; the person has the last word.
  const row = plan.getByRole("listitem").filter({ hasText: "Count fees in Java" }).first();
  await row.getByRole("button", { name: "Model: Fast" }).click();
  await page.getByRole("radio", { name: "Deep" }).click();
  await expect(row.getByRole("button", { name: "Model: Deep" })).toBeVisible();
  const review = plan.locator(".swarm-review");
  await expect(review.getByRole("button", { name: "Model: Deep" })).toBeVisible();
  await review.getByRole("button", { name: "Who reviews the parts" }).click();
  await page.getByRole("menuitemradio", { name: "Nobody" }).click();
  await expect(review.getByRole("button", { name: /^Model/ })).toHaveCount(0);
  await expect
    .poll(() => daemon.of("ai.swarm.change"))
    .toEqual([
      { chat: "c1", part: "fee", brief: "Change the fee, and test it." },
      { chat: "c1", part: "fee", check: "./mvnw -q -pl fees test" },
      { chat: "c1", part: "fee", want: { model: "deep" } },
      { chat: "c1", reviewer: { agent: "", want: {} } },
    ]);
  await plan.getByRole("button", { name: "Who does Count tax in Kotlin" }).click();
  await page.getByRole("menuitemradio", { name: /Claude, company/ }).click();
  await expect
    .poll(() => daemon.of("ai.swarm.change").at(-1))
    .toEqual({ chat: "c1", part: "vat", agent: "claude-company" });
  await plan.getByRole("button", { name: "Leave out Write it down" }).click();
  await expect(plan.getByText("Write it down")).toHaveCount(0);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/swarm-plan.png` });
  await plan.getByRole("button", { name: "Start" }).click();
  await expect(plan).toHaveCount(0);

  daemon.chat({ title: "Count tax", parent: "c1", state: "works", running: true });
  daemon.teams = [
    {
      chat: "c1",
      goal: "Tax and fees",
      parts: [
        part("fee", "Count fees in Java", { state: "done", chat: "c9", branch: "agents/fee-1" }),
        part("vat", "Count tax in Kotlin", { state: "works", chat: "c2", branch: "agents/vat-1" }),
        part("docs", "Write it down", { state: "failed", chat: "c8", note: "Out of luck" }),
      ],
    },
  ];
  daemon.event("ai.swarm.changed", { chat: "c1" });
  const team = page.getByRole("region", { name: "The swarm" });
  await expect(team.getByText("1 at work, 1 failed, 1 ready to bring in")).toBeVisible();
  await expect(team.getByText("Out of luck")).toBeVisible();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/swarm.png` });
  await team.getByRole("button", { name: "Go on" }).click();
  await expect.poll(() => daemon.of("ai.swarm.go_on")).toEqual([{ chat: "c1", part: "docs" }]);
  await team.getByRole("button", { name: "Bring in", exact: true }).click();
  await expect.poll(() => daemon.of("ai.swarm.bring")).toEqual([
    { chat: "c1", part: "fee", uncommitted: false },
  ]);
  await expect(team.getByText("brought in", { exact: true })).toBeVisible();

  // Checked and reviewed by others, as one sees; what is ready goes in at once.
  const good = { ok: true, said: "" };
  daemon.teams = [
    {
      chat: "c1",
      goal: "Tax and fees",
      parts: [
        part("vat", "Count tax in Kotlin", {
          ...{ state: "done", chat: "c2", branch: "agents/vat-1", after: ["fee"] },
          ...{ checked: good, reviewed: good },
        }),
        part("fee", "Count fees in Java", { state: "done", chat: "c9", branch: "agents/fee-1" }),
        part("docs", "Write it down", {
          ...{ state: "done", chat: "c8", branch: "agents/docs-1", reviewer: "c7" },
          ...{ reviewed: { ok: false, said: "No" }, checked: { ok: true, said: "3 tests ran" } },
          note: "The reviewer still wants changes",
        }),
        part("more", "More tests", {
          ...{ state: "stopped", stage: "checks", chat: "c6", check: "./gradlew test" },
        }),
        part("late", "A late part", {
          ...{ state: "waits", held: { percent: 93, label: "5-hour limit", resets: null } },
        }),
      ],
    },
  ];
  daemon.event("ai.swarm.changed", { chat: "c1" });
  await expect(team.getByText("Claude Code, checked and reviewed")).toBeVisible();
  await expect(team.getByText("to look at", { exact: true })).toBeVisible();
  await team.getByRole("button", { name: "More for Write it down" }).click();
  await page.getByRole("menuitem", { name: "Show the output of its check" }).click();
  await expect(team.getByText("3 tests ran")).toBeVisible();
  // One that waits for a new plan is begun by the person all the same.
  await expect(team.getByText("93 % of 5-hour limit used")).toBeVisible();
  await team.getByRole("button", { name: "Begin", exact: true }).click();
  await expect.poll(() => daemon.of("ai.swarm.go_on").at(-1)).toEqual({ chat: "c1", part: "late" });
  // All that is ready, tried together before it reaches one's files.
  await team.getByRole("button", { name: "Try together" }).click();
  await expect(team.getByText("do not go together")).toBeVisible();
  await expect(team.getByRole("button", { name: "Try together" })).toHaveCount(0);
  await team.getByRole("button", { name: "All parts together", exact: true }).click();
  await expect(team.getByText("TaxTest: 2 is not 3")).toBeVisible();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/swarm-done.png` });
  await team.getByRole("button", { name: "Have it mended" }).click();
  await expect.poll(() => daemon.of("ai.chat.send").at(-1)).toMatchObject({ chat: "c1" });
  expect(String(daemon.of("ai.chat.send").at(-1)?.text)).toContain("TaxTest: 2 is not 3");
  (daemon.teams[0]?.parts as P[]).pop();
  daemon.event("ai.swarm.changed", { chat: "c1" });
  await team.getByRole("button", { name: "Bring all in" }).click();
  await expect
    .poll(() =>
      daemon
        .of("ai.swarm.bring")
        .slice(1)
        .map((x) => x.part),
    )
    .toEqual(["fee", "vat"]);
  daemon.teams = [
    {
      chat: "c1",
      goal: "Tax and fees",
      parts: [part("vat", "Count tax in Kotlin", { state: "works", stage: "reviews", chat: "c2" })],
    },
  ];
  daemon.event("ai.swarm.changed", { chat: "c1" });
  await expect(team.getByText("in review", { exact: true })).toBeVisible();

  // What the app told the one that leads does not look like the person's words.
  daemon.steps.c1 = [
    {
      ...{ kind: "said", who: "person", n: 9, at: 9, until: 9, rev: ++daemon.rev },
      text: "This is the IDE, not the person. News of your swarm:\n- fee (Count fees in Java) is done\n\nRead each.",
    },
  ];
  daemon.tell("c1", {});
  await expect(page.getByText("Count fees in Java is done", { exact: true })).toBeVisible();
  await expect(page.getByText("Read each.")).toHaveCount(0);

  // To the one at work, and back to the one that leads.
  await team.getByRole("button", { name: "Open the session of Count tax in Kotlin" }).click();
  await expect(page.getByRole("heading", { name: "Count tax" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Swarm", exact: true })).toHaveCount(1);
  await page.getByRole("button", { name: "Swarm", exact: true }).click();
  await expect(team).toBeVisible();

  // The switch, for a session that is there already.
  await page.getByRole("button", { name: "Swarm", exact: true, pressed: true }).click();
  await expect.poll(() => daemon.of("ai.swarm.switch")).toEqual([{ chat: "c1", on: false }]);
});

test("each organisation has its own open session, and the list has those of all", async ({
  page,
}) => {
  const daemon = new Daemon();
  daemon.chat({ title: "Repair the total" });
  daemon.chat({ title: "Rates of tomorrow", root: "/pretend/bank/rates" });
  daemon.chat({ title: "May it write", root: "/pretend/bank/rates", state: "asks", running: true });
  const answer = daemon.answer.bind(daemon);
  daemon.answer = async (command, p) => {
    if (command === "lsp.build_state") {
      // The first organisation is slow to answer: it comes when one is in the other.
      if (String(p.path).startsWith("/pretend/shop")) await new Promise((r) => setTimeout(r, 900));
      return { root: String(p.path).slice(0, -2), tool: "maven" };
    }
    if (command === "git.file") return { repo: { root: p.root }, text: "" };
    if (command === "git.status")
      return { root: p.root, branch: `main-of-${String(p.root).split("/").pop()}`, upstream: null, ahead: 0, behind: 0, files: [], head: "a" };
    return answer(command, p);
  };
  await openWith(page, daemon);
  const list = page.getByRole("region", { name: "Sessions" });
  await list.getByRole("option", { name: /Repair the total/ }).click();
  await expect(page.locator(".agent-head h2")).toHaveText("Repair the total");
  const go = (root: string) =>
    page.evaluate(async (r) => {
      (await import("/src/core/layout.ts" as string)).openFolder(r);
    }, root);

  // Into the other: its branch, a new session, its own ones in front.
  await go("/pretend/bank");
  await expect(page.locator(".branch-pick")).toContainText("main-of-bank");
  await expect(page.locator(".agent-head h2")).toHaveCount(0);
  await expect(list.getByRole("option", { name: /Rates of tomorrow/ })).toBeVisible();
  await page.waitForTimeout(1000);
  await expect(page.locator(".branch-pick")).toContainText("main-of-bank");
  const box = page.getByLabel("What a new session is to do");
  await box.fill("Half a thought");

  // One of the first is there, folded, and goes on without leaving.
  await expect(list.getByText("Other organisations")).toBeVisible();
  await expect(list.getByRole("option", { name: /Repair the total/ })).toHaveCount(0);
  await list.getByRole("button", { name: /^shop/ }).click();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/orgs.png` });
  await list.getByRole("option", { name: /Repair the total/ }).click();
  await expect(page.locator(".agent-head h2")).toHaveText("Repair the total");
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/orgs-in.png` });
  await page.getByRole("button", { name: "Go to shop" }).click();
  await expect(page.locator(".branch-pick")).toContainText("main-of-shop");
  await expect(page.locator(".agent-head h2")).toHaveText("Repair the total");
  await expect(page.getByRole("button", { name: "Go to shop" })).toHaveCount(0);

  // Back: a new session, with the words begun there.
  await go("/pretend/bank");
  await expect(box).toHaveValue("Half a thought");

  // Only one of them.
  await list.getByRole("button", { name: /^Which sessions/ }).click();
  await page.getByText("Only shop").click();
  await expect(list.getByRole("option")).toHaveCount(1);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/orgs-only.png` });
  await list.getByRole("button", { name: "Show all" }).click();
  await expect(list.getByRole("option", { name: /Rates of tomorrow/ })).toBeVisible();
});
