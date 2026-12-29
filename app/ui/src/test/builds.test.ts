import { beforeEach, describe, expect, it, test } from "vitest";
import {
  buildLine,
  buildName,
  goingOn,
  lineOf,
  nearestFirst,
  setSkipTests,
  withSwitches,
  wordsOf,
} from "../core/builds";

describe("Maven and Gradle", () => {
  beforeEach(() => setSkipTests(false));
  it("splits a typed line as a shell would", () => {
    expect(wordsOf(`clean install -Dname="a b" 'c d' -x test`)).toEqual([
      ...["clean", "install", "-Dname=a b", "c d", "-x", "test"],
    ]);
    expect(wordsOf(lineOf(["-Dname=a b", "test"]))).toEqual(["-Dname=a b", "test"]);
  });
  it("skips tests unless they are asked for", () => {
    const maven = (...goals: string[]) => withSwitches({ root: "/r", tool: "maven", goals });
    const gradle = (...goals: string[]) => withSwitches({ root: "/r", tool: "gradle", goals });
    expect(maven("package")).toEqual(["package"]);
    setSkipTests(true);
    expect(maven("package")).toEqual(["package", "-DskipTests"]);
    expect(maven("clean", "test")).toEqual(["clean", "test"]);
    expect(gradle("build")).toEqual(["build", "-x", "test"]);
    expect(gradle("build", "-x", "test")).toEqual(["build", "-x", "test"]);
  });
  it("names a run after its module and goals", () => {
    const g = ["org.apache.maven.plugins:maven-clean-plugin:clean", "-X"];
    expect(buildName({ root: "/a/shop", tool: "maven", goals: g })).toBe(
      "shop maven-clean-plugin:clean",
    );
    expect(buildName({ root: "/a/shop", tool: "gradle", module: ":app", goals: ["build"] })).toBe(
      "app build",
    );
  });
});

test("a line for Maven or Gradle is known by how one types it", () => {
  expect(buildLine("mvn clean install")).toEqual({ tool: "maven", line: "clean install" });
  expect(buildLine("./mvnw  -q test ")).toEqual({ tool: "maven", line: "-q test" });
  expect(buildLine("gradlew.bat build")).toEqual({ tool: "gradle", line: "build" });
  expect(buildLine("mvn")).toEqual({ tool: "maven", line: "" });
  expect(buildLine("mvnrepository")).toBeNull();
  expect(buildLine("gradle.properties")).toBeNull();
  const at = (root: string) => ({ root, tool: "maven" as const });
  const all = [at("/w/a"), at("/w/shop"), at("/w/shop/svc")];
  expect(nearestFirst(all, "/w/shop/svc/pom.xml").map((p) => p.root)).toEqual([
    "/w/shop/svc",
    "/w/shop",
    "/w/a",
  ]);
  expect(goingOn("maven", undefined, "clean")).toEqual(["clean install", "clean verify"]);
});

it("a run setting has a name as people write it", async () => {
  const { freeName, validName } = await import("../core/running");
  for (const ok of ["My shop (local)", "käse", "a.b-c"]) expect(validName(ok)).toBe(true);
  for (const no of ["", " ", ".x", "a/b", "a:b", "a,b", "x".repeat(65)])
    expect(validName(no)).toBe(false);
  expect(freeName("clean install -DskipTests")).toBe("clean install -DskipTests");
  expect(validName(freeName("a/b:c, d"))).toBe(true);
});
