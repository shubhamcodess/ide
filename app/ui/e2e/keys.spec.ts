import { expect, type Page, test } from "@playwright/test";

/** A compose file whose daemon is made up: what is asked, shown and written. */
const FILE = "services:\n  web:\n    image: a\n    \n";
const SNAP = {
  id: 1,
  version: 1,
  language: "compose",
  tokens: [],
  issues: [],
  outline: [],
  folding: [],
  disk_version: "1",
};

async function open(page: Page, asked: Record<string, unknown>[]) {
  await page.addInitScript(() => localStorage.setItem("ui.started", "1"));
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) =>
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const { id } = m;
      const method = String(m.params?.command ?? m.method);
      const params = m.params?.params ?? {};
      let result: unknown = {};
      if (method === "file.read") result = { text: FILE, binary: false, version: "1", size: FILE.length };
      if (method === "doc.open" || method === "doc.edit") result = { ...SNAP, ...params };
      if (method === "doc.issues" || method === "doc.outline" || method === "doc.folding")
        result = [];
      if (method === "doc.complete") {
        asked.push(params);
        const at = params.at as number;
        const word = /[\w]*$/.exec((params.text as string).slice(0, at))?.[0] ?? "";
        const all = [
          {
            label: "restart",
            insert: "restart: |",
            detail: "",
            kind: "key",
            doc: "When it is started again, `always`",
          },
          { label: "always", insert: "always|", detail: "", kind: "value", doc: "" },
        ];
        const choices = /restart: \w*$/.test((params.text as string).slice(0, at))
          ? all.slice(1)
          : all.slice(0, 1);
        result = { from: at - word.length, to: at, choices };
      }
      ws.send(JSON.stringify({ jsonrpc: "2.0", id, result }));
    }),
  );
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const at = "/src/core/layout.ts";
    const L = await import(at);
    L.openFolder("/pretend");
    L.openView("editor", { props: { root: "/pretend", path: "compose.yaml" }, where: "main" });
  });
}

test("a key is offered with what it does, and its values right after", async ({ page }) => {
  const asked: Record<string, unknown>[] = [];
  await open(page, asked);
  await page.locator(".cm-line").nth(3).click();
  await page.keyboard.press("End");
  await page.keyboard.type("res", { delay: 40 });
  const list = page.locator(".cm-tooltip-autocomplete li");
  await expect(list).toHaveCount(1);
  await expect(list).toContainText("restart");
  expect(asked.at(-1)).toMatchObject({ path: "compose.yaml" });
  const info = page.locator(".cm-completionInfo");
  await expect(info.locator("code")).toHaveText("always");
  // Beside the list, and not cut off by it.
  const seen = await info.evaluate((e) => {
    const r = e.getBoundingClientRect();
    return e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
  });
  expect(seen).toBe(true);
  await page.waitForTimeout(100);
  await page.keyboard.press("Enter");
  await expect(list).toHaveText(/always/);
  await page.waitForTimeout(100);
  await page.keyboard.press("Enter");
  await expect(page.locator(".cm-line").nth(3)).toHaveText("    restart: always");
});
