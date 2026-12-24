import { expect, type Page, test } from "@playwright/test";

/** An engine that is made up: nothing here reaches a real one. */
const COMPOSE = "/pretend/shop/compose.yaml";
const FILE = "name: shop\nservices:\n  api:\n    build: .\n  db:\n    image: postgres:17\n";
const SNAP = {
  id: 1,
  version: 1,
  language: "yaml",
  tokens: [],
  issues: [],
  outline: [],
  folding: [],
  disk_version: "1",
};
const box = (name: string, more: object = {}) => ({
  id: `id-${name}`,
  container: `shop-${name}-1`,
  service: name,
  project: "shop",
  file: COMPOSE,
  health: null,
  image: `shop-${name}:1`,
  state: "running",
  status: "Up 2 hours",
  managed: false,
  ports: [],
  ...more,
});

class Engine {
  boxes = [
    box("api", {
      ports: [
        { container: "8080/tcp", host_port: 18080 },
        { container: "5005/tcp", host_port: 15005 },
      ],
    }),
    box("db", {
      status: "Up 2 hours (healthy)",
      health: "healthy",
      ports: [{ container: "5432/tcp", host_port: 15432 }],
    }),
    box("broken", { state: "exited", status: "Exited (3) 5 minutes ago" }),
    box("lone", { project: null, service: null, file: null, container: "lone" }),
  ];
  asked: [string, Record<string, unknown>][] = [];
  orders = 3;
  off = false;
  private lines(name: string) {
    const at = (n: number) => `2026-12-24T10:00:${String(n).padStart(2, "0")}.000000000Z`;
    if (name !== "shop-api-1") return [{ line: `${name} says hello`, stamp: at(1) }];
    const out = [
      { line: "2026-12-24T10:00:00.000Z ERROR 1 --- [main] c.shop.Orders : failed", stamp: at(0) },
      { line: "java.lang.IllegalStateException: no tea", stamp: at(0) },
      { line: "\tat com.corp.shop.Orders.take(Orders.java:12)", stamp: at(0) },
      { line: '{"level":"WARN","message":"low on tea"}', stamp: at(0) },
    ];
    for (let i = 1; i <= this.orders; i++) out.push({ line: `order ${i}`, stamp: at(i) });
    return out;
  }
  answer(command: string, p: Record<string, unknown>): unknown {
    this.asked.push([command, p]);
    const one = this.boxes.find((b) => b.container === p.container);
    switch (command) {
      case "containers.engine.info":
        return {
          engine: { host: "unix:///pretend.sock", kind: "docker", version: "28" },
          cpus: 8,
          memory_bytes: 8e9,
        };
      case "containers.list":
        return { containers: this.boxes };
      case "containers.stats":
        return {
          stats: (p.containers as string[]).map((container) => ({
            container,
            cpu_percent: 1.5,
            memory_bytes: 214_000_000,
            memory_limit_bytes: 512_000_000,
          })),
        };
      case "containers.logs": {
        const all = this.lines(String(p.container));
        const after = p.after as string | undefined;
        return { lines: after ? all.filter((l) => l.stamp > after) : all };
      }
      case "containers.inspect":
        return {
          id: "abc",
          image: one?.image,
          state: one?.state,
          exit_code: 0,
          started_at: "2026-12-24T08:00:00Z",
          restart_count: 0,
          command: "java -jar app.jar",
          ports: [{ container: "8080/tcp", host_port: 18080, connect: "127.0.0.1" }],
          env: [{ name: "DB_PASSWORD", value: "••••" }],
          mounts: [{ Type: "volume", Name: "data", Source: "/x", Destination: "/data", RW: true }],
          networks: ["shop_default"],
        };
      case "containers.stop":
        if (one) Object.assign(one, { state: "exited", status: "Exited (143) 1 second ago" });
        return {};
      case "containers.restart":
        if (one) Object.assign(one, { state: "running", status: "Up 1 second" });
        return {};
      case "containers.remove":
        this.boxes = this.boxes.filter((b) => b !== one);
        return {};
      case "containers.stock":
        return {
          images: [
            { id: "i1", short: "i1", tags: ["shop-api:1"], size_bytes: 2e8, used_by: ["shop-api-1"] },
            { id: "i2", short: "i2", tags: [], size_bytes: 1e8 },
          ],
          volumes: [{ name: "data", driver: "local", used_by: ["shop-api-1"] }],
          networks: [{ name: "bridge", driver: "bridge", built_in: true }],
          build_cache_bytes: 3e8,
        };
      case "containers.image.inspect":
        return {
          id: "i1",
          tags: ["shop-api:1"],
          size_bytes: 2e8,
          platform: "linux/arm64",
          command: "java -jar app.jar",
          ports: ["8080/tcp"],
          volumes: [],
          env: [],
          steps: [{ step: "RUN /bin/sh -c make # buildkit", size_bytes: 5e6 }],
        };
      default:
        return {};
    }
  }
}

async function openWith(page: Page, engine: Engine) {
  // The whole service is made up: only what this window asks has an answer.
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const reply = command.startsWith("containers.") && !engine.off
        ? { result: engine.answer(command, m.params.params ?? {}) }
        : /^(session|events)\./.test(command)
          ? { result: {} }
          : command === "file.read"
            ? { result: { text: FILE, binary: false, version: "1", size: FILE.length } }
            : command === "doc.open"
              ? { result: { ...SNAP, ...m.params.params } }
          : { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    openFolder("/pretend/shop");
    openView("containers", { singleton: true, where: "bottom" });
  });
}
const row = (page: Page, name: string) =>
  page
    .locator(".box-row")
    .filter({ has: page.locator(".box-name", { hasText: new RegExp(`^${name}$`) }) });
