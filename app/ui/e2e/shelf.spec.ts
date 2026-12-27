import { expect, test } from "@playwright/test";

/** A made-up shop: changes go to the shelf and come back, a stash and the local history are at hand. */
test("changes are put aside and brought back in the Git panel", async ({ page }) => {
  const root = "/w/all";
  const shop = "/w/all/shop";
  const file = (path: string, index = ".", worktree = "M") => ({
    path,
    index,
    worktree,
    untracked: false,
    conflicted: false,
  });
  const status = {
    root: shop,
    branch: "main",
    upstream: "origin/main",
    ahead: 0,
    behind: 0,
    remote: true,
    state: null,
    head: "a1",
    files: [file("src/Cart.java", "M", "."), file("src/Price.kt")],
  };
  const ago = (min: number) => new Date(Date.now() - min * 60_000).toISOString();
  const held = (path: string, s = "M", untracked = false) => ({ path, status: s, untracked });
  const shelves: Record<string, unknown>[] = [
    { id: "2", sha: "s2", name: "Round the total", branch: "main", date: ago(50), done: false, files: [held("src/Total.kt"), held("src/Round.java", "A")] },
    { id: "1.9", sha: "s1", name: "Old idea", branch: "main", date: ago(9000), done: true, files: [held("a.kt")] },
  ];
  const stashes = [
    { index: 0, sha: "t1", name: "Before switching to feature/tax", branch: "main", date: ago(200), files: [held("src/Tax.java"), held("notes.md", "A", true)] },
  ];
  const now = Date.now();
  const versions = [
    { id: 9, path: `${shop}/src/Cart.java`, at: now - 60_000, cause: "saved", gone: false, size: 900 },
    { id: 8, path: `${shop}/a-service-with-a-long-name/src/main/kotlin/com/example/shop/src/Price.kt`, at: now - 900_000, cause: "outside", gone: false, size: 1900 },
    { id: 7, path: `${shop}/src/Old.kt`, at: now - 4_000_000, cause: "deleted", gone: true, size: 0 },
  ];
  const done: string[] = [];
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  let tell = (_: object) => {};
  await page.routeWebSocket(/pretend/, (ws) => {
    tell = (payload) =>
      ws.send(JSON.stringify({ jsonrpc: "2.0", method: "event", params: { topic: "index.changed", payload, seq: 1 } }));
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? m.params ?? {};
      const say = (): unknown => {
        switch (command) {
          case "settings.get":
            return { effective: {}, locked: [] };
          case "repo.scan":
            return { repos: [{ repo: "w", worktrees: [{ path: shop, status: { exists: true, dirty: true } }] }] };
          case "git.status":
            return status;
          case "git.kept":
            return { shelves, stashes };
          case "git.shelve":
            done.push(`shelve ${p.name}: ${p.paths}`);
            status.files = status.files.filter((f) => !p.paths.includes(f.path));
            shelves.unshift({ id: "3", sha: "s3", name: p.name, branch: "main", date: ago(0), done: false, files: p.paths.map((x: string) => held(x)) });
            return { shelved: true, seq: 5 };
          case "git.unshelve":
            done.push(`unshelve ${p.id} ${p.keep} ${p.paths}`);
            return { conflicts: [], seq: 6 };
          case "git.stash.pop":
            done.push(`pop ${p.index} ${p.sha}`);
            return { conflicts: [] };
          case "git.stage":
          case "git.unstage":
            done.push(`${command.slice(4)} ${p.paths}`);
            return {};
          case "settings.set":
            done.push(`set ${p.key} ${p.value}`);
            return {};
          case "git.stash.apply":
            done.push(`apply ${p.index} ${p.paths}`);
            return { conflicts: [] };
          case "git.undo":
            done.push(`undo ${p.seq}`);
            return {};
          case "git.file":
            return { text: p.rev === "s2" ? "new\n" : "old\n", exists: true, binary: false };
          case "localhistory.timeline":
            return { versions, labels: [], more: false };
          case "localhistory.version":
            return { text: "now\n", previous: { text: "then\n" } };
          default:
            return {};
        }
      };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: say() }));
    });
  });
  await page.goto("/");
  await page.evaluate(async (root) => {
    const layout = await import("/src/core/layout.ts" as string);
    layout.openFolder(root);
    layout.openView("changes", { singleton: true, where: "left" });
  }, root);

  // The ticked file goes under a name, from the button over the list.
  const box = page.getByPlaceholder("What changed in shop?");
  await box.fill("half a thought");
  await page.getByRole("button", { name: "Shelve changes of shop" }).click();
  await page.keyboard.type("tax first");
  await page.getByText("Shelve the 1 ticked").click();
  await expect.poll(() => done).toEqual(["shelve tax first: src/Cart.java"]);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => done.at(-1)).toBe("undo 5");

  const tab = (name: string) => page.getByRole("tab", { name, exact: true });
  await tab("Shelf").click();
  await expect(page.getByText("tax first", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: /Round the total.*2 files/ }).click();
  await page.getByRole("button", { name: "Bring back src/Round.java" }).click();
  await expect.poll(() => done.at(-1)).toBe("unshelve 2 false src/Round.java");
  await page.getByRole("button", { name: "Bring back Round the total" }).click();
  await expect.poll(() => done.at(-1)).toBe("unshelve 2 false ");
  // One that went is apart.
  await expect(page.getByText("Old idea")).toHaveCount(0);
  await page.getByRole("button", { name: /Brought back or removed/ }).click();
  await expect(page.getByText("Old idea")).toBeVisible();
  // What it changed, in the diff.
  await page.getByTitle("src/Total.kt").click();
  await expect(page.locator(".diff-host")).toContainText("new");

  await tab("Stash").click();
  await page.getByRole("button", { name: "Bring back Before switching to feature/tax" }).click();
  await expect.poll(() => done.at(-1)).toBe("pop 0 t1");

  // Files stand in their folders in all four parts; a list is one click away, and kept.
  await tab("Local history").click();
  await page.getByRole("button", { name: "Show files in their folders" }).click();
  await expect.poll(() => done.at(-1)).toBe("set git.files.view list");
  await expect(page.locator(".past-row")).toHaveCount(3);
  // A long path is cut short: when it was, and the buttons, have their own room.
  const row = page.locator(".past-row").nth(1);
  const when = await row.locator(".num").boundingBox();
  const act = await row.locator(".git-act").first().boundingBox();
  expect((when?.x ?? 0) + (when?.width ?? 0)).toBeLessThanOrEqual(act?.x ?? 0);
  await page.locator(".past-says").nth(1).click();
  await expect(page.getByRole("tab", { name: /Price.kt/ })).toBeVisible();

  await page.getByRole("button", { name: "Show files in their folders" }).click();
  await page.getByTitle("Every change in the project").click();
  await expect(page.getByTitle(`${shop}/src/Old.kt`, { exact: true })).toBeVisible();
  await page.getByTitle(`${shop}/src/Cart.java`, { exact: true }).click();
  await expect(page.locator(".past-row")).toHaveCount(1);
  await page.getByRole("button", { name: /^src 2$/ }).click();
  await expect(page.locator(".past-row")).toHaveCount(0);
  await tab("Stash").click();
  await page.getByRole("button", { name: /Before switching.*2 files/ }).click();
  await page.getByRole("button", { name: "Bring back src", exact: true }).click();
  await expect.poll(() => done.at(-1)).toBe("apply 0 src/Tax.java");
  await tab("Commit").click();
  await page.getByRole("checkbox", { name: "Stage all in src" }).click();
  await expect.poll(() => done.at(-1)).toBe("stage src/Price.kt");
  await page.getByRole("button", { name: /^src 1$/ }).click();
  await expect(page.getByTitle("src/Price.kt", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Show files in their folders" }).click();
  await expect.poll(() => done.at(-1)).toBe("set git.files.view list");
  await expect(page.getByTitle("src/Price.kt", { exact: true })).toBeVisible();

  // What was typed for the commit waited.
  await tab("Commit").click();
  await expect(box).toHaveValue("half a thought");

  // A file changed by another program is there by itself, without a refresh.
  await expect(page.getByText("Vat.kt")).toHaveCount(0);
  status.files = [...status.files, file("src/Vat.kt")];
  tell({ root: shop, git: false });
  await expect(page.getByText("Vat.kt")).toBeVisible();
});
