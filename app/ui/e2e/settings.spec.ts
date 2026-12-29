import { expect, type Page, test } from "@playwright/test";

/** A daemon that is made up: it keeps settings, and has one that is locked. */
async function open(page: Page) {
  const kept: Record<string, unknown> = {};
  const lock = "editor.save.format";
  const tree = () => {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries({ ...kept, [lock]: true })) {
      const parts = k.split(".");
      let at = out;
      for (const p of parts.slice(0, -1)) {
        at[p] ??= {};
        at = at[p] as Record<string, unknown>;
      }
      at[parts.at(-1) ?? ""] = v;
    }
    return out;
  };
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      let result: unknown = {};
      if (m.method === "settings.get" && !m.params?.key) result = { effective: tree(), locked: [lock] };
      else if (m.method === "settings.set") kept[m.params.key] = m.params.value;
      else if (m.method === "plugin.invoke")
        return ws.send(
          JSON.stringify({ jsonrpc: "2.0", id: m.id, error: { code: -32000, message: "no" } }),
        );
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openSettings } = await import("/src/core/commands.ts" as string);
    openSettings("Code style");
  });
  await expect(page.getByRole("region", { name: "Layout" })).toBeVisible();
  return kept;
}
const nav = (page: Page, name: string) =>
  page.locator(".prefs-nav").getByRole("button", { name, exact: true }).click();

test("code style is kept, and what the organisation set cannot be changed", async ({ page }) => {
  const kept = await open(page);
  await page.getByRole("switch", { name: "Organise imports" }).click();
  await expect.poll(() => kept["editor.save.imports"]).toBe(true);
  const locked = page.getByRole("switch", { name: "Reformat the file" });
  await expect(locked).toBeDisabled();
  await expect(locked).toHaveAttribute("aria-checked", "true");
  const wide = page.getByRole("spinbutton", { name: "Longest line" });
  await wide.fill("7");
  await wide.press("Tab");
  await expect(wide).toHaveValue("");
  expect(kept["code.width"]).toBeUndefined();
  await wide.fill("100");
  await wide.press("Tab");
  await expect.poll(() => kept["code.width"]).toBe(100);
});

test("the size of the code changes at once", async ({ page }) => {
  const kept = await open(page);
  await nav(page, "Editor");
  const size = page.getByRole("spinbutton", { name: "Size of the code" });
  await size.fill("15");
  await size.press("Tab");
  await expect.poll(() => kept["editor.font.size"]).toBe(15);
  await expect(page.locator("html")).toHaveCSS("--fs-code", "15px");
});

test("a name gets a type, and the search leads to pages of their own", async ({ page }) => {
  const kept = await open(page);
  await nav(page, "File types");
  await page.getByRole("textbox", { name: "Names, with * for any text" }).fill("*.tpl");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect.poll(() => kept["files.types"]).toEqual({ "*.tpl": "yaml" });
  await page.getByRole("button", { name: "Remove *.tpl" }).click();
  await expect.poll(() => kept["files.types"]).toEqual({});
  await page.getByPlaceholder("Search settings").fill("star imports");
  await page.getByRole("button", { name: /star imports.*Code style/ }).click();
  await expect(page.getByRole("region", { name: "Imports in Java" })).toBeVisible();
});
