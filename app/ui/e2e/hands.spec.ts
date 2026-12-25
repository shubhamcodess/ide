import { expect, type Page, test } from "@playwright/test";

/** A file whose daemon is made up: what the hands do in it, and what is kept. */
const FILE = "one = 1\ntwo = one\nthree = one\n\nlast = 0\n";
const SNAP = {
  id: 1,
  version: 1,
  language: "text",
  tokens: [],
  issues: [],
  outline: [],
  folding: [],
  disk_version: "1",
};

async function open(page: Page, saved: unknown[][] = [], effective = {}) {
  await page.addInitScript(() => localStorage.setItem("ui.started", "1"));
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) =>
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const method = String(m.params?.command ?? m.method);
      const params = m.params?.params ?? m.params ?? {};
      let result: unknown = {};
      if (method === "file.read")
        result = { text: FILE, binary: false, version: "1", size: FILE.length };
      if (method === "doc.open" || method === "doc.edit") result = { ...SNAP, ...params };
      if (/^doc\.(issues|outline|folding)$/.test(method)) result = [];
      if (method === "doc.around") result = { around: [] };
      if (method === "settings.get") result = { effective, locked: [] };
      if (method === "settings.set") saved.push([params.key, params.value]);
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
    }),
  );
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await show(page, "a.conf");
  await expect(page.locator(".cm-line")).toHaveCount(6);
}
const show = (page: Page, path: string) =>
  page.evaluate(async (path) => {
    const L = await import("/src/core/layout.ts" as string);
    L.openFolder("/pretend");
    L.openView("editor", { props: { root: "/pretend", path }, where: "main" });
  }, path);
const run = (page: Page, id: string) =>
  page.evaluate(async (id) => {
    const C = await import("/src/core/commands.ts" as string);
    C.runCommand(id);
  }, id);
const lines = (page: Page) => page.locator(".cm-line");

test("several cursors, lines that are doubled and dropped, brackets in pairs", async ({ page }) => {
  await open(page);
  await lines(page).first().click();
  await page.keyboard.press("Home");
  for (let i = 0; i < 3; i++) {
    await run(page, "edit.nextOccurrence");
    await expect
      .poll(() => page.evaluate(() => (document.querySelectorAll(".cm-cursor").length)))
      .toBe(i + 1);
  }
  await page.keyboard.type("uno");
  await expect(lines(page)).toHaveText(["uno = 1", "two = uno", "three = uno", "", "last = 0", ""]);

  await page.keyboard.press("Escape");
  await lines(page).nth(4).click();
  await run(page, "edit.duplicate");
  await expect(lines(page).nth(5)).toHaveText("last = 0");
  await run(page, "edit.deleteLine");
  await expect(lines(page)).toHaveCount(6);
  await lines(page).nth(3).click();
  await page.keyboard.type("f(a[0");
  await expect(lines(page).nth(3)).toHaveText("f(a[0])");
  await page.keyboard.type("])");
  await expect(lines(page).nth(3)).toHaveText("f(a[0])");
});

test("a template of one's own becomes its text with Tab, and goes around lines", async ({
  page,
}) => {
  const hole = "$" + "{who}";
  await open(page, [], {
    editor: {
      templates: [
        { word: "hi", says: "greet", text: `hello ${hole}!`, lang: "all" },
        { word: "block", says: "", text: "{\n\t$SELECTION$\n}", lang: "all" },
      ],
    },
  });
  await lines(page).nth(3).click();
  await page.keyboard.type("hi");
  await expect(page.locator(".cm-tooltip-autocomplete li")).toContainText(["greet"]);
  await page.keyboard.press("Tab");
  await expect(lines(page).nth(3)).toHaveText("hello who!");
  await page.keyboard.type("you");
  await expect(lines(page).nth(3)).toHaveText("hello you!");
  await page.keyboard.press("Escape");
  await run(page, "edit.surround");
  await page.getByRole("option", { name: "block" }).click();
  await expect(lines(page).nth(3)).toHaveText("{");
  await expect(lines(page).nth(4)).toHaveText(/^\s+hello you!$/);
});

test("a bookmark stays with its line and is kept; tabs are pinned and come back", async ({
  page,
}) => {
  const saved: unknown[][] = [];
  await open(page, saved);
  await lines(page).nth(4).click();
  await run(page, "bookmarks.toggle");
  await expect(page.locator(".cm-bookmark")).toHaveCount(1);
  await lines(page).nth(3).click();
  await page.keyboard.press("Enter");
  await expect
    .poll(() => saved.at(-1), { timeout: 5000 })
    .toEqual([
      "editor.bookmarks",
      [{ root: "/pretend", path: "a.conf", line: 6, text: "last = 0" }],
    ]);
  await run(page, "ui.open.bookmarks");
  await expect(page.locator(".bookmark-row")).toHaveText(/last = 0\s*6/);

  await show(page, "b.conf");
  const tabs = page.locator(".tab", { hasText: ".conf" });
  await expect(tabs).toHaveCount(2);
  await lines(page).first().click();
  await run(page, "ui.view.pin");
  await expect(tabs.first()).toContainText("b.conf");
  // Pinned: it stays.
  await run(page, "ui.view.close");
  await expect(tabs).toHaveCount(2);
  await tabs.nth(1).click();
  await lines(page).first().click();
  await run(page, "ui.view.close");
  await expect(tabs).toHaveCount(1);
  await run(page, "ui.view.reopen");
  await expect(tabs).toHaveCount(2);
  await page.locator(".bookmark-row").press("Delete");
  await expect(page.locator(".bookmarks")).toContainText("No bookmarks yet");
});
