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
      case "db.test":
        return { product: "PostgreSQL", version: "17.5", ms: 12 };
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
        return { columns: COLUMNS, rows: ROWS(0, 100), more: true, ms: 3 };
      case "db.more":
        return { rows: ROWS(100, 500), more: false };
      case "db.objects":
        return {
          objects: [
            { kind: "function", name: "left_of", note: "(p_item bigint) integer" },
            { kind: "sequence", name: "orders_id_seq", note: "orders.id" },
          ].map((o) => ({ schema: "shop", of: null, key: null, ...o })),
          refused: [],
        };
      case "db.parts":
        return {
          constraints: [
            { name: "orders_pkey", kind: "primary key", text: "PRIMARY KEY (id)" },
            { name: "paid", kind: "check", text: "CHECK (total > 0)" },
          ],
          triggers: [{ name: "told", note: "tell()", text: "CREATE TRIGGER told" }],
          made: null,
        };
      case "db.object":
        return {
          parameters: [{ name: "p_item", way: "in", type: "bigint", default: "" }],
          facts: [["Gives", "integer"]],
          made: "create function left_of",
          refused: [],
        };
      case "db.statements": {
        const sql = String(p.sql);
        return {
          statements: [...sql.matchAll(/(select|delete|selct)[^;]*/g)].map((m) => ({
            from: m.index,
            to: m.index + m[0].length,
            kind: m[1],
            runs: true,
          })),
        };
      }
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
  await openView(page, last);
}
async function openView(page: Page, last: string) {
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
const table = (page: Page, name: RegExp) => view(page).getByRole("treeitem", { name });
const cell = (page: Page, row: number, col: number) =>
  view(page).locator(".db-line").nth(row).getByRole("gridcell").nth(col);
const foot = (page: Page) => view(page).locator(".db-foot");

test("rows come as one scrolls; a foreign key leads to its row", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await table(page, /orders/).click();
  await expect(foot(page)).toContainText("100 rows");
  expect(daemon.of("db.query")[0]).toMatchObject({ limit: 100 });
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
  await expect(foot(page)).toContainText("100 rows");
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
  await expect(foot(page)).toContainText("100 rows");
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
  await expect(foot(page)).toContainText("100 rows");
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

test("what cannot be opened says what to do, once, with the driver's words below", async ({
  page,
}) => {
  const daemon = new Daemon();
  daemon.broken["db.open"] = "there is no database file `shop.db` in /pretend/shop";
  await openWith(page, daemon, DEV.id);
  const said = view(page).getByRole("alert");
  await expect(said).toContainText("dev cannot be opened");
  await expect(said).toContainText("There is no database file at this place");
  await expect(said).not.toContainText("/pretend/shop");
  await button(page, "Details").click();
  await expect(said).toContainText("in /pretend/shop");
  // The list is read anew: that is no reason to try again by itself.
  await page.evaluate(async () => {
    const { refresh } = await import("/src/core/db.ts" as string);
    await refresh();
    await refresh();
  });
  expect(daemon.of("db.open")).toHaveLength(1);
  delete daemon.broken["db.open"];
  await button(page, "Try again").click();
  await expect(table(page, /orders/)).toBeVisible();
});

test("a result that was let go is read again as far as it was", async ({ page }) => {
  const daemon = new Daemon();
  const old = daemon.answer.bind(daemon);
  let end = 0;
  let gone = false;
  daemon.answer = (command, p) => {
    const was = old(command, p);
    // The daemon gives 5,000 rows at the most, whatever is asked.
    const n = Math.min(Number(p.limit ?? 500), 5000);
    if (command === "db.query") {
      end = n;
      gone = false;
      return { columns: COLUMNS, rows: ROWS(0, n), more: true, ms: 1 };
    }
    if (command === "db.more") {
      if (gone) throw new Error("the result was closed; run the query again");
      end += n;
      return { rows: ROWS(end - n, n), more: true };
    }
    return was;
  };
  await openWith(page, daemon, DEV.id);
  const seen = await page.evaluate(async (id) => {
    const { Reader } = await import("/src/core/dbRead.ts" as string);
    const r = new Reader(id);
    await r.read("select 1");
    await r.next(5000);
    await r.next(1000);
    (window as unknown as { r: unknown }).r = r;
    return r.rows().length;
  }, DEV.id);
  expect(seen).toBe(6100);
  gone = true;
  const after = await page.evaluate(async () => {
    const r = (window as unknown as { r: { next(): Promise<boolean>; rows(): string[][] } }).r;
    const first = r.rows()[0];
    const ok = await r.next();
    const rows = r.rows();
    return [ok, rows.length >= 6100, new Set(rows.map((x) => x[0])).size === rows.length, rows[0] === first];
  });
  expect(after).toEqual([true, true, true, true]);
});

test("the statement at the cursor stays the one that runs when the pane comes back", async ({
  page,
}) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await button(page, "Query").click();
  const text = view(page).locator(".cm-content");
  await text.click();
  await page.keyboard.type("select 1;\nselect 2");
  const ran = async () => {
    await button(page, "Run").click();
    return daemon.of("db.statement").at(-1)?.at;
  };
  await expect.poll(ran).toBe(18);
  await button(page, "Tables").click();
  await expect(text).toHaveCount(0);
  await button(page, "Query").click();
  await expect.poll(ran).toBe(18);
});

test("a connection is written by its parts and tried before it is saved", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await button(page, "Connections").click();
  await button(page, "Write one by hand").click();
  const v = view(page);
  // It has nothing to do with the one that was looked at before.
  await expect(v.locator(".db-head")).toHaveText("New connection");
  const box = (name: string) => v.getByLabel(name, { exact: true });
  await box("Database").fill("core");
  await expect(box("Address")).toHaveValue("jdbc:postgresql://localhost:5432/core");
  await expect(box("Name")).toHaveAttribute("placeholder", "core local");
  await box("Password").fill("typed");
  await button(page, "Test connection").click();
  await expect(v.getByRole("status")).toHaveText("Connected: PostgreSQL 17.5, 12 ms");
  expect(daemon.of("db.test")[0]).toMatchObject({
    connection: { id: "", url: "jdbc:postgresql://localhost:5432/core" },
    password: "typed",
  });
  expect(daemon.of("db.save")).toHaveLength(0);
  // What was said counts only for what stood there.
  await box("Host").fill("db.example.org");
  await expect(v.getByRole("status")).toHaveText("");
  daemon.broken["db.test"] = "Connection to db.example.org:5432 refused.";
  await button(page, "Test connection").click();
  await expect(v.getByRole("alert")).toContainText("Nothing answers at this address");
  // Another kind keeps the place, with its own usual port.
  await v.getByRole("button", { name: /^Type/ }).click();
  await page.getByRole("menu").getByText("SQL Server").click();
  await expect(box("Address")).toHaveValue(
    "jdbc:sqlserver://db.example.org:1433;databaseName=core",
  );
  // The fields stay while the address is typed, and go when it says more.
  await box("Address").fill("");
  await expect(box("Host")).toBeVisible();
  await box("Address").fill("jdbc:postgresql://a:1,b:2/core");
  await box("User").click();
  await expect(box("Host")).toHaveCount(0);
});

