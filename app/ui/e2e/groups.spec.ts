import { expect, type Page, test } from "@playwright/test";

/** Made-up services and containers: nothing here starts a process. */
async function open(page: Page) {
  const asked: { command: string; p: Record<string, unknown> }[] = [];
  const state = {
    live: false,
    broken: false,
    much: false,
    group: null as null | { runs: string[]; containers: string[]; compose: unknown[]; name: string },
  };
  const kept = [{ name: "redis", image: "redis:7-alpine", ports: [{ container: 6379 }] }];
  const layers: Record<string, unknown>[] = [];
  const profiles = ["orders", "payments"].map((name) => ({
    run: name,
    name,
    kind: "spring_boot",
    root: `/pretend/shop/${name}`,
  }));
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? {};
      asked.push({ command, p });
      const g = state.group;
      const failed = [{ run: "orders", error: "orders exited while starting" }];
      const known: Record<string, () => unknown> = {
        "run.profile.list": () => ({ profiles }),
        "run.list": () => ({
          runs: state.live
            ? profiles.map((c, i) => ({ ...c, status: "running", ports: { http: 18080 + i } }))
            : [],
          governor: { budget_mb: 4000, used_mb: 900, physical_mb: 16000 },
        }),
        "run.group.list": () => ({
          groups: g
            ? [
                {
                  ...g,
                  ws: "",
                  saved: true,
                  need_mb: 1100,
                  step: null,
                  runs: g.runs.map((name) => ({ run: name, name, expected_mb: 550 })),
                },
              ]
            : [],
        }),
        "run.group.save": () => {
          state.group = p.group;
          return {};
        },
        "run.group.start": () => {
          if (state.much && !p.force)
            return {
              containers: [],
              started: [],
              failed: [],
              skipped: [],
              admission: {
                budget_mb: 4000,
                used_mb: 3600,
                need_mb: 1100,
                enough: true,
                proposals: [{ run: "old-app", idle_min: 40, frees_mb: 900 }],
              },
            };
          if (state.broken)
            return {
              containers: [],
              started: [],
              failed,
              skipped: [{ run: "payments", because: "orders" }],
            };
          state.live = true;
          return {
            containers: [{ name: "redis" }],
            started: [{ run: "orders" }, { run: "payments" }],
            failed: [],
            skipped: [],
            elapsed_ms: 3000,
          };
        },
        "run.profile.get": () => ({
          profile: {
            ...profiles.find((x) => x.run === p.run),
            args: [],
            vm_args: [],
            props: {},
            env: { REGION: "us" },
            secret_env: {},
            ports: [],
            depends_on: [],
          },
        }),
        "run.layer.list": () => ({ layers }),
        "run.layer.save": () => {
          layers.push(p);
          return {};
        },
        "run.secret.set": () => ({ saved: p.key }),
        "run.env": () => ({
          env: {
            REGION: p.group
              ? {
                  layer: "group",
                  from: "Checkout",
                  value: "eu",
                  overrides: [{ layer: "profile", value: "us" }],
                }
              : { layer: "profile", value: "us" },
            SHOP_TOKEN: { layer: "folder", from: "/pretend/shop", secret: true, missing: true },
          },
          props: {},
          group: p.group ?? null,
        }),
        "run.group.stop": () => {
          state.live = false;
          return { stopped: [], containers: [], kept: [] };
        },
        "containers.profile.list": () => ({ profiles: kept }),
        "containers.profile.save": () => {
          kept.push(p.profile);
          return {};
        },
        "containers.secret.set": () => ({ saved: true }),
        "containers.list": () => ({ containers: [] }),
      };
      const make = known[command];
      const reply = make
        ? { result: make() }
        : /^(session|events)\./.test(command)
          ? { result: {} }
          : { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder } = await import("/src/core/layout.ts" as string);
    const { openGroups } = await import("/src/core/running.ts" as string);
    openFolder("/pretend/shop");
    openGroups();
  });
  return { asked, state, layers };
}
const section = (page: Page, title: string) => page.locator(".group-title", { hasText: title });

