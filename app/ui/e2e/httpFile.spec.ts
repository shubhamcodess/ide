import { expect, type Page, test } from "@playwright/test";

/** A `.http` file and an OpenAPI description, with a made-up daemon. */
const HTTP = `@api = {{host}}

### Sign in
# @name login
POST {{api}}/login

{"user": "ann"}

> {% client.global.set("token", response.body.token); %}

### All orders
GET {{api}}/orders
Authorization: Bearer {{token}}
`;
const API = "openapi: 3.0.0\npaths:\n  /orders:\n    get:\n      summary: All orders\n";
const files: Record<string, string> = {
  "shop.http": HTTP,
  "openapi.yaml": API,
  "http-client.env.json": '{"local": {"host": "http://localhost:1"}}',
};
interface Asked {
  request: { method: string; url: string };
  vars: [string, string][];
}
async function setup(page: Page, asked: Asked[]) {
  await page.addInitScript(() => localStorage.setItem("ui.started", "1"));
  await page.routeWebSocket("ws://127.0.0.1:9/pretend", (ws) =>
    ws.onMessage((m) => {
      const { id, method, params } = JSON.parse(String(m));
      const command = String(params?.command ?? method);
      const p = params?.params ?? params ?? {};
      const text = files[p?.path];
      let result: unknown = {};
      if (command === "file.read") {
        if (text === undefined)
          return ws.send(JSON.stringify({ id, error: { code: "invoke_failed", message: "not there" } }));
        result = { path: p.path, text, version: "v1", size: text.length, language: null };
      } else if (command === "doc.open")
        result = {
          id: 1,
          version: 1,
          language: "text",
          tokens: [],
          issues: [],
          outline: [],
          folding: [],
          disk_version: "1",
        };
      else if (/^doc\.(issues|outline|folding)$/.test(command)) result = [];
      else if (command === "requests.list") result = { kept: [], envs: [], sent: [] };
      else if (command === "run.list") result = { runs: [] };
      else if (command === "run.profile.list") result = { profiles: [] };
      else if (command === "requests.openapi")
        result = {
          title: "Shop",
          servers: ["https://shop.test/api"],
          prefix: "/api",
          operations: [
            {
              path: "/orders",
              tag: "",
              summary: "All orders",
              deprecated: false,
              request: { method: "GET", url: "/orders", path: {}, off: [], headers: [] },
            },
          ],
        };
      else if (command === "requests.send") {
        asked.push(p);
        const body = p.request.url.endsWith("/login") ? '{"token":"t-1"}' : "[]";
        const headers = [["content-type", "application/json"]];
        result = { status: 200, reason: "OK", headers, body, bytes: body.length, ms: 5, sent: "s1" };
      }
      ws.send(JSON.stringify({ id, result }));
    }),
  );
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { running: true, url: "ws://127.0.0.1:9/pretend" } }),
  );
  await page.goto("/");
}
const open = (page: Page, path: string) =>
  page.evaluate(async (path) => {
    const L = await import("/src/core/layout.ts" as string);
    L.openFolder("/pretend");
    L.openView("editor", { props: { root: "/pretend", path } });
  }, path);

test("a request of a file is sent with its environment, and leaves a value for the next", async ({
  page,
}) => {
  const asked: Asked[] = [];
  await setup(page, asked);
  await open(page, "shop.http");
  await expect(page.locator(".cm-send")).toHaveCount(2);
  await page.locator(".http-env").click();
  await page.getByRole("menuitemradio", { name: "local" }).click();
  await expect(page.locator(".http-env")).toContainText("local");
  await page.locator(".cm-line", { hasText: '"ann"' }).click();
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(page.locator(".cm-http-went.ok")).toHaveText(["200  5 ms"]);
  expect(asked[0]?.request).toMatchObject({ method: "POST", url: "{{api}}/login" });
  expect(asked[0]?.vars).toEqual([
    ["host", "http://localhost:1"],
    ["api", "{{host}}"],
  ]);
  await page.locator(".cm-send").nth(1).click();
  await expect(page.locator(".cm-http-went.ok")).toHaveCount(2);
  expect(asked[1]?.vars).toContainEqual(["token", "t-1"]);
  await expect(page.locator(".req-from")).toContainText("All orders");
});

test("an operation of a description opens as a request", async ({ page }) => {
  await setup(page, []);
  await open(page, "openapi.yaml");
  await expect(page.locator(".cm-api")).toHaveCount(2);
  await page.locator(".cm-api").nth(1).click();
  await expect(page.locator(".req-url")).toHaveValue("https://shop.test/api/orders");
});
