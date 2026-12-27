import { expect, test } from "@playwright/test";

test("an agent writes a pull request, and own words are kept", async ({ page }) => {
  const asked: Record<string, unknown>[] = [];
  let hold = false;
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? m.params ?? {};
      if (command === "ai.pull.draft") asked.push(p);
      const known: Record<string, unknown> = {
        "settings.get": { effective: { ai: { git: { agent: "mine" } } }, locked: [] },
        "ai.accounts": {
          accounts: [
            {
              id: "mine",
              vendor: "claude",
              vendor_title: "Claude Code",
              name: "My agent",
              own_sign_in: false,
              only_in: [],
              options: {},
              allowed: true,
              program: "/pretend/agent",
              needs: "",
              tool: null,
              needs_tool: null,
              offer: null,
            },
          ],
          default: "mine",
        },
        "git.branches": {
          local: [
            { name: "feature/x", sha: "a", upstream: "origin/feature/x", ahead: 0, behind: 0, current: true },
          ],
          remote: [{ name: "origin/main", sha: "b" }],
          default: "main",
        },
        "pulls.new": {
          remote: "origin",
          default: "main",
          templates: [{ name: "Usual", body: "## Why" }],
          there: [],
          people: [],
          labels: [],
        },
        "git.log": {
          commits: [
            { sha: "a1a1a1a1", parents: ["b"], subject: "Round prices", author: "A", email: "", date: "2026-12-01T10:00:00Z" },
          ],
        },
        "git.diff": { files: [], base: "b" },
        "git.show": { message: "Round prices" },
        "ai.pull.draft": { title: "Round prices to cents", body: "## Why\nA cent was lost.", by: "mine" },
      };
      const answer = () =>
        ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: known[command] ?? {} }));
      if (command === "ai.pull.draft" && hold) setTimeout(answer, 800);
      else answer();
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    const { openNewPull } = await import("/src/core/newPull.ts" as string);
    const { setGitAgent } = await import("/src/core/agentPrefs.ts" as string);
    openFolder("/pretend/shop");
    setGitAgent("mine");
    openNewPull("/pretend/shop", "feature/x");
  });
  const title = page.getByLabel("Title", { exact: true });
  await expect(title).toHaveValue("Round prices");
  await page.getByRole("button", { name: "Write it" }).click();
  await expect(title).toHaveValue("Round prices to cents");
  await expect(page.getByLabel("Description")).toHaveValue("## Why\nA cent was lost.");
  expect(asked[0]).toMatchObject({ base: "origin/main", branch: "feature/x", template: "## Why", begun: "" });

  hold = true;
  await page.getByRole("button", { name: "Rewrite" }).click();
  await title.fill("My own title");
  await expect(page.getByRole("button", { name: "Use it" })).toBeVisible();
  await expect(title).toHaveValue("My own title");
});
