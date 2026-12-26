import { expect, test } from "@playwright/test";

/** What the daemon would say is made up: nobody is asked about a library here. */
const FOUND = [
  {
    name: "com.example:old-parser",
    version: "1.0",
    severity: "critical",
    test: false,
    declared: true,
    closes: "1.2",
    holes: [{ id: "X-1", cve: "CVE-2099-0001", summary: "Runs what it is told", severity: "critical", closed_in: "1.2" }],
    at: [{ path: "pom.xml", line: 3, col: 4 }],
  },
  {
    name: "com.example:test-kit",
    version: "2.0",
    severity: "low",
    test: true,
    declared: true,
    closes: null,
    holes: [{ id: "X-2", cve: "CVE-2099-0002", summary: "Says too much", severity: "low", closed_in: null }],
    at: [],
  },
];

test("nothing is asked before the person allows it; then the worst stands first", async ({ page }) => {
  let on = false;
  const asked: Record<string, unknown>[] = [];
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? m.params ?? {}) as Record<string, unknown>;
      let reply: object = { error: { code: -32000, message: "not in this test" } };
      if (command === "build.links")
        reply = { result: { projects: [{ root: "/pretend/shop" }], links: [] } };
      else if (command === "build.holes") {
        asked.push(p);
        const told = on && p.ask;
        reply = {
          result: { on, locked: false, resolved: true, libraries: 12, at_ms: told ? Date.now() : null, found: told ? FOUND : [] },
        };
      } else if (/^settings\.set/.test(command)) {
        on = true;
        reply = { result: {} };
      } else if (/^(session|events|settings)\./.test(command)) reply = { result: {} };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    openFolder("/pretend/shop");
    openView("holes", { singleton: true, where: "main" });
  });
  await expect(page.getByText("Names and versions of the libraries are sent to osv.dev")).toBeVisible();
  expect(asked.some((p) => p.ask)).toBe(false);
  await page.locator(".holes-ask .btn").first().click();
  await expect(page.getByText("com.example:old-parser")).toBeVisible();
  await expect(page.getByText("com.example:test-kit")).toHaveCount(0);
  await page.getByRole("button", { name: "Tests too (1)" }).click();
  await expect(page.getByText("com.example:test-kit")).toBeVisible();
});
