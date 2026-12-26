import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    openFolder("/pretend/shop");
  });
});

test("an icon per group, its tools as tabs, and the same icon folds it", async ({ page }) => {
  const icon = page.getByRole("button", { name: "Services", exact: true });
  await icon.click();
  const panel = page.locator("[data-stack=bottom]");
  await expect(panel.getByRole("tab", { name: "Containers" })).toBeVisible();
  await panel.getByRole("button", { name: "Kafka" }).click();
  await expect(panel.getByRole("tab", { name: "Kafka" })).toHaveAttribute("aria-selected", "true");
  // Another group takes the panel with its own tabs only.
  await page.getByRole("button", { name: "Run and test", exact: true }).click();
  await expect(panel.getByRole("tab", { name: "Kafka" })).toHaveCount(0);
  // It comes back as it was left.
  await icon.click();
  await expect(panel.getByRole("tab", { name: "Kafka" })).toHaveAttribute("aria-selected", "true");
  await icon.click();
  await expect(panel).toHaveCount(0);
});

test("the main menu leads to every tool, also with the keyboard", async ({ page }) => {
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem", { name: "View" })).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await page.getByRole("menuitem", { name: "Tool windows" }).hover();
  await page.getByRole("menuitem", { name: "Database" }).click();
  await expect(page.getByRole("tab", { name: "Database" })).toBeVisible();
  // What needs a file says so instead of doing nothing.
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "Refactor" }).hover();
  await expect(page.getByRole("menuitem", { name: "Rename…" })).toBeDisabled();
});

test("a double click gives the window to a tab, and takes it back", async ({ page }) => {
  const stack = (id: string) => page.locator(`[data-stack=${id}]`);
  await page.getByRole("button", { name: "Services", exact: true }).click();
  await expect(stack("bottom")).toBeVisible();
  // Also a tab that was not open yet.
  await stack("bottom").getByRole("button", { name: "Kubernetes" }).dblclick();
  await expect(stack("left")).toHaveCount(0);
  await expect(stack("main")).toHaveCount(0);
  await expect(stack("bottom").getByRole("tab", { name: "Kubernetes" })).toBeVisible();
  await stack("bottom").getByRole("tab", { name: "Kubernetes" }).dblclick();
  await expect(stack("left")).toBeVisible();
  // The icon of a panel that is covered shows it instead of folding it.
  await stack("bottom").getByRole("tab", { name: "Kubernetes" }).dblclick();
  await expect(stack("left")).toHaveCount(0);
  await page.getByRole("button", { name: "Project", exact: true }).click();
  await expect(stack("left")).toBeVisible();
  await expect(stack("main")).toBeVisible();
});

test("the tools have their signs in the menu", async ({ page }) => {
  await page.getByRole("button", { name: "All tools" }).click();
  await expect(page.locator(".menu-item .menu-icon svg")).toHaveCount(11);
});
