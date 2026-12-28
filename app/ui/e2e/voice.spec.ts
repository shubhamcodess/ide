import { readFileSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";

/*
 * Talking and reading aloud. The microphone is the browser's pretended one.
 * With VOICE_REAL (the home of a daemon that runs and has the models) and
 * VOICE_SAID (a recording), the words are really heard; VOICE_ROOT is the
 * project whose names it knows.
 */
const real = process.env.VOICE_REAL;
test.use({
  launchOptions: {
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      "--autoplay-policy=no-user-gesture-required",
      ...(process.env.VOICE_SAID ? [`--use-file-for-fake-audio-capture=${process.env.VOICE_SAID}%noloop`] : []),
    ],
  },
});

type P = Record<string, unknown>;
const t = Date.now();
const chat = {
  chat: "c1", agent: "copilot", root: "/pretend/shop", title: "Prices in cents", created: t - 60_000,
  used: t, parent: null, at: null, turns: 1, running: false, state: "done", ended: null, error: null,
  files: [], edits: 0, want: {}, commands: [], line: [], queue: [], asks: [], options: [], terminals: [], rev: 9,
};
const steps = [
  { n: 1, at: t - 60_000, until: null, rev: 1, kind: "said", who: "person", text: "Are the tests fine?" },
  { n: 2, at: t - 50_000, until: null, rev: 2, kind: "said", who: "agent", text: "The tests pass now." },
  { n: 3, at: t - 50_000, until: null, rev: 3, kind: "ended", reason: "end_turn", took: 2000 },
];
const pack = (id: string, use: string, title: string, more: P = {}) => ({
  id, use, title, about: "English.", licence: "Apache 2.0", licence_url: "https://example.com/licence",
  english: true, bytes: 477_000_000, missing: 480_000_000, here: false, from: "huggingface.co", ...more,
});
const second = () => {
  const b = Buffer.alloc(44 + 16_000);
  b.write("RIFF"); b.writeUInt32LE(36 + 16_000, 4); b.write("WAVEfmt ", 8); b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22); b.writeUInt32LE(16_000, 24); b.writeUInt32LE(32_000, 28);
  b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write("data", 36); b.writeUInt32LE(16_000, 40);
  return b.toString("base64");
};

async function open(page: Page, here = true) {
  const asked: [string, P][] = [];
  let there = here;
  let heard = 0;
  let wire: WebSocket | undefined;
  const waits = new Map<number, (r: unknown) => void>();
  if (real) {
    const ep = JSON.parse(readFileSync(`${real}/run/api.json`, "utf8")) as { url: string; token: string };
    wire = new WebSocket(ep.url);
    await new Promise((r) => wire?.addEventListener("open", r));
    wire.addEventListener("message", (e) => {
      const m = JSON.parse(String(e.data));
      waits.get(m.id)?.(m);
      waits.delete(m.id);
    });
    wire.send(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "session.authenticate", params: { token: ep.token } }));
  }
  const voice = (c: string, p: P): unknown => {
    if (c === "voice.get") there = true;
    if (c === "voice.open") return { id: 1 };
    if (c === "voice.pieces") return { pieces: ["The tests pass now.", "All of them."] };
    if (c === "voice.say") return { wav: second() };
    if (c === "voice.hear") {
      if (p.fresh) heard = 0;
      heard++;
      const words = ["Open", "Open the OrderService", "Open the OrderService and look at lines 3 to 5"];
      return {
        text: words[Math.min(heard, 3) - 1], quiet_ms: 0, lines: null,
        files: heard > 1 ? [{ path: "/pretend/shop/src/OrderService.java", said: "OrderService", lines: p.end ? [3, 5] : null }] : [],
      };
    }
    if (c !== "voice.state") return {};
    const one = (id: string) => ({ id, own: false, ready: there, trouble: there ? null : "Its model is not on this computer yet." });
    const m = there ? { missing: 0, here: true } : {};
    return {
      on: true, can: true, listen: one("fast"), read: one("voice"), voices: ["Easton", "Zoey"], getting: null,
      packs: [pack("fast", "listen", "Parakeet Unified", m), pack("many", "listen", "Nemotron 3.5", { english: false }), pack("voice", "read", "Phonon 31M", { ...m, bytes: 66_000_000 })],
    };
  };
  await page.route("**/__daemon", (r) => r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }));
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const c = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as P;
      asked.push([c, p]);
      if (c === "ai.chat.watch" && Number(p.rev) >= 9) await new Promise((r) => setTimeout(r, 3000));
      if (wire && c.startsWith("voice.")) {
        const id = m.id + 1000;
        if (p.roots && process.env.VOICE_ROOT) p.roots = [process.env.VOICE_ROOT];
        const r = (await new Promise((done) => {
          waits.set(id, done);
          wire?.send(JSON.stringify({ ...m, id }));
        })) as P;
        if (c === "voice.hear") console.log(`${Date.now() % 100_000} ${JSON.stringify((r.result as P)?.text ?? r.error)}`);
        return ws.send(JSON.stringify({ ...r, id: m.id }));
      }
      const known: P = {
        "settings.get": { effective: {}, locked: [] },
        "ai.accounts": { accounts: [{ id: "copilot", name: "GitHub Copilot", vendor: "copilot", vendor_title: "GitHub Copilot", allowed: true, program: "/x", sign_in: true, only_in: [], own_sign_in: false }], default: "copilot" },
        "ai.chat.watch": { rev: 9, chats: [chat], items: { c1: steps }, gone: [], all: true },
        "ai.swarm.list": { teams: [] },
        "ai.logs": { logs: {} },
        "ai.skills.list": { skills: [], lent: true },
        "repo.scan": { repos: [] },
        "ai.chat.changes": { files: [] },
      };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: c.startsWith("voice.") ? voice(c, p) : (known[c] ?? {}) }));
    });
  });
  await page.addInitScript(() => {
    const w = window as unknown as { tones: number[] };
    w.tones = [];
    const start = OscillatorNode.prototype.start;
    OscillatorNode.prototype.start = function (at) {
      w.tones.push(this.frequency.value);
      start.call(this, at);
    };
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/pretend/shop");
    (await import("/src/core/agents.ts" as string)).openAgents();
    (await import("/src/core/agentPrefs.ts" as string)).showWork(false);
  });
  await page.getByText("Prices in cents").first().click();
  return asked;
}
const shot = (page: Page, name: string) =>
  process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined;
