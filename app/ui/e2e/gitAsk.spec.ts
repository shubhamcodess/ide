import { expect, test } from "@playwright/test";

const step = (title: string, command: string, more = {}) => ({
  title,
  about: [],
  shown: [command],
  command: "git.fetch",
  destructive: false,
  lasting: false,
  status: "pending",
  ...more,
});

test("words become a plan that runs only after a yes, and stops where it must", async ({ page }) => {
  const calls: [string, Record<string, unknown>][] = [];
  const plan = {
    id: "p1",
    root: "/pretend/shop",
    summary: "Rebase feature/x onto origin/main, then push feature/x",
    branch: "feature/x",
    steps: [
      step("Fetch origin", "git fetch origin"),
      step("Rebase feature/x onto origin/main", "git rebase --autostash origin/main", {
        destructive: true,
      }),
      step("Push feature/x", "git push --force-with-lease origin feature/x", {
        destructive: true,
        lasting: true,
      }),
    ],
    state: "proposed",
    next: 0,
    stop: null as unknown,
    by: null,
    note: null,
  };
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? m.params ?? {};
      if (command.startsWith("ai.git.")) calls.push([command, p]);
      if (command === "ai.git.confirm") plan.state = "confirmed";
      if (command === "ai.git.continue") {
        plan.stop = null;
        plan.state = "done";
        plan.steps[2] = { ...step("Push feature/x", ""), status: "done" };
        plan.next = 3;
      }
      if (command === "ai.git.step") {
        const now = plan.steps[plan.next];
        if (plan.next < 2 && now) {
          now.status = "done";
          plan.next += 1;
        } else {
          if (now) now.status = "stopped";
          plan.state = "stopped";
          plan.stop = {
            kind: "confirm_required",
            details: { will_lose: { remote_commits: [{ sha: "a1", subject: "Work of a friend" }] } },
          };
        }
      }
      const known: Record<string, unknown> = {
        "settings.get": { effective: {}, locked: [] },
        "repo.scan": {
          repos: [
            {
              repo: "github.com/pretend/shop",
              worktrees: [{ path: "/pretend/shop", branch: "feature/x", status: { dirty: true } }],
            },
          ],
        },
        "ai.git.plans": { plans: [] },
      };
      const result = command.startsWith("ai.git.") && command !== "ai.git.plans" ? plan : (known[command] ?? {});
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    const { openGitAgent } = await import("/src/core/gitAgent.ts" as string);
    openFolder("/pretend/shop");
    openGitAgent("/pretend/shop");
  });
  const box = page.getByLabel("What Git is to do");
  await box.fill("rebase onto main and push");
  await box.press("Enter");
  await expect(page.getByRole("heading", { name: plan.summary })).toBeVisible();
  await expect(page.getByText("git rebase --autostash origin/main")).toBeVisible();
  await expect(page.getByText("Cannot be undone")).toBeVisible();
  expect(calls.map((c) => c[0])).not.toContain("ai.git.confirm");

  await page.getByRole("button", { name: "Run", exact: true }).click();
  await expect(page.getByText("The server would lose 1 commit:")).toBeVisible();
  await expect(page.getByText("Work of a friend")).toBeVisible();
  await page.getByRole("button", { name: "Lose them and go on" }).click();
  await expect(page.getByText("Done.")).toBeVisible();
  expect(calls.at(-1)).toEqual(["ai.git.continue", { plan: "p1", confirm: true }]);
});
