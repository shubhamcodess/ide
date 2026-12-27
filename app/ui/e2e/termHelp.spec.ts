import { expect, type Page, test } from "@playwright/test";

const PROMPT = "shop % ";

/** A shell that writes back what is typed, and an agent with one answer. */
async function openWith(page: Page, answer: Record<string, unknown>) {
  const asked: Record<string, unknown>[] = [];
  const told: Record<string, unknown>[] = [];
  const ran: string[] = [];
  let out = PROMPT;
  let line = "";
  let wake = () => {};
  const say = (text: string) => {
    out += text;
    wake();
  };
  await page.addInitScript(() => localStorage.setItem("agents.used", "1"));
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? {};
      const done = (result: unknown) =>
        ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
      if (command === "terminal.open") return done({ id: 1 });
      if (command === "terminal.where")
        return done({ cwd: "/pretend/shop", waits: true, own_shell: true, shell: "zsh" });
      if (command === "terminal.names") return done({ names: ["ls", "git", "echo"] });
      if (command === "ai.accounts") {
        const acme = { id: "acme", vendor: "claude", vendor_title: "Acme", name: "Acme" };
        const more = { only_in: [], options: {}, allowed: true, program: "/bin/agent" };
        return done({ accounts: [{ ...acme, ...more }], default: "acme" });
      }
      if (command === "ai.terminal.ask") {
        asked.push(p);
        return done(answer);
      }
      if (command === "ai.terminal.ran") {
        told.push(p);
        return done({ known: true });
      }
      if (command === "terminal.write") {
        for (const c of String(p.data)) {
          if (c === "\r") {
            ran.push(line);
            line = "";
            say(`\r\n${PROMPT}`);
          } else if (c === "\u0015") {
            say("\b \b".repeat(line.length));
            line = "";
          } else if (c >= " " && c <= "~") {
            line += c;
            say(c);
          }
        }
        return done({});
      }
      if (command === "terminal.read") {
        if (out.length <= p.since)
          await new Promise<void>((r) => {
            wake = r;
          });
        return done({ data: out.slice(p.since), next: out.length, running: true });
      }
      if (/^(session|events)\./.test(command)) return done({});
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, error: { code: -1, message: "no" } }));
    });
  });
  await page.goto("/");
  await page.evaluate(async () => {
    const at = (p: string) => import(/* @vite-ignore */ p);
    (await at("/src/core/layout.ts")).openFolder("/pretend/shop");
    (await at("/src/editor/terminal.ts")).openTerminalAt("/pretend/shop");
  });
  return { asked, ran, told };
}

test("plain words become a command that only Enter runs", async ({ page }) => {
  const s = await openWith(page, { command: "rm -r out", about: "Deletes out.", by: "acme" });
  const bar = page.locator(".term-help");
  await expect(bar).toContainText("begin a line with /t");
  await page.locator(".xterm").click();

  // Before agent mode only the word asks.
  await page.keyboard.type("/t remove the output");
  await page.keyboard.press("Enter");
  await expect(bar).toContainText("Deletes files");
  await expect(page.locator(".xterm-rows")).toContainText("% rm -r out");
  expect(s.asked[0]?.say).toBe("remove the output");
  expect(s.ran).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(page.locator(".xterm-rows")).toContainText("% /t remove the output");
  await page.keyboard.press("Enter");
  await expect(bar).toContainText("Deletes files");
  await page.keyboard.press("Enter");
  await expect.poll(() => s.ran).toEqual(["rm -r out"]);

  // In agent mode a command runs as always, and words ask.
  await page.getByRole("button", { name: "Agent mode" }).click();
  await expect(bar).toContainText("Commands run as always");
  await page.keyboard.type("git status");
  await page.keyboard.press("Enter");
  await expect.poll(() => s.ran.length).toBe(2);
  expect(s.asked.length).toBe(2);
  await page.keyboard.type("remove what was built in here");
  await page.keyboard.press("Enter");
  await expect(bar).toContainText("Deletes files");
  expect(s.asked[2]?.say).toBe("remove what was built in here");
  expect(s.asked.every((a) => a.output === undefined)).toBe(true);
  expect(s.ran.length).toBe(2);
});

test("what an agent asks back is shown, and the output goes only on a press", async ({ page }) => {
  const s = await openWith(page, { says: "Which port do you mean?", by: "acme" });
  const bar = page.locator(".term-help");
  await bar.getByRole("button", { name: "Agent mode" }).click();
  await bar.getByRole("button", { name: "What went wrong?" }).click();
  await expect(bar).toContainText("Which port do you mean?");
  expect(s.asked[0]).toHaveProperty("output");
  expect(s.ran).toEqual([]);
});

test("what was run of an answer is told for the list of agents' work", async ({ page }) => {
  const { ran, told } = await openWith(page, { command: "ls -S", about: "Sizes.", ask: "a-1" });
  await expect(page.locator(".xterm-rows")).toContainText("shop %");
  await page.keyboard.type("/t largest files");
  await page.keyboard.press("Enter");
  await expect(page.locator(".xterm-rows")).toContainText("ls -S");
  await expect(page.locator(".term-help")).toContainText("Sizes.");
  await page.keyboard.type("r");
  await expect(page.locator(".xterm-rows")).toContainText("ls -Sr");
  await page.keyboard.press("Enter");
  await expect.poll(() => ran).toEqual(["ls -Sr"]);
  await expect.poll(() => told).toEqual([{ ask: "a-1", line: "ls -Sr" }]);
});

test("a terminal that is hidden and shown again helps as before", async ({ page }) => {
  const { asked, ran } = await openWith(page, { command: "ls -S", about: "Sizes." });
  const rows = page.locator(".xterm-rows");
  const fold = page.getByRole("button", { name: "Terminal", exact: true });
  await expect(rows).toContainText("shop %");
  await expect(page.locator(".term-help")).toContainText("Agent mode");
  await fold.click();
  await expect(rows).toHaveCount(0);
  await fold.click();
  await expect(rows).toContainText("shop %");
  await expect(rows).not.toContainText("Could not start");
  await expect(page.locator(".term-help")).toContainText("Agent mode");
  // Half a line, and later the offered command, are still known.
  await page.keyboard.type("/t largest");
  await expect(rows).toContainText("/t largest");
  await fold.click();
  await fold.click();
  await expect(page.locator(".term-help")).toContainText("Agent mode");
  await expect(rows).toContainText("/t largest");
  await page.keyboard.type(" files");
  await page.keyboard.press("Enter");
  await expect(rows).toContainText("ls -S");
  expect(asked).toMatchObject([{ say: "largest files" }]);
  await expect(page.locator(".term-help")).toContainText("Sizes.");
  await fold.click();
  await fold.click();
  await expect(page.locator(".term-help")).toContainText("Sizes.");
  await expect(rows).toContainText("ls -S");
  await page.keyboard.press("Enter");
  await expect.poll(() => ran).toEqual(["ls -S"]);

  // Agent mode stays on as well.
  await page.locator(".term-agent, .term-help button", { hasText: "Agent mode" }).first().click();
  await fold.click();
  await fold.click();
  await expect(page.locator(".term-help")).toBeVisible();
  await expect(rows).toContainText("ls -S");
  await page.keyboard.type("show me the largest files please");
  await page.keyboard.press("Enter");
  await expect.poll(() => asked.length).toBe(2);
});
