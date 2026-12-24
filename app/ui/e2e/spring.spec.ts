import { expect, type Page, test } from "@playwright/test";

/** A Spring application that is made up; `open` says whether it tells what is inside. */
async function running(page: Page, open: boolean) {
  const said: { command: string; p: Record<string, unknown> }[] = [];
  let shows = open;
  const bodies: Record<string, unknown> = {
    mappings: {
      contexts: {
        shop: {
          mappings: {
            dispatcherServlets: {
              dispatcherServlet: [
                {
                  handler: "shop.Orders#one(long)",
                  details: {
                    handlerMethod: { className: "shop.Orders", name: "one" },
                    requestMappingConditions: { methods: ["GET"], patterns: ["/orders/{id}"] },
                  },
                },
              ],
            },
          },
        },
      },
    },
    beans: {
      contexts: {
        shop: {
          beans: {
            orders: { type: "shop.Orders", scope: "singleton", dependencies: ["clock"] },
            clock: { type: "org.springframework.Clock", scope: "singleton", dependencies: [] },
          },
        },
      },
    },
    env: {
      activeProfiles: ["dev"],
      propertySources: [
        {
          name: "Config resource 'class path resource [application.yml]' via location 'x'",
          properties: {
            "shop.name": {
              value: "******",
              origin: "class path resource [application.yml] - 2:9",
            },
          },
        },
      ],
    },
  };
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? {};
      said.push({ command, p });
      if (command === "run.start") shows = true;
      const known: Record<string, unknown> = {
        "run.profile.list": {
          profiles: [
            {
              run: "r1",
              name: "shop",
              kind: "spring_boot",
              root: "/pretend/shop",
              main: "shop.App",
            },
          ],
        },
        "run.list": {
          runs: [
            { run: "r1", name: "shop", status: "running", started_ms: 5, ports: { http: 18080 } },
          ],
        },
        "run.logs": { status: "running", last: 1, lines: [{ n: 1, text: "Started App" }] },
        "run.start": { run: "r1" },
        "run.stop": {},
        "run.actuator": shows
          ? {
              status: 200,
              has: true,
              context: "/shop",
              cut: false,
              body: JSON.stringify(bodies[String(p.part)]),
            }
          : { status: 404, has: true, shows: ["health", "prometheus"], body: "", context: "/shop" },
        "spring.model": { projects: [] },
        "spring.values": {
          files: [
            {
              path: "src/main/resources/application.yml",
              module: null,
              entries: [{ key: "shop.name", value: "tea", line: 1, hidden: false }],
            },
          ],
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
    const { setShownRun } = await import("/src/core/running.ts" as string);
    openFolder("/pretend/shop");
    setShownRun("r1");
    openView("run", { singleton: true, where: "bottom" });
  });
  await expect(page.locator(".run-out")).toContainText("Started App");
  return said;
}
const tab = (page: Page, name: string) =>
  page.locator(".run-view").getByRole("button", { name, exact: true });

test("a running Spring application is looked into beside its log", async ({ page }) => {
  await running(page, true);
  const row = page.locator(".spring-row");
  await tab(page, "Endpoints").click();
  await expect(page.locator(".run-out")).toBeHidden();
  await expect(row).toContainText(["/shop/orders/{id}"]);

  await tab(page, "Beans").click();
  await page.getByRole("button", { name: /^What orders needs/ }).click();
  await page.getByRole("treeitem", { name: /clock/ }).first().click();
  // It lies among the libraries' own, which open for it.
  await expect(page.locator(".spring-row.on")).toContainText("clock");

  await tab(page, "Settings").click();
  const setting = row.filter({ hasText: "shop.name" });
  await expect(setting).toContainText("tea");
  await expect(setting).toContainText("line 2");

  await tab(page, "Log").click();
  await expect(page.locator(".run-out")).toContainText("Started App");
  await tab(page, "Endpoints").click();
  await row.first().click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Send a request/ }).click();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeVisible();
});

test("one that keeps it to itself is started again with it open", async ({ page }) => {
  const said = await running(page, false);
  await tab(page, "Beans").click();
  await page.getByRole("button", { name: "Start again with this open" }).click();
  await expect(page.locator(".spring-row").first()).toContainText("orders");
  const start = said.find((s) => s.command === "run.start");
  expect(start?.p.props).toMatchObject({
    "management.endpoints.web.exposure.include": "health,info,beans,env,mappings,prometheus",
  });
});
