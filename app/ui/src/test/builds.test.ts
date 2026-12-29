import { beforeEach, describe, expect, it } from "vitest";
import { buildName, lineOf, setSkipTests, withSwitches, wordsOf } from "../core/builds";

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
