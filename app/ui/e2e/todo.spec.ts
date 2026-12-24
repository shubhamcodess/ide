import { expect, test } from "@playwright/test";

const line = (n: number, text: string) => ({ line: n, col: 4, end_col: 8, text });

test("what is still to do is listed, narrowed and named by one's own words", async ({ page }) => {
  const saved: unknown[] = [];
  let pattern = "";
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? m.params ?? {};
      if (command === "search.text") pattern = String(p.pattern);
      if (command === "settings.set") saved.push([p.key, p.value]);
      const known: Record<string, unknown> = {
        "search.text": {
          total: 4,
          truncated: false,
          elapsed_ms: 1,
          files: [
            {
              root: "/pretend/shop",
              path: "src/Pay.java",
              matches: [
                line(3, "// TODO(sam): round"),
                line(7, "// FIXME loses a cent"),
                line(9, 'say("TODO")'),
              ],
            },
            {
              root: "/pretend/shop",
              path: "src/Ship.kt",
              matches: [line(2, 'fun send() = TODO("the carrier")')],
            },
          ],
        },
        "settings.get": { effective: {}, locked: [] },
        "settings.set": {},
        "repo.scan": {
          repos: [{ worktrees: [{ path: "/pretend/shop", status: { dirty: true } }] }],
        },
        "git.status": {
          root: "/pretend/shop",
          files: [{ path: "src/Ship.kt", index: ".", worktree: "M", untracked: false }],
        },
      };
      const reply =
        command in known
          ? { result: known[command] }
          : /^(session|events)\./.test(command)
            ? { result: {} }
            : { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    openFolder("/pretend/shop");
    openView("todo", { singleton: true, where: "bottom" });
  });
  const view = page.locator(".todo");
  const marks = view.getByRole("treeitem", { level: 2 });
  await expect(marks).toHaveCount(3);
  await expect(marks.first()).toContainText("round");
  await expect(marks.first()).toContainText("sam");

  await view.getByRole("button", { name: "FIXME 1" }).click();
  await expect(marks).toHaveText([/loses a cent/]);
  await view.getByRole("button", { name: "FIXME 1" }).click();
  await view.getByRole("button", { name: "Changed files" }).click();
  await expect(marks).toHaveText([/the carrier/]);
  await view.getByRole("button", { name: "All", exact: true }).click();

  await view.getByLabel("Filter").fill("cent");
  await expect(marks).toHaveCount(1);
  await view.getByLabel("Filter").press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(marks.first()).toHaveAttribute("aria-selected", "true");
  await marks.first().click({ button: "right" });
  await page.getByRole("menuitem", { name: /Choose the words/ }).click();

  const words = page.getByLabel("Words that mean to do");
  await words.fill("FIXME, @later");
  await words.press("Enter");
  await expect.poll(() => saved).toContainEqual(["editor.todo_marks", ["FIXME", "@later"]]);
  await expect.poll(() => pattern).toContain("@later");
});
