import { expect, test } from "@playwright/test";

/** Made-up branches: nothing here runs Git. */
test("branches in folders, here and on the server; found and fetched", async ({ page }) => {
  const root = "/pretend/shop";
  const one = (name: string, more = {}) => ({ name, upstream: `origin/${name}`, ahead: 0, behind: 0, upstream_gone: false, date: "2026-12-20T10:00:00Z", subject: "x", worktree: null, current: false, ...more });
  const far = (name: string) => ({ name: `origin/${name}`, date: "2026-12-21T10:00:00Z", subject: "x" });
  const remote = ["main", "feature/cents", "feature/pay/tax", "feature/pay/refund", "fix/rounding", "release/1.0", "release/1.1"].map(far);
  const asked: [string, Record<string, unknown>][] = [];
  await page.route("**/__daemon", (r) => r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }));
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const c = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? {};
      asked.push([c, p]);
      if (c === "git.fetch" && p.all) remote.push(far("team/brand-new"));
      const known: Record<string, unknown> = {
        "repo.scan": { repos: [{ repo: "shop", worktrees: [{ path: root, status: { exists: true, dirty: true } }] }] },
        "git.status": { root, branch: "feature/cents", upstream: "origin/feature/cents", ahead: 0, behind: 0, remote: true, state: null, head: "a", files: [{ path: "src/A.java", index: ".", worktree: "M", untracked: false, conflicted: false }] },
        "git.branches": { local: [one("main", { behind: 2 }), one("feature/cents", { current: true }), one("feature/old", { upstream_gone: true }), one("agents/refund", { worktree: "/pretend/shop-refund", ahead: 1 })], remote },
        "git.pull": { changed: true, commits: 2 },
        "git.fetch": { updated: 1, missed: [] },
        "git.branch.switch": { branch: "tax" },
      };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: known[c] ?? {} }));
    });
  });
  await page.setViewportSize({ width: 1300, height: 860 });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/pretend/shop");
    (await import("/src/core/gitTab.ts" as string)).openGitTab("commit");
  });
  await page.getByRole("button", { name: "Branches of shop" }).click();
  const list = page.getByRole("dialog", { name: "Branches of shop" });
  const row = (name: string | RegExp) => list.getByRole("option", { name });
  const shot = (n: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${n}.png` }) : undefined);
  await expect(row(/^origin, 7/)).toBeVisible();
  await expect(row(/tax/)).toBeVisible();
  await page.waitForTimeout(250);
  await shot("branches");

  // A folder closes and opens, the list stays.
  await row(/^release, 2, open/).click();
  await expect(row(/1\.1/)).toHaveCount(0);
  await row(/^release, 2, closed/).click();
  await expect(row(/1\.1/)).toBeVisible();

  // What is new on the server comes in, in the same list, and is found.
  const field = list.locator("input");
  await field.fill("brand");
  await expect(row(/brand-new/)).toHaveCount(0);
  await list.getByRole("button", { name: "Fetch all" }).click();
  await expect(row(/team\/brand-new/)).toBeVisible();
  await expect(list).toContainText("1 branch updated");
  expect(asked.find(([c, p]) => c === "git.fetch" && p.all)?.[1]).toEqual({ root, all: true });
  await field.fill("feature");
  await shot("branches-found");
  await field.fill("tax");
  await field.press("ControlOrMeta+Enter");
  await expect(list).toHaveCount(0);
  await expect.poll(() => asked.find(([c]) => c === "git.branch.switch")?.[1]).toEqual({ root, name: "origin/feature/pay/tax" });

  // Choosing one asks what to do with it; the list waits behind.
  const menu = page.getByRole("menu").first();
  const again = async (text: string) => {
    await page.getByRole("button", { name: "Branches of shop" }).click();
    await field.fill(text);
  };
  const last = (c: string) => asked.filter(([x]) => x === c).at(-1)?.[1];
  await again("");
  await row(/^main current|^main/).first().click();
  await expect(menu.getByRole("menuitem", { name: "Check out", exact: true })).toBeFocused();
  await expect(menu).toContainText("New branch from main…");
  await expect(menu.getByRole("menuitem", { name: /^Pull/ })).toContainText("↓2");
  await page.waitForTimeout(200);
  await shot("branch-menu");
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(field).toBeFocused();

  // By keys alone: found, Enter, Enter.
  await field.fill("main");
  await field.press("Enter");
  await page.keyboard.press("Enter");
  await expect(list).toHaveCount(0);
  await expect.poll(() => last("git.branch.switch")).toEqual({ root, name: "main" });

  // One that is not checked out is pulled without going to it.
  await again("main");
  await field.press("ArrowRight");
  await menu.getByRole("menuitem", { name: /^Pull/ }).click();
  await expect.poll(() => last("git.pull")).toEqual({ root, branch: "main" });
  await expect(page.getByText("Pulled 2 commits into main.")).toBeVisible();

  // The other button too; one that is open elsewhere leads to its folder.
  await again("refund");
  await row(/agents\/refund/).click({ button: "right" });
  await expect(menu.getByRole("menuitem", { name: "Open its folder, shop-refund" })).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(list).toBeVisible();

  // Another row takes the menu over; the field and a click outside end it, never the list alone.
  await field.fill("");
  await row(/^main/).first().click();
  await row(/^old/).click();
  await expect(page.getByRole("menu")).toHaveCount(1);
  await expect(menu).toContainText("New branch from feature/old…");
  await field.click();
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(list).toBeVisible();
  await row(/^main/).last().click();
  await expect(menu).toContainText("New branch from origin/main…");
  await page.mouse.click(200, 600);
  await expect(list).toHaveCount(0);
  await expect(page.getByRole("menu")).toHaveCount(0);

  // A new branch from one of the server.
  await page.getByRole("button", { name: "Branches of shop" }).click();
  await field.fill("release 1.1");
  await field.press("Enter");
  await menu.getByRole("menuitem", { name: "New branch from origin/release/1.1…" }).click();
  await expect(page.getByRole("dialog", { name: "New branch" })).toContainText("from origin/release/1.1");
});