test("the tree has more than tables, and opens what is asked for", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const v = view(page);
  await button(page, "Open Functions").click();
  await button(page, "Open left_of").click();
  await expect(table(page, /^p_item/)).toContainText("bigint");
  await table(page, /left_of/).click();
  await expect(v.locator(".db-main")).toContainText("Gives");
  await expect(v.locator(".db-main")).toContainText("create function left_of");
  await button(page, "Call it…").click();
  await expect(v.locator(".cm-content").first()).toContainText("select shop.left_of(:p_item);");
  await button(page, "Tables").click();
  // Nothing of a table is read before it is opened.
  expect(daemon.of("db.table")).toHaveLength(0);
  await button(page, "Open orders").click();
  await expect(table(page, /customer_id/)).toBeVisible();
  await button(page, "Open Constraints").click();
  await table(page, /paid/).click();
  await expect(v.locator(".db-main")).toContainText("CHECK (total > 0)");
  await v.getByLabel("Find in the database").fill("seq");
  await expect(v.getByRole("treeitem")).toHaveCount(2);
  await expect(table(page, /orders_id_seq/)).toBeVisible();
});

test("each query book has its own text and rows; each statement its sign", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const v = view(page);
  await button(page, "Query").click();
  const text = v.locator(".cm-content:visible");
  await text.click();
  await page.keyboard.type("select 1;\nselct 2;\nselect 3");
  const sign = v.locator(".db-run-mark:visible");
  // The word that is none has no sign.
  await expect(sign).toHaveCount(2);
  await sign.nth(1).click();
  await expect(foot(page)).toContainText("100 rows");
  expect(daemon.of("db.statement").at(-1)?.at).toBe(19);
  await button(page, "New query").click();
  await expect(v.getByRole("tab", { name: "Query 2" })).toHaveAttribute("aria-selected", "true");
  await expect(v.getByRole("grid")).toHaveCount(0);
  await text.fill("select 4");
  await v.getByRole("tab", { name: "Query 2" }).dblclick();
  await v.getByLabel("Name of the query").fill("late orders");
  await page.keyboard.press("Enter");
  await v.getByRole("tab", { name: "Query 1" }).click();
  await expect(text).toContainText("select 3");
  await expect(v.getByRole("grid")).toBeVisible();
  await button(page, "Close late orders").click();
  await expect(v.getByRole("tab")).toHaveCount(1);
  await page.getByRole("button", { name: "Open it again" }).first().click();
  await expect(text).toContainText("select 4");
  await page.reload();
  await openView(page, DEV.id);
  await button(page, "Query").click();
  await expect(v.getByRole("tab", { name: "late orders" })).toBeVisible();
});

