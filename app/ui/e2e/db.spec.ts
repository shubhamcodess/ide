import { expect, type Page, test } from "@playwright/test";

/** Databases that are made up: nothing here reaches a real one. */
const conn = (id: string, name: string, more: object = {}) => ({
  id,
  name,
  from: "own",
  of: "",
  profile: null,
  running: false,
  engine: "postgresql",
  engine_name: "PostgreSQL",
  url: "jdbc:postgresql://localhost:5432/shop",
  user: "me",
  password: true,
  local: true,
  writes: false,
  writes_locked: false,
  production: false,
  color: null,
  missing: [],
  in_memory: false,
  file: null,
  open: false,
  own: { id, name, url: "", writes: false },
  ...more,
});
const DEV = conn("own|dev", "dev", { writes: true });
const READ = conn("own|stage", "stage");
const LIVE = conn("own|live", "shop-live", { writes: true, production: true, color: "#d93025" });
const MEM = conn("run|till|spring.datasource", "till", {
  engine: "h2",
  url: "jdbc:h2:mem:till",
  in_memory: true,
  from: "run",
  of: "till",
  own: null,
});
const column = (name: string, type: string) => ({
  name,
  type,
  size: 0,
  scale: 0,
  null: true,
  default: null,
  note: null,
});
const COLUMNS = [
  { name: "id", type: "int8", kind: "number", table: "orders" },
  { name: "customer_id", type: "int8", kind: "number", table: "orders" },
  { name: "status", type: "text", kind: "text", table: "orders" },
  { name: "detail", type: "jsonb", kind: "text", table: "orders" },
];
const ROWS = (from: number, n: number) =>
  Array.from({ length: n }, (_, i) => [
    String(9_007_199_254_740_000n + BigInt(from + i)),
    "7",
    from + i ? "NEW" : null,
    '{"city": "Pune"}',
  ]);
type P = Record<string, unknown>;

class Daemon {
  connections = [DEV, READ, LIVE, MEM];
  asked: [string, P][] = [];
  broken: Record<string, string> = {};
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): unknown {
    this.asked.push([command, p]);
    const broken = this.broken[command];
    if (broken) throw new Error(broken);
    switch (command) {
      case "db.list":
        return { connections: this.connections, helper: null, notes: [] };
      case "db.open":
        return {
          product: "PostgreSQL",
          version: "17",
          driver: "42",
          schema: "shop",
          catalog: null,
          quote: '"',
          engine: "postgresql",
        };
      case "db.tables":
        return {
          tables: ["customer", "orders"].map((name) => ({
            schema: "shop",
            name,
            kind: "TABLE",
            note: null,
          })),
          more: false,
        };
      case "db.table":
        return {
          columns:
            p.table === "orders"
              ? COLUMNS.map((c) => column(c.name, c.type))
              : [column("id", "int8"), column("name", "text")],
          key: ["id"],
          refers:
            p.table === "orders"
              ? [{ name: "fk", schema: "shop", table: "customer", column: "customer_id", to: "id" }]
              : [],
          referred: [],
          indexes: [],
          create: `create table shop.${p.table} ();\n`,
        };
      case "db.query":
        return { columns: COLUMNS, rows: ROWS(0, 500), more: true, ms: 3 };
      case "db.more":
        return { rows: ROWS(500, 100), more: false };
      case "db.write":
        return { changed: [1], ms: 2 };
      case "db.statement": {
        const sql = String(p.sql);
        return {
          count: sql.trim() ? 1 : 0,
          from: 0,
          to: sql.length,
          sql,
          params: [...sql.matchAll(/:(\w+)/g)].map((m) => m[1]),
          kind: /^\w+/.exec(sql)?.[0] ?? "",
          reads: /^select/i.test(sql),
          all_rows: /^delete/i.test(sql) && !/where/i.test(sql),
        };
      }
      default:
        return {};
    }
  }
}

async function openWith(page: Page, daemon: Daemon, last = DEV.id) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? {}) as P;
      let reply: object;
      if (command.startsWith("db."))
        reply = await Promise.resolve()
          .then(() => daemon.answer(command, p))
          .then(
            (result) => ({ result }),
            (e: Error) => ({ error: { code: -32000, message: e.message } }),
          );
      else if (/^(session|events)\./.test(command)) reply = { result: {} };
      else reply = { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async (last) => {
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    const { choose } = await import("/src/core/db.ts" as string);
    openFolder("/pretend/shop");
    choose(last);
    openView("database", { singleton: true, where: "main" });
  }, last);
}
const view = (page: Page) => page.locator(".db-view");
const button = (page: Page, name: string) =>
  view(page).getByRole("button", { name, exact: true });
const table = (page: Page, name: RegExp) => view(page).getByRole("option", { name });
const cell = (page: Page, row: number, col: number) =>
  view(page).locator(".db-line").nth(row).getByRole("gridcell").nth(col);
const foot = (page: Page) => view(page).locator(".db-foot");

