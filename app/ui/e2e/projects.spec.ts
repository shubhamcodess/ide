import { expect, type Page, test } from "@playwright/test";

const ROOT = "/pretend/shop";
/** A made-up daemon with two builds in one repository; the first cannot load its libraries. */
async function open(page: Page) {
  const asked: { command: string; p: Record<string, unknown> }[] = [];
  const module = {
    ...{ name: "app", dir: ".", coords: null, packaging: null, file: "pom.xml", holds: false },
    ...{ kotlin: false, level: null, sources: [], missing: [], output: "", test_output: "" },
    ...{ depends_on: [], dependencies: [] },
  };
  const answer = (command: string, p: Record<string, unknown>): unknown => {
    switch (command) {
      case "build.links":
        return { links: [], projects: [{ root: `${ROOT}/one` }, { root: `${ROOT}/two` }] };
      case "build.structure":
        return {
          ...{ root: p.path, tool: "maven", wrapper: true, modules: [module], libraries: null },
          ...{ status: "none", notes: [] },
          trouble: { reason: "The server “company” asks for a sign-in.", act: "sign_in" },
        };
      case "jdk.for_repo":
        return { requirement: { major: 26, file: "pom.xml" }, jdk: null, fit: "missing" };
      case "jdk.list":
        return { jdks: [] };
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
  await page.evaluate(async (root) => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    const { openProject } = await import("/src/core/project.ts" as string);
    openFolder(root);
    openProject(`${root}/one`, "problems");
  }, ROOT);
  return asked;
}

test("problems of a project say their cause and lead to what helps", async ({ page }) => {
  await open(page);
  const row = page.locator(".ps-row").filter({ hasText: "The libraries could not be loaded" });
  await expect(row).toContainText("“company” asks for a sign-in");
  await expect(row.getByRole("button", { name: "Try again" })).toBeVisible();
  const jdk = page.locator(".ps-row").filter({ hasText: "No JDK 26 on this computer" });
  await expect(jdk).toContainText("pom.xml asks for it.");
  await row.getByRole("button", { name: "Fix" }).click();
  await expect(page.getByPlaceholder("Search settings")).toBeVisible();
  await expect(page.getByRole("region", { name: "Maven" })).toBeVisible();
});

test("each build of a repository can be chosen", async ({ page }) => {
  const asked = await open(page);
  await page.getByRole("button", { name: "Repository" }).click();
  await page.locator('[role^="menuitem"]').filter({ hasText: "two" }).first().click();
  await expect
    .poll(() => asked.some((a) => a.command === "build.structure" && a.p.path === `${ROOT}/two`))
    .toBe(true);
});
