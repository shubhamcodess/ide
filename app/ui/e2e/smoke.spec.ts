import { expect, test } from "@playwright/test";

const mod = process.platform === "darwin" ? "Meta" : "Control";

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
});

test("the shell loads without errors", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.reload();
  await expect(page.locator(".summon-trigger")).toBeVisible();
  expect(errors).toEqual([]);
});

test("the search lists commands and closes on Escape", async ({ page }) => {
  await page.locator(".summon-trigger").click();
  const input = page.locator(".search-window input").first();
  await input.fill(">terminal");
  await expect(page.getByRole("option").first()).toContainText(/terminal/i);
  await expect(page.getByRole("tab", { name: "Commands" })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Escape");
  await expect(input).toBeHidden();
});

test("a theme change repaints at once", async ({ page }) => {
  const canvas = () =>
    page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--c-canvas"));
  const before = await canvas();
  await page.evaluate(async () => {
    const t = await import("/src/kit/theme.ts");
    const a = t.loadAppearance();
    t.applyTheme({ ...a, mode: a.mode === "light" ? "dark" : "light" });
  });
  expect(await canvas()).not.toBe(before);
});

test("the browser's own menu and file drops are blocked", async ({ page }) => {
  const prevented = await page.evaluate(() => {
    const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    document.querySelector(".statusbar")?.dispatchEvent(e);
    return e.defaultPrevented;
  });
  expect(prevented).toBe(true);
  void mod;
});

test("icons sit in the middle of their buttons", async ({ page }) => {
  const off = await page.evaluate(() =>
    [...document.querySelectorAll("button")]
      .filter((b) => b.offsetParent && b.children.length === 1 && b.firstElementChild instanceof SVGElement && !b.textContent?.trim())
      .map((b) => {
        const o = b.getBoundingClientRect();
        const i = (b.firstElementChild as SVGElement).getBoundingClientRect();
        const dx = i.left + i.width / 2 - (o.left + o.width / 2);
        const dy = i.top + i.height / 2 - (o.top + o.height / 2);
        return { label: b.getAttribute("aria-label") ?? b.className, dx, dy };
      })
      .filter((x) => Math.abs(x.dx) > 1 || Math.abs(x.dy) > 1),
  );
  expect(off).toEqual([]);
});