test("rows are saved and copied in the form one asks for", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const pick = async (what: string, form: string) => {
    await button(page, "Export").click();
    await page.getByRole("menu").getByText(what, { exact: true }).click();
    await page.getByRole("menu").getByText(form, { exact: true }).click();
  };
  await table(page, /orders/).click();
  await expect(foot(page)).toContainText("100 rows");
  // In a browser the rest is read here first.
  const file = page.waitForEvent("download");
  await pick("Save all rows to a file", "Markdown table");
  expect((await file).suggestedFilename()).toBe("orders.md");
  await expect(foot(page)).toContainText("600 rows");
  // In the app the daemon does it, and the finished file goes where one said.
  const said: string[][] = [];
  await page.exposeFunction("said", (...a: string[]) => void said.push(a));
  await page.evaluate(() => {
    const w = window as unknown as Record<string, unknown>;
    w.__TAURI__ = {
      core: {
        invoke: async (c: string, a: { name?: string; from?: string; to?: string }) => {
          await (w.said as (...x: string[]) => Promise<void>)(c, a.from ?? "", a.to ?? "");
          return c === "choose_place" ? `/pretend/${a.name}` : null;
        },
      },
    };
  });
  const old = daemon.answer.bind(daemon);
  let looks = 0;
  daemon.answer = (command, p) => {
    if (command === "db.export") old(command, p);
    if (command === "db.export") return { export: 4 };
    if (command !== "db.exports") return old(command, p);
    looks++;
    const e = { id: 4, conn: DEV.id, name: "orders.csv", to: "/pretend/orders.csv" };
    const now = { rows: 2_000_000, state: looks < 4 ? "runs" : "done", file: "/cache/4" };
    return { exports: [{ ...e, ...now, why: null, ms: 9000 }] };
  };
  await button(page, "Read again").click();
  await expect(foot(page)).toContainText("more as you scroll");
  await pick("Save all rows to a file", "CSV");
  await expect(page.locator(".statusbar")).toContainText("orders.csv, 2,000,000 rows");
  await expect(page.getByText("2,000,000 rows saved to /pretend/orders.csv.").first()).toBeVisible();
  expect(daemon.of("db.export")[0]).toMatchObject({ form: "csv", file: "orders.csv" });
  expect(said.at(-1)).toEqual(["keep_file", "/cache/4", "/pretend/orders.csv"]);
  await expect(page.locator(".statusbar")).not.toContainText("orders.csv");
});