test("a service group is made, started and stopped", async ({ page }) => {
  const { asked, state } = await open(page);
  await page.getByRole("button", { name: "New group" }).last().click();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("Checkout");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("option", { name: "Checkout" })).toBeVisible();

  await section(page, "Services").getByRole("button", { name: "Add" }).click();
  await page.getByRole("option", { name: /orders/ }).click();
  await expect(page.locator(".group-row")).toHaveCount(1);
  // The list stays for the next one.
  await page.getByRole("option", { name: /payments/ }).click();
  await expect(page.locator(".group-row")).toHaveCount(2);

  await section(page, "Containers").getByRole("button", { name: "Add" }).click();
  await page.getByText("New database, cache or broker…").click();
  await page.getByRole("button", { name: "Save and add" }).click();
  await expect(page.getByText(/POSTGRES_PASSWORD needs a value/)).toBeVisible();
  await page.locator(".run-form input[type=password]").fill("test-only");
  await page.getByRole("button", { name: "Save and add" }).click();
  await expect(page.locator(".group-row", { hasText: "postgres" })).toBeVisible();
  const saved = asked.find((a) => a.command === "containers.profile.save");
  expect(JSON.stringify(saved)).not.toContain("test-only");
  expect(state.group).toMatchObject({ runs: ["orders", "payments"], containers: ["postgres"] });

  await page.getByRole("button", { name: "Run the group" }).click();
  await expect(page.getByText("2 of 2 services run")).toBeVisible();
  await expect(page.locator(".run-bar")).toContainText("Checkout");
  await page.getByRole("button", { name: "Stop the group" }).click();
  await expect(page.getByText("2 of 2 services run")).toHaveCount(0);
});

test("a group says what failed, and asks before it takes too much memory", async ({ page }) => {
  const { asked, state } = await open(page);
  state.group = { name: "Checkout", runs: ["orders", "payments"], containers: [], compose: [] };
  await page.evaluate(async () => {
    await (await import("/src/core/running.ts" as string)).refreshRuns();
  });
  state.broken = true;
  await page.getByRole("button", { name: "Run the group" }).click();
  await expect(
    page.getByText("Checkout: orders did not start. payments was left out, as it needs orders."),
  ).toBeVisible();
  await expect(page.locator(".group-row", { hasText: "orders" })).toContainText("Did not start");
  state.broken = false;
  state.much = true;
  await page.getByRole("button", { name: "Run the group" }).click();
  await expect(page.getByText(/Checkout may need 1,100 MB/)).toBeVisible();
  await expect(page.getByText(/Pausing old-app makes room/)).toBeVisible();
  expect(state.live).toBe(false);
  await page.getByRole("button", { name: "Start anyway" }).click();
  await expect(page.getByText("2 of 2 services run")).toBeVisible();
  expect(asked.filter((a) => a.command === "run.group.start").map((a) => a.p.force)).toEqual([
    false,
    false,
    true,
  ]);
});

test("a group shares values, and a service says where each of its values is set", async ({
  page,
}) => {
  const { asked, state, layers } = await open(page);
  state.group = { name: "Checkout", runs: ["orders", "payments"], containers: [], compose: [] };
  await page.evaluate(async () => {
    await (await import("/src/core/running.ts" as string)).refreshRuns();
  });
  const vars = page.locator(".env").first();
  await vars.getByRole("button", { name: "Text", exact: true }).click();
  await vars.locator("textarea").fill("REGION=eu\nSHOP_TOKEN=test-only");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("button", { name: "Save", exact: true })).toHaveCount(0);
  // The secret went to the keychain, its key to the group.
  expect(layers).toHaveLength(1);
  expect(layers[0]).toMatchObject({ scope: "group", name: "Checkout", env: { REGION: "eu" } });
  expect(JSON.stringify(layers)).not.toContain("test-only");
  expect(asked.filter((a) => a.command === "run.secret.set")).toHaveLength(1);

  await page.locator(".group-row", { hasText: "orders" }).click({ button: "right" });
  await page.getByText("What it starts with").click();
  const region = page.locator(".sv-one", { hasText: "REGION" });
  await expect(region).toContainText("Group Checkout");
  await expect(region.locator(".sv-was")).toContainText("This run setting");
  await expect(page.getByText("Not in the keychain: set its value")).toBeVisible();
  await page.getByRole("button", { name: /^Seen as/ }).click();
  await page.getByText("Started alone").last().click();
  await expect(region.locator(".sv-was")).toHaveCount(0);
  await page.getByRole("button", { name: "Shared in shop" }).click();
  await expect(page.getByRole("button", { name: /^Folder: Everything in shop/ })).toBeVisible();
});
