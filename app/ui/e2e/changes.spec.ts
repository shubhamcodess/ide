import { expect, test } from "@playwright/test";

/** A made-up workspace: a shop with work in it, a service behind its server, and a pull request to read. */
test("what is to do with the server is one click, and a pull request to read can go", async ({ page }) => {
  const root = "/w/all";
  const copy = "/w/all/shop.worktrees/pr-7";
  const file = (path: string, index = ".", worktree = "M") => ({
    path,
    index,
    worktree,
    untracked: false,
    conflicted: false,
  });
  const base = { branch: "main", upstream: "origin/main", ahead: 0, behind: 0, remote: true, state: null };
  const at: Record<string, Record<string, unknown>> = {
    "/w/all/shop": { ...base, root: "/w/all/shop", head: "a1", files: [file("src/Cart.java"), file("src/Price.kt")] },
    "/w/all/billing": { ...base, root: "/w/all/billing", head: "b1", behind: 2, files: [] },
    [copy]: { ...base, root: copy, branch: null, upstream: null, head: "c1", files: [] },
  };
  const done: string[] = [];
  const work = { id: "work", name: "A Person", email: "a@example.com" };
  const names = [work, { id: "home", name: "A Person", email: "a@home.example" }];
  const mine: Record<string, string> = {};
  let newer = false;
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? m.params ?? {};
      const s = at[p.root as string];
      const say = (): unknown => {
        switch (command) {
          case "settings.get":
            return { effective: {}, locked: [] };
          case "repo.scan":
            return {
              repos: [
                {
                  repo: "w",
                  worktrees: Object.keys(at).map((path) => ({
                    path,
                    status: { exists: true, dirty: true },
                  })),
                },
              ],
            };
          case "git.status":
            return s ?? {};
          case "git.review.get":
            return {
              review:
                p.root === copy && at[copy]
                  ? { number: 7, title: "Round the total", head: "c1", home: "/w/all/shop", files: [], changed: 0 }
                  : null,
            };
          case "git.stage":
            if (s) s.files = (s.files as { path: string }[]).map((f) => file(f.path, "M", "."));
            return {};
          case "git.commit":
            done.push(`commit ${p.message}`);
            if (s) Object.assign(s, { files: [], ahead: 1, head: "a2" });
            return { subject: p.message, seq: 1 };
          case "git.fetch":
            if (newer && s && p.root === "/w/all/shop") s.behind = 1;
            return { updated: newer ? 1 : 0 };
          case "git.pull":
            done.push(`pull ${p.mode}`);
            newer = false;
            if (s) s.behind = 0;
            return { changed: true };
          case "git.push":
            if (newer) return { rejected: true };
            done.push("push");
            if (s) s.ahead = 0;
            return { pushed: "main" };
          case "git.review.remove":
            done.push("remove");
            delete at[copy];
            return {};
          case "git.identity.check":
            return {
              root: p.root,
              ok: true,
              effective: names.find((n) => n.id === mine[p.root as string]) ?? work,
              rule: { scope: mine[p.root as string] ? "worktree" : "org" },
              by_rule: work,
            };
          case "git.identity.list":
            return { identities: names };
          case "git.rule.list":
            return { rules: [] };
          case "git.identity.save":
            names.push({ id: p.id, name: p.name, email: p.email });
            return {};
          case "git.identity.apply":
            mine[p.root as string] = String(p.identity ?? "");
            return { applied: names.find((n) => n.id === p.identity) ?? work };
          case "git.commit_validate":
            return { ok: true, problems: [] };
          case "git.state":
            return { state: null, branch: s?.branch, head: s?.head, conflicts: [], detached_only: [{}, {}] };
          default:
            return {};
        }
      };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: say() }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async (dir) => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    openFolder(dir);
    const { runCommand } = await import("/src/core/commands.ts" as string);
    runCommand("git.changes");
  }, root);

  const project = (name: string) =>
    page.locator(".changes .space").filter({ has: page.locator(".space-head", { hasText: name }) });
  // A project nobody touched here is listed as soon as its server went on.
  await project("billing").getByRole("button", { name: "Pull 2" }).click();
  await expect.poll(() => done).toEqual(["pull ff"]);
  // The three are always there; what has nothing to do is off.
  await expect(project("billing").getByRole("button", { name: "Pull", exact: true })).toBeEnabled();
  await expect(project("billing").getByRole("button", { name: "Push", exact: true })).toBeDisabled();
  await expect(project("billing").getByRole("button", { name: "Sync", exact: true })).toBeEnabled();
  await expect(project("billing")).toContainText("Up to date");

  // The box says where one is and what comes next; a message stays with its project.
  const box = page.locator(".commit-box");
  const field = box.locator("textarea");
  await expect(box.locator(".commit-where")).toContainText("shop");
  await expect(box.getByRole("status")).toHaveText("Tick files for this commit.");
  await field.fill("Round prices");
  await box.locator(".commit-where").click();
  await page.getByRole("menuitemradio", { name: /billing/ }).or(page.getByRole("menuitem", { name: /billing/ })).first().click();
  await expect(field).toHaveValue("");
  await box.locator(".commit-where").click();
  await page.getByRole("menuitemradio", { name: /shop/ }).or(page.getByRole("menuitem", { name: /shop/ })).first().click();
  await expect(field).toHaveValue("Round prices");
  await box.getByRole("button", { name: "Tick all" }).click();
  await expect(box.getByRole("status")).toHaveText("2 files ready to commit.");

  // Somebody pushed in between: it says so, and does both after a yes.
  newer = true;
  await box.getByRole("button", { name: "Commit and push" }).click();
  await expect(page.getByText("The server has 1 newer commit on main")).toBeVisible();
  expect(done).toEqual(["pull ff", "commit Round prices"]);
  await page.getByText("Pull, then push").click();
  await expect.poll(() => done.slice(2)).toEqual(["pull rebase", "push"]);

  // Another name for the commits of this project, and only of this one.
  const as = box.locator(".commit-as");
  await expect(as).toContainText("a@example.com");
  await as.click();
  await expect(page.getByText("Commits in shop are made as")).toBeVisible();
  await page.getByRole("menuitemradio", { name: /a@home\.example/ }).click();
  await expect(as).toContainText("a@home.example");
  expect(mine).toEqual({ "/w/all/shop": "home" });
  await as.click();
  await page.getByText("Follow the settings again").click();
  await expect(as).toContainText("a@example.com");

  // What was opened to read is said to be that, has nothing to push, and goes from here.
  const copies = page.locator(".copies");
  await expect(copies).toContainText("#7 Round the total");
  await expect(copies.getByRole("button", { name: /Push|Publish/ })).toHaveCount(0);
  await expect(page.getByText("detached HEAD")).toHaveCount(0);
  await copies.getByRole("button", { name: "Remove" }).click();
  await expect(copies).toHaveCount(0);
  expect(done.at(-1)).toBe("remove");

  // One that is not there yet: Settings opens its form, and the project takes it.
  await as.click();
  await page.getByText("Add another…").click();
  const form = page.getByRole("region", { name: "Git identity" });
  await form.getByLabel("Name", { exact: true }).fill("A Person");
  await form.getByLabel("E-mail").fill("a@client.example");
  await form.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => mine["/w/all/shop"]).toBe("a-client-example");
});