const tones = (page: Page) => page.evaluate(() => (window as unknown as { tones: number[] }).tones.splice(0));
const names = (asked: [string, P][]) => asked.map(([c]) => c);

test("one talks, the words stand in the box, and the file goes along", async ({ page }) => {
  test.skip(!!real);
  const asked = await open(page);
  const box = page.getByLabel("Tell this session");
  await box.fill("Please");
  await page.getByRole("button", { name: "Talk instead of typing" }).click();
  await expect(box).toHaveValue(/^Please open the OrderService/);
  await expect(page.getByRole("button", { name: "End talking" })).toBeVisible();
  // One hears and sees that the microphone is open, and that the words are not settled.
  await expect(page.getByRole("img", { name: "The microphone is open" })).toBeVisible();
  await expect(box).toHaveCSS("font-style", "italic");
  expect(await tones(page)).toEqual([587, 880]);
  await shot(page, "voice-talking");
  await page.getByRole("button", { name: "End talking" }).click();
  await expect(page.getByRole("button", { name: "Talk instead of typing" })).toBeVisible();
  await expect(box).toHaveValue("Please open the OrderService and look at lines 3 to 5");
  await expect(box).toHaveCSS("font-style", "normal");
  await expect(page.getByRole("img", { name: "The microphone is open" })).toBeHidden();
  expect(await tones(page)).toEqual([880, 587]);
  await expect(page.locator(".say-piece", { hasText: "OrderService.java" })).toBeVisible();
  const hear = asked.filter(([c]) => c === "voice.hear");
  expect(hear.some(([, p]) => String(p.pcm).length > 4000)).toBe(true);
  expect(hear.at(-1)?.[1].end).toBe(true);

  // Changed by hand while one talks: it goes on after what is there.
  await page.getByRole("button", { name: "Talk instead of typing" }).click();
  await expect(page.getByRole("button", { name: "End talking" })).toBeVisible();
  await expect.poll(() => asked.filter(([c]) => c === "voice.hear").length).toBeGreaterThan(hear.length + 1);
  await box.fill("My own words.");
  await expect(box).toHaveValue(/^My own words\. Open/);
  expect(asked.some(([c, p]) => c === "voice.hear" && p.fresh)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Talk instead of typing" })).toBeVisible();
  await expect.poll(() => names(asked).at(-1) === "voice.shut" || names(asked).includes("voice.shut")).toBe(true);
  await expect(box).toHaveValue(/^My own words\. Open/);
});

test("a model is fetched only when one says so, and an answer is read aloud", async ({ page }) => {
  test.skip(!!real);
  const asked = await open(page, false);
  await page.getByRole("button", { name: "Talk instead of typing" }).click();
  const row = page.locator(".say-voice");
  await expect(row).toContainText("Parakeet Unified, 480 MB from huggingface.co");
  await shot(page, "voice-offer");
  expect(names(asked)).not.toContain("voice.get");
  expect(names(asked)).not.toContain("voice.open");
  await row.getByRole("button", { name: "Download" }).click();
  await expect(row).toContainText("Ready. Click the microphone and talk.");

  await page.getByRole("button", { name: "Read aloud" }).click();
  await expect(page.getByRole("button", { name: "Stop reading" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Read aloud" })).toBeVisible();
  expect(await tones(page)).toEqual([392, 523]);
  expect(asked.filter(([c]) => c === "voice.say").map(([, p]) => p.text)).toEqual(["The tests pass now.", "All of them."]);

  await page.evaluate(async () => (await import("/src/core/commands.ts" as string)).openSettings("Voice"));
  await expect(page.getByRole("region", { name: "Talking" })).toContainText("Nemotron 3.5");
  await expect(page.getByLabel("Path of a model of your own").first()).toBeVisible();
  await shot(page, "voice-settings");
});

test("for real: a recording is heard, and read aloud", async ({ page }) => {
  test.skip(!real);
  await open(page);
  const box = page.getByLabel("Tell this session");
  await page.getByRole("button", { name: "Talk instead of typing" }).click();
  console.log(`${Date.now() % 100_000} clicked`);
  await page.waitForTimeout(Number(process.env.VOICE_FOR ?? 9000));
  await page.getByRole("button", { name: "End talking" }).click();
  await expect(page.getByRole("button", { name: "Talk instead of typing" })).toBeVisible();
  console.log(await box.inputValue(), await page.locator(".say-piece").allInnerTexts());
  await shot(page, "voice-real");
  await page.getByRole("button", { name: "Read aloud" }).click();
  await expect(page.getByRole("button", { name: "Stop reading" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Read aloud" })).toBeVisible();
});
