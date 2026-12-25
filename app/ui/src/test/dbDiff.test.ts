import { expect, test } from "vitest";
import type { Detail } from "../core/db";
import { columnType, compare, createTable } from "../core/dbDiff";
import type { Entity, Field } from "../core/dbEntity";
import { draft, nextVersion, type Row, steps } from "../core/dbMigrate";

const field = (name: string, type: string, more: Partial<Field> = {}): Field => ({
  name,
  column: { name: name.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`), exact: false },
  type,
  kind: "value",
  id: false,
  table: 0,
  to: null,
  key: null,
  mapped: null,
  stored: "",
  constants: [],
  length: null,
  precision: null,
  scale: null,
  required: false,
  unique: false,
  definition: null,
  large: false,
  converted: false,
  generated: "",
  line: 0,
  source: null,
  ...more,
});
const entity = (fields: Field[], more: Partial<Entity> = {}): Entity => ({
  name: "Order",
  schema: null,
  tables: [{ name: "orders", exact: false }],
  several: null,
  place: { root: "/r", path: "Order.java", line: 1, label: "Order" } as Entity["place"],
  fields,
  notes: [],
  indexes: [],
  module: null,
  ...more,
});
const col = (name: string, type: string, size = 0, more = {}) => ({
  name,
  type,
  size,
  scale: 0,
  null: true,
  default: null,
  note: null,
  ...more,
});
const table = (columns: Detail["columns"], more: Partial<Detail> = {}): Detail => ({
  columns,
  key: ["id"],
  refers: [],
  referred: [],
  indexes: [],
  create: "",
  ...more,
});
const id = field("id", "Long", { id: true, required: true, generated: "sequence" });
const db = { engine: "postgresql", quote: '"', name: "orders" };
const key = () => id;
const idCol = col("id", "bigserial", 19, { null: false });
const say = (e: Entity, d: Detail, engine = "postgresql") =>
  compare(e, 0, d, { ...db, engine }, key).map((x) => [x.text, ...x.sql]);

test("a table that has what the code has says nothing, in both languages", () => {
  const d = table([
    idCol,
    col("code", "varchar", 40, { null: false }),
    col("n", "int4", 10),
    col("at", "timestamptz", 35),
    col("ok", "bool", 1),
    col("total", "numeric", 38, { scale: 2 }),
    col("level", "int2", 5),
    col("odd", "jsonb"),
  ]);
  for (const [text, int, bool] of [
    ["String", "Integer", "Boolean"],
    ["String?", "Int?", "Boolean?"],
  ] as const)
    expect(
      say(
        entity([
          id,
          field("code", text, { length: 40, required: true }),
          field("n", int),
          field("at", "java.time.Instant"),
          field("ok", bool),
          field("total", "BigDecimal"),
          field("level", "Level", { stored: "number" }),
          field("odd", "Map<String, Object>", { converted: true }),
        ]),
        d,
      ),
    ).toEqual([]);
});

test("what the table lacks, holds otherwise or has no index for", () => {
  const e = entity(
    [
      id,
      field("code", "String", { length: 40, required: true }),
      field("placedAt", "LocalDateTime"),
      field("total", "Long"),
      field("customer", "Customer", {
        kind: "one",
        key: "id",
        column: { name: "customer_id", exact: false },
      }),
    ],
    { indexes: [{ columns: ["placed_at"], unique: false }] },
  );
  const d = table([
    idCol,
    col("code", "varchar", 20),
    col("total", "int4", 10),
    col("customer_id", "int8", 19),
    col("region", "varchar", 9, { null: false }),
  ]);
  expect(say(e, d)).toEqual([
    [
      "code holds 20 characters, code may have 40",
      "alter table orders alter column code type varchar(40);",
    ],
    ["code may be empty, code may not", "alter table orders alter column code set not null;"],
    [
      "The table has no column placed_at for placedAt",
      "alter table orders add column placed_at timestamp(6);",
    ],
    ["total is int4, but total is Long", "alter table orders alter column total type bigint;"],
    [
      "There is no index on placed_at, which the code asks for",
      "create index ix_orders_placed_at on orders (placed_at);",
    ],
    [
      "customer_id leads to another table and has no index",
      "create index ix_orders_customer_id on orders (customer_id);",
    ],
    ["region needs a value, but Order has no property for it: new rows are refused"],
  ]);
  expect(say(e, d, "mysql")[0]?.[1]).toBe("alter table orders modify column code varchar(40);");
  expect(say(e, d, "oracle")[2]?.[1]).toBe("alter table orders add placed_at timestamp(6);");
  expect(say(e, d, "sqlserver")[1]?.[1]).toBe(
    "alter table orders alter column code varchar(40) not null;",
  );
});

test("a table that is not there", () => {
  const e = entity([
    id,
    field("code", "String", { required: true, unique: true }),
    field("customer", "Customer", {
      kind: "one",
      key: "id",
      column: { name: "customer_id", exact: false },
    }),
  ]);
  expect(createTable(e, 0, db, key)).toEqual([
    "-- The sequence Hibernate 6 asks for new keys; another name or step is in @SequenceGenerator.\ncreate sequence orders_seq start with 1 increment by 50;",
    "create table orders (\n  id bigint not null,\n  code varchar(255) not null unique,\n  customer_id bigint,\n  primary key (id)\n);",
    "create index ix_orders_customer_id on orders (customer_id);",
  ]);
  expect(columnType(field("a", "UUID"), "mysql", key)).toBe("binary(16)");
  expect(columnType(field("a", "Money"), "mysql", key)).toBe(null);
});

test("the next version follows the last one", () => {
  expect(nextVersion([])).toBe("1");
  expect(nextVersion(["1", "10", "9"])).toBe("11");
  expect(nextVersion(["001", "002"])).toBe("003");
  expect(nextVersion(["1_2", "1_10"])).toBe("1_11");
  const now = new Date("2026-12-25T10:11:12Z");
  expect(nextVersion(["20240101120000"], now)).toBe("20261225101112");
  const f = (version: string, path: string, name = "ann") => ({
    path,
    kind: "changeset" as const,
    version,
    name,
    checksum: null,
    line: 0,
  });
  const set = {
    tool: "liquibase" as const,
    dir: "c",
    files: [f("1", "c/001-a.xml"), f("2", "c/002-b.xml")],
  };
  expect(draft(set, "change orders", "select 1;")).toEqual({
    path: "c/003-change_orders.sql",
    text: "--liquibase formatted sql\n\n--changeset ann:3\nselect 1;\n",
  });
  expect(draft({ tool: "flyway", dir: "m", files: [] }, "create Payment", "", ["4"]).path).toBe(
    "m/V5__create_payment.sql",
  );
});

test("files and history of Flyway together", () => {
  const file = (version: string, name: string, checksum: number, kind = "versioned") => ({
    path: `V${version}`,
    kind: kind as "versioned",
    version,
    name,
    checksum,
    line: 0,
  });
  const row = (version: string | null, description: string, checksum: number, more = {}): Row => ({
    version,
    description,
    type: "SQL",
    checksum: `${checksum}`,
    success: "t",
    installed_on: null,
    execution_time: "3",
    ...more,
  });
  const files = [
    file("1", "a", 1),
    file("2_1", "b", 22),
    file("2_2", "late", 9),
    file("3", "c", 3),
    file("4", "d", 4),
    file("", "views", 6, "repeatable"),
  ];
  const all = steps({ tool: "flyway", files }, [
    row("1", "a", 1),
    row("2.1", "b", 2),
    row("2.5", "other", 2),
    row("3", "c", 3, { success: "f" }),
    row(null, "views", 5),
  ]);
  expect(all.map((s) => [s.version, s.state])).toEqual([
    ["", "waits"],
    ["4", "waits"],
    ["3", "failed"],
    ["2.5", "gone"],
    ["2.2", "late"],
    ["2.1", "changed"],
    ["1", "ran"],
  ]);
  expect(steps({ tool: "flyway", files }, null).every((s) => s.state === "waits")).toBe(true);
  const taken = steps({ tool: "flyway", files: files.slice(0, 2) }, [
    row("2", "<< Flyway Baseline >>", 0, { type: "BASELINE", checksum: null }),
  ]);
  expect(taken.map((s) => s.state)).toEqual(["waits", "before"]);
});