/** Pictures to look at, only when asked for. */
const picture = async (page: Page, name: string) => {
  const to = process.env.PICTURES;
  if (to) await page.screenshot({ path: `${to}/${name}.png` });
};

test("containers stand under their project and say how they are", async ({ page }) => {
  await openWith(page, new Engine());
  await expect(row(page, "shop")).toContainText("2 of 3 run");
  await expect(row(page, "broken")).toContainText("Ended with code 3, 5 minutes ago");
  await expect(row(page, "api")).toContainText("214 MB");
  await expect(row(page, "Others")).toBeVisible();
  await picture(page, "boxes");
  await row(page, "shop").locator(".box-fold").click();
  await expect(row(page, "api")).toBeHidden();
});

test("the log goes on without saying anything twice", async ({ page }) => {
  const engine = new Engine();
  await openWith(page, engine);
  await row(page, "api").click();
  const lines = page.locator(".run-line");
  await expect(lines).toHaveCount(7);
  engine.orders = 5;
  await expect(lines).toHaveCount(9);
  await expect(lines.last()).toContainText("order 5");
  await expect(page.locator(".out-level.error")).toContainText("1");
  await expect(page.locator(".out-level.warn")).toContainText("1");
  await picture(page, "log");
  // All of the project in one, each line with who said it.
  await row(page, "shop").click();
  await expect(page.locator(".log-from").first()).toBeVisible();
  await expect(page.locator(".run-out")).toContainText("shop-db-1 says hello");
  await expect(row(page, "shop")).toHaveAttribute("aria-selected", "true");
  await expect(row(page, "api")).toHaveAttribute("aria-selected", "false");
  await picture(page, "logs");
});

test("details, stop and start", async ({ page }) => {
  const engine = new Engine();
  await openWith(page, engine);
  await row(page, "db").click();
  await page.getByRole("button", { name: "Details" }).click();
  await expect(page.locator(".box-about")).toContainText("java -jar app.jar");
  await picture(page, "details");
  await page.locator(".run-main").getByRole("button", { name: "Stop" }).click();
  await expect(page.locator(".run-main .run-state")).toHaveText("Ended 1 second ago");
  await page.locator(".run-main").getByRole("button", { name: "Start", exact: true }).click();
  await expect(page.locator(".run-main .run-state")).toHaveText("Runs 1 second");
  await row(page, "api").click({ button: "right" });
  await expect(page.locator(".context-menu")).toContainText("Attach the debugger");
  await picture(page, "menu");
});

test("clean up takes only what is ticked, after a question", async ({ page }) => {
  const engine = new Engine();
  await openWith(page, engine);
  await expect(row(page, "api")).toBeVisible();
  await page.getByRole("button", { name: "Clean up" }).click();
  const remove = page.locator(".box-foot button");
  await expect(remove).toBeDisabled();
  await page.locator(".box-waste", { hasText: "shop-broken-1" }).locator("input").check();
  await picture(page, "clean");
  await remove.click();
  expect(engine.asked.some(([c]) => c === "containers.remove")).toBe(false);
  await page.getByRole("option", { name: /^Remove/ }).click();
  await expect(row(page, "broken")).toBeHidden();
  await expect(row(page, "api")).toBeVisible();
  const removed = engine.asked.filter(([c]) => /remove|clear/.test(c));
  expect(removed).toEqual([["containers.remove", { container: "shop-broken-1" }]]);
});

test("an image tells how it was built", async ({ page }) => {
  await openWith(page, new Engine());
  await page.getByRole("button", { name: "Images" }).click();
  await row(page, "shop-api:1").click();
  await expect(page.locator(".box-about")).toContainText("RUN make");
  await picture(page, "image");
});

test("a compose file starts its services from the code", async ({ page }) => {
  await openWith(page, new Engine());
  await page.evaluate(async () => {
    const { openView } = await import("/src/core/layout.ts" as string);
    openView("editor", { props: { root: "/pretend/shop", path: "compose.yaml" }, where: "main" });
  });
  await expect(page.locator(".cm-box")).toHaveCount(3);
  await page.locator(".cm-box").nth(1).click();
  await expect(page.locator(".context-menu")).toContainText("Build and start api");
  await picture(page, "code");
});

test("hidden it asks nothing; an engine that comes back is found", async ({ page }) => {
  const engine = new Engine();
  await openWith(page, engine);
  await row(page, "api").click();
  await expect(page.locator(".run-line")).toHaveCount(7);
  const hide = page.locator("button[aria-label^=Hide], button[title^=Hide]").last();
  await hide.click();
  await expect(row(page, "api")).toBeHidden();
  await page.waitForTimeout(1200);
  const asked = engine.asked.length;
  await page.waitForTimeout(3500);
  expect(engine.asked.length).toBe(asked);
  await page.evaluate(async () => {
    const { openView } = await import("/src/core/layout.ts" as string);
    openView("containers", { singleton: true, where: "bottom" });
  });
  engine.off = true;
  await expect(page.getByText("No container engine answers")).toBeVisible({ timeout: 9000 });
  engine.off = false;
  await expect(row(page, "api")).toBeVisible({ timeout: 9000 });
});
