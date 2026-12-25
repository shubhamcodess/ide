import { expect, test } from "vitest";
import { filled, inShort, laidOut, oneByOne, SqlLog, together } from "../core/sqlLog";

const at = 1_000_000;
let n = 0;
const boot = (thread: string, logger: string, message: string, ms = 0) => ({
  n: ++n,
  at_ms: at + ms,
  text: `2026-12-25T10:00:00.000+05:30 DEBUG 77 --- [shop] [${thread.padStart(15)}] ${logger} : ${message}`,
});
const SERVLET = "o.s.web.servlet.DispatcherServlet       ";

test("statements stand with their values under their request", () => {
  const log = new SqlLog();
  log.feed([
    boot("nio-8080-exec-1", SERVLET, 'GET "/orders?city=Pune", parameters={masked}'),
    boot("nio-8080-exec-2", SERVLET, 'POST "/orders", parameters={}'),
    boot(
      "nio-8080-exec-1",
      "org.hibernate.SQL                       ",
      "select o1_0.id from orders o1_0 where o1_0.city=? and o1_0.at>? and o1_0.note='?'",
    ),
    boot("nio-8080-exec-2", "org.hibernate.SQL", "insert into orders (code,id) values (?,?)"),
    boot(
      "nio-8080-exec-1",
      "org.hibernate.orm.jdbc.bind",
      "binding parameter (1:VARCHAR) <- [O'Hara]",
    ),
    boot(
      "nio-8080-exec-2",
      "org.hibernate.orm.jdbc.bind",
      "binding parameter (1:VARCHAR) <- [null]",
    ),
    boot(
      "nio-8080-exec-1",
      "org.hibernate.orm.jdbc.bind",
      "binding parameter (2:TIMESTAMP_UTC) <- [2026-12-25T10:00:00Z]",
    ),
    boot("nio-8080-exec-2", "org.hibernate.orm.jdbc.bind", "binding parameter (2:BIGINT) <- [7]"),
    boot("nio-8080-exec-1", SERVLET, "Completed 200 OK"),
    ...[1, 2, 3].flatMap((i) => [
      boot("nio-8080-exec-2", "org.hibernate.SQL", "select c from customer c where c.id=?"),
      boot(
        "nio-8080-exec-2",
        "o.h.type.descriptor.sql.BasicBinder",
        `binding parameter [1] as [BIGINT] - [${i}]`,
      ),
    ]),
  ]);
  const [a, b] = log.requests;
  if (!a || !b) throw new Error("two requests");
  expect([a.name, a.status, b.name, b.status]).toEqual([
    "GET /orders?city=Pune",
    "200",
    "POST /orders",
    "",
  ]);
  expect(a.sent.map(filled)).toEqual([
    "select o1_0.id from orders o1_0 where o1_0.city='O''Hara' and o1_0.at>'2026-12-25 10:00:00+00:00' and o1_0.note='?'",
  ]);
  const told = together(b);
  expect(told.map((t) => [t.all.length, oneByOne(t)])).toEqual([
    [1, false],
    [3, true],
  ]);
  expect(told[1]?.all.map(filled)[2]).toBe("select c from customer c where c.id=3");
  expect(filled(b.sent[0] as (typeof b.sent)[0])).toBe(
    "insert into orders (code,id) values (null,7)",
  );
});

test("what no request sent, JdbcTemplate, and logs written in other ways", () => {
  const log = new SqlLog();
  log.feed([
    boot(
      "scheduling-1",
      "o.s.jdbc.core.JdbcTemplate",
      "Executing prepared SQL statement [select a from b where c = ? and d = ?]",
    ),
    boot(
      "scheduling-1",
      "o.s.jdbc.core.StatementCreatorUtils",
      "Setting SQL statement parameter value: column index 1, parameter value [x], value class [java.lang.String], SQL type unknown",
    ),
    boot(
      "scheduling-1",
      "o.s.jdbc.core.StatementCreatorUtils",
      "Setting SQL statement parameter value: column index 2, parameter value [5], value class [java.lang.Integer], SQL type 4",
    ),
    boot("scheduling-1", "org.hibernate.SQL", "select 1", 200),
    boot("scheduling-1", "org.hibernate.SQL", "select 2", 9000),
    { n: 90, at_ms: at, text: "10:00:00.000 [main] DEBUG org.hibernate.SQL -- select 3" },
    {
      n: 91,
      at_ms: at,
      text: '{"thread_name":"http-1","logger":"org.hibernate.SQL"}',
      logger: "org.hibernate.SQL",
      message: "select 4",
    },
    { n: 92, at_ms: at, text: "select 5 from a log that says nothing" },
  ]);
  expect(log.requests.map((r) => [r.name, r.own, r.sent.map(filled).join("; ")])).toEqual([
    ["scheduling-1", true, "select a from b where c = 'x' and d = 5; select 1"],
    ["scheduling-1", true, "select 2"],
    ["main", true, "select 3"],
    ["http-1", true, "select 4"],
  ]);
});

test("a value that is not all in the log stays a parameter; one go with many rows is one", () => {
  const log = new SqlLog();
  log.feed([
    boot("main", "org.hibernate.SQL", "insert into a values (?,?)"),
    boot("main", "org.hibernate.orm.jdbc.bind", "binding parameter (1:BIGINT) <- [1]"),
    boot("main", "org.hibernate.orm.jdbc.bind", "binding parameter (2:VARCHAR) <- [two"),
    boot("main", "org.hibernate.orm.jdbc.bind", "binding parameter (1:BIGINT) <- [2]"),
    boot("main", "org.hibernate.orm.jdbc.bind", "binding parameter (2:BLOB) <- [java.nio]"),
  ]);
  const s = log.requests[0]?.sent[0];
  expect(s && [s.sets, filled(s)]).toEqual([2, "insert into a values (2,?)"]);
});

test("a line of Hibernate is laid out", () => {
  expect(
    laidOut(
      "select a,(select 1 from x where y=1) from orders o left join customer c on c.id=o.c where a=' from ' order by a",
    ),
  ).toBe(
    "select a,(select 1 from x where y=1)\nfrom orders o\nleft join customer c on c.id=o.c\nwhere a=' from '\norder by a",
  );
  expect(laidOut("delete from a where b=1")).toBe("delete from a\nwhere b=1");
  expect(inShort(`select ${"o1_0.id,".repeat(20)}o1_0.x from orders o1_0 where o1_0.id=?`)).toBe(
    "select … from orders o1_0 where o1_0.id=?",
  );
});
