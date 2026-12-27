import { expect, type Page, test } from "@playwright/test";

/** Code an agent suggests ahead of the cursor, taken by its keys (ADR-0111). */
type P = Record<string, unknown>;
const JAVA = "class Sum {\n    int sum(int a, int b) {";
const KOTLIN = "fun sum(a: Int, b: Int): Int {";

async function openWith(page: Page, path: string, text: string, prefs: P, answers: P[]) {
  const asked: P[] = [];
  const told: P[] = [];
  let stops = 0;
  await page.addInitScript(() => localStorage.setItem("agents.used", "1"));
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  const acme = { id: "acme", vendor: "claude", vendor_title: "Acme", name: "Acme" };
  const more = { only_in: [], options: {}, allowed: true, program: "/bin/agent" };
  const doc = { id: 1, version: 1, tokens: [], issues: [], outline: [], folding: [] };
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage(async (raw) => {
      const m = JSON.parse(String(raw));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as P;
      const send = (r: P) => ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...r }));
      const done = (result: unknown) => send({ result });
      if (/^(session|events)\./.test(command)) return done({});
      if (command === "ai.accounts")
        return done({ accounts: [{ ...acme, ...more }], default: "acme" });
      if (command === "fs.read" || command === "file.read")
        return done({ text, encoding: "UTF-8", bom: false, binary: false, version: "1", stamp: "1" });
      if (command === "doc.edit") return done({ version: 2 });
      if (command === "doc.open")
        return done({ ...doc, language: "text", root: p.root, path: p.path, text });
      if (command === "ai.suggest.state")
        return done({
          here: { agent: "acme", itself: prefs.when === "pause", may: !prefs.locked },
          paces: {},
        });
      if (command === "ai.suggest") {
        asked.push(p);
        const a = answers.shift() ?? { text: null, why: "nothing" };
        await new Promise((r) => setTimeout(r, Number(a.after ?? 0)));
        return done({ by: "acme", model: "Small", ...a });
      }
      if (command === "ai.suggest.stop") {
        stops++;
        return done({ stopped: true });
      }
      if (command === "ai.suggest.taken") {
        told.push(p);
        return done({ ok: true });
      }
      send({ error: { code: -32000, message: "not in this test" } });
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(
    async ([file, set]) => {
      const { setSuggestSet } = await import("/src/core/agentPrefs.ts" as string);
      setSuggestSet({ agent: "", when: "", ...(set as object) });
      const { openFolder, openView } = await import("/src/core/layout.ts" as string);
      openFolder("/pretend/shop");
      openView("editor", { props: { root: "/pretend/shop", path: file } });
    },
    [path, prefs] as const,
  );
  const code = page.locator(".cm-host .cm-content");
  await code.click({ timeout: 8000 });
  await page.keyboard.press("ControlOrMeta+End");
  await page.evaluate(() => {
    const el = document.querySelector<HTMLElement>(".cm-host .cm-content");
    const sel = getSelection();
    if (el) sel?.selectAllChildren(el);
    sel?.collapseToEnd();
  });
  const lines = async () => (await code.locator(".cm-line").allTextContents()).join("\n");
  return { asked, told, code, lines, stops: () => stops, grey: page.locator(".cm-ghost") };
}
const word = process.platform === "darwin" ? "Alt+ArrowRight" : "Control+ArrowRight";
const line = process.platform === "darwin" ? "Meta+ArrowRight" : "End";

for (const [path, text, said] of [
  ["Sum.java", JAVA, "\n        int sum = a + b;\n        return sum;"],
  ["Sum.kt", KOTLIN, "\n    val sum = a + b\n    return sum"],
] as const)
  test(`code is asked for by a key and taken in pieces: ${path}`, async ({ page }) => {
    const t = await openWith(page, path, text, {}, [{ text: said }]);
    await page.keyboard.press("Alt+Backslash");
    await expect(t.grey).toHaveText(said.slice(1));
    expect(t.asked[0]).toMatchObject({ agent: "acme", path, text, invoked: true });
    // Nothing is in the file before it is taken.
    expect(await t.code.locator(".cm-line").count()).toBe(text.split("\n").length);
    await page.keyboard.press(word);
    await page.keyboard.press(word);
    await page.keyboard.type(" =");
    await page.keyboard.press(line);
    const [, first = "", last = ""] = said.split("\n");
    await expect(t.grey).toHaveText(last);
    await page.keyboard.press("Tab");
    await expect(t.grey).toHaveCount(0);
    await expect.poll(t.lines).toContain(`${first}\n${last}`);
    // Told once, and without the code.
    await expect.poll(() => t.told.length).toBe(1);
    expect(t.told[0]).toMatchObject({ agent: "acme", path, lines: 3 });
    expect(JSON.stringify(t.told)).not.toContain("sum =");
    // Without a suggestion the keys mean what they always do.
    const before = await t.lines();
    await page.keyboard.press("Tab");
    await expect.poll(t.lines).not.toBe(before);
  });

