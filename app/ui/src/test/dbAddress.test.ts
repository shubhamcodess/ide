import { expect, it } from "vitest";
import { fileFor, KINDS, made, nameFrom, taken, turned } from "../core/dbAddress";

const parts = (kind: string, host: string, port: string, base: string, rest = "") => ({
  kind,
  host,
  port,
  base,
  rest,
});

it("takes an address apart and puts the same one together", () => {
  const all: [string, ReturnType<typeof parts>][] = [
    [
      "jdbc:postgresql://localhost:5432/orders?ssl=true",
      parts("postgresql", "localhost", "5432", "orders", "?ssl=true"),
    ],
    ["jdbc:postgresql://[::1]:5432/a", parts("postgresql", "[::1]", "5432", "a")],
    ["jdbc:mysql://db.example.org/a", parts("mysql", "db.example.org", "", "a")],
    ["jdbc:oracle:thin:@//h:1521/XEPDB1", parts("oracle", "h", "1521", "XEPDB1")],
    [
      "jdbc:sqlserver://h:1433;databaseName=Shop;encrypt=true",
      parts("sqlserver", "h", "1433", "Shop", ";encrypt=true"),
    ],
    ["jdbc:db2://h:50000/A:currentSchema=X;", parts("db2", "h", "50000", "A", ":currentSchema=X;")],
    ["jdbc:sqlite:/a/b.db?mode=ro", parts("sqlite", "", "", "/a/b.db", "?mode=ro")],
    ["jdbc:h2:file:~/data/a;MODE=MySQL", parts("h2", "", "", "~/data/a", ";MODE=MySQL")],
  ];
  for (const [url, p] of all) {
    expect(taken(url)).toEqual(p);
    expect(made(p)).toBe(url);
  }
  for (const k of KINDS) {
    const p = turned(parts("postgresql", "h", "5432", "a"), k.id);
    expect(taken(made(p))).toEqual(p);
  }
});

it("leaves alone what the fields cannot say", () => {
  for (const url of [
    "",
    "postgresql://h/a",
    "jdbc:postgresql://a:1,b:2/x",
    "jdbc:postgresql://me:secret@h/x",
    "jdbc:oracle:thin:@h:1521:XE",
    "jdbc:oracle:thin:@(DESCRIPTION=(ADDRESS=x))",
    "jdbc:sqlserver://h\\instance;databaseName=a",
    "jdbc:sqlite::memory:",
    "jdbc:h2:tcp://h/a",
    "jdbc:snowflake://x",
  ])
    expect(taken(url), url).toBeNull();
});

it("keeps the place when the kind changes, but not the usual port", () => {
  const pg = parts("postgresql", "h", "5432", "a", "?ssl=true");
  expect(turned(pg, "mysql")).toEqual(parts("mysql", "h", "3306", "a"));
  expect(turned({ ...pg, port: "7000" }, "mysql").port).toBe("7000");
  expect(turned(pg, "sqlite")).toEqual(parts("sqlite", "", "", ""));
  expect(turned(parts("sqlite", "", "", "/a.db"), "oracle")).toEqual(
    parts("oracle", "localhost", "1521", ""),
  );
});

it("knows the file and a name", () => {
  expect(fileFor("h2", "/a/shop.mv.db")).toBe("/a/shop");
  expect(fileFor("sqlite", "/a/shop.db")).toBe("/a/shop.db");
  expect(nameFrom(parts("postgresql", "localhost", "5432", "core"))).toBe("core local");
  expect(nameFrom(parts("mysql", "db.example.org", "", "core"))).toBe("core on db.example.org");
  expect(nameFrom(parts("sqlite", "", "", "/a/shop.db"))).toBe("shop.db");
});
