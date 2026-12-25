import { expect, test } from "vitest";
import type { Detail, Table } from "../core/db";
import { inFile, inSql, named, sqlFile, sqlIn, wrongIn } from "../core/sqlText";

const table = (name: string, schema = "shop"): Table => ({
  schema,
  name,
  kind: "TABLE",
  note: null,
});
const tables = [table("orders"), table("customer"), table("order_item")];
const COLUMNS: Record<string, string> = {
  orders: "id code status total customer_id placed_at",
  customer: "id full_name active",
  order_item: "id order_id product",
};
const detail = (t: Table) =>
  ({
    columns: (COLUMNS[t.name] ?? "").split(" ").map((name) => ({ name })),
  }) as unknown as Detail;
const wrong = (sql: string) =>
  wrongIn(sql, { name: "db", tables, detail }).wrong.map((w) => sql.slice(w.from, w.to));

test("SQL is found in the texts of both languages", () => {
  const java = `// "select a from b"
class A { String a = "select id " + "from orders";
 String b = "Select a file"; char c = '"'; String d = """
   update orders set code = ?
   """; @Query("from Order o") x(); @Query(value = "select 1 from x", nativeQuery = true) y();
 @Query(nativeQuery = true, value = "select 2 from x") z(); String e = "delete from orders where " + w; }`;
  const all = sqlIn(java, false);
  expect(all.map((s) => [s.text.trim(), s.jpql, s.open])).toEqual([
    ["select id from orders", false, false],
    ["update orders set code = ?", false, false],
    ["from Order o", true, false],
    ["select 1 from x", false, false],
    ["select 2 from x", false, false],
    ["delete from orders where", false, true],
  ]);
  const first = all[0];
  if (!first) throw new Error("none");
  const at = first.text.indexOf("orders");
  const [[from, to] = [0, 0]] = inFile(first, at, at + 6);
  expect(java.slice(from, to)).toBe("orders");
  expect(inSql(first, from)).toBe(at);
  expect(inFile(first, 7, 14).length).toBe(2);
  const kotlin =
    'val a = "select * from $table"; val b = """select id from orders where a = \'\\$x\'"""';
  expect(sqlIn(kotlin, true).map((s) => s.open)).toEqual([true, false]);
});

test("parameters without a name get one", () => {
  expect(named("select '?' from a where b = ? and c = ? -- ?")).toBe(
    "select '?' from a where b = :p1 and c = :p2 -- ?",
  );
  expect(named("a = ?2")).toBe("a = :p2");
});

test("names that the database does not have are marked", () => {
  expect(wrong("select * from ordrs")).toEqual(["ordrs"]);
  expect(wrong("select o.id, o.cod from shop.orders o join custmer c on c.id = o.x")).toEqual([
    "custmer",
    "cod",
    "x",
  ]);
  expect(wrong("insert into orders (id, cod) values (1, 'a')")).toEqual(["cod"]);
  expect(wrong("update orders set stats = 'A' where id = 1")).toEqual(["stats"]);
  expect(wrong("select id, totl from orders where code = 'x'")).toEqual(["totl"]);
  expect(wrong("select a.id from orders a, custmer b")).toEqual(["custmer"]);
});

test("what is right or not surely wrong is left alone", () => {
  for (const sql of [
    "select count(*) n, status s from orders group by status order by n desc limit 5",
    "select extract(year from placed_at) y, trim(both from code) from orders",
    "with big as (select id from orders) select b.id, b.thing from big b",
    "with big(a, b) as (select id, code from orders) select a from big",
    "select x.a from (select id a from orders) x join customer c on c.id = x.a",
    "select * from generate_series(1, 3) g, pg_class k where g.a = k.b",
    "select code::text, date '2026-01-01', total * 2 from orders where status is distinct from 'A'",
    "select o.ctid from orders o where exists (select 1 from order_item i where i.order_id = o.id)",
    "insert into orders (id) values (1) on conflict (id) do update set code = excluded.code",
    "insert into orders select * from orders",
    "create table fresh (a int); select a from fresh",
    "select id from other.thing",
    "select id from orders where status = :status and code = ? for update skip locked",
    "delete from orders where placed_at < now() - interval '1 day'",
    'select "Odd" from orders',
    "select sum(total) over (partition by customer_id order by id rows between unbounded preceding and current row) from orders",
    "select case when total > 1 then 'a' else 'b' end kind from orders",
    "select cast(total as varchar) from orders",
  ])
    expect(wrong(sql), sql).toEqual([]);
  expect(sqlFile("a").to).toBe(1);
});