test("rows come as one scrolls; a foreign key leads to its row", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await table(page, /orders/).click();
  await expect(foot(page)).toContainText("500 rows");
  expect(await view(page).locator(".db-line").count()).toBeLessThan(80);
  await view(page)
    .getByRole("grid")
    .evaluate((g) => g.scrollTo(0, g.scrollHeight));
  await expect(foot(page)).toContainText("600 rows");
  await view(page)
    .getByRole("grid")
    .evaluate((g) => g.scrollTo(0, 0));
  // Long numbers keep every digit.
  await expect(view(page).locator(".db-line").nth(1)).toContainText("9007199254740001");
  await view(page).getByRole("columnheader", { name: /status/ }).click();
  await expect.poll(() => String(daemon.of("db.query").at(-1)?.sql)).toContain('order by "status"');
  await cell(page, 0, 0).click();
  if (!(await button(page, "Go to customer").isVisible())) await button(page, "Form").click();
  await button(page, "Go to customer").click();
  await expect
    .poll(() => String(daemon.of("db.query").at(-1)?.sql))
    .toBe('select * from "shop"."customer"\nwhere ("id" = 7\n)');
});

test("a changed cell is a statement that is shown before it runs", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await table(page, /orders/).click();
  await cell(page, 1, 2).dblclick();
  const box = view(page).getByLabel("New value of status");
  await box.fill("it's paid");
  await box.press("Enter");
  await expect(foot(page)).toContainText("1 row changed here, not in the database yet");
  expect(daemon.of("db.write")).toHaveLength(0);
  await button(page, "Show the statements").click();
  const plan = view(page).getByLabel("What will run");
  const sql = `update "shop"."orders" set "status" = 'it''s paid' where "id" = 9007199254740001`;
  await expect(plan).toContainText(sql);
  await button(page, "Run 1 statement").click();
  await expect.poll(() => daemon.of("db.write")).toHaveLength(1);
  expect(daemon.of("db.write")[0]).toMatchObject({ id: DEV.id, statements: [sql], rows: 1 });
  // By its key the row stays where it was.
  await expect.poll(() => String(daemon.of("db.query").at(-1)?.sql)).toContain('order by "id"');
  await expect(foot(page)).toContainText("500 rows");
});

test("a refused change keeps what was typed", async ({ page }) => {
  const daemon = new Daemon();
  daemon.broken["db.write"] = "ERROR: value too long for type character varying(3)";
  await openWith(page, daemon);
  await table(page, /orders/).click();
  await cell(page, 1, 2).dblclick();
  await view(page).getByLabel("New value of status").fill("long");
  await page.keyboard.press("Enter");
  await button(page, "Show the statements").click();
  await button(page, "Run 1 statement").click();
  await expect(view(page).getByRole("alert")).toContainText("Value too long for type");
  await expect(cell(page, 1, 2)).toHaveText("long");
  await button(page, "Drop my changes").click();
  await expect(cell(page, 1, 2)).toHaveText("NEW");
});

test("in production nothing is changed before its name is typed", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon, LIVE.id);
  await expect(view(page)).toContainText("Production");
  await button(page, "Query").click();
  await view(page).locator(".cm-content").fill("delete from orders where id = 1");
  await button(page, "Run").click();
  const box = view(page).getByLabel("Type shop-live to confirm");
  await box.fill("shop");
  await box.press("Enter");
  expect(daemon.of("db.write")).toHaveLength(0);
  // Leaving is a no.
  await box.press("Escape");
  await expect(box).toBeHidden();
  expect(daemon.of("db.write")).toHaveLength(0);
  await button(page, "Run").click();
  await box.fill("shop-live");
  await box.press("Enter");
  await expect(foot(page)).toContainText("1 row changed");
  expect(daemon.of("db.write")).toHaveLength(1);
  expect(daemon.of("db.write")[0]).toMatchObject({ confirm: "shop-live", all_rows: false });
});

test("read only means that no cell opens and no change runs", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon, READ.id);
  await table(page, /orders/).click();
  await expect(foot(page)).toContainText("500 rows");
  await cell(page, 1, 2).dblclick();
  await expect(view(page).getByLabel("New value of status")).toHaveCount(0);
  await button(page, "Query").click();
  await view(page).locator(".cm-content").fill("delete from orders");
  await button(page, "Run").click();
  await expect(view(page).getByRole("alert")).toContainText("This DELETE changes something");
  expect(daemon.of("db.write")).toHaveLength(0);
});

test("a parameter is asked for once, and a failure takes the old rows away", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await button(page, "Query").click();
  const text = view(page).locator(".cm-content");
  await text.fill("select * from orders where id = :id");
  await button(page, "Run").click();
  await expect(view(page).getByLabel("Parameters")).toBeVisible();
  expect(daemon.of("db.query")).toHaveLength(0);
  await page.keyboard.type("5");
  await page.keyboard.press("Enter");
  await expect(foot(page)).toContainText("500 rows");
  expect(daemon.of("db.query")[0]).toMatchObject({ values: { id: "5" } });
  await button(page, "Plan").click();
  await expect.poll(() => String(daemon.of("db.query").at(-1)?.sql)).toMatch(/^explain select/);
  expect(daemon.of("db.query").at(-1)).toMatchObject({ values: { id: "5" } });
  daemon.broken["db.query"] = 'ERROR: relation "nope" does not exist\n  Position: 15';
  await text.fill("select * from nope");
  await button(page, "Run").click();
  await expect(view(page).getByRole("alert")).toContainText('Relation "nope" does not exist');
  await expect(view(page).getByRole("grid")).toHaveCount(0);
});

test("a database in the memory of its service says so and is not tried", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon, MEM.id);
  await expect(view(page)).toContainText("nobody else can reach it");
  expect(daemon.of("db.open")).toHaveLength(0);
});
