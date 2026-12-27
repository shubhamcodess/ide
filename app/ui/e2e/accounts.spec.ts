import { expect, type Page, test } from "@playwright/test";

type P = Record<string, unknown>;

/** Two made-up companies, one of them with many repositories, and one owner that no account opens. */
async function open(page: Page, many = 120) {
  const asked: { command: string; p: P }[] = [];
  const repo = (owner: string, n: string) => ({ root: `/w/${n}`, repo: `${owner}/${n}` });
  const big = Array.from({ length: many }, (_, i) => repo("acme", `service-${String(i).padStart(3, "0")}`));
  const key = {
    ...{ id: "k1", name: "ann", server: "github.com", kind: "gh", login: "ann", org: "acme" },
    ...{ scopes: null, expires: null, path: null, there: true, takes: true, locked: false, limit: null, used_by: [] },
  };
  const org = (id: string, name: string, owners: string[]) => ({ id, name, owners });
  const orgs = [org("acme", "Acme", ["github.com/acme"]), org("globex", "Globex", ["github.com/globex"])];
  const owner = (name: string, repos: P[], at: string | null, k: P | null = key) => ({
    ...{ server: "github.com", owner: name, key: k, by: "found", org: at, tried: [], ssh: false, repos },
  });
  const owners = [
    owner("acme", big, "acme"),
    owner("globex", [repo("globex", "till"), repo("globex", "stock")], "globex"),
    owner("ann", [repo("ann", "notes")], null, null),
  ];
  const names = [
    { id: "corp", name: "Ann Example", email: "ann@acme.example" },
    { id: "home", name: "Ann Example", email: "ann@home.example" },
  ];
  const rules: P[] = [{ scope: "org", value: "github.com/acme", identity: "corp" }];
  const pins: Record<string, string> = { "/w/service-003": "home" };
  const git = { name: "Ann Example", email: "ann@old.example" };
  const ruleOf = (root: string) => {
    const o = owners.find((x) => x.repos.some((r) => r.root === root));
    const r = rules.find((x) => x.value === `github.com/${o?.owner}`);
    return names.find((n) => n.id === r?.identity) ?? null;
  };
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) =>
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as P;
      asked.push({ command, p });
      const root = p.root as string;
      const say = (): unknown => {
        switch (command) {
          case "settings.get":
            return { effective: {}, locked: [] };
          case "repo.scan":
            return { repos: owners.flatMap((o) => o.repos).map((r) => ({ repo: r.repo, worktrees: [{ path: r.root, status: { exists: true } }] })) };
          case "access.here":
            return { owners };
          case "access.list":
            return { orgs, keys: [key], bindings: [] };
          case "git.identity.list":
            return { identities: names };
          case "git.rule.list":
            return { rules };
          case "git.rule.save":
            rules.push(p);
            return {};
          case "git.identity.check": {
            const by = ruleOf(root);
            const pin = names.find((n) => n.id === pins[root]);
            const want = pin ?? by;
            return {
              ...{ root, ok: true, effective: want ?? git, expected: want, by_rule: by },
              rule: want ? { scope: pin ? "worktree" : "org" } : null,
            };
          }
          case "git.identity.apply":
            if (p.identity) pins[root] = String(p.identity);
            else delete pins[root];
            return { applied: names.find((n) => n.id === p.identity) ?? ruleOf(root) };
          default:
            return {};
        }
      };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: say() }));
    }),
  );
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/w");
    (await import("/src/core/commands.ts" as string)).openAccounts();
  });
  return { asked, pins };
}

test("accounts, identities and organisations are each in one place", async ({ page }) => {
  const { asked, pins } = await open(page);
  const card = (name: string) => page.getByRole("region", { name, exact: true });
  await expect(card("Accounts")).toContainText("GitHub CLI · github.com · for Acme");
  await expect(card("Git identities")).toContainText("Ann Example · for Acme");
  const orgs = card("Organisations and repositories");
  await expect(orgs).toContainText("120 repositories here");
  // Only what needs something, and what is short, is open.
  await expect(orgs).toContainText("1 owner needs an account");
  await expect(orgs.getByRole("button", { name: /^Globex/ })).toHaveAttribute("aria-expanded", "true");
  const acme = orgs.getByRole("button", { name: /^Acme/ });
  await expect(acme).toHaveAttribute("aria-expanded", "false");

  // An organisation takes an identity; its repositories go along.
  await orgs.getByRole("button", { name: "Git identity of Globex: As Git is set up" }).click();
  await page.getByRole("menuitem", { name: /ann@home\.example/ }).click();
  await expect(page.getByText("2 repositories here commit from now on as Ann Example <ann@home.example>.")).toBeVisible();

  // Many are found by name and changed at once; no more are read than are seen.
  const before = asked.filter((a) => a.command === "git.identity.check").length;
  await orgs.getByRole("button", { name: /^Globex/ }).click();
  await acme.click();
  await expect(orgs.getByRole("button", { name: "Git identity of service-003: ann@home.example" })).toBeVisible();
  await expect(orgs.getByText("its own")).toHaveCount(1);
  expect(asked.filter((a) => a.command === "git.identity.check").length - before).toBeLessThan(25);
  await orgs.getByLabel("Find a repository").fill("service-01");
  await orgs.getByLabel("Choose all that were found").check();
  await expect(orgs.getByRole("status")).toHaveText("10 chosen");
  await orgs.getByRole("button", { name: /Git identity of those chosen/ }).click();
  await page.getByRole("menuitem", { name: /ann@home\.example/ }).click();
  await expect(page.getByText("New commits in 10 repositories are made as")).toBeVisible();
  expect(Object.keys(pins).filter((r) => r.startsWith("/w/service-01")).length).toBe(10);

  // One goes back to what its organisation has.
  await orgs.getByRole("button", { name: "Git identity of service-010: ann@home.example" }).click();
  await page.getByRole("menuitem", { name: /Follow the organisation/ }).click();
  await expect(orgs.getByRole("button", { name: "Git identity of service-010: ann@acme.example" })).toBeVisible();

  // Another identity for the company leaves alone what was chosen by hand.
  await orgs.getByRole("button", { name: /^Git identity of Acme/ }).click();
  await page.getByRole("menuitem", { name: /As Git is set up/ }).click();
  await expect(page.getByText("Repositories keep the identity they have now.")).toBeVisible();
});

test("an organisation is set up in one go", async ({ page }) => {
  const { asked } = await open(page, 3);
  await page.getByRole("button", { name: "New organisation" }).click();
  const form = page.getByRole("region", { name: "Organisation", exact: true });
  await form.getByLabel("Name").fill("Private");
  await form.getByText("ann", { exact: true }).first().click();
  await form.getByRole("button", { name: /Git identity for its commits/ }).click();
  await page.getByRole("menuitem", { name: /ann@home\.example/ }).click();
  await form.getByRole("button", { name: "Create" }).click();
  await expect(form).toHaveCount(0);
  await expect
    .poll(() => asked.find((a) => a.command === "git.rule.save")?.p)
    .toEqual({ scope: "org", value: "github.com/ann", identity: "home" });
  expect(asked.find((a) => a.command === "access.org.save")?.p).toMatchObject({ name: "Private", owners: ["github.com/ann"] });
});
