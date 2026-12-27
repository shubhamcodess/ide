import { expect, test } from "@playwright/test";

type P = Record<string, unknown>;
const at = (line: number, col: number) => ({ line, col });
const span = (from: number, to: number) => ({ start: at(from, 0), end: at(to, 0) });

async function openWith(page: import("@playwright/test").Page, path: string, set: P = {}) {
  const asked: { command: string; p: P }[] = [];
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  const pay = { name: "pay", kind: "method", range: span(1, 3), selection: span(1, 1) };
  const outline = [
    { name: "Till", kind: "class", range: span(0, 4), selection: span(0, 0), children: [pay] },
  ];
  const text = "class Till {\n  pay() {\n    now\n  }\n}\n";
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((raw) => {
      const m = JSON.parse(String(raw));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as P;
      asked.push({ command, p });
      const done = (result: unknown) =>
        ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
      if (/^(session|events)\./.test(command)) return done({});
      if (command === "settings.get") return done({ effective: { ui: set }, locked: [] });
      if (command === "settings.set") return done({});
      if (command === "file.read")
        return done({ text, encoding: "UTF-8", bom: false, binary: false, version: "1", stamp: "1" });
      if (command === "doc.open")
        return done({
          ...{ id: 1, version: 1, tokens: [], issues: [], folding: [], outline },
          ...{ language: "text", root: p.root, path: p.path, text },
        });
      if (command === "doc.outline") return done({ items: outline, version: 1 });
      if (command === "file.list")
        return done({ entries: [{ name: "Till.kt", dir: false }], stamp: "1" });
      ws.send(
        JSON.stringify({ jsonrpc: "2.0", id: m.id, error: { code: -32000, message: "no" } }),
      );
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate((file) => {
    return import("/src/core/layout.ts" as string).then((l) => {
      l.openFolder("/pretend/shop");
      l.openView("editor", { props: { root: "/pretend/shop", path: file } });
    });
  }, path);
  await page.locator(".cm-host .cm-line").nth(2).click();
  return asked;
}

const LONG = "src/main/kotlin/com/example/shop/orders/payments/internal/till/Till.kt";

test("the bottom bar says where one is, and scrolls when it is long", async ({ page }) => {
  await openWith(page, LONG);
  const way = page.getByRole("navigation", { name: "Where you are" });
  await expect(way).toContainText("shop");
  await expect(way.getByRole("button", { name: "Till.kt" })).toBeVisible();
  // The class has the name of its file and is not said twice.
  await expect(way.getByRole("button", { name: "pay", exact: true })).toBeVisible();
  await expect(way.getByRole("button", { name: "Till", exact: true })).toHaveCount(0);
  const scrolled = () => way.evaluate((n) => [n.scrollLeft > 0, n.classList.contains("long")]);
  await page.setViewportSize({ width: 1700, height: 700 });
  await expect.poll(scrolled).toEqual([false, false]);
  // Without room it scrolls, with the file and the method in sight.
  await page.setViewportSize({ width: 820, height: 700 });
  await expect.poll(scrolled).toEqual([true, true]);
  await expect(way.getByRole("button", { name: "pay", exact: true })).toBeInViewport({ ratio: 1 });
  await way.hover();
  await page.mouse.wheel(0, -2000);
  await expect.poll(scrolled).toEqual([false, true]);
  await page.setViewportSize({ width: 1700, height: 700 });
  await expect.poll(scrolled).toEqual([false, false]);

  await way.getByRole("button", { name: "till", exact: true }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Open something in here…" }).click();
  await expect(page.getByPlaceholder("Name of a file or folder")).toBeVisible();
  await expect(page.getByRole("option", { name: "Till.kt" })).toBeVisible();
});

test("one chooses what the bottom bar shows", async ({ page }) => {
  const asked = await openWith(page, "src/Till.kt", { status_bar: { bell: false } });
  const bar = page.locator(".statusbar");
  await expect(bar.getByRole("button", { name: "3:8" })).toBeVisible();
  await expect(bar.getByRole("button", { name: /Notifications/ })).toHaveCount(0);
  await expect(bar.getByText("UTF-8")).toHaveCount(0);
  await bar.click({ button: "right", position: { x: 700, y: 12 } });
  await page.getByRole("menuitemradio", { name: "Line and column" }).click();
  await expect(bar.getByRole("button", { name: "3:8" })).toHaveCount(0);
  expect(asked.find((a) => a.command === "settings.set")?.p).toEqual({
    key: "ui.status_bar",
    value: { bell: false, position: false },
  });
  // The app itself is in the corner, at the very end.
  const corner = bar.getByRole("button", { name: "The app: about, restart and more" });
  const box = await corner.boundingBox();
  expect((box?.x ?? 0) + (box?.width ?? 0)).toBe(page.viewportSize()?.width);
  await corner.click();
  await page.getByRole("menuitem", { name: "About" }).click();
  await expect(page.getByRole("dialog", { name: "About" })).toBeVisible();
  await page.keyboard.press("Escape");
  await corner.click();
  await expect(page.getByRole("menuitem", { name: /Keymap/ })).toBeVisible();
});