test("another one, the one before, and away with it", async ({ page }) => {
  const t = await openWith(page, "Sum.java", JAVA, {}, [{ text: "return a;" }, { text: "return b;" }]);
  await page.keyboard.press("Alt+Backslash");
  await expect(t.grey).toHaveText("return a;");
  await page.keyboard.press("Alt+BracketRight");
  await expect(t.grey).toHaveText("return b;");
  expect(t.asked[1]?.not).toEqual(["return a;"]);
  await page.keyboard.press("Alt+BracketLeft");
  await expect(t.grey).toHaveText("return a;");
  expect(t.asked.length).toBe(2);
  await page.keyboard.press("Escape");
  await expect(t.grey).toHaveCount(0);
  expect(t.told).toEqual([]);
});

test("it comes by itself only where that is wished, after a pause", async ({ page }) => {
  const slow = { text: "late", after: 1500 };
  const t = await openWith(page, "Sum.kt", KOTLIN, { when: "pause" }, [slow, { text: "a + b" }]);
  await page.keyboard.type(" return ", { delay: 40 });
  await expect.poll(() => t.asked.length).toBe(1);
  expect(t.asked[0]?.invoked).toBe(false);
  // The cursor goes elsewhere: nobody waits for it, and it is not shown.
  await page.keyboard.press("ArrowLeft");
  await expect.poll(t.stops).toBe(1);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.type(" ");
  await expect(t.grey).toHaveText("a + b");
  await page.keyboard.type("x");
  await expect(t.grey).toHaveCount(0);
});

test("nothing is asked by itself unless it is switched on", async ({ page }) => {
  const t = await openWith(page, "Sum.kt", KOTLIN, { when: "key" }, []);
  await page.keyboard.type(" return ");
  await page.waitForTimeout(900);
  expect(t.asked).toEqual([]);
  await page.keyboard.press("Alt+Backslash");
  await expect(page.getByText("Nothing to suggest here.")).toBeVisible();
});

test("the switch in the bottom bar turns it on for this file alone", async ({ page }) => {
  const t = await openWith(page, "Sum.java", JAVA, {}, [{ text: "a" }, { text: "b" }, { text: "c" }]);
  const lamp = page.locator(".st-suggest");
  await expect(lamp).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.type(" ");
  await page.waitForTimeout(700);
  expect(t.asked).toEqual([]);
  // On: at once where the cursor stands, then after each pause; Tab is all it takes.
  await lamp.click();
  await expect(lamp).toHaveAttribute("aria-pressed", "true");
  await expect(t.grey).toHaveText("a");
  expect(t.asked[0]).toMatchObject({ invoked: false, wished: true });
  await page.keyboard.press("Tab");
  await expect(t.grey).toHaveText("b");
  const file = (path: string) =>
    page.evaluate(async (p) => {
      const { openView } = await import("/src/core/layout.ts" as string);
      openView("editor", { props: { root: "/pretend/shop", path: p } });
    }, path);
  await file("Other.kt");
  await page.locator(".cm-host .cm-content").click();
  await expect(lamp).toHaveAttribute("aria-pressed", "false");
  await file("Sum.java");
  await page.locator(".cm-host .cm-content").click();
  await expect(lamp).toHaveAttribute("aria-pressed", "true");
  await lamp.click();
  await expect(lamp).toHaveAttribute("aria-pressed", "false");
  await expect(t.grey).toHaveCount(0);
});

test("the switch is not the person's where the organisation has decided", async ({ page }) => {
  await openWith(page, "Sum.kt", KOTLIN, { when: "pause", locked: true }, []);
  await expect(page.locator(".st-suggest")).toBeDisabled();
  await expect(page.locator(".st-suggest")).toHaveAttribute("aria-pressed", "true");
});
