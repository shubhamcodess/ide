import { type ChildProcess, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { expect, type Page, test } from "@playwright/test";

/*
 * The window by voice (northstar U7m, a trial): the real daemon, a real project in a
 * folder of its own, the real tree and editor. Only what is heard is pretended, word for
 * word, and the agent, so that nothing is sent anywhere. Needs `cargo build -p daemon`.
 */
const program = resolve(import.meta.dirname, "../../../target/debug/daemon");
test.use({
  launchOptions: {
    args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--autoplay-policy=no-user-gesture-required"],
  },
});
test.skip(!existsSync(program), "the daemon is not built");

type P = Record<string, unknown>;
const long = (first: string) => `${first}\n${Array.from({ length: 60 }, (_, i) => `  // ${i + 2}`).join("\n")}\n}\n`;
const PROJECTS = {
  java: {
    file: "OrderService.java", say: "order service",
    files: {
      "microservices/orders/src/main/java/shop/OrderService.java": long("public class OrderService {"),
      "microservices/orders/src/main/resources/application.yaml": "a: 1\n",
      "microservices/billing/src/main/resources/application.yaml": "b: 1\n",
      "docs/notes.md": "# Notes\n",
    },
  },
  kotlin: {
    file: "InvoiceService.kt", say: "invoice service",
    files: {
      "microservices/billing/src/main/kotlin/shop/InvoiceService.kt": long("class InvoiceService {"),
      "docs/notes.md": "# Notes\n",
    },
  },
};
let base = "";
let daemon: ChildProcess | undefined;
test.beforeAll(async () => {
  base = mkdtempSync(join(tmpdir(), "steer-"));
  for (const [name, p] of Object.entries(PROJECTS))
    for (const [f, text] of Object.entries(p.files)) {
      mkdirSync(dirname(join(base, name, f)), { recursive: true });
      writeFileSync(join(base, name, f), text);
    }
  daemon = spawn(program, ["--home", join(base, "home"), "--memory-secrets"], { stdio: "ignore" });
  await expect.poll(() => existsSync(join(base, "home/run/api.json")), { timeout: 20_000 }).toBe(true);
});
test.afterAll(async () => {
  const gone = new Promise((r) => daemon?.once("exit", r));
  daemon?.kill();
  await gone;
  rmSync(base, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
});

const t = Date.now();
const chat = (root: string) => ({
  chat: "c1", agent: "copilot", root, title: "Prices in cents", created: t - 60_000, used: t, parent: null,
  at: null, turns: 1, running: false, state: "done", ended: null, error: null, files: [], edits: 0, want: {},
  commands: [], line: [], queue: [], asks: [], options: [], terminals: [], rev: 9,
});

/** The window with a mouth: what is said comes word by word, and then it is quiet. */
async function open(page: Page, which: keyof typeof PROJECTS, ready = true) {
  const root = join(base, which);
  const ep = JSON.parse(readFileSync(join(base, "home/run/api.json"), "utf8")) as { url: string; token: string };
  const asked: [string, P][] = [];
  let toSay: string[] = [];
  let heard: string[] = [];
  let quiet = 0;
  const voice = (c: string, p: P): unknown => {
    if (c === "voice.open") return { id: 1 };
    if (c === "voice.hear") {
      if (p.fresh) heard = [];
      const next = toSay.splice(0, 3);
      if (next.length) {
        heard.push(...next);
        quiet = 0;
      } else quiet += (String(p.pcm).length * 0.75) / 32;
      return { text: heard.join(" "), quiet_ms: Math.round(quiet), lines: null, files: [] };
    }
    if (c !== "voice.state") return {};
    const one = { id: "fast", own: false, ready, trouble: ready ? null : "Its model is not on this computer yet." };
    const pack = { id: "fast", use: "listen", title: "Parakeet Unified", about: "", licence: "x", licence_url: "https://example.com", english: true, bytes: 477e6, missing: 480e6, here: ready, from: "huggingface.co" };
    return { on: true, can: true, listen: one, read: one, voices: [], getting: null, packs: [pack] };
  };
  await page.route("**/__daemon", (r) => r.fulfill({ json: { url: "ws://127.0.0.1:9/bridge", token: ep.token } }));
  await page.routeWebSocket(/bridge/, (ws) => {
    // From here and not from the page: the daemon answers only pages it knows.
    const server = new WebSocket(ep.url);
    const ready = new Promise((r) => server.addEventListener("open", r));
    server.addEventListener("message", (e) => ws.send(String(e.data)));
    ws.onClose(() => server.close());
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const c = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as P;
      asked.push([c, p]);
      if (!/^(voice|ai)\./.test(c)) {
        await ready;
        return server.send(String(text));
      }
      if (c === "ai.chat.watch" && Number(p.rev) >= 9) await new Promise((r) => setTimeout(r, 3000));
      const known: P = {
        "ai.accounts": { accounts: [{ id: "copilot", name: "GitHub Copilot", vendor: "copilot", vendor_title: "GitHub Copilot", allowed: true, program: "/x", sign_in: true, only_in: [], own_sign_in: false }], default: "copilot" },
        "ai.chat.watch": { rev: 9, chats: [chat(root)], items: { c1: [{ n: 1, at: t, until: null, rev: 1, kind: "said", who: "agent", text: "Ready." }] }, gone: [], all: true },
        "ai.swarm.list": { teams: [] }, "ai.logs": { logs: {} }, "ai.skills.list": { skills: [], lent: true }, "ai.chat.changes": { files: [] },
      };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: c.startsWith("voice.") ? voice(c, p) : (known[c] ?? {}) }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async (r) => (await import("/src/core/layout.ts" as string)).openFolder(r), root);
  await page.evaluate(async (r) => (await import("/src/core/rpc.ts" as string)).call("index.add", { path: r }), root);
  await expect
    .poll(() => page.evaluate(async (r) => (await (await import("/src/core/rpc.ts" as string)).call("search.files", { query: "", roots: [r], limit: 9 })).files.length, root))
    .toBe(Object.keys(PROJECTS[which].files).length);
  const say = async (words: string) => {
    // One breath after the other has been dealt with.
    await expect.poll(() => toSay.length === 0 && quiet > 700, { timeout: 8000 }).toBe(true);
    toSay = words.split(" ");
  };
  return { asked, say, root };
}
const bar = (page: Page) => page.getByRole("region", { name: "Steering by voice" });
const did = (page: Page) => bar(page).getByRole("status").first();
const steer = (page: Page) =>
  page.evaluate(async () => (await import("/src/core/commands.ts" as string)).runCommand("voice.steer"));
const line = (page: Page) =>
  page.evaluate(async () => (await import("/src/editor/state.ts" as string)).cursor()?.line);
const shot = (page: Page, name: string) =>
  process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined;

for (const which of ["java", "kotlin"] as const)
  test(`the goal of the plan, from the files panel to send, in ${which}`, async ({ page }) => {
    const { asked, say } = await open(page, which);
    const p = PROJECTS[which];
    // The session one had open last; from here on no hand touches a thing.
    await page.evaluate(async () => {
      const a = await import("/src/core/agents.ts" as string);
      a.openSession("c1");
      (await import("/src/core/agentPrefs.ts" as string)).showAgents(false);
    });
    await steer(page);
    await expect(bar(page)).toContainText("Steering");
    await say("Open the files panel.");
    await expect(page.getByRole("tree", { name: "Files" })).toBeVisible();
    await say("Scroll.");
    await expect(did(page)).toContainText(/Scrolled|Already/);
    await say("Go to the microservices folder.");
    await expect(page.getByRole("treeitem", { name: "microservices" })).toHaveAttribute("aria-selected", "true");
    await expect(page.getByRole("treeitem", { name: "microservices" })).toHaveAttribute("aria-expanded", "false");
    await say("Expand it.");
    await expect(page.getByRole("treeitem", { name: "microservices" })).toHaveAttribute("aria-expanded", "true");
    // Only this one: what lies below stays closed.
    await expect(page.getByRole("treeitem", { name: "billing" })).toHaveAttribute("aria-expanded", "false");
    await shot(page, `steer-${which}-tree`);
    await say(`Open ${p.say}.`);
    await expect(page.locator(".cm-content").first()).toContainText(p.file.replace(/\..*/, ""));
    await say("Go to line thirty.");
    await expect.poll(() => line(page)).toBe(30);
    await expect(did(page)).toContainText("Line 30");
    await shot(page, `steer-${which}-line`);
    await say("Open the agent panel.");
    await expect(page.getByText("Prices in cents").first()).toBeVisible();
    await say("Click the mic.");
    await expect(bar(page)).toContainText("Writing");
    await say("Please check the rounding and then open the files panel and send a report.");
    const box = page.getByLabel("Tell this session");
    // Orders inside a message are words of it.
    await expect(box).toHaveValue("Please check the rounding and then open the files panel and send a report.");
    await shot(page, `steer-${which}-writing`);
    await say("Stop.");
    await expect(bar(page)).toContainText("Steering");
    await expect(box).toHaveValue("Please check the rounding and then open the files panel and send a report.");
    expect(asked.some(([c]) => c === "ai.chat.send")).toBe(false);
    await say("Send.");
    await expect(did(page)).toContainText("Sent to the agent");
    await expect.poll(() => asked.filter(([c]) => c === "ai.chat.send").length).toBe(1);
    expect(JSON.stringify(asked.find(([c]) => c === "ai.chat.send"))).toContain("check the rounding");
    await say("Stop listening.");
    await expect(bar(page)).toBeHidden({ timeout: 8000 });
    expect(asked.filter(([c]) => c === "voice.open").length).toBe(1);
  });

test("two that fit are asked with numbers, and what was done is taken back", async ({ page }) => {
  const { asked, say } = await open(page, "java");
  await steer(page);
  await say("Open the files panel and expand the docs folder.");
  await expect(page.getByRole("treeitem", { name: "docs" })).toHaveAttribute("aria-expanded", "true");
  await say("Undo that.");
  await expect(page.getByRole("treeitem", { name: "docs" })).toHaveAttribute("aria-expanded", "false");
  await say("Open application yaml.");
  await expect(bar(page).getByRole("group", { name: /Which one/ }).getByRole("button")).toHaveCount(2);
  await shot(page, "steer-which");
  await say("Two.");
  await expect(page.locator(".cm-content").first()).toContainText(/[ab]: 1/);
  // Nothing was written: there is nothing to send. And nothing here deletes.
  await say("Send.");
  await expect(did(page)).toContainText("Nothing to send");
  await say("Delete this file.");
  await expect(did(page)).toContainText("Not understood: Delete this file");
  await shot(page, "steer-lost");
  expect(asked.some(([c]) => /delete|ai\.chat\.send/.test(c))).toBe(false);
  await page.keyboard.press("Escape");
  await expect(bar(page)).toBeHidden();
});

test("without the model the bar offers it, and nothing is fetched or heard", async ({ page }) => {
  const { asked } = await open(page, "java", false);
  await steer(page);
  await expect(bar(page)).toContainText("Not listening");
  await expect(bar(page)).toContainText("Parakeet Unified, 480 MB from huggingface.co");
  expect(asked.some(([c]) => /^voice\.(get|open|hear)$/.test(c))).toBe(false);
  await page.keyboard.press("Escape");
  await expect(bar(page)).toBeHidden();
});
