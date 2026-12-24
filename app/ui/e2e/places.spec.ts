import { expect, type Page, test } from "@playwright/test";

/** A made-up disk: folders with projects in them. Nothing here touches files. */
class Disk {
  orgs: Record<string, string[]> = { "/pretend/all/acme": ["pay", "shop"], "/pretend/all/beta": ["ui"] };
  asked: string[] = [];
  answer(command: string, p: Record<string, string>): unknown {
    this.asked.push(command);
    const name = (x: string) => x.split("/").pop() ?? "";
    const project = (org: string) => (n: string) => ({
      name: n,
      path: `${org}/${n}`,
      build: "Maven",
      git: true,
    });
    switch (command) {
      case "folder.home":
        return { home: "/pretend", suggested: "/pretend/dev" };
      case "folder.look": {
        const at = p.path ?? "";
        const groups = Object.entries(this.orgs)
          .filter(([o]) => o.startsWith(`${at}/`))
          .map(([o, l]) => ({ name: name(o), path: o, projects: l.length }));
        const mine = this.orgs[at];
        return {
          path: at,
          name: name(at),
          kind: mine ? (mine.length ? "organisation" : "empty") : groups.length ? "group" : "missing",
          projects: (mine ?? []).map(project(at)),
          groups,
        };
      }
      case "folder.make": {
        const path = `${p.parent}/${p.name}`;
        this.orgs[path] ??= [];
        return { path, name: p.name, existed: false };
      }
      case "project.clone": {
        if (p.url?.includes("none")) throw new Error("repository not found");
        this.orgs[p.into ?? ""]?.push(name(p.url ?? ""));
        return { path: `${p.into}/${name(p.url ?? "")}`, name: name(p.url ?? "") };
      }
      case "repo.scan":
        return {
          repos: (this.orgs[p.path ?? ""] ?? []).map((n) => ({
            repo: n,
            stashes: 0,
            worktrees: [{ path: `${p.path}/${n}`, branch: "main", status: { branch: "main" } }],
          })),
        };
      case "workspace.list":
        return [];
      case "file.list":
        return { entries: [] };
      default:
        throw new Error("not in this test");
    }
  }
}

async function start(page: Page, disk: Disk) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      let reply: object;
      try {
        reply = /^(session|events)\./.test(command)
          ? { result: {} }
          : { result: disk.answer(command, m.params?.params ?? {}) };
      } catch (e) {
        reply = { error: { code: -32000, message: (e as Error).message } };
      }
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.addInitScript(() => localStorage.setItem("ui.started", "1"));
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
}
const open = (page: Page, path: string) =>
  page.evaluate(async (p) => {
    const { openPlace } = await import("/src/core/places.ts" as string);
    await openPlace(p);
  }, path);
/** Pictures to look at, only when asked for. */
const picture = async (page: Page, name: string) => {
  const to = process.env.PICTURES;
  if (to) await page.waitForTimeout(250);
  if (to) await page.screenshot({ path: `${to}/${name}.png` });
};
const dialog = (page: Page) => page.getByRole("dialog");

test("a new organisation goes straight on to its first project", async ({ page }) => {
  const disk = new Disk();
  await start(page, disk);
  await expect(page.getByRole("heading", { name: "Open your code" })).toBeVisible();
  await picture(page, "welcome");
  await page.getByRole("button", { name: /^New organisation/ }).click();
  await dialog(page).getByLabel("Name").fill("Payments");
  await expect(dialog(page)).toContainText("Makes /pretend/dev/Payments");
  await picture(page, "new");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("Payments is ready");
  await expect(page.locator(".trust-bar")).toHaveCount(0);

  const address = dialog(page).getByLabel("Clone from Git");
  await expect(address).toBeFocused();
  await address.fill("corp/none");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("none was not cloned: repository not found");
  await picture(page, "add");
  await address.fill("corp/ledger");
  await page.keyboard.press("Enter");
  await expect.poll(() => disk.orgs["/pretend/dev/Payments"]).toEqual(["ledger"]);
  await dialog(page).getByRole("button", { name: "Dismiss" }).click();
  await picture(page, "add2");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  await page.evaluate(async () => {
    const { runCommand } = await import("/src/core/commands.ts" as string);
    runCommand("ui.open.estate");
  });
  await expect(page.locator(".repo-row")).toContainText("ledger");
  await expect(page.locator(".space-head")).toContainText("1 project");
  await picture(page, "home");
});

test("a folder of organisations asks once, and is offered again when closed", async ({ page }) => {
  await start(page, new Disk());
  await open(page, "/pretend/all");
  await expect(dialog(page)).toContainText("all holds 2 folders with projects");
  await picture(page, "choose");
  await dialog(page).getByRole("button", { name: "Open 2 organisations" }).click();
  const names = () =>
    page.evaluate(async () => {
      const { state } = await import("/src/core/layout.ts" as string);
      return state.workspaces.map((w: { name: string }) => w.name);
    });
  expect(await names()).toEqual(["acme", "beta"]);
  await page.evaluate(async () => {
    const { state, closeWorkspace } = await import("/src/core/layout.ts" as string);
    for (const w of [...state.workspaces]) closeWorkspace(w.id);
  });
  const again = page.locator(".earlier-row", { hasText: "acme" });
  await expect(again).toContainText("2 projects");
  await picture(page, "again");
  await again.getByRole("button").first().click();
  expect(await names()).toEqual(["acme"]);
});

test("a folder that is gone says so and can be taken off", async ({ page }) => {
  const disk = new Disk();
  await start(page, disk);
  await open(page, "/pretend/all/beta");
  await page.evaluate(async () => {
    const { state, closeWorkspace } = await import("/src/core/layout.ts" as string);
    closeWorkspace(state.workspaces[0].id);
  });
  delete disk.orgs["/pretend/all/beta"];
  await page.locator(".earlier-open").click();
  await expect(page.getByText("is not there any more.")).toBeVisible();
  await page.getByRole("button", { name: "Take it off the list" }).click();
  await expect(page.locator(".earlier-row")).toHaveCount(0);
});
