import { describe, expect, it } from "vitest";
import { isBuildFile, isSpringConfig } from "../editor/buildFile";
import { type Mark, menuOf } from "../editor/spring";
import { curlOf, type Place } from "../editor/springPlaces";
import { grouped } from "../views/spring";
import { slug } from "../views/springNew";

const place = (label: string): Place => ({
  root: "/w",
  path: `a/${label}.java`,
  line: 3,
  col: 1,
  label,
  detail: "",
});
const labels = (m: ReturnType<typeof menuOf>["menu"]) =>
  m.map((e) => (e === "-" ? "-" : e.label)).filter((l) => l !== "-");

describe("Spring in the editor", () => {
  it("goes to the only place, and lists several", () => {
    const m: Mark = { line: 1, kind: "bean", title: "Bean `a`", places: [place("One")] };
    expect(menuOf([m], 8080, { x: 0, y: 0 }).one?.label).toBe("One");
    const two = menuOf([{ ...m, places: [place("One"), place("Two")] }], 8080, { x: 0, y: 0 });
    expect(two.one).toBeUndefined();
    expect(labels(two.menu)).toEqual(["Bean a", "One", "Two"]);
  });

  it("offers the other repositories for an endpoint and a topic", () => {
    const at = { x: 0, y: 0 };
    const web: Mark = {
      line: 1,
      kind: "endpoint",
      title: "GET /a",
      places: [],
      endpoint: { method: "GET", path: "/a", kind: "server" },
    };
    expect(labels(menuOf([web], 8080, at).menu)).toEqual([
      "GET /a",
      "Find callers in other repositories",
      "Send a request…",
      "Copy as curl",
      "Copy path",
    ]);
    const topic: Mark = {
      ...web,
      kind: "listener",
      title: "Listens to a",
      endpoint: { method: "topic", path: "a", kind: "listener" },
    };
    expect(labels(menuOf([topic], 8080, at).menu)).toEqual([
      "Listens to a",
      "Find in other repositories",
    ]);
  });

  it("writes a curl a shell can run", () => {
    expect(curlOf({ method: "GET", path: "/a/{id}", kind: "server" }, 8081)).toBe(
      "curl -g -X GET 'http://localhost:8081/a/{id}'",
    );
    expect(curlOf({ method: "POST", path: "/it's", kind: "server" }, 80)).toBe(
      `curl -X POST -H 'Content-Type: application/json' -d '{}' 'http://localhost:80/it'\\''s'`,
    );
  });

  it("knows its files", () => {
    expect(
      ["a/application.yml", "application-dev.properties", "bootstrap.yaml", "x/my.yml"].map(
        isSpringConfig,
      ),
    ).toEqual([true, true, true, false]);
    expect(
      ["build.gradle", "a/settings.gradle.kts", "gradle/libs.versions.toml", "a.toml"].map(
        isBuildFile,
      ),
    ).toEqual([true, true, true, false]);
  });
});

describe("the Spring view", () => {
  const groups = [
    { name: "orders", lines: [{ id: "1", tag: "GET", text: "/orders" }] },
    { name: "stock", lines: [{ id: "2", tag: "POST", text: "/stock" }] },
  ];
  it("closes a group, and a filter opens it", () => {
    const closed = new Set(["orders"]);
    expect(grouped(groups, "", closed).map((l) => l.id)).toEqual([
      "head:orders",
      "head:stock",
      "2",
    ]);
    expect(grouped(groups, "get ord", closed).map((l) => l.id)).toEqual(["head:orders", "1"]);
    expect(grouped(groups, "none", closed)).toEqual([]);
  });
  it("makes a folder of a name", () => {
    expect([slug("Order service"), slug(" --A.b! ")]).toEqual(["order-service", "a-b"]);
  });
});
