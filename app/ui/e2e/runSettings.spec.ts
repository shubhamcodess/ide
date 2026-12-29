import { expect, type Page, test } from "@playwright/test";

const show = (page: Page) =>
  page.evaluate(async () => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    const { editConfigs } = await import("/src/core/running.ts" as string);
    openFolder("/pretend/shop");
    editConfigs("/pretend/shop", "shop");
  });

/** A daemon that is made up: it keeps settings and files, and starts nothing. */
async function open(page: Page) {
  const asked: { command: string; p: Record<string, unknown> }[] = [];
  const kept = new Map<string, Record<string, unknown>>();
  const files = new Map<string, string>();
  const empty = { launch: "direct", args: [], vm_args: [], env: {}, props: {}, secret_env: {} };
  kept.set("shop", {
    ...empty,
    ...{ name: "shop", root: "/pretend/shop", kind: "main", main: "com.shop.App", module: "app" },
    ...{ secret_props: {}, ports: [], depends_on: [], compile: true, dev_profile: true },
  });
  const answer = (command: string, p: Record<string, unknown>): unknown => {
    const run = String(p.run ?? "");
    const path = String(p.path ?? "");
    switch (command) {
      case "run.profile.list":
        return { profiles: [...kept.values()].map((x) => ({ ...x, run: x.name, ws: "" })) };
      case "run.list":
        return { runs: [] };
      case "run.jdks":
        return { jdks: [] };
      case "run.ides":
        return { found: [] };
      case "run.detect":
        return { candidates: [], profiles: ["local"], env_files: [] };
      case "run.profile.get":
        return { profile: kept.get(run) };
      case "run.profile.save": {
        const x = p.profile as Record<string, unknown>;
        kept.set(String(x.name), x);
        return { run: x.name };
      }
      case "run.profile.export":
        return { toml: `name = "${run}"\n`, file_name: `${run}.run.toml` };
      case "file.read":
        return files.has(path) ? { text: files.get(path) } : undefined;
      case "file.create":
      case "file.write":
        files.set(path, String(p.text));
        return {};
      case "file.delete":
        files.delete(path);
        return {};
      default:
        return /^(session|events|settings)\./.test(command) ? {} : undefined;
    }
  };
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? m.params ?? {};
      asked.push({ command, p });
      const result = answer(command, p);
      const reply =
        result === undefined
          ? { error: { code: -32000, message: "not in this test" } }
          : { result };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await show(page);
  await expect(page.getByRole("textbox", { name: "Name" })).toHaveValue("shop");
  return { asked, kept, files };
}
const item = (page: Page, name: RegExp) =>
  page.locator('[role^="menuitem"]').filter({ hasText: name }).first().click();
const save = (page: Page) => page.getByRole("button", { name: "Save", exact: true });

test("an option is shown when asked for, kept, and goes with its cross", async ({ page }) => {
  const { kept } = await open(page);
  await expect(page.getByRole("textbox", { name: "VM options" })).toHaveCount(0);
  await page.keyboard.press("Tab");
  await page.getByRole("textbox", { name: "Name" }).press("Alt+KeyM");
  await item(page, /^VM options/);
  await page.getByRole("textbox", { name: "VM options" }).fill('-Xmx1g -Da="b c"');
  await page.getByRole("button", { name: "Modify options" }).click();
  await item(page, /test classes/);
  await page.getByRole("button", { name: "Modify options" }).click();
  await item(page, /Goals or tasks before/);
  await page.getByLabel("Goals or tasks before it").fill("generate-sources\npackage -DskipTests");
  await save(page).click();
  await expect(save(page)).toBeDisabled();
  expect(kept.get("shop")).toMatchObject({
    vm_args: ["-Xmx1g", "-Da=b c"],
    test_classpath: true,
    before: [["generate-sources"], ["package", "-DskipTests"]],
  });
  await page.getByRole("button", { name: "Switch off: With test classes" }).click();
  await save(page).click();
  await expect.poll(() => kept.get("shop")?.test_classpath).toBe(false);
});

test("a setting kept in the repository stays there when another is added", async ({ page }) => {
  const { files, asked, kept } = await open(page);
  await page.getByLabel("Keep in the repository").check();
  await save(page).click();
  await expect.poll(() => [...files.keys()]).toEqual([".run/shop.run.toml"]);

  await page.getByRole("button", { name: "Add a run setting" }).click();
  await item(page, /^Goals or tasks of/);
  await page.getByRole("textbox", { name: "Goals or tasks" }).fill("clean verify");
  await expect(page.getByLabel("Keep in the repository")).not.toBeChecked();
  await save(page).click();
  await expect.poll(() => kept.get("shop-build")?.goals).toEqual(["clean", "verify"]);
  await expect(save(page)).toBeDisabled();
  expect([...files.keys()]).toEqual([".run/shop.run.toml"]);
  expect(asked.some((a) => a.command === "file.delete")).toBe(false);
});

test("what the repository says differently can be taken over or written", async ({ page }) => {
  const { files } = await open(page);
  files.set(".run/shop.run.toml", 'name = "shop"\nargs = ["x"]\n');
  await page.reload();
  await expect(page.locator(".statusbar")).toBeVisible();
  await show(page);
  await expect(page.getByText("says something else")).toBeVisible();
  await page.getByRole("button", { name: "Write mine" }).click();
  await expect(page.getByText("says something else")).toHaveCount(0);
  expect(files.get(".run/shop.run.toml")).toBe('name = "shop"\n');
});
